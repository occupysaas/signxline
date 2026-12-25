//! Makes a document ready to be drawn on: what is shown over its pages becomes a part of
//! them, and nothing in it acts any more but links.
//!
//! Where a viewer looks for something to do, only entries that are known to be harmless
//! stay: in the catalog, the pages, the outline and the links. Everywhere else,
//! `active.rs` finds by its shape what could act.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use hayro_syntax::object::{self as syntax, Dict, MaybeRef, Name, ObjectIdentifier};
use hayro_syntax::page::Page;
use hayro_syntax::xref::XRef;
use hayro_syntax::{Pdf, PdfData};
use lopdf::{DecompressError, Dictionary, Object, ObjectId, Stream, dictionary};

use crate::active::{self, ENTRY, Kind, LINK_ACTION, Look, Rules, Seen, Work};
use crate::annotations::{Appearances, Shown, is_hidden};
use crate::layers::Off;
use crate::rewrite::{
    Changes, Edits, Flat, Layer, Leaves, add, damaged, dictionary_of, hayro_id, replaces_colors,
    require, rewrite,
};
use crate::xmp::{self, Claim};
use crate::{PdfError, form, layers};

/// How many annotations are drawn into all pages. Pages can share a long list.
const MAX_DRAWN: usize = 100_000;
/// The largest metadata that is read.
pub(crate) const MAX_METADATA: usize = 16 * 1024 * 1024;

/// Where an item of the outline leads to others.
pub(crate) const OUTLINE_ITEMS: [&str; 4] = ["First", "Last", "Next", "Prev"];

/// A document that is ready to be drawn on.
#[derive(Clone, PartialEq)]
pub struct Flattened {
    pub bytes: Vec<u8>,
    /// How many embedded files were left out.
    pub attachments_removed: u32,
    /// Whether the document said that it conforms to PDF/A or PDF/UA. Values that are
    /// drawn on it have no tags, and their images can be transparent.
    pub claim_removed: bool,
}

/// Shows the size only, so that a document can't end up in a log.
impl fmt::Debug for Flattened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Flattened")
            .field("bytes", &self.bytes.len())
            .field("attachments_removed", &self.attachments_removed)
            .field("claim_removed", &self.claim_removed)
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
    let mut claim_removed = false;
    let edit = |file: &mut lopdf::Document, pdf: &Pdf| {
        // It reads all objects, which can repair the list of them.
        let own = Pdf::new(data.clone()).map_err(|_| PdfError::CannotRewrite)?;
        if form::has_signatures(&own) {
            return Err(PdfError::Signed);
        }
        let off = layers::check(file)?;
        let catalog = file.catalog().ok().map(|dict| Seen { file, dict });
        let rules = Rules::new(catalog.as_ref());
        let kept: [&[u8]; 4] = [b"Root", b"Info", b"ID", b"Size"];
        let trailer = std::mem::take(&mut file.trailer).into_iter();
        // Files that only the trailer leads to are counted too.
        attachments_removed = count_files(file, trailer.clone().collect())?;
        file.trailer = trailer
            .filter(|(key, _)| kept.contains(&key.as_slice()))
            .collect();
        let edits = edit(file, pdf, Layer::new(data), off, &rules)?;
        claim_removed = edits.metadata.is_some();
        Ok(Changes::Edited(edits))
    };
    let bytes = rewrite(data, edit, |written| {
        // Nobody may depend on the comparison alone for this.
        let root = written.xref().root_id();
        let rules = Rules::new(written.xref().get::<Dict<'_>>(root).as_ref());
        let mut objects = written.objects().into_iter();
        let is_harmless = objects.all(|object| !acts(&rules, object));
        rules.check()?;
        require(is_harmless)
    })?;
    Ok(Flattened {
        bytes,
        attachments_removed,
        claim_removed,
    })
}

/// Whether an object of a written file has something in it that acts.
fn acts(rules: &Rules, object: syntax::Object<'_>) -> bool {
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
                let kind = rules.kind_of(&dict);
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
        if dict.keys().any(|key| rules.is_removed_entry(&dict, &key)) {
            return true;
        }
        pending.extend(dict.entries().filter_map(|(_, value)| match value {
            MaybeRef::NotRef(object) => Some((object, false)),
            MaybeRef::Ref(_) => None,
        }));
    }
    false
}

fn edit<'a>(
    file: &mut lopdf::Document,
    pdf: &'a Pdf,
    layer: Layer<'a>,
    off: Off,
    rules: &Rules,
) -> Result<Edits, PdfError> {
    let mut flat = Flat::default();
    let mut edits = Edits::default();
    draw_annotations(file, pdf, layer, (off, rules), &mut edits, &mut flat)?;
    trim_catalog(file, rules, &mut edits, &mut flat)?;
    trim_page_tree(file, &mut flat)?;
    trim_outline(file, rules, &mut flat)?;

    let mut active: HashSet<ObjectId> = HashSet::new();
    // PostScript among the resources is for printers alone, and no page image shows it.
    let mut scripts: HashSet<ObjectId> = HashSet::new();
    for (id, object) in &file.objects {
        let is_active = match object {
            Object::Dictionary(dict) => {
                let kind = rules.kind_of(&Seen { file, dict });
                let is_link =
                    kind == Kind::Annotation && flat.roles.get(&hayro_id(*id)) == Some(&Role::Link);
                kind.is_removed() && !is_link
            }
            Object::Stream(stream) => {
                let dict = &stream.dict;
                let seen = Seen { file, dict };
                if seen.name("Subtype").as_deref() == Some(b"PS") {
                    scripts.insert(*id);
                }
                active::is_active_stream(&seen)
            }
            _ => false,
        };
        if is_active {
            active.insert(*id);
        }
    }
    rules.check()?;
    // Something that a page needs can't be deleted, and it can't stay either.
    let drawn = drawn_objects(file);
    require(active.difference(&scripts).all(|id| !drawn.contains(id)))?;
    let has_role = |id: &ObjectId| flat.roles.contains_key(&hayro_id(*id));
    require(!active.iter().any(has_role))?;

    let ids: Vec<ObjectId> = file.objects.keys().copied().collect();
    for id in ids {
        let Some(object) = file.objects.get_mut(&id) else {
            continue;
        };
        let mut object = std::mem::replace(object, Object::Null);
        clean(file, rules, &mut object);
        file.objects.insert(id, object);
    }
    rules.check()?;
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
fn clean(file: &lopdf::Document, rules: &Rules, object: &mut Object) {
    let is_removed = |object: &Object| match object {
        Object::Dictionary(dict) => rules.kind_of(&Seen { file, dict }).is_removed(),
        _ => false,
    };
    let dict = match object {
        Object::Array(items) => {
            for item in items {
                if is_removed(item) {
                    *item = Object::Null;
                }
                clean(file, rules, item);
            }
            return;
        }
        Object::Dictionary(dict) => {
            if rules.kind_of(&Seen { file, dict }) == Kind::Link {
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
        is_removed(value) || rules.is_removed_entry(&seen, key)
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
        clean(file, rules, value);
    }
}

fn keep(dict: &mut Dictionary, is_kept: impl Fn(&[u8]) -> bool) {
    let gone: Vec<Vec<u8>> = dict.iter().map(|(key, _)| key.clone()).collect();
    for key in gone.iter().filter(|key| !is_kept(key)) {
        dict.remove(key);
    }
}

/// Counts the embedded files that can be reached from the trailer. A file with several
/// names, or with a copy for each system, counts once. Under a key that no standard knows,
/// each counts.
fn count_files(file: &mut lopdf::Document, trailer: Dictionary) -> Result<u32, PdfError> {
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
    let work = Work::new();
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
            const KEYS: [&[u8]; 5] = [b"UF", b"F", b"Unix", b"Mac", b"DOS"];
            let stream = |name: &Object| {
                let id = name.as_reference().ok()?;
                matches!(file.get_object(id), Ok(Object::Stream(_))).then_some(id)
            };
            let known = KEYS.iter().filter_map(|key| names.get(key).ok());
            let mut found = known.filter_map(stream);
            files.extend(found.next());
            copies.extend(found);
            if active::is_file_name(&Seen { file, dict }, &work) {
                if !work.spend(names.len().saturating_mul(ENTRY)) {
                    break;
                }
                let unknown = names
                    .iter()
                    .filter(|(key, _)| !KEYS.contains(&key.as_slice()));
                files.extend(unknown.filter_map(|(_, name)| stream(name)));
            }
        }
        pending.extend(dict.iter().map(|(_, value)| (None, value)));
    }
    work.check()?;
    files.extend(streams.difference(&copies));
    Ok(u32::try_from(files.len()).unwrap_or(u32::MAX))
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

/// What becomes of a list of annotations.
#[derive(Default)]
struct Plan {
    drawn: Vec<Shown>,
    /// The new list, or `None` if nothing is left in it.
    links: Option<Object>,
}

/// Draws the annotations of all pages into them, and leaves only bare links in the lists.
fn draw_annotations<'a>(
    file: &mut lopdf::Document,
    pdf: &'a Pdf,
    mut layer: Layer<'a>,
    (off, rules): (Off, &Rules),
    edits: &mut Edits,
    flat: &mut Flat,
) -> Result<(), PdfError> {
    let mut looks = Appearances::new(off);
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
                plan.fill(
                    file,
                    pdf.xref(),
                    (&list, items),
                    (&mut looks, rules, left),
                    flat,
                )?;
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
            // Page images show an appearance with whatever state the page leaves, and here
            // it is drawn with the state that the page starts with. They show no borders.
            let has_forms = plan
                .drawn
                .iter()
                .any(|shown| matches!(shown, Shown::Form(..)));
            let leaves = if has_forms {
                Leaves::Nothing
            } else {
                Leaves::Anything
            };
            let drawing = drawing(
                file,
                pdf,
                &mut layer,
                (id, page),
                &plan.drawn,
                &mut edits.added,
            )?;
            edits.wrappers.pop();
            let wrapper = layer.draw(file, pdf, id, page, drawing, leaves)?;
            edits.wrappers.push(Some(wrapper));
        }
    }
    edits.forms = looks.into_forms().map(hayro_id).collect();
    Ok(())
}

/// The operators that draw all this on a page.
fn drawing<'a>(
    file: &mut lopdf::Document,
    pdf: &'a Pdf,
    layer: &mut Layer<'a>,
    (id, page): (ObjectId, &Page<'a>),
    drawn: &[Shown],
    added: &mut HashSet<ObjectIdentifier>,
) -> Result<String, PdfError> {
    let mut content = String::new();
    let replaces_colors = replaces_colors(page);
    for look in drawn {
        match look {
            Shown::Form(form, matrix) => {
                layer.check_form(pdf, page, *form)?;
                let name = layer.name(file, id, page, "XObject", *form)?;
                let [a, b, c, d, e, f] = matrix.as_coeffs();
                let operators =
                    format!("q\n{a:.9} {b:.9} {c:.9} {d:.9} {e:.6} {f:.6} cm\n/{name} Do\nQ\n");
                // One without resources has those of the page, with its colours.
                let own = file.get_object(*form).and_then(Object::as_stream);
                let has_own = own.is_ok_and(|form| form.dict.has(b"Resources"));
                if replaces_colors && has_own {
                    let form = dictionary! { name.as_str() => *form };
                    let resources = dictionary! { "XObject" => form };
                    content += &layer.shield(file, id, page, operators, resources, added)?;
                } else {
                    content += &operators;
                }
            }
            Shown::Operators(operators) if replaces_colors => {
                let resources = Dictionary::new();
                content += &layer.shield(file, id, page, operators.clone(), resources, added)?;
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

impl Plan {
    /// Takes the list as both readers have it. At most `most` annotations are drawn.
    fn fill(
        &mut self,
        file: &mut lopdf::Document,
        xref: &XRef,
        (list, items): (&syntax::Array<'_>, Vec<Object>),
        (looks, rules, most): (&mut Appearances, &Rules, usize),
        flat: &mut Flat,
    ) -> Result<(), PdfError> {
        form::check_complete(list).map_err(|_| PdfError::CannotRewrite)?;
        require(list.raw_iter().count() == items.len())?;
        let mut links: Vec<Object> = Vec::new();
        for (item, own) in list.raw_iter().zip(items) {
            let Some(annotation) = dictionary_of(xref, &item) else {
                continue;
            };
            if let MaybeRef::Ref(id) = &item {
                looks.count_read((*id).into(), annotation.data().len())?;
            }
            if let Some(shown) = looks.of(file, &annotation)? {
                looks.check_layer(file, &annotation)?;
                self.drawn.push(shown);
                if self.drawn.len() > most {
                    return Err(PdfError::TooComplex);
                }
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
            trim_link(file, rules, id)?;
            set_role(flat, id, Role::Link)?;
            links.push(id.into());
        }
        self.links = (!links.is_empty()).then(|| links.into());
        Ok(())
    }
}

pub(crate) fn lopdf_id(id: ObjectIdentifier) -> Result<ObjectId, PdfError> {
    let generation = u16::try_from(id.gen_number).map_err(|_| PdfError::CannotRewrite)?;
    Ok((id.obj_number, generation))
}

/// An object has one role. A damaged file can use one in two ways.
fn set_role(flat: &mut Flat, id: ObjectId, role: Role) -> Result<(), PdfError> {
    let old = flat.roles.insert(hayro_id(id), role);
    require(old.is_none_or(|old| old == role))
}

/// Leaves a bare area: what it leads to, and no appearance or border.
fn trim_link(file: &mut lopdf::Document, rules: &Rules, id: ObjectId) -> Result<(), PdfError> {
    trim_action(file, rules, id)?;
    let link = own_dictionary(file, id)?;
    keep(link, |key| Role::Link.keeps(key));
    link.set("Border", vec![Object::from(0), 0.into(), 0.into()]);
    Ok(())
}

/// Takes the action out of a link or an item of the outline, unless it is a link.
fn trim_action(file: &mut lopdf::Document, rules: &Rules, id: ObjectId) -> Result<(), PdfError> {
    let dict = file.get_dictionary(id).map_err(damaged)?;
    if !rules.has_link(&Seen { file, dict }) {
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

fn trim_catalog(
    file: &mut lopdf::Document,
    rules: &Rules,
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
    if matches!(catalog.get(b"Outlines"), Ok(Object::Dictionary(_))) {
        catalog.remove(b"Outlines");
    }
    if shows_files {
        catalog.remove(b"PageMode");
    }
    if !rules.has_web_base() {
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

/// An item that is written inside another one, which no program does, is dropped. So all
/// that are left are objects of their own.
fn trim_outline(
    file: &mut lopdf::Document,
    rules: &Rules,
    flat: &mut Flat,
) -> Result<(), PdfError> {
    let catalog = file.catalog().map_err(damaged)?;
    let root = catalog.get(b"Outlines").and_then(Object::as_reference);
    let mut pending: Vec<ObjectId> = root.into_iter().collect();
    let mut seen: HashSet<ObjectId> = HashSet::new();
    while let Some(item) = pending.pop() {
        if !seen.insert(item) || !matches!(file.objects.get(&item), Some(Object::Dictionary(_))) {
            continue;
        }
        trim_action(file, rules, item)?;
        let dict = own_dictionary(file, item)?;
        keep(dict, |key| Role::Outline.keeps(key));
        for key in OUTLINE_ITEMS {
            match dict.get(key.as_bytes()) {
                Ok(Object::Reference(next)) => pending.push(*next),
                Ok(Object::Dictionary(_)) => {
                    dict.remove(key.as_bytes());
                }
                _ => {}
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The check of the written file finds these on its own.
    #[test]
    fn what_acts_is_found() {
        let script = "/S /JavaScript /JS (a)";
        // An object of the file, and whether it acts.
        let table = [
            (format!("<< {script} >>"), true),
            (format!("<< {script} /P 1 /K 1 >>"), true),
            (
                format!("<< {script} /Type /StructElem /P 9 0 R /K 1 >>"),
                true,
            ),
            (
                format!("<< /First << /A << {script} /P 1 /K 1 >> >> >>"),
                true,
            ),
            (format!("<< /Dest << {script} /P 1 /K 1 >> >>"), true),
            (format!("[(a) << /D << {script} >> >>]"), true),
            ("<< /UF (a) /EF << /Other 4 0 R >> >>".into(), true),
            ("<< /EF << /Other 4 0 R >> >>".into(), false),
            ("<< /S /URI /URI (a.exe) >>".into(), true),
            ("<< /S /URI /URI (https://a.example) >>".into(), false),
            ("<< /S /Sound /P 9 0 R /K 1 >>".into(), false),
        ];
        for (object, expected) in table {
            let file = format!(
                "%PDF-1.7\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
                 2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
                 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >> endobj\n\
                 4 0 obj << /Length 1 >> stream\na\nendstream endobj\n\
                 5 0 obj {object} endobj\ntrailer << /Root 1 0 R >>"
            );
            let pdf = Pdf::new(file.into_bytes()).expect("the file");
            let rules = Rules::new(None::<&Dict<'_>>);
            let found = pdf.objects().into_iter().any(|object| acts(&rules, object));
            assert_eq!(found, expected, "{object}");
        }
    }
}
