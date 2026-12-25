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
use lopdf::{Dictionary, Object, ObjectId};

use crate::PdfError;
use crate::colors::{Spaces, inline_device};
use crate::filters::{Filter, spend};
use crate::rewrite::{ends_as_it_began, hayro_id, is_default_space, paints, require};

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
    /// The appearances of an annotation: normal, rollover and down.
    Looks,
    /// One of `Looks`: content, or a list with content for each state.
    Look,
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
    Glyphs,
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
            (Use::Glyphs, _) => Use::Content,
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
                | b"XFAImages"
                | b"Renditions",
            ) => NOTHING,

            // Only a stream is run.
            (Use::Object | Use::Content, _) => NOTHING,

            (Use::Form, b"Fields") => Use::Annotation,
            (Use::Form | Use::Annotation, b"DR") => Use::Resources,
            (Use::Form, b"XFA" | b"CO") => NOTHING,
            // The icons of a button.
            (Use::Annotation, b"MK") => Use::Objects,
            (Use::Annotation, b"AP") => Use::Looks,
            (Use::Looks, _) => Use::Look,
            (Use::Look, _) => Use::Content,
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
            (Use::Font, b"CharProcs") => Use::Glyphs,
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

    /// The uses of an entry of a stream. A viewer can take its dictionary for any other one.
    /// If that is a list of names, each of them can be the name of content too.
    fn of_stream_entry(self, key: &[u8]) -> [Use; 2] {
        let listed = match self {
            Use::Objects | Use::Looks | Use::Fonts | Use::Glyphs | Use::States | Use::Patterns => {
                self.of_entry(key)
            }
            Use::Unknown => Use::Content,
            _ => Use::Nothing,
        };
        let own = match key {
            b"Length" | b"Filter" | b"DecodeParms" | b"F" | b"FFilter" | b"FDecodeParms"
            | b"OC" | b"OPI" | b"Metadata" | b"PieceInfo" | b"AF" | b"Measure" | b"PtData" => {
                Use::Nothing
            }
            b"ColorSpace" if self == Use::Image => Use::Nothing,
            _ if self.is_listed() => self.of_entry(key),
            b"Resources" => Use::Resources,
            b"ExtGState" => Use::State,
            b"Group" | b"Shading" | b"Ref" | b"PS" => Use::Nothing,
            _ => Use::Unknown,
        };
        [listed, own]
    }

    /// Whether `of_entry` knows entries of it.
    fn is_listed(self) -> bool {
        !matches!(
            self,
            Use::Unknown | Use::PageContent | Use::Object | Use::Look | Use::Pattern | Use::Content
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
    let any = |is_it: &dyn Fn(&Object) -> bool| {
        let mut objects = file.objects.values();
        objects.any(|object| has(object, &is_it))
    };
    require(!any(&is_default_name))?;
    let renames_device = any(&|object| renames_device(file, object));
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
        // Without colour spaces of its own, it is refused if it names one. Viewers may look for
        // it in different places.
        let own = xref.get::<syntax::Stream<'_>>(hayro_id(id));
        let own = own.and_then(|own| own.dict().get::<syntax::Dict<'_>>("Resources"));
        let own = own.and_then(|own| own.get::<syntax::Dict<'_>>("ColorSpace"));
        let mut spaces = Spaces::new(file, xref, own.unwrap_or_default(), None);
        let is_balanced = ends_as_it_began(content, renames_device, &mut spaces, &mut left)?;
        require(is_balanced)?;
    }
    Ok(nested)
}

/// Whether an object or anything that is written inside it is what is looked for.
fn has(object: &Object, is_it: &impl Fn(&Object) -> bool) -> bool {
    let in_dict = |dict: &Dictionary| dict.iter().any(|(_, value)| has(value, is_it));
    is_it(object)
        || match object {
            Object::Array(items) => items.iter().any(|item| has(item, is_it)),
            Object::Dictionary(dict) => in_dict(dict),
            Object::Stream(stream) => in_dict(&stream.dict),
            _ => false,
        }
}

/// Whether it is the name of a colour space that `flatten` removes. Viewers don't agree on what
/// they show if an image, a list of colours or anything else has it.
fn is_default_name(object: &Object) -> bool {
    matches!(object, Object::Name(name) if is_default_space(name))
}

/// Whether resources have another colour space under a name of one of the device. Some viewers
/// take that for an inline image, so it can have more data for them.
fn renames_device(file: &lopdf::Document, object: &Object) -> bool {
    let dict = match object {
        Object::Dictionary(dict) => dict,
        Object::Stream(stream) => &stream.dict,
        _ => return false,
    };
    let spaces = dict.get_deref(b"ColorSpace", file);
    let spaces = spaces.and_then(Object::as_dict);
    spaces.is_ok_and(|spaces| spaces.iter().any(|(name, _)| inline_device(name).is_some()))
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
                    pending.extend(entries(dict, |key| [used.of_entry(key)]));
                }
                _ => {}
            }
        }
    }
    found
}

fn entries<const N: usize>(
    dict: &Dictionary,
    uses_of: impl Fn(&[u8]) -> [Use; N],
) -> impl Iterator<Item = (&Object, Use)> {
    let entries = dict.iter();
    let entries = entries.flat_map(move |(key, value)| uses_of(key).map(|used| (value, used)));
    entries.filter(|(_, used)| *used != Use::Nothing)
}

/// The data of a stream, or `None` if it can't be decoded, or if the two readers don't get the
/// same. More than what is `left` is `TooComplex`, before it takes any memory.
pub(crate) fn decode(
    file: &lopdf::Document,
    xref: &XRef,
    id: ObjectId,
    left: &mut usize,
) -> Result<Option<Vec<u8>>, PdfError> {
    let Some(read) = xref.get::<syntax::Stream<'_>>(hayro_id(id)) else {
        return Ok(None);
    };
    let dict = read.dict();
    // The data is in another file, or hayro takes the short names of inline images.
    if dict.contains_key("F") || dict.contains_key("DP") {
        return Ok(None);
    }
    let Some(filters) = Filter::list(dict, false, left)? else {
        return Ok(None);
    };
    let mut data = read.raw_data().into_owned();
    spend(left, data.len())?;
    // Nothing comes out of nothing, also without the end that a filter needs.
    if data.is_empty() {
        return Ok(Some(data));
    }
    // This is what is written.
    let is_same = |object: &Object| matches!(object, Object::Stream(own) if own.content == data);
    if !file.get_object(id).is_ok_and(is_same) {
        return Ok(None);
    }
    for filter in &filters {
        match filter.decode(data, left)? {
            Some(decoded) => data = decoded,
            None => return Ok(None),
        }
    }
    // hayro does the same steps, so it can't take more.
    let decoded = read.decoded_data();
    Ok(decoded
        .is_ok_and(|decoded| *decoded == *data)
        .then_some(data))
}
