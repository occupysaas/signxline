//! The content that other content can draw: forms, the glyphs of Type 3 fonts, patterns and
//! the forms of soft masks. The operators around the content of a page end what the page
//! leaves, but they can't end what one of these does to the content after it.
//!
//! Follow Do and soft masks with the caller's fill and stroke spaces. Cache each
//! stream by the operands those spaces require and the resources that resolve
//! its names. Every possible content stream still gets checked, even unused. The
//! streams that are left out have a use, wherever they are named, that is surely another
//! one, such as an image or a font program.

use std::collections::{BTreeSet, HashMap, HashSet};

use hayro_syntax::object as syntax;
use hayro_syntax::xref::XRef;
use lopdf::{Dictionary, Object, ObjectId};

use crate::PdfError;
use crate::colors::{Parts, Profiles, Spaces, inline_device};
use crate::filters::{Filter, spend};
use crate::rewrite::{ends_as_it_began, hayro_id, is_default_space, paints, require};
use hayro_syntax::page::Resources;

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
    Glyph,
    Appearance,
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
            (Use::Glyphs, _) => Use::Glyph,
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
            (Use::Object | Use::Appearance | Use::Glyph | Use::Content, _) => NOTHING,

            (Use::Form, b"Fields") => Use::Annotation,
            (Use::Form | Use::Annotation, b"DR") => Use::Resources,
            (Use::Form, b"XFA" | b"CO") => NOTHING,
            // The icons of a button.
            (Use::Annotation, b"MK") => Use::Objects,
            (Use::Annotation, b"AP") => Use::Looks,
            (Use::Looks, _) => Use::Look,
            (Use::Look, _) => Use::Appearance,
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
            Use::Unknown
                | Use::PageContent
                | Use::Object
                | Use::Glyph
                | Use::Appearance
                | Use::Look
                | Use::Pattern
                | Use::Content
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

pub(crate) type Call = (ObjectId, [Parts; 2]);

/// Resolve a name where the operator occurs. A gs leaves both spaces alone,
/// but its soft mask group uses the state at gs (ISO 32000-2, 11.6.5).
pub(crate) struct Calls<'a> {
    objects: syntax::Dict<'a>,
    states: syntax::Dict<'a>,
    /// The group of the soft mask of each state that was looked up. To find it
    /// takes reading the whole state.
    masks: HashMap<Vec<u8>, Option<ObjectId>>,
    pub(crate) pending: Vec<Call>,
}

impl<'a> Calls<'a> {
    pub(crate) fn new(resources: &Resources<'a>) -> Self {
        Self {
            objects: resources.x_objects.clone(),
            states: resources.ext_g_states.clone(),
            masks: HashMap::new(),
            pending: Vec::new(),
        }
    }

    pub(crate) fn record(
        &mut self,
        op: &[u8],
        name: &[u8],
        colors: [Parts; 2],
        left: &mut usize,
    ) -> Result<(), PdfError> {
        let target = if op == b"Do" {
            let form = self.objects.get_ref(name);
            form.map(|id| crate::flatten::lopdf_id(id.into()))
                .transpose()?
        } else if let Some(group) = self.masks.get(name) {
            *group
        } else {
            let group = self.group(name, left)?;
            spend(left, name.len() + std::mem::size_of::<ObjectId>())?;
            self.masks.insert(name.to_vec(), group);
            group
        };
        if let Some(stream) = target {
            let call = (stream, colors);
            if self.pending.last() != Some(&call) {
                spend(left, std::mem::size_of::<Call>())?;
                self.pending.push(call);
            }
        }
        Ok(())
    }

    fn group(&self, name: &[u8], left: &mut usize) -> Result<Option<ObjectId>, PdfError> {
        let Some(state) = self.states.get::<syntax::Dict<'_>>(name) else {
            return Ok(None);
        };
        spend(left, state.data().len())?;
        let Some(mask) = state.get::<syntax::Dict<'_>>("SMask") else {
            return Ok(None);
        };
        spend(left, mask.data().len())?;
        let group = mask.get_ref("G");
        group
            .map(|id| crate::flatten::lopdf_id(id.into()))
            .transpose()
    }
}

type Key = (Call, [*const u8; 3]);

struct Frame<'a> {
    resources: Resources<'a>,
    calls: Vec<Call>,
    key: Option<Key>,
    height: usize,
}

struct Walk<'a> {
    file: &'a lopdf::Document,
    xref: &'a XRef,
    streams: BTreeSet<ObjectId>,
    nested: Nested,
    left: usize,
    renames_device: bool,
    // None while on the stack. A completed subtree still counts towards depth.
    heights: HashMap<Key, Option<usize>>,
    fonts: HashSet<[*const u8; 4]>,
    glyphs: Vec<(Resources<'a>, Vec<Call>)>,
}

impl<'a> Walk<'a> {
    /// Type 3 procedures use the font's resources, or the enclosing
    /// resources when the font omits them (ISO 32000-2, 9.6.4).
    fn collect_glyphs(&mut self, resources: &Resources<'a>) -> Result<(), PdfError> {
        let names = [
            &resources.fonts,
            &resources.color_spaces,
            &resources.x_objects,
            &resources.ext_g_states,
        ];
        if !self.fonts.insert(names.map(|d| d.data().as_ptr())) {
            return Ok(());
        }
        let states = &resources.ext_g_states;
        spend(
            &mut self.left,
            resources.fonts.data().len() + states.data().len(),
        )?;
        let named = resources
            .fonts
            .keys()
            .filter_map(|name| resources.fonts.get::<syntax::Dict<'_>>(name));
        let selected = states.keys().filter_map(|name| {
            let state = states.get::<syntax::Dict<'_>>(name)?;
            let font = state.get::<syntax::Array<'_>>("Font")?;
            font.iter::<syntax::Dict<'_>>().next()
        });
        for font in named.chain(selected) {
            let Some(procs) = font.get::<syntax::Dict<'_>>("CharProcs") else {
                continue;
            };
            spend(
                &mut self.left,
                procs.data().len() + std::mem::size_of::<Resources<'_>>(),
            )?;
            let mut calls = Vec::new();
            for name in procs.keys() {
                if let Some(id) = procs.get_ref(name) {
                    spend(&mut self.left, std::mem::size_of::<Call>())?;
                    calls.push((crate::flatten::lopdf_id(id.into())?, [Parts::Unknown; 2]));
                }
            }
            let own = font
                .get::<syntax::Dict<'_>>("Resources")
                .map(Resources::new);
            self.glyphs
                .push((own.unwrap_or_else(|| resources.clone()), calls));
        }
        Ok(())
    }

    fn follow(&mut self, resources: Resources<'a>, calls: Vec<Call>) -> Result<(), PdfError> {
        self.collect_glyphs(&resources)?;
        let mut stack = vec![Frame {
            resources,
            calls,
            key: None,
            height: 0,
        }];
        while !stack.is_empty() {
            let depth = stack.len();
            let frame = stack.last_mut().unwrap();
            let Some(call @ (id, first)) = frame.calls.pop() else {
                let done = stack.pop().unwrap();
                if let Some(key) = done.key {
                    self.heights.insert(key, Some(done.height));
                    let parent = stack.last_mut().unwrap();
                    parent.height = parent.height.max(done.height + 1);
                }
                continue;
            };
            if !self.streams.contains(&id) {
                continue;
            }
            let own = self
                .xref
                .get::<syntax::Stream<'_>>(hayro_id(id))
                .and_then(|stream| stream.dict().get::<syntax::Dict<'_>>("Resources"));
            let resources = own
                .map(Resources::new)
                .unwrap_or_else(|| frame.resources.clone());
            let names = [
                &resources.color_spaces,
                &resources.x_objects,
                &resources.ext_g_states,
            ];
            let key = (call, names.map(|dict| dict.data().as_ptr()));
            let height = match self.heights.get(&key) {
                // A cycle has returned to exactly the same state.
                Some(None) => continue,
                Some(Some(height)) => Some(*height),
                None => None,
            };
            if depth + height.unwrap_or(0) > crate::rewrite::MAX_TREE_DEPTH {
                return Err(PdfError::TooComplex);
            }
            if let Some(height) = height {
                frame.height = frame.height.max(height + 1);
                continue;
            }
            spend(&mut self.left, std::mem::size_of::<(Key, Option<usize>)>())?;
            self.heights.insert(key, None);
            let mut calls = Vec::new();
            if let Some(content) = decode(self.file, self.xref, id, &mut self.left)? {
                self.nested.paints.insert(id, paints(&content));
                let mut spaces =
                    Spaces::new(self.file, self.xref, resources.color_spaces.clone(), None);
                spaces.first = first;
                spaces.calls = Some(Calls::new(&resources));
                require(ends_as_it_began(
                    content,
                    self.renames_device,
                    &mut spaces,
                    &mut self.left,
                )?)?;
                calls = spaces.calls.unwrap().pending;
            } else {
                self.nested.is_complete = false;
            }
            self.collect_glyphs(&resources)?;
            stack.push(Frame {
                resources,
                calls,
                key: Some(key),
                height: 0,
            });
        }
        Ok(())
    }
}

/// Check forms with the colours at Do (ISO 32000-2, 8.10). Unused
/// streams still get the original standalone check.
pub(crate) fn check(file: &lopdf::Document, pdf: &hayro_syntax::Pdf) -> Result<Nested, PdfError> {
    check_with_limit(file, pdf, MAX_NESTED)
}

fn check_with_limit(
    file: &lopdf::Document,
    pdf: &hayro_syntax::Pdf,
    limit: usize,
) -> Result<Nested, PdfError> {
    let any = |is_it: &dyn Fn(&Object) -> bool| {
        let mut objects = file.objects.values();
        objects.any(|object| has(object, &is_it))
    };
    require(!any(&is_default_name))?;
    let mut roots = Vec::new();
    let mut walk = Walk {
        file,
        xref: pdf.xref(),
        streams: streams(file, &mut roots),
        nested: Nested {
            paints: HashMap::new(),
            is_complete: true,
        },
        left: limit,
        renames_device: any(&|object| renames_device(file, object)),
        heights: HashMap::new(),
        fonts: HashSet::new(),
        glyphs: Vec::new(),
    };
    let mut left = crate::rewrite::MAX_CONTENT;
    let mut profiles = Profiles::default();
    if !walk.streams.is_empty() {
        for page in pdf.pages().iter() {
            let calls = crate::rewrite::page_calls(file, pdf, page, &mut profiles, &mut left)?;
            walk.follow(page.resources().clone(), calls)?;
        }
    }
    let empty = Resources::new(syntax::Dict::default());
    let (glyphs, roots): (Vec<_>, Vec<_>) = roots
        .into_iter()
        .partition(|(_, first)| *first == [Parts::Unknown; 2]);
    walk.follow(empty.clone(), roots)?;
    while let Some((resources, calls)) = walk.glyphs.pop() {
        walk.follow(resources, calls)?;
    }
    for call in glyphs {
        if !walk.nested.paints.contains_key(&call.0) {
            walk.follow(empty.clone(), vec![call])?;
        }
    }
    for id in walk.streams.clone() {
        if !walk.nested.paints.contains_key(&id) {
            walk.follow(empty.clone(), vec![(id, [Parts::Numbers(1); 2])])?;
        }
    }
    Ok(walk.nested)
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
fn streams(file: &lopdf::Document, roots: &mut Vec<Call>) -> BTreeSet<ObjectId> {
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
                    // Appearances start afresh. Coloured tiling patterns have
                    // the initial state, uncoloured ones cannot set colours
                    // (ISO 32000-2, 8.7.3). What a Type 3 glyph starts with
                    // isn't said, so it has to choose its spaces (9.6.4).
                    match used {
                        Use::Glyph => roots.push((id, [Parts::Unknown; 2])),
                        Use::Pattern
                            if dict
                                .get_deref(b"PaintType", file)
                                .and_then(Object::as_i64)
                                .ok()
                                == Some(2) =>
                        {
                            roots.push((id, [Parts::Stencil; 2]))
                        }
                        Use::Look | Use::Appearance | Use::Pattern => {
                            roots.push((id, [Parts::Numbers(1); 2]))
                        }
                        _ => {}
                    }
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

#[test]
fn inherited_state_costs_once_even_for_alternating_calls() {
    use crate::common;
    let mut doc = common::document(&[common::Page {
        content: "/X Do 0 0 0 rg /X Do 0 g ".repeat(50).into(),
        ..Default::default()
    }]);
    let form = common::add_form(&mut doc, [1., 0., 0., 1., 0., 0.], &" ".repeat(10000));
    common::add_resource(&mut doc, 1, "XObject", "X", form);
    let pdf = hayro_syntax::Pdf::new(common::save_classic(doc.clone())).unwrap();
    assert!(matches!(
        check_with_limit(&doc, &pdf, 15000),
        Err(PdfError::TooComplex)
    ));
    check_with_limit(&doc, &pdf, 25000).unwrap();
}

#[test]
fn a_state_is_read_once_however_often_it_is_selected() {
    use crate::common;
    use lopdf::dictionary;
    let mut doc = common::document(&[common::Page {
        content: "/S gs ".repeat(1000).into(),
        ..Default::default()
    }]);
    let form = common::add_form(&mut doc, [1., 0., 0., 1., 0., 0.], "");
    common::add_resource(&mut doc, 1, "XObject", "X", form);
    let state = dictionary! {"Pad" => Object::string_literal("x".repeat(100_000))};
    common::add_resource(&mut doc, 1, "ExtGState", "S", state);
    let pdf = hayro_syntax::Pdf::new(common::save_classic(doc.clone())).unwrap();
    let calls = |left: &mut usize| {
        let page = &pdf.pages()[0];
        crate::rewrite::page_calls(&doc, &pdf, page, &mut Profiles::default(), left)
    };
    let mut left = 150_000;
    calls(&mut left).unwrap();
    // It is counted, and only once.
    assert!(left < 50_000, "{left}");
}
