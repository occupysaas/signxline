//! The content that other content can draw: forms, the glyphs of Type 3 fonts, patterns and
//! the forms of soft masks. The operators around the content of a page end what the page
//! leaves, but they can't end what one of these does to the content after it.
//!
//! Viewers don't agree on how a name leads to content, so nobody's rules for that are copied
//! here. Every stream that could be run is checked, whether something uses it or not. The
//! streams that are left out have a use, wherever they are named, that is surely another
//! one, such as an image or a font program.

use std::collections::{BTreeSet, HashMap, HashSet};

use hayro_syntax::object as syntax;
use hayro_syntax::xref::XRef;
use lopdf::{DecompressError, Dictionary, Object, ObjectId, Stream};

use crate::PdfError;
use crate::rewrite::{ends_as_it_began, hayro_id, paints, require};

/// How many bytes may be read and decoded, each step of a decoding counted.
const MAX_NESTED: usize = 128 * 1024 * 1024;

/// What something is used for, by the way that led to it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Use {
    /// Nothing here is ever run.
    Nothing,
    /// Everything here could be content.
    Unknown,
    Catalog,
    Names,
    Form,
    Annotation,
    /// A page or a node of the page tree.
    Page,
    /// The content of a page, which `Layer::draw` looks at.
    PageContent,
    Resources,
    Objects,
    /// One of `Objects`: an image, or content.
    Object,
    Image,
    Fonts,
    Font,
    States,
    State,
    SoftMask,
    Patterns,
    Pattern,
    Content,
}

impl Use {
    /// The use of an entry.
    fn of_entry(self, key: &[u8]) -> Use {
        const NOTHING: Use = Use::Nothing;
        match (self, key) {
            (Use::Nothing, _) => NOTHING,
            (Use::Objects, _) => Use::Object,
            (Use::Fonts, _) => Use::Font,
            (Use::States, _) => Use::State,
            (Use::Patterns, _) => Use::Pattern,

            (Use::Catalog, b"Pages") => Use::Page,
            (Use::Catalog, b"AcroForm") => Use::Form,
            (Use::Catalog, b"Names") => Use::Names,
            (
                Use::Catalog,
                b"Metadata" | b"PieceInfo" | b"StructTreeRoot" | b"OutputIntents" | b"Dests"
                | b"Outlines" | b"Threads" | b"OCProperties" | b"OpenAction" | b"AA" | b"AF"
                | b"Legal" | b"Perms" | b"DSS" | b"Collection" | b"SpiderInfo" | b"PageLabels"
                | b"ViewerPreferences" | b"Requirements",
            ) => NOTHING,
            (
                Use::Names,
                b"Dests"
                | b"JavaScript"
                | b"EmbeddedFiles"
                | b"Pages"
                | b"Templates"
                | b"IDS"
                | b"URLS"
                | b"AlternatePresentations"
                | b"Renditions",
            ) => NOTHING,

            (Use::Form, b"Fields") => Use::Annotation,
            (Use::Form | Use::Annotation, b"DR") => Use::Resources,
            (Use::Form, b"XFA" | b"CO") => NOTHING,
            (Use::Annotation, b"Parent" | b"Kids" | b"Popup" | b"IRT") => Use::Annotation,
            (
                Use::Annotation,
                b"P" | b"A" | b"AA" | b"PA" | b"Dest" | b"V" | b"DV" | b"Opt" | b"RC" | b"RV"
                | b"Contents" | b"FS" | b"Sound" | b"Movie" | b"OC" | b"AF" | b"Lock" | b"SV"
                | b"BS" | b"BE" | b"Border" | b"3DD" | b"3DV" | b"3DA" | b"RichMediaContent"
                | b"RichMediaSettings" | b"Measure" | b"PieceInfo" | b"Metadata",
            ) => NOTHING,

            (Use::Page, b"Kids" | b"Parent") => Use::Page,
            (Use::Page, b"Contents") => Use::PageContent,
            (Use::Page, b"Annots") => Use::Annotation,
            (Use::Page, b"Thumb") => Use::Image,
            (
                Use::Page,
                b"Group" | b"Metadata" | b"PieceInfo" | b"B" | b"A" | b"AA" | b"AF"
                | b"OutputIntents" | b"SeparationInfo" | b"VP" | b"Trans" | b"PresSteps"
                | b"BoxColorInfo",
            ) => NOTHING,
            (Use::Page | Use::Font, b"Resources") => Use::Resources,

            (Use::Resources, b"XObject") => Use::Objects,
            (Use::Resources, b"Font") => Use::Fonts,
            (Use::Resources, b"ExtGState") => Use::States,
            (Use::Resources, b"Pattern") => Use::Patterns,
            (Use::Resources, b"ColorSpace" | b"Shading" | b"Properties" | b"ProcSet") => NOTHING,

            (Use::Font, b"DescendantFonts") => Use::Font,
            (
                Use::Font,
                b"Encoding" | b"ToUnicode" | b"FontDescriptor" | b"CIDSystemInfo" | b"CIDToGIDMap"
                | b"Widths" | b"W" | b"W2" | b"Metadata" | b"PieceInfo",
            ) => NOTHING,
            (Use::State, b"SMask") => Use::SoftMask,
            (Use::State, b"Font") => Use::Font,
            (
                Use::State,
                b"BG" | b"BG2" | b"UCR" | b"UCR2" | b"TR" | b"TR2" | b"HT" | b"HTO" | b"Metadata",
            ) => NOTHING,
            (Use::Pattern, b"ExtGState") => Use::State,
            (Use::Pattern, b"Shading") => NOTHING,
            (Use::SoftMask, b"G") => Use::Content,
            (Use::SoftMask, b"TR" | b"BC") => NOTHING,

            // Ghostscript runs a mask that doesn't say that it is an image.
            (Use::Image, b"SMask" | b"Mask" | b"Alternates" | b"Image") => Use::Object,
            (_, _) => Use::Unknown,
        }
    }

    /// The use of an entry of a stream.
    fn of_stream_entry(self, key: &[u8]) -> Use {
        match key {
            b"Length" | b"Filter" | b"DecodeParms" | b"F" | b"FFilter" | b"FDecodeParms"
            | b"OC" | b"OPI" | b"Metadata" | b"PieceInfo" | b"AF" | b"Measure" | b"PtData" => {
                Use::Nothing
            }
            b"ColorSpace" if self == Use::Image => Use::Nothing,
            // A viewer can take the dictionary of a stream for any other one.
            _ if self.is_listed() => self.of_entry(key),
            b"Resources" => Use::Resources,
            b"ExtGState" => Use::State,
            b"Group" | b"Shading" | b"Ref" | b"PS" => Use::Nothing,
            _ => Use::Unknown,
        }
    }

    /// Whether `of_entry` knows entries of it.
    fn is_listed(self) -> bool {
        !matches!(
            self,
            Use::Unknown | Use::PageContent | Use::Object | Use::Pattern | Use::Content
        )
    }

    /// Whether a stream with this use is never run where other content is drawn.
    fn is_other(self) -> bool {
        matches!(self, Use::Nothing | Use::PageContent | Use::Image)
    }
}

/// The streams that could be run as content, all of which end as they began.
pub(crate) struct Nested {
    /// Whether each can leave a mark. A stream that can't be decoded isn't here.
    paints: HashMap<ObjectId, bool>,
    is_complete: bool,
}

impl Nested {
    /// Whether a stream can leave a mark, or `None` if it can't be decoded.
    pub(crate) fn paints(&self, id: ObjectId) -> Option<bool> {
        self.paints.get(&id).copied()
    }

    /// Refuses a file with content that can't be decoded. hayro shows nothing of it, but
    /// another viewer can show a part.
    pub(crate) fn check_complete(&self) -> Result<(), PdfError> {
        require(self.is_complete)
    }
}

/// Checks all content of a file that other content could draw, each stream once. Nothing may
/// be added to the file before.
pub(crate) fn check(file: &lopdf::Document, xref: &XRef) -> Result<Nested, PdfError> {
    let mut left = MAX_NESTED;
    let mut nested = Nested {
        paints: HashMap::new(),
        is_complete: true,
    };
    for id in streams(file) {
        let Some(content) = decode(file, xref, id, &mut left)? else {
            nested.is_complete = false;
            continue;
        };
        nested.paints.insert(id, paints(&content));
        require(ends_as_it_began(content, &mut left)?)?;
    }
    Ok(nested)
}

/// Finds the streams. An object that is used in several ways is looked at for each.
fn streams(file: &lopdf::Document) -> BTreeSet<ObjectId> {
    let mut found = BTreeSet::new();
    let mut seen: HashSet<(ObjectId, Use)> = HashSet::new();
    let root = file.trailer.get(b"Root").and_then(Object::as_reference);
    let pages: Vec<ObjectId> = file.page_iter().collect();
    let pages = pages.into_iter().map(|page| (page, Use::Page));
    let mut objects: Vec<(ObjectId, Use)> = pages.collect();
    objects.extend(root.map(|root| (root, Use::Catalog)));
    while let Some((id, used)) = objects.pop() {
        if used == Use::Nothing || !seen.insert((id, used)) {
            continue;
        }
        let mut pending: Vec<(&Object, Use)> = Vec::new();
        match file.objects.get(&id) {
            Some(Object::Stream(stream)) => {
                let dict = &stream.dict;
                // PostScript is for printers alone, and `flatten` takes it out.
                let is_image = matches!(
                    dict.get_deref(b"Subtype", file).and_then(Object::as_name),
                    Ok(b"Image" | b"PS")
                );
                let used = match used {
                    Use::Object if is_image => Use::Image,
                    _ => used,
                };
                if !used.is_other() {
                    found.insert(id);
                }
                pending.extend(entries(dict, |key| used.of_stream_entry(key)));
            }
            Some(object) => pending.push((object, used)),
            None => {}
        }
        // What is written directly inside.
        while let Some((object, used)) = pending.pop() {
            match object {
                Object::Reference(id) => objects.push((*id, used)),
                Object::Array(items) => pending.extend(items.iter().map(|item| (item, used))),
                Object::Dictionary(dict) => {
                    pending.extend(entries(dict, |key| used.of_entry(key)));
                }
                _ => {}
            }
        }
    }
    found
}

fn entries(
    dict: &Dictionary,
    use_of: impl Fn(&[u8]) -> Use,
) -> impl Iterator<Item = (&Object, Use)> {
    let entries = dict.iter().map(move |(key, value)| (value, use_of(key)));
    entries.filter(|(_, used)| *used != Use::Nothing)
}

/// Whether encoded data says where it ends.
fn has_end(filter: &[u8], data: &[u8]) -> bool {
    match filter {
        b"ASCIIHexDecode" => data.trim_ascii_end().ends_with(b">"),
        b"ASCII85Decode" => data.trim_ascii_end().ends_with(b"~>"),
        // After the two bytes of the header. Viewers don't mind a wrong checksum.
        b"FlateDecode" => data.get(2..).is_some_and(|data| {
            let mut reader = flate2::bufread::DeflateDecoder::new(data);
            std::io::copy(&mut reader, &mut std::io::sink()).is_ok()
        }),
        _ => true,
    }
}

/// The data of a stream, or `None` if it can't be decoded, or if the two readers don't get the
/// same. More than what is `left` is `TooComplex`, before it takes any memory.
pub(crate) fn decode(
    file: &lopdf::Document,
    xref: &XRef,
    id: ObjectId,
    left: &mut usize,
) -> Result<Option<Vec<u8>>, PdfError> {
    let Ok(Object::Stream(stream)) = file.get_object(id) else {
        return Ok(None);
    };
    let dict = &stream.dict;
    // The data is in another file, or hayro takes the short names of inline images.
    if dict.has(b"F") || dict.has(b"DP") {
        return Ok(None);
    }
    let list = |key: &[u8]| -> Vec<&Object> {
        let resolve = |object| {
            file.dereference(object)
                .map_or(&Object::Null, |found| found.1)
        };
        match dict.get(key).map(resolve) {
            Ok(Object::Array(items)) => items.iter().map(resolve).collect(),
            Ok(Object::Null) | Err(_) => Vec::new(),
            Ok(object) => vec![object],
        }
    };
    let mut spend = |size: usize| {
        *left = left.checked_sub(size).ok_or(PdfError::TooComplex)?;
        Ok(*left)
    };
    let mut most = spend(stream.content.len())?;
    let (filters, params) = (list(b"Filter"), list(b"DecodeParms"));
    let mut data = stream.content.clone();
    for (at, filter) in filters.into_iter().enumerate() {
        let mut dict = Dictionary::new();
        dict.set("Filter", filter.clone());
        if let Some(Object::Dictionary(params)) = params.get(at) {
            let mut own = Dictionary::new();
            for (key, value) in params {
                let value = file
                    .dereference(value)
                    .map_or(&Object::Null, |found| found.1);
                own.set(key.clone(), value.clone());
            }
            dict.set("DecodeParms", own);
        }
        let encoded = Stream::new(dict, data);
        data = match encoded.decompressed_content_with_limit(most) {
            Ok(data) => data,
            Err(lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. })) => {
                return Err(PdfError::TooComplex);
            }
            Err(_) => return Ok(None),
        };
        most = spend(data.len())?;
        // Without an end, viewers give more or less of the last bytes.
        if !filter
            .as_name()
            .is_ok_and(|filter| has_end(filter, &encoded.content))
        {
            return Ok(None);
        }
    }
    let read = xref.get::<syntax::Stream<'_>>(hayro_id(id));
    let read = read.and_then(|stream| stream.decoded_data().ok());
    Ok(read.is_some_and(|read| *read == *data).then_some(data))
}
