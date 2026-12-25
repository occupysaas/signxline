//! Makes a document ready to be drawn on: what is shown over its pages becomes a part of
//! them, and nothing in it acts any more but links.
//!
//! Where a viewer looks for something to do, only entries that are known to be harmless
//! stay: in the catalog, the pages, the outline and the links. Everywhere else,
//! `active.rs` finds by its shape what could act.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::{self, Write};
use std::rc::Rc;

use hayro_interpret::kurbo::{Affine, Rect as Box, Shape};
use hayro_syntax::content::UntypedIter;
use hayro_syntax::object::{self as syntax, Dict, MaybeRef, Name, ObjectIdentifier};
use hayro_syntax::page::Page;
use hayro_syntax::xref::XRef;
use hayro_syntax::{Pdf, PdfData};
use lopdf::{DecompressError, Dictionary, Object, ObjectId, Stream, dictionary};

use crate::active::{self, Kind, LINK_ACTION, Look, Seen, is_web_address, kind_of};
use crate::layers::Off;
use crate::rewrite::{
    Changes, Edits, Flat, Layer, add, damaged, dictionary_of, hayro_id, require, rewrite,
};
use crate::xmp::{self, Claim};
use crate::{PdfError, form, layers};

/// How many annotations are drawn into all pages. Pages can share a long list.
const MAX_DRAWN: usize = 100_000;
/// How many bytes all appearances may have when they are decoded, each counted once.
const MAX_APPEARANCES: usize = 1024 * 1024 * 1024;
/// The largest metadata that is read.
pub(crate) const MAX_METADATA: usize = 16 * 1024 * 1024;

/// The flags of an annotation that no viewer shows on the screen.
const HIDDEN: u32 = 1 << 1;
const NO_VIEW: u32 = 1 << 5;

/// A document that is ready to be drawn on.
#[derive(Clone, PartialEq)]
pub struct Flattened {
    pub bytes: Vec<u8>,
    /// How many embedded files were left out.
    pub attachments_removed: u32,
    /// Whether the document said that it conforms to PDF/A.
    pub pdfa_claim_removed: bool,
}

/// Shows the size only, so that a document can't end up in a log.
impl fmt::Debug for Flattened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Flattened")
            .field("bytes", &self.bytes.len())
            .field("attachments_removed", &self.attachments_removed)
            .field("pdfa_claim_removed", &self.pdfa_claim_removed)
            .finish()
    }
}

/// What a dictionary is for, which decides what stays in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Catalog,
    Names,
    PageTree,
    Page,
    /// The outline or an item of it.
    Outline,
    /// The annotation of a link.
    Link,
}

impl Role {
    pub(crate) fn keeps(self, key: &[u8]) -> bool {
        let kept: &[&str] = match self {
            Role::Catalog => &[
                "Type",
                "Version",
                "Extensions",
                "Pages",
                "PageLabels",
                "Names",
                "Dests",
                "ViewerPreferences",
                "PageLayout",
                "PageMode",
                "Outlines",
                "Threads",
                "URI",
                "Metadata",
                "StructTreeRoot",
                "MarkInfo",
                "Lang",
                "OutputIntents",
                "PieceInfo",
                "OCProperties",
            ],
            Role::Names => &["Dests"],
            Role::PageTree => &[
                "Type",
                "Parent",
                "Kids",
                "Count",
                "Resources",
                "MediaBox",
                "CropBox",
                "Rotate",
            ],
            Role::Page => &[
                "Type",
                "Parent",
                "LastModified",
                "Resources",
                "MediaBox",
                "CropBox",
                "BleedBox",
                "TrimBox",
                "ArtBox",
                "BoxColorInfo",
                "Contents",
                "Rotate",
                "Group",
                "Thumb",
                "B",
                "Dur",
                "Trans",
                "Annots",
                "Metadata",
                "PieceInfo",
                "StructParents",
                "ID",
                "PZ",
                "SeparationInfo",
                "Tabs",
                "UserUnit",
                "VP",
                "OutputIntents",
            ],
            Role::Outline => &[
                "Type", "Title", "Parent", "Prev", "Next", "First", "Last", "Count", "Dest", "A",
                "SE", "C", "F",
            ],
            // Without its appearance, its border and their colour.
            Role::Link => &[
                "Type",
                "Subtype",
                "Rect",
                "QuadPoints",
                "Contents",
                "P",
                "NM",
                "M",
                "F",
                "H",
                "A",
                "Dest",
                "StructParent",
                "OC",
                "Lang",
            ],
        };
        kept.iter().any(|kept| kept.as_bytes() == key)
    }
}

pub(crate) fn flatten(data: &PdfData) -> Result<Flattened, PdfError> {
    let mut attachments_removed = 0;
    let mut pdfa_claim_removed = false;
    let edit = |file: &mut lopdf::Document, pdf: &Pdf| {
        // It reads all objects, which can repair the list of them.
        let own = Pdf::new(data.clone()).map_err(|_| PdfError::CannotRewrite)?;
        if form::has_signatures(&own) {
            return Err(PdfError::Signed);
        }
        let off = layers::check(file)?;
        let kept: [&[u8]; 4] = [b"Root", b"Info", b"ID", b"Size"];
        let trailer = std::mem::take(&mut file.trailer).into_iter();
        // Files that only the trailer leads to are counted too.
        attachments_removed = count_files(file, trailer.clone().collect());
        file.trailer = trailer
            .filter(|(key, _)| kept.contains(&key.as_slice()))
            .collect();
        let edits = edit(file, pdf, off)?;
        pdfa_claim_removed = edits.metadata.is_some();
        Ok(Changes::Edited(edits))
    };
    let bytes = rewrite(data, edit, |written| {
        // Nobody may depend on the comparison alone for this.
        require(written.objects().into_iter().all(|object| !acts(object)))
    })?;
    Ok(Flattened {
        bytes,
        attachments_removed,
        pdfa_claim_removed,
    })
}

/// Whether an object of a written file has something in it that acts.
fn acts(object: syntax::Object<'_>) -> bool {
    let mut pending = vec![(object, true)];
    while let Some((object, is_own)) = pending.pop() {
        let dict = match object {
            syntax::Object::Array(items) => {
                let items = items.raw_iter().filter_map(|item| match item {
                    MaybeRef::NotRef(object) => Some((object, false)),
                    MaybeRef::Ref(_) => None,
                });
                pending.extend(items);
                continue;
            }
            syntax::Object::Stream(stream) => {
                if active::is_active_stream(stream.dict()) {
                    return true;
                }
                stream.dict().clone()
            }
            syntax::Object::Dict(dict) => {
                let kind = kind_of(&dict);
                // The links of pages are objects of their own.
                let is_link = is_own && kind == Kind::Annotation && is_kept_link(&dict);
                if kind.is_removed() && !is_link {
                    return true;
                }
                let is_known = |key: Name<'_>| LINK_ACTION.contains(&key.as_str());
                if kind == Kind::Link && !dict.keys().all(is_known) {
                    return true;
                }
                dict
            }
            _ => continue,
        };
        if dict.keys().any(|key| active::is_removed_entry(&dict, &key)) {
            return true;
        }
        pending.extend(dict.entries().filter_map(|(_, value)| match value {
            MaybeRef::NotRef(object) => Some((object, false)),
            MaybeRef::Ref(_) => None,
        }));
    }
    false
}

fn edit(file: &mut lopdf::Document, pdf: &Pdf, off: Off) -> Result<Edits, PdfError> {
    let mut flat = Flat::default();
    let mut edits = Edits::default();
    draw_annotations(file, pdf, off, &mut edits, &mut flat)?;
    trim_catalog(file, &mut edits, &mut flat)?;
    trim_page_tree(file, &mut flat)?;
    trim_outline(file, &mut flat)?;

    let mut active: HashSet<ObjectId> = HashSet::new();
    for (id, object) in &file.objects {
        let is_active = match object {
            Object::Dictionary(dict) => {
                let kind = kind_of(&Seen { file, dict });
                let is_link =
                    kind == Kind::Annotation && flat.roles.get(&hayro_id(*id)) == Some(&Role::Link);
                kind.is_removed() && !is_link
            }
            Object::Stream(stream) => {
                let dict = &stream.dict;
                active::is_active_stream(&Seen { file, dict })
            }
            _ => false,
        };
        if is_active {
            active.insert(*id);
        }
    }
    // Something that a page needs can't be deleted, and it can't stay either.
    require(active.is_disjoint(&drawn_objects(file)))?;
    let has_role = |id: &ObjectId| flat.roles.contains_key(&hayro_id(*id));
    require(!active.iter().any(has_role))?;

    let ids: Vec<ObjectId> = file.objects.keys().copied().collect();
    for id in ids {
        let Some(object) = file.objects.get_mut(&id) else {
            continue;
        };
        let mut object = std::mem::replace(object, Object::Null);
        clean(file, &mut object);
        file.objects.insert(id, object);
    }
    for id in &active {
        file.objects.remove(id);
    }
    file.prune_objects();
    flat.deleted = active.into_iter().map(hayro_id).collect();
    edits.flattened = Some(flat);
    Ok(edits)
}

/// Takes out everything that acts and is written directly inside an object. lopdf limits
/// how deep that can be.
fn clean(file: &lopdf::Document, object: &mut Object) {
    let is_removed = |object: &Object| match object {
        Object::Dictionary(dict) => kind_of(&Seen { file, dict }).is_removed(),
        _ => false,
    };
    let dict = match object {
        Object::Array(items) => {
            for item in items {
                if is_removed(item) {
                    *item = Object::Null;
                }
                clean(file, item);
            }
            return;
        }
        Object::Dictionary(dict) => {
            if kind_of(&Seen { file, dict }) == Kind::Link {
                keep(dict, |key| {
                    LINK_ACTION.iter().any(|kept| kept.as_bytes() == key)
                });
            }
            dict
        }
        Object::Stream(stream) => &mut stream.dict,
        _ => return,
    };
    let seen = Seen { file, dict };
    let is_gone = |(key, value): &(&Vec<u8>, &Object)| {
        is_removed(value) || active::is_removed_entry(&seen, key)
    };
    let gone: Vec<Vec<u8>> = dict
        .iter()
        .filter(is_gone)
        .map(|(key, _)| key.clone())
        .collect();
    for key in gone {
        dict.remove(&key);
    }
    for (_, value) in dict.iter_mut() {
        clean(file, value);
    }
}

fn keep(dict: &mut Dictionary, is_kept: impl Fn(&[u8]) -> bool) {
    let gone: Vec<Vec<u8>> = dict.iter().map(|(key, _)| key.clone()).collect();
    for key in gone.iter().filter(|key| !is_kept(key)) {
        dict.remove(key);
    }
}

/// Counts the embedded files that can be reached from the trailer. A file with several
/// names, or with a copy for each system, counts once.
fn count_files(file: &mut lopdf::Document, trailer: Dictionary) -> u32 {
    file.trailer = trailer;
    let reached = file.traverse_objects(|_| {});
    let mut files = BTreeSet::new();
    // Streams that a counted name leads to as well.
    let mut copies = BTreeSet::new();
    let trailer = file.trailer.iter().map(|(_, value)| value);
    let objects = reached
        .iter()
        .filter_map(|id| Some((Some(*id), file.objects.get(id)?)));
    let mut pending: Vec<(Option<ObjectId>, &Object)> =
        trailer.map(|value| (None, value)).chain(objects).collect();
    let mut streams = BTreeSet::new();
    while let Some((id, object)) = pending.pop() {
        let dict = match object {
            Object::Array(items) => {
                pending.extend(items.iter().map(|item| (None, item)));
                continue;
            }
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => {
                let dict = &stream.dict;
                if (Seen { file, dict }).name("Type").as_deref() == Some(b"EmbeddedFile") {
                    streams.extend(id);
                }
                dict
            }
            _ => continue,
        };
        let names = dict.get_deref(b"EF", file).and_then(Object::as_dict);
        if let Ok(names) = names {
            let mut found = ["UF", "F", "Unix", "Mac", "DOS"].iter().filter_map(|key| {
                let id = names
                    .get(key.as_bytes())
                    .and_then(Object::as_reference)
                    .ok()?;
                matches!(file.get_object(id), Ok(Object::Stream(_))).then_some(id)
            });
            files.extend(found.next());
            copies.extend(found);
        }
        pending.extend(dict.iter().map(|(_, value)| (None, value)));
    }
    files.extend(streams.difference(&copies));
    u32::try_from(files.len()).unwrap_or(u32::MAX)
}

/// Everything that decides how the pages look, without what isn't drawn. A resource in
/// `/Properties` only names a part of the content.
fn drawn_objects(file: &lopdf::Document) -> HashSet<ObjectId> {
    const NOT_DRAWN: [&[u8]; 6] = [
        b"AF",
        b"Metadata",
        b"PieceInfo",
        b"Properties",
        b"StructParent",
        b"StructParents",
    ];
    let mut pending: Vec<&Object> = Vec::new();
    for object in file.objects.values() {
        // Of the page tree with its pages, and what forms have on their own.
        if let Object::Dictionary(dict) = object {
            let kind = dict.get(b"Type").and_then(Object::as_name);
            if matches!(kind, Ok(b"Page" | b"Pages")) {
                let entries = [b"Contents".as_slice(), b"Resources"];
                pending.extend(entries.iter().filter_map(|key| dict.get(key).ok()));
            }
        }
    }
    for page in file.page_iter() {
        if let Ok(dict) = file.get_dictionary(page) {
            pending.extend(dict.get(b"Contents").ok());
            pending.extend(dict.get(b"Resources").ok());
        }
    }
    let mut seen = HashSet::new();
    while let Some(object) = pending.pop() {
        match object {
            Object::Reference(id) => {
                if seen.insert(*id) {
                    pending.extend(file.objects.get(id));
                }
            }
            Object::Array(items) => pending.extend(items),
            Object::Dictionary(dict) => pending.extend(drawn_entries(dict, &NOT_DRAWN)),
            Object::Stream(stream) => pending.extend(drawn_entries(&stream.dict, &NOT_DRAWN)),
            _ => {}
        }
    }
    seen
}

fn drawn_entries<'a>(
    dict: &'a Dictionary,
    without: &'a [&'a [u8]],
) -> impl Iterator<Item = &'a Object> {
    let entries = dict.iter();
    let entries = entries.filter(|(key, _)| !without.contains(&key.as_slice()));
    entries.map(|(_, value)| value)
}

/// Something that is drawn into a page.
enum Shown {
    /// A form with the matrix that puts it at its place.
    Form(ObjectId, Affine),
    /// Operators, as for a border.
    Operators(String),
}

/// What becomes of a list of annotations.
#[derive(Default)]
struct Plan {
    drawn: Vec<Shown>,
    /// The new list, or `None` if nothing is left in it.
    links: Option<Object>,
}

/// Draws the annotations of all pages into them, and leaves only bare links in the lists.
fn draw_annotations(
    file: &mut lopdf::Document,
    pdf: &Pdf,
    off: Off,
    edits: &mut Edits,
    flat: &mut Flat,
) -> Result<(), PdfError> {
    let mut layer = Layer::new();
    let mut looks = Appearances {
        off,
        forms: HashMap::new(),
        size: 0,
    };
    // Pages can share a list.
    let mut plans: HashMap<*const u8, Rc<Plan>> = HashMap::new();
    let mut left = MAX_DRAWN;
    let pages: Vec<ObjectId> = file.page_iter().collect();
    for (id, page) in pages.into_iter().zip(pdf.pages().iter()) {
        edits.wrappers.push(None);
        let list = form::annotations(pdf.xref(), page.raw());
        let Some(list) = list.map_err(|_| PdfError::CannotRewrite)? else {
            let page = file.get_dictionary_mut(id).map_err(damaged)?;
            page.remove(b"Annots");
            continue;
        };
        let plan = match plans.entry(list.data().as_ptr()) {
            Entry::Occupied(plan) => Rc::clone(plan.get()),
            Entry::Vacant(place) => {
                let is_shared = page.raw().get_ref("Annots").is_some();
                let dict = file.get_dictionary(id).map_err(damaged)?;
                let items = dict.get_deref(b"Annots", file).and_then(Object::as_array);
                let items = items.map_err(damaged)?.clone();
                let mut plan = Plan::default();
                plan.fill(file, pdf.xref(), (&list, items), &mut looks, flat)?;
                if let Some(Object::Array(links)) = plan.links.take_if(|_| is_shared) {
                    plan.links = Some(add(file, links)?.into());
                }
                Rc::clone(place.insert(Rc::new(plan)))
            }
        };
        let dict = file.get_dictionary_mut(id).map_err(damaged)?;
        match &plan.links {
            Some(links) => dict.set("Annots", links.clone()),
            None => {
                dict.remove(b"Annots");
            }
        }
        left = left
            .checked_sub(plan.drawn.len())
            .ok_or(PdfError::TooComplex)?;
        if !plan.drawn.is_empty() {
            let drawing = drawing(file, &mut layer, id, page, &plan.drawn)?;
            edits.wrappers.pop();
            let wrapper = layer.draw(file, pdf, id, page, drawing)?;
            edits.wrappers.push(Some(wrapper));
        }
    }
    edits.forms = looks.forms.into_keys().map(hayro_id).collect();
    Ok(())
}

/// The operators that draw all this on a page.
fn drawing(
    file: &mut lopdf::Document,
    layer: &mut Layer,
    id: ObjectId,
    page: &Page<'_>,
    drawn: &[Shown],
) -> Result<String, PdfError> {
    let mut content = String::new();
    for look in drawn {
        match look {
            Shown::Form(form, matrix) => {
                let name = layer.name(file, id, page, "XObject", *form)?;
                let [a, b, c, d, e, f] = matrix.as_coeffs();
                let _ = writeln!(
                    content,
                    "q\n{a:.9} {b:.9} {c:.9} {d:.9} {e:.6} {f:.6} cm\n/{name} Do\nQ"
                );
            }
            Shown::Operators(operators) => content.push_str(operators),
        }
    }
    Ok(content)
}

/// Whether an annotation stays: a link that viewers show, on any page.
pub(crate) fn is_kept_link(annotation: &Dict<'_>) -> bool {
    let is_link = annotation.name("Subtype").as_deref() == Some(b"Link");
    is_link && !is_hidden(annotation) && annotation.get::<syntax::Rect>("Rect").is_some()
}

fn is_hidden(annotation: &Dict<'_>) -> bool {
    let flags = annotation.get::<u32>("F").unwrap_or(0);
    flags & (HIDDEN | NO_VIEW) != 0
}

impl Plan {
    /// Takes the list as both readers have it.
    fn fill(
        &mut self,
        file: &mut lopdf::Document,
        xref: &XRef,
        (list, items): (&syntax::Array<'_>, Vec<Object>),
        looks: &mut Appearances,
        flat: &mut Flat,
    ) -> Result<(), PdfError> {
        form::check_complete(list).map_err(|_| PdfError::CannotRewrite)?;
        require(list.raw_iter().count() == items.len())?;
        let mut links: Vec<Object> = Vec::new();
        for (item, own) in list.raw_iter().zip(items) {
            let Some(annotation) = dictionary_of(xref, &item) else {
                continue;
            };
            if let Some(shown) = looks.of(file, &annotation)? {
                looks.check_layer(file, &annotation)?;
                self.drawn.push(shown);
            }
            if !is_kept_link(&annotation) {
                continue;
            }
            let id = match own {
                Object::Reference(id) => id,
                // Written inside the list. It becomes an object, like the others.
                Object::Dictionary(link) => add(file, link)?,
                _ => return Err(PdfError::CannotRewrite),
            };
            trim_link(file, id)?;
            set_role(flat, id, Role::Link)?;
            links.push(id.into());
        }
        self.links = (!links.is_empty()).then(|| links.into());
        Ok(())
    }
}

fn lopdf_id(id: ObjectIdentifier) -> Result<ObjectId, PdfError> {
    let generation = u16::try_from(id.gen_number).map_err(|_| PdfError::CannotRewrite)?;
    Ok((id.obj_number, generation))
}

/// An object has one role. A damaged file can use one in two ways.
fn set_role(flat: &mut Flat, id: ObjectId, role: Role) -> Result<(), PdfError> {
    let old = flat.roles.insert(hayro_id(id), role);
    require(old.is_none_or(|old| old == role))
}

/// Forms that annotations are shown with, each looked at once.
struct Appearances {
    off: Off,
    /// `None` if a form can't be drawn.
    forms: HashMap<ObjectId, Option<Appearance>>,
    size: usize,
}

#[derive(Clone, Copy)]
struct Appearance {
    /// The box of the form, with its matrix applied.
    bounds: Box,
    paints: bool,
}

impl Appearances {
    /// Refuses what is on a layer that is off. hayro shows it on a page image, and other
    /// viewers don't.
    fn check_layer(&self, file: &lopdf::Document, dict: &Dict<'_>) -> Result<(), PdfError> {
        let is_hidden = match dict.get_ref("OC") {
            Some(layer) => self.off.hides(file, lopdf_id(layer.into())?),
            None => dict.get::<Dict<'_>>("OC").is_some(),
        };
        if is_hidden {
            return Err(PdfError::LayersNotSupported);
        }
        Ok(())
    }

    /// How an annotation is shown, as the page images have it. `None` if it isn't.
    fn of(
        &mut self,
        file: &mut lopdf::Document,
        annotation: &Dict<'_>,
    ) -> Result<Option<Shown>, PdfError> {
        let subtype = annotation.name("Subtype").unwrap_or_default();
        let rect = annotation.get::<syntax::Rect>("Rect");
        let Some(rect) = rect.filter(|_| !is_hidden(annotation)) else {
            return Ok(None);
        };
        let rect = Box::new(rect.x0, rect.y0, rect.x1, rect.y1);
        require(rect.is_finite())?;
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return Ok(None);
        }

        let normal = annotation.get::<Dict<'_>>("AP");
        let normal = normal.and_then(|looks| looks.get::<syntax::Object<'_>>("N"));
        let form = match normal {
            None if subtype == b"Link" => return Ok(border(annotation, rect)),
            None if subtype == b"Popup" => return Ok(None),
            Some(syntax::Object::Stream(form)) => Some(form),
            Some(syntax::Object::Dict(states)) => {
                let state = annotation.get::<Name<'_>>("AS");
                let is_off = state.as_ref().is_some_and(|state| **state == *b"Off");
                let state = state.as_deref().unwrap_or(b"Off");
                let form = states.get::<syntax::Stream<'_>>(state);
                if form.is_none() && is_off {
                    return Ok(None);
                }
                form
            }
            _ => None,
        };
        let appearance = match form {
            Some(form) => {
                self.check_layer(file, form.dict())?;
                let id = lopdf_id(form.obj_id())?;
                self.form(file, id, &form)?.map(|look| (id, look))
            }
            None => None,
        };
        let refused = if subtype == b"Widget" {
            PdfError::FieldWithoutAppearance
        } else {
            PdfError::AnnotationWithoutAppearance
        };
        let (id, Appearance { bounds, paints }) = appearance.ok_or(refused.clone())?;
        if !paints {
            return Ok(None);
        }
        // As ISO 32000-1, 12.5.5 has it: the box of the form fills the rectangle.
        let (x, y) = (
            rect.width() / bounds.width(),
            rect.height() / bounds.height(),
        );
        let matrix = Affine::new([
            x,
            0.0,
            0.0,
            y,
            rect.x0 - x * bounds.x0,
            rect.y0 - y * bounds.y0,
        ]);
        if !matrix.is_finite() {
            return Err(refused);
        }
        Ok(Some(Shown::Form(id, matrix)))
    }

    fn form(
        &mut self,
        file: &mut lopdf::Document,
        id: ObjectId,
        form: &syntax::Stream<'_>,
    ) -> Result<Option<Appearance>, PdfError> {
        if let Some(known) = self.forms.get(&id) {
            return Ok(*known);
        }
        let dict = form.dict();
        let content = form.decoded_data().ok();
        self.size += content.as_ref().map_or(0, |content| content.len());
        if self.size > MAX_APPEARANCES {
            return Err(PdfError::TooComplex);
        }
        let look = content
            .zip(dict.get::<[f32; 4]>("BBox"))
            .and_then(|(content, bounds)| {
                let [x0, y0, x1, y1] = bounds.map(f64::from);
                let matrix = dict.get::<[f64; 6]>("Matrix");
                let matrix = matrix.map_or(Affine::IDENTITY, Affine::new);
                let bounds = (matrix * Box::new(x0, y0, x1, y1).to_path(0.1)).bounding_box();
                let paints = paints(&content);
                let has_area = bounds.width() > 0.0 && bounds.height() > 0.0;
                // One without a size is fine if there is nothing to see anyway.
                let is_usable = bounds.is_finite() && (has_area || !paints);
                is_usable.then_some(Appearance { bounds, paints })
            });
        if look.is_some() {
            let Some(Object::Stream(stream)) = file.objects.get_mut(&id) else {
                return Err(PdfError::CannotRewrite);
            };
            // It can be left out in an appearance, but not where a page draws a form.
            if !stream
                .dict
                .get(b"Subtype")
                .is_ok_and(|name| name == &Object::from("Form"))
            {
                stream.dict.set("Subtype", "Form");
            }
        }
        self.forms.insert(id, look);
        Ok(look)
    }
}

/// Whether there is an operator that can leave a mark.
fn paints(content: &[u8]) -> bool {
    const PAINTING: [&[u8]; 17] = [
        b"f", b"F", b"f*", b"B", b"B*", b"b", b"b*", b"S", b"s", b"sh", b"Do", b"Tj", b"TJ", b"'",
        b"\"", b"BI", b"EI",
    ];
    let mut operators = UntypedIter::new(content);
    while let Some(instruction) = operators.next() {
        let operator: &[u8] = instruction.operator;
        if PAINTING.contains(&operator) {
            return true;
        }
    }
    false
}

/// The border of a link. The standard has one of 1 point as the default, but no common
/// viewer draws a border that nothing asks for.
fn border(annotation: &Dict<'_>, rect: Box) -> Option<Shown> {
    let numbers = |list: syntax::Array<'_>| -> Vec<f64> { list.iter::<f64>().collect() };
    let mut radius = (0.0, 0.0);
    let (width, style, dashes) = if let Some(style) = annotation.get::<Dict<'_>>("BS") {
        let dashes = style.get::<syntax::Array<'_>>("D").map(numbers);
        (
            style.get::<f64>("W").unwrap_or(1.0),
            style.name("S").unwrap_or_else(|| b"S".to_vec()),
            dashes.unwrap_or_else(|| vec![3.0]),
        )
    } else {
        let parts = annotation.get::<syntax::Array<'_>>("Border")?;
        let parts: Vec<syntax::Object<'_>> = parts.iter().collect();
        let number = |at: usize| match parts.get(at) {
            Some(syntax::Object::Number(number)) => Some(number.as_f64()),
            _ => None,
        };
        radius = (number(0)?, number(1)?);
        let dashes = match parts.get(3) {
            Some(syntax::Object::Array(dashes)) => numbers(dashes.clone()),
            _ => Vec::new(),
        };
        let style: &[u8] = if dashes.is_empty() { b"S" } else { b"D" };
        (number(2)?, style.to_vec(), dashes)
    };
    let color = match annotation.get::<syntax::Array<'_>>("C").map(numbers) {
        None => String::from("0 G"),
        Some(parts) => {
            let operator = match parts.len() {
                1 => "G",
                3 => "RG",
                4 => "K",
                _ => return None,
            };
            let parts = parts
                .iter()
                .map(|part| format!("{:.4}", part.clamp(0.0, 1.0)));
            format!("{} {operator}", parts.collect::<Vec<_>>().join(" "))
        }
    };
    if !(width > 0.0 && width.is_finite()) || color.contains("NaN") {
        return None;
    }
    let width = width.min(rect.width().min(rect.height()) / 2.0);
    let is_dash = |dash: &f64| dash.is_finite() && *dash >= 0.0;
    let has_dashes = style == b"D"
        && (1..=16).contains(&dashes.len())
        && dashes.iter().all(is_dash)
        && dashes.iter().sum::<f64>() > 0.0;
    let dashes: Vec<String> = if has_dashes {
        dashes.iter().map(|dash| format!("{dash:.3}")).collect()
    } else {
        Vec::new()
    };
    let inner = rect.inset(-width / 2.0);
    let path = if style == b"U" {
        let Box { x0, y0, x1, .. } = inner;
        format!("{x0:.3} {y0:.3} m {x1:.3} {y0:.3} l S")
    } else {
        outline(inner, radius)
    };
    let dashes = dashes.join(" ");
    Some(Shown::Operators(format!(
        "q\n{color}\n{width:.3} w\n[{dashes}] 0 d\n{path}\nQ\n"
    )))
}

/// A rectangle, with round corners if it has a radius in both directions.
fn outline(rect: Box, (across, up): (f64, f64)) -> String {
    let Box { x0, y0, x1, y1 } = rect;
    if !(across > 0.0 && up > 0.0) {
        return format!(
            "{x0:.3} {y0:.3} {:.3} {:.3} re S",
            rect.width(),
            rect.height()
        );
    }
    let (rx, ry) = (across.min(rect.width() / 2.0), up.min(rect.height() / 2.0));
    // How far the control points of a quarter of a circle are from its corner.
    const CORNER: f64 = 0.447_715;
    let (cx, cy) = (rx * CORNER, ry * CORNER);
    let line = |x: f64, y: f64| format!("{x:.3} {y:.3} l");
    let curve = |a: (f64, f64), b: (f64, f64), end: (f64, f64)| {
        let (ax, ay) = a;
        let (bx, by) = b;
        let (x, y) = end;
        format!("{ax:.3} {ay:.3} {bx:.3} {by:.3} {x:.3} {y:.3} c")
    };
    [
        format!("{:.3} {y0:.3} m", x0 + rx),
        line(x1 - rx, y0),
        curve((x1 - cx, y0), (x1, y0 + cy), (x1, y0 + ry)),
        line(x1, y1 - ry),
        curve((x1, y1 - cy), (x1 - cx, y1), (x1 - rx, y1)),
        line(x0 + rx, y1),
        curve((x0 + cx, y1), (x0, y1 - cy), (x0, y1 - ry)),
        line(x0, y0 + ry),
        curve((x0, y0 + cy), (x0 + cx, y0), (x0 + rx, y0)),
        String::from("s"),
    ]
    .join("\n")
}

/// Leaves a bare area: what it leads to, and no appearance or border.
fn trim_link(file: &mut lopdf::Document, id: ObjectId) -> Result<(), PdfError> {
    trim_action(file, id)?;
    let link = own_dictionary(file, id)?;
    keep(link, |key| Role::Link.keeps(key));
    link.set("Border", vec![Object::from(0), 0.into(), 0.into()]);
    Ok(())
}

/// Takes the action out of a link or an item of the outline, unless it is a link.
fn trim_action(file: &mut lopdf::Document, id: ObjectId) -> Result<(), PdfError> {
    let dict = file.get_dictionary(id).map_err(damaged)?;
    let action = Seen { file, dict }.dict("A");
    if action.is_none_or(|action| kind_of(&action) != Kind::Link) {
        own_dictionary(file, id)?.remove(b"A");
    }
    Ok(())
}

/// The object with this number itself, and not one that it refers to.
fn own_dictionary(file: &mut lopdf::Document, id: ObjectId) -> Result<&mut Dictionary, PdfError> {
    match file.objects.get_mut(&id) {
        Some(Object::Dictionary(dict)) => Ok(dict),
        _ => Err(PdfError::CannotRewrite),
    }
}

/// Whether links can be relative to the base address of the document. Without one, they
/// are relative to where the document is.
pub(crate) fn has_web_base(catalog: &impl Look) -> bool {
    let base = catalog.dict("URI").and_then(|uri| uri.text("Base"));
    base.is_none_or(|base| is_web_address(&base))
}

fn trim_catalog(
    file: &mut lopdf::Document,
    edits: &mut Edits,
    flat: &mut Flat,
) -> Result<(), PdfError> {
    let id = file.trailer.get(b"Root").and_then(Object::as_reference);
    let id = id.map_err(damaged)?;
    let mut catalog = own_dictionary(file, id)?.clone();
    set_role(flat, id, Role::Catalog)?;
    keep(&mut catalog, |key| Role::Catalog.keeps(key));

    let names = catalog
        .get(b"Names")
        .and_then(|names| file.dereference(names));
    if let Ok((place, Object::Dictionary(names))) = names {
        let has_places = names.has(b"Dests");
        match place.filter(|_| has_places) {
            Some(place) => {
                keep(own_dictionary(file, place)?, |key| Role::Names.keeps(key));
                set_role(flat, place, Role::Names)?;
            }
            None if has_places => {
                let mut names = names.clone();
                keep(&mut names, |key| Role::Names.keeps(key));
                catalog.set("Names", names);
            }
            None => {
                catalog.remove(b"Names");
            }
        }
    }
    let seen = Seen {
        file,
        dict: &catalog,
    };
    let shows_files = seen.name("PageMode").as_deref() == Some(b"UseAttachments");
    let has_web_base = has_web_base(&seen);
    if shows_files {
        catalog.remove(b"PageMode");
    }
    if !has_web_base {
        catalog.remove(b"URI");
    }

    let metadata = catalog
        .get_deref(b"Metadata", file)
        .and_then(Object::as_stream);
    if let Ok(metadata) = metadata {
        let content = plain_metadata(metadata)?;
        match content.map_or(Claim::None, |content| xmp::without_claim(&content)) {
            Claim::None => {}
            Claim::Removed(left) => {
                let mut metadata = metadata.clone();
                metadata.set_plain_content(left.into_bytes());
                let metadata = add(file, metadata)?;
                catalog.set("Metadata", metadata);
                edits.metadata = Some(Some(hayro_id(metadata)));
            }
            Claim::Unreadable => {
                catalog.remove(b"Metadata");
                edits.metadata = Some(None);
            }
        }
    }
    file.objects.insert(id, catalog.into());
    Ok(())
}

/// `None` if the data is damaged, so that nobody can read a claim in it.
pub(crate) fn plain_metadata(metadata: &Stream) -> Result<Option<Vec<u8>>, PdfError> {
    match metadata.get_plain_content_with_limit(MAX_METADATA) {
        Ok(content) => Ok(Some(content)),
        Err(lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. })) => {
            Err(PdfError::TooComplex)
        }
        Err(_) => Ok(None),
    }
}

fn trim_page_tree(file: &mut lopdf::Document, flat: &mut Flat) -> Result<(), PdfError> {
    let mut seen: HashSet<ObjectId> = HashSet::new();
    for page in file.page_iter().collect::<Vec<_>>() {
        if seen.insert(page) {
            keep(own_dictionary(file, page)?, |key| Role::Page.keeps(key));
            set_role(flat, page, Role::Page)?;
        }
    }
    let root = file.catalog().and_then(|catalog| catalog.get(b"Pages"));
    let mut pending: Vec<ObjectId> = root.and_then(Object::as_reference).into_iter().collect();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        let Some(Object::Dictionary(_)) = file.objects.get(&node) else {
            continue;
        };
        keep(own_dictionary(file, node)?, |key| Role::PageTree.keeps(key));
        set_role(flat, node, Role::PageTree)?;
        let node = own_dictionary(file, node)?;
        let kids = node.get(b"Kids").cloned();
        let kids = kids.and_then(|kids| file.dereference(&kids)?.1.as_array().cloned());
        let kids = kids.unwrap_or_default();
        pending.extend(kids.iter().filter_map(|kid| kid.as_reference().ok()));
    }
    Ok(())
}

fn trim_outline(file: &mut lopdf::Document, flat: &mut Flat) -> Result<(), PdfError> {
    let outline = |dict: &Dictionary, keys: &[&str]| -> Vec<ObjectId> {
        let entries = keys.iter().filter_map(|key| dict.get(key.as_bytes()).ok());
        entries
            .filter_map(|entry| entry.as_reference().ok())
            .collect()
    };
    let catalog = file.catalog().map_err(damaged)?;
    let mut pending = outline(catalog, &["Outlines"]);
    if let Ok(Object::Dictionary(root)) = catalog.get(b"Outlines") {
        pending = outline(root, &["First", "Last"]);
    }
    let mut seen: HashSet<ObjectId> = HashSet::new();
    while let Some(item) = pending.pop() {
        if !seen.insert(item) || !matches!(file.objects.get(&item), Some(Object::Dictionary(_))) {
            continue;
        }
        trim_action(file, item)?;
        let dict = own_dictionary(file, item)?;
        keep(dict, |key| Role::Outline.keeps(key));
        pending.extend(outline(dict, &["First", "Last", "Next", "Prev"]));
        set_role(flat, item, Role::Outline)?;
    }
    Ok(())
}

/// The metadata that is written in place of the old one.
pub(crate) fn new_metadata(xmp: String) -> Stream {
    let dict = dictionary! { "Type" => "Metadata", "Subtype" => "XML" };
    // Other programs look for it in the bytes of the file.
    Stream::new(dict, xmp.into_bytes()).with_compression(false)
}
