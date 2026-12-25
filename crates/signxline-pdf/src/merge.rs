//! Puts several documents into one file.
//!
//! Each part is loaded with lopdf, and what its pages need is copied with new numbers.
//! Links, bookmarks and layers are built anew from what is known to be harmless. Nothing
//! else of a part is taken over, above all no names: a name in the catalog would hold for
//! all parts. Then hayro reads the written file, and every copy is compared with its
//! original.
//!
//! Parts can be damaged, or made to do harm. An object is copied once, however many others
//! refer to it, and what is written in several places counts towards a limit. So the
//! written file is about as large as its parts.

use std::collections::{HashMap, HashSet};

use hayro_syntax::Pdf;
use hayro_syntax::object::{self as syntax, Dict, MaybeRef, Name, ObjectIdentifier};
use hayro_syntax::xref::XRef;
use lopdf::xref::XrefType;
use lopdf::{Dictionary, Object, ObjectId, Stream, StringFormat, dictionary};
use sha2::{Digest, Sha256};

use crate::active::{ENTRY, Look, Rules, Seen, Work, scheme};
use crate::document::guarded;
use crate::flatten::acts;
use crate::layers::Off;
use crate::overlay::check_annotations;
use crate::rewrite::{
    Changes, Item, MAX_TREE_DEPTH, ResourceFinder, Watched, add, damaged, entry, hayro_id, require,
    rewrite,
};
use crate::{Document, PageInfo, PdfError, form, layers};

/// How deep lists and dictionaries may be written inside each other. lopdf reads 100.
const MAX_DEPTH: usize = 128;

/// The entries of a layer that are kept. Viewers may take its `/Usage` for a state, even if
/// the document has no rule for it.
const LAYER: [&[u8]; 3] = [b"Type", b"Name", b"Intent"];

/// The boxes that a page doesn't inherit.
const OWN_BOXES: [&str; 3] = ["BleedBox", "TrimBox", "ArtBox"];

/// Puts flattened documents into one file, in their order. The pages look as they do in
/// their documents.
///
/// Links to web addresses stay, and so do links and bookmarks to places in the same
/// document. Layers stay as each document shows them by default. Everything else that isn't
/// part of a page is left out: tags, page labels, names, metadata, and what the document
/// says about itself. The same parts always give the same bytes.
///
/// No parts at all are `NoPages`. For the other errors see
/// [`check_mergeable`](Document::check_mergeable).
pub fn merge(parts: &[Document]) -> Result<Vec<u8>, PdfError> {
    guarded(|| join(parts))
}

impl Document {
    /// Whether [`merge`] can take this document, which it finds out by trying.
    ///
    /// One with layers that can be shown in another way than by default, without anybody
    /// choosing that, is `LayersNotSupported`, and one with a digital signature is `Signed`.
    /// Annotations other than bare links, active resources and unsafe rewrites give
    /// `CannotRewrite`. Exceeding the work or size limit gives `TooComplex`. The
    /// whole merge must fit those limits too.
    pub fn check_mergeable(&self) -> Result<(), PdfError> {
        guarded(|| join(std::slice::from_ref(self)).map(|_| ()))
    }
}

const MAX_PART_BYTES: usize = 256 * 1024 * 1024;

fn remaining_after(left: usize, original: usize, rewritten: usize) -> Result<usize, PdfError> {
    left.checked_sub(original.max(rewritten))
        .ok_or(PdfError::TooComplex)
}

fn join(parts: &[Document]) -> Result<Vec<u8>, PdfError> {
    if parts.is_empty() {
        return Err(PdfError::NoPages);
    }
    // The normalised copies stay in memory for the comparison. Reserve room beyond
    // the envelope's 100 MB for values, fonts and the certificate.
    let mut remaining = MAX_PART_BYTES;
    let work = Work::new();
    let mut target = Target::new();
    let mut copied = Vec::new();
    let mut hash = Sha256::new();
    for part in parts {
        let original: &[u8] = part.data.as_ref();
        if original.len() > remaining {
            return Err(PdfError::TooComplex);
        }
        hash.update((original.len() as u64).to_le_bytes());
        hash.update(original);
        // lopdf can lose something of a damaged file. This finds it, and gives a file that
        // both readers read alike.
        let prepare = |file: &mut lopdf::Document, _: &Pdf| {
            count_objects(file, &work)?;
            if form::has_signatures(&part.read()?) {
                return Err(PdfError::Signed);
            }
            Ok(Changes::Nothing)
        };
        let same = rewrite(&part.data, prepare, |_| Ok(()))?;
        remaining = remaining_after(remaining, original.len(), same.len())?;
        copied.push(target.add(same, &work)?);
    }
    let bytes = target.write(&hash.finalize()[..16])?;
    let infos = parts.iter().flat_map(|part| part.pages());
    check(&bytes, infos, &copied)?;
    Ok(bytes)
}

/// What was taken from a part, to compare it with the written file.
struct Copied {
    /// The part as lopdf wrote it.
    part: Pdf,
    pages: Vec<ObjectId>,
    /// The objects of the part that were met, with their numbers in the written file. `None`
    /// if they were left out.
    copies: HashMap<ObjectId, Option<ObjectId>>,
    /// Nodes of the page tree whose resources became an object.
    nodes: Vec<(ObjectId, ObjectId)>,
    /// Links and bookmarks.
    built: Vec<ObjectId>,
}

/// The file that is written.
struct Target {
    file: lopdf::Document,
    tree: ObjectId,
    pages: Vec<Object>,
    bookmarks: Vec<Bookmark>,
    layers: Vec<Object>,
    off: Vec<Object>,
}

struct Bookmark {
    id: ObjectId,
    /// Its place in the list, which is before this one's.
    parent: Option<usize>,
    is_open: bool,
    /// Its title, its look and its target.
    dict: Dictionary,
}

impl Target {
    fn new() -> Self {
        let mut file = lopdf::Document::with_version("1.7");
        file.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
        let tree = file.new_object_id();
        Target {
            file,
            tree,
            pages: Vec::new(),
            bookmarks: Vec::new(),
            layers: Vec::new(),
            off: Vec::new(),
        }
    }

    /// Adds the pages of a part, and what belongs to them.
    fn add(&mut self, bytes: Vec<u8>, work: &Work) -> Result<Copied, PdfError> {
        let source = lopdf::Document::load_mem(&bytes).map_err(damaged)?;
        let pdf = Pdf::new(bytes).map_err(|_| PdfError::CannotRewrite)?;
        check_annotations(&pdf)?;
        let off = layers::check(&source)?;

        let catalog = source.catalog().map_err(damaged)?;
        let has_version_2 = |version: &[u8]| version.starts_with(b"2");
        if has_version_2(source.version.as_bytes())
            || name(&source, catalog, b"Version").is_some_and(has_version_2)
        {
            self.file.version = "2.0".into();
        }

        let pages: Vec<ObjectId> = source.page_iter().collect();
        let mut part = Part::new(&source, catalog, self, off, work)?;
        for page in &pages {
            let id = part.target.file.new_object_id();
            require(part.pages.insert(*page, id).is_none())?;
            part.order.push(id);
        }
        for page in &pages {
            part.add_page(*page)?;
        }
        part.add_outline(catalog)?;
        part.copy_pending()?;
        part.work.check()?;
        part.rules.check()?;
        let Part {
            copies,
            nodes,
            order,
            built,
            ..
        } = part;
        Ok(Copied {
            part: pdf,
            pages: order,
            copies,
            nodes: nodes.into_iter().collect(),
            built,
        })
    }

    fn write(mut self, id: &[u8]) -> Result<Vec<u8>, PdfError> {
        let count = self.pages.len() as i64;
        let pages = dictionary! { "Type" => "Pages", "Kids" => self.pages, "Count" => count };
        self.file.objects.insert(self.tree, pages.into());
        let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => self.tree };
        if !self.bookmarks.is_empty() {
            catalog.set("Outlines", add_bookmarks(&mut self.file, self.bookmarks));
        }
        if !self.layers.is_empty() {
            // Without an `/Order`, viewers don't offer to switch them.
            let mut view = Dictionary::new();
            if !self.off.is_empty() {
                view.set("OFF", self.off);
            }
            let layers = dictionary! { "OCGs" => self.layers, "D" => view };
            catalog.set("OCProperties", layers);
        }
        let catalog = add(&mut self.file, catalog)?;
        self.file.trailer.set("Root", catalog);
        let id = Object::String(id.to_vec(), StringFormat::Hexadecimal);
        self.file.trailer.set("ID", vec![id.clone(), id]);
        // Check the final graph too, including lists and links built from scratch.
        visit(&self.file, |object| match object {
            Object::Reference(id) => require(self.file.objects.contains_key(id)),
            _ => Ok(()),
        })?;

        let mut bytes = Vec::new();
        let saved = self.file.save_to(&mut bytes);
        saved.map_err(|_| PdfError::CannotRewrite)?;
        Ok(bytes)
    }
}

/// Links the bookmarks with each other, and returns the number of the outline.
fn add_bookmarks(file: &mut lopdf::Document, mut bookmarks: Vec<Bookmark>) -> ObjectId {
    let mut outline = dictionary! { "Type" => "Outlines" };
    let root = file.new_object_id();
    // The last one so far below each, and below the outline.
    let mut last: HashMap<Option<usize>, usize> = HashMap::new();
    for at in 0..bookmarks.len() {
        let (id, parent) = (bookmarks[at].id, bookmarks[at].parent);
        let holder = parent.map_or(root, |parent| bookmarks[parent].id);
        bookmarks[at].dict.set("Parent", holder);
        if let Some(before) = last.insert(parent, at) {
            let before_id = bookmarks[before].id;
            bookmarks[at].dict.set("Prev", before_id);
            bookmarks[before].dict.set("Next", id);
        } else {
            let holder = parent.map_or(&mut outline, |parent| &mut bookmarks[parent].dict);
            holder.set("First", id);
        }
        let holder = parent.map_or(&mut outline, |parent| &mut bookmarks[parent].dict);
        holder.set("Last", id);
    }
    // How many can be seen below each when it is open. Those come after it in the list.
    let mut seen = vec![0_i64; bookmarks.len()];
    let mut all = 0;
    for (at, mut bookmark) in bookmarks.into_iter().enumerate().rev() {
        if seen[at] > 0 {
            let sign = if bookmark.is_open { 1 } else { -1 };
            bookmark.dict.set("Count", sign * seen[at]);
        }
        let more = 1 + if bookmark.is_open { seen[at] } else { 0 };
        match bookmark.parent {
            Some(parent) => seen[parent] += more,
            None => all += more,
        }
        file.objects.insert(bookmark.id, bookmark.dict.into());
    }
    outline.set("Count", all);
    file.objects.insert(root, outline.into());
    root
}

/// Check membership references before evaluating layer states. Charge uses of indirect
/// names before looking up types and actions. Both readers can allocate a fresh copy
/// on each lookup.
fn count_objects(file: &lopdf::Document, work: &Work) -> Result<(), PdfError> {
    let mut checked = HashSet::new();
    visit(file, |value| {
        let dict = match value {
            Object::Dictionary(dict) => Some(dict),
            Object::Stream(stream) => Some(&stream.dict),
            _ => None,
        };
        if let Some(dict) = dict
            && name(file, dict, b"Type") == Some(b"OCMD")
        {
            check_membership(file, dict, &mut checked)?;
        }
        if let Object::Reference(id) = value
            && let Some(Object::Name(name)) = file.objects.get(id)
        {
            work.spend(name.len());
        }
        work.check()
    })
}

// A missing group can count as on. Replacing its reference with null can
// change the result of a policy or expression. Follow shared arrays once.
fn check_membership(
    file: &lopdf::Document,
    dict: &Dictionary,
    checked: &mut HashSet<ObjectId>,
) -> Result<(), PdfError> {
    let mut pending: Vec<_> = [b"OCGs".as_slice(), b"VE"]
        .into_iter()
        .filter_map(|key| dict.get(key).ok())
        .collect();
    while let Some(value) = pending.pop() {
        match value {
            Object::Array(items) => pending.extend(items),
            Object::Reference(id) if checked.insert(*id) => {
                let object = file.objects.get(id).ok_or(PdfError::CannotRewrite)?;
                require(kept(object, file)?)?;
                if object.as_array().is_ok() {
                    pending.push(object);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn kept(object: &Object, file: &lopdf::Document) -> Result<bool, PdfError> {
    match object {
        Object::Null => Ok(false),
        Object::Reference(_) => Err(PdfError::CannotRewrite),
        Object::Dictionary(dict) => Ok(!is_structure(&Seen { file, dict })),
        _ => Ok(true),
    }
}

/// Visits each object and what is written inside it, without following references.
fn visit(
    file: &lopdf::Document,
    mut check: impl FnMut(&Object) -> Result<(), PdfError>,
) -> Result<(), PdfError> {
    let mut pending = Vec::new();
    for root in file.objects.values() {
        pending.push(root);
        while let Some(value) = pending.pop() {
            check(value)?;
            match value {
                Object::Array(items) => pending.extend(items),
                Object::Dictionary(dict) => pending.extend(dict.iter().map(|(_, value)| value)),
                Object::Stream(stream) => {
                    pending.extend(stream.dict.iter().map(|(_, value)| value))
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// What an object is, if it is there. A reference that leads to another one, which the
/// standard doesn't allow, leads nowhere here. Otherwise, many could lead to a long list.
fn look<'a>(file: &'a lopdf::Document, object: &'a Object) -> Option<&'a Object> {
    let object = match object {
        Object::Reference(id) => file.objects.get(id)?,
        object => object,
    };
    (!matches!(object, Object::Reference(_) | Object::Null)).then_some(object)
}

fn get<'a>(file: &'a lopdf::Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    look(file, dict.get(key).ok()?)
}

fn name<'a>(file: &'a lopdf::Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    get(file, dict, key)?.as_name().ok()
}

fn dict<'a>(
    file: &'a lopdf::Document,
    holder: &'a Dictionary,
    key: &[u8],
) -> Option<&'a Dictionary> {
    get(file, holder, key)?.as_dict().ok()
}

fn list<'a>(file: &'a lopdf::Document, holder: &'a Dictionary, key: &[u8]) -> Option<&'a [Object]> {
    let list = get(file, holder, key)?.as_array().ok()?;
    Some(list.as_slice())
}

fn number(file: &lopdf::Document, object: &Object) -> Option<Object> {
    let number = look(file, object)?;
    matches!(number, Object::Integer(_) | Object::Real(_)).then(|| number.clone())
}

/// The first numbers of a list, if it has as many.
fn numbers(file: &lopdf::Document, list: &Object, count: usize) -> Option<Vec<Object>> {
    let list = look(file, list)?.as_array().ok()?.get(..count)?;
    list.iter().map(|item| number(file, item)).collect()
}

/// Whether a part of a page can only refer to this: the pages themselves and the tags, which
/// lead to everything else in a document.
fn is_structure(dict: &impl Look) -> bool {
    let kinds: [&[u8]; 5] = [
        b"Catalog",
        b"Pages",
        b"Page",
        b"StructTreeRoot",
        b"StructElem",
    ];
    dict.name("Type")
        .is_some_and(|kind| kinds.contains(&&*kind))
}

/// Whether an entry has the place of something among the tags. A resource can have such a
/// name too, but it isn't a number.
fn is_tag_key(key: &[u8]) -> bool {
    matches!(key, b"StructParent" | b"StructParents")
}

fn is_layer(dict: &impl Look) -> bool {
    dict.name("Type").as_deref() == Some(b"OCG")
}

/// The part that is being copied.
struct Part<'a> {
    source: &'a lopdf::Document,
    target: &'a mut Target,
    off: Off,
    rules: Rules,
    /// What may be written in several places, though it is there once.
    work: &'a Work,
    /// The address that others are relative to.
    base: Option<&'a str>,
    /// The targets that have a name, as a string and as a name.
    texts: HashMap<&'a [u8], &'a Object>,
    names: Option<&'a Dictionary>,
    /// The pages with their new numbers, and these in order.
    pages: HashMap<ObjectId, ObjectId>,
    order: Vec<ObjectId>,
    copies: HashMap<ObjectId, Option<ObjectId>>,
    /// Those of them that are still to be copied.
    pending: Vec<(ObjectId, ObjectId)>,
    nodes: HashMap<ObjectId, ObjectId>,
    /// Annotations that were met, and lists of them that pages can share.
    links: HashMap<ObjectId, Option<ObjectId>>,
    lists: HashMap<ObjectId, Option<ObjectId>>,
    built: Vec<ObjectId>,
}

impl<'a> Part<'a> {
    fn new(
        source: &'a lopdf::Document,
        catalog: &'a Dictionary,
        target: &'a mut Target,
        off: Off,
        work: &'a Work,
    ) -> Result<Self, PdfError> {
        let rules = Rules::new(Some(&Seen {
            file: source,
            dict: catalog,
        }));
        let base = dict(source, catalog, b"URI").and_then(|uri| get(source, uri, b"Base"));
        let base = base.and_then(|base| std::str::from_utf8(base.as_str().ok()?).ok());
        let base = base.filter(|_| rules.has_web_base());
        let texts = named_targets(source, catalog, work);
        work.check()?;
        Ok(Part {
            source,
            target,
            off,
            rules,
            work,
            base,
            texts,
            names: dict(source, catalog, b"Dests"),
            pages: HashMap::new(),
            order: Vec::new(),
            copies: HashMap::new(),
            pending: Vec::new(),
            nodes: HashMap::new(),
            links: HashMap::new(),
            lists: HashMap::new(),
            built: Vec::new(),
        })
    }

    /// The new number of an object, or `None` if it is left out.
    fn refer(&mut self, id: ObjectId) -> Result<Option<ObjectId>, PdfError> {
        if let Some(copy) = self.copies.get(&id) {
            return Ok(*copy);
        }
        let file = self.source;
        let is_kept = match file.objects.get(&id) {
            Some(object) => kept(object, file)?,
            None => false,
        };
        let copy = if is_kept {
            let copy = self.target.file.new_object_id();
            self.pending.push((id, copy));
            Some(copy)
        } else {
            // It can be a layer that is off, although it isn't there. What belongs to it
            // would be shown.
            require(!self.off.hides(file, id)?)?;
            None
        };
        self.copies.insert(id, copy);
        Ok(copy)
    }

    fn copy(&mut self, object: &Object, depth: usize) -> Result<Object, PdfError> {
        let depth = depth.checked_sub(1).ok_or(PdfError::TooComplex)?;
        Ok(match object {
            Object::Reference(id) => self.refer(*id)?.map_or(Object::Null, Object::Reference),
            Object::Array(items) => {
                let items = items.iter().map(|item| self.copy(item, depth));
                items.collect::<Result<Vec<_>, _>>()?.into()
            }
            Object::Dictionary(dict) => self.copy_entries(dict, depth)?.into(),
            // A stream is always an object of its own.
            Object::Stream(_) => return Err(PdfError::CannotRewrite),
            object => object.clone(),
        })
    }

    /// An entry that leads nowhere is the same as none.
    fn copy_entries(&mut self, dict: &Dictionary, depth: usize) -> Result<Dictionary, PdfError> {
        let file = self.source;
        // Only rebuilt links and bookmarks may point to destinations. A resource
        // could otherwise retain a page number or a name from the old catalog.
        require(!matches!(name(file, dict, b"S"), Some(b"GoTo" | b"URI")))?;
        require(!is_structure(&Seen { file, dict }))?;
        require(name(file, dict, b"Subtype") != Some(b"Link") || !dict.has(b"Rect"))?;
        let is_layer = is_layer(&Seen { file, dict });
        let mut copy = Dictionary::new();
        for (key, value) in dict.iter() {
            if (is_layer && !LAYER.contains(&key.as_slice()))
                || (is_tag_key(key) && number(file, value).is_some())
            {
                continue;
            }
            let value = self.copy(value, depth)?;
            if !value.is_null() {
                copy.set(key.clone(), value);
            }
        }
        Ok(copy)
    }

    /// Copies all objects that were referred to, and those that they refer to.
    fn copy_pending(&mut self) -> Result<(), PdfError> {
        let file = self.source;
        while let Some((from, to)) = self.pending.pop() {
            let object = file.objects.get(&from).ok_or(PdfError::Internal)?;
            let copy = match object {
                Object::Stream(stream) => {
                    let mut dict = self.copy_entries(&stream.dict, MAX_DEPTH)?;
                    dict.set("Length", stream.content.len() as i64);
                    Object::from(Stream {
                        dict,
                        ..stream.clone()
                    })
                }
                object => self.copy(object, MAX_DEPTH)?,
            };
            let kind = object.as_dict().ok();
            let kind = kind.and_then(|dict| name(file, dict, b"Type"));
            // What such a group shows comes from its layers.
            let is_off = kind != Some(b"OCMD") && self.off.hides(file, from)?;
            if is_off || kind == Some(b"OCG") {
                self.target.layers.push(to.into());
            }
            if is_off {
                self.target.off.push(to.into());
            }
            self.target.file.objects.insert(to, copy);
        }
        Ok(())
    }

    fn add_page(&mut self, id: ObjectId) -> Result<(), PdfError> {
        let file = self.source;
        let own = file.objects.get(&id).and_then(|page| page.as_dict().ok());
        let own = own.ok_or(PdfError::CannotRewrite)?;
        let mut page = dictionary! { "Type" => "Page", "Parent" => self.target.tree };

        // What it has itself, or the nearest node above it.
        let (mut media_box, mut crop_box, mut rotate, mut resources) = (None, None, None, None);
        let (mut node_id, mut node) = (id, own);
        for _ in 0..MAX_TREE_DEPTH {
            let area = |key: &[u8]| numbers(file, node.get(key).ok()?, 4);
            media_box = media_box.or_else(|| area(b"MediaBox"));
            crop_box = crop_box.or_else(|| area(b"CropBox"));
            rotate = rotate.or_else(|| number(file, node.get(b"Rotate").ok()?));
            if resources.is_none() && dict(file, node, b"Resources").is_some() {
                resources = Some((node_id, node.get(b"Resources").map_err(damaged)?));
            }
            let parent = node.get(b"Parent").and_then(Object::as_reference);
            let above = parent
                .ok()
                .and_then(|id| Some((id, file.objects.get(&id)?)));
            let Some((parent, Object::Dictionary(above))) = above else {
                break;
            };
            (node_id, node) = (parent, above);
        }
        for (key, value) in [("MediaBox", media_box), ("CropBox", crop_box)] {
            if let Some(value) = value {
                page.set(key, value);
            }
        }
        if let Some(rotate) = rotate {
            page.set("Rotate", rotate);
        }
        let resources = match resources {
            // Pages can share what is written in a node.
            Some((node, Object::Dictionary(dict))) if node != id => {
                Object::Reference(self.node_resources(node, dict)?)
            }
            Some((_, value)) => self.copy(value, MAX_DEPTH)?,
            None => Dictionary::new().into(),
        };
        page.set("Resources", resources);

        for key in OWN_BOXES {
            let area = own.get(key.as_bytes()).ok();
            if let Some(area) = area.and_then(|area| numbers(file, area, 4)) {
                page.set(key, area);
            }
        }
        let unit = own.get(b"UserUnit").ok();
        if let Some(unit) = unit.and_then(|unit| number(file, unit)) {
            page.set("UserUnit", unit);
        }
        for key in ["Contents", "Group"] {
            if let Ok(value) = own.get(key.as_bytes()) {
                let value = self.copy(value, MAX_DEPTH)?;
                if !value.is_null() {
                    page.set(key, value);
                }
            }
        }
        if let Some(links) = self.page_links(own)? {
            page.set("Annots", links);
        }
        let new = *self.pages.get(&id).ok_or(PdfError::CannotRewrite)?;
        self.target.file.objects.insert(new, page.into());
        self.target.pages.push(new.into());
        Ok(())
    }

    fn node_resources(&mut self, node: ObjectId, dict: &Dictionary) -> Result<ObjectId, PdfError> {
        if let Some(copy) = self.nodes.get(&node) {
            return Ok(*copy);
        }
        let copy = self.copy_entries(dict, MAX_DEPTH)?;
        let copy = add(&mut self.target.file, copy)?;
        self.nodes.insert(node, copy);
        Ok(copy)
    }

    /// The new list of links, if any are left.
    fn page_links(&mut self, page: &'a Dictionary) -> Result<Option<Object>, PdfError> {
        let file = self.source;
        let Some(items) = list(file, page, b"Annots") else {
            return Ok(None);
        };
        let place = page.get(b"Annots").and_then(Object::as_reference).ok();
        if let Some(copy) = place.and_then(|id| self.lists.get(&id)) {
            return Ok(copy.map(Object::from));
        }
        let mut links: Vec<Object> = Vec::new();
        for item in items {
            let known = item.as_reference().ok().and_then(|id| self.links.get(&id));
            let link = match known {
                Some(link) => *link,
                None => {
                    let link = look(file, item).and_then(|item| item.as_dict().ok());
                    let link = link.map(|link| self.link(link)).transpose()?.flatten();
                    if let Ok(id) = item.as_reference() {
                        self.links.insert(id, link);
                    }
                    link
                }
            };
            links.extend(link.map(Object::from));
        }
        let Some(place) = place else {
            return Ok((!links.is_empty()).then(|| links.into()));
        };
        let copy = if links.is_empty() {
            None
        } else {
            Some(add(&mut self.target.file, links)?)
        };
        self.lists.insert(place, copy);
        Ok(copy.map(Object::from))
    }

    /// Adds a link with nothing in it but its area and where it leads. One that leads
    /// nowhere is left out.
    fn link(&mut self, link: &'a Dictionary) -> Result<Option<ObjectId>, PdfError> {
        let file = self.source;
        let area = link.get(b"Rect").ok();
        let area = area.and_then(|area| numbers(file, area, 4));
        let (Some(area), Some((key, target))) = (area, self.target_of(link)) else {
            return Ok(None);
        };
        let mut copy = dictionary! {
            "Type" => "Annot",
            "Subtype" => "Link",
            "Rect" => area,
            "Border" => vec![Object::from(0), 0.into(), 0.into()],
            key => target,
        };
        if let Some(corners) = list(file, link, b"QuadPoints")
            && self.work.spend(corners.len().saturating_mul(ENTRY))
            && let Some(corners) = corners.iter().map(|corner| number(file, corner)).collect()
        {
            copy.set("QuadPoints", Object::Array(corners));
        }
        if let Some(text) = self.text(link, b"Contents") {
            copy.set("Contents", text);
        }
        if let Some(flags @ Object::Integer(_)) = get(file, link, b"F") {
            copy.set("F", flags.clone());
        }
        if let Some(look) = name(file, link, b"H").filter(|look| self.work.spend(look.len())) {
            copy.set("H", Object::Name(look.to_vec()));
        }
        if let Ok(layer @ Object::Reference(_)) = link.get(b"OC") {
            let layer = self.copy(layer, MAX_DEPTH)?;
            if !layer.is_null() {
                copy.set("OC", layer);
            }
        }
        let id = add(&mut self.target.file, copy)?;
        self.built.push(id);
        Ok(Some(id))
    }

    /// A string, which is written where it is used.
    fn text(&self, holder: &Dictionary, key: &[u8]) -> Option<Object> {
        let text = get(self.source, holder, key)?;
        let length = text.as_str().ok()?.len();
        self.work.spend(length + ENTRY).then(|| text.clone())
    }

    /// Where a link or a bookmark leads, as the entry that says so.
    fn target_of(&self, holder: &'a Dictionary) -> Option<(&'static str, Object)> {
        let file = self.source;
        let action =
            dict(file, holder, b"A").filter(|_| self.rules.has_link(&Seen { file, dict: holder }));
        let from_action = action.and_then(|action| match name(file, action, b"S")? {
            b"URI" => Some(("A", self.web_link(action)?.into())),
            b"GoTo" => Some(("Dest", self.place(get(file, action, b"D")?)?)),
            _ => None,
        });
        from_action.or_else(|| Some(("Dest", self.place(get(file, holder, b"Dest")?)?)))
    }

    /// A relative address becomes a whole one, since each part can have another base.
    fn web_link(&self, action: &Dictionary) -> Option<Dictionary> {
        let mut address = self.text(action, b"URI")?;
        if scheme(address.as_str().ok()?).is_none() {
            let relative = std::str::from_utf8(address.as_str().ok()?).ok()?;
            // The base is read and written for each.
            let base = self.base.as_ref()?;
            self.work.spend(base.len()).then_some(())?;
            address = Object::string_literal(resolve(base, relative)?);
        }
        let mut link = dictionary! { "S" => "URI", "URI" => address };
        if let Some(Object::Boolean(true)) = get(self.source, action, b"IsMap") {
            link.set("IsMap", true);
        }
        Some(link)
    }

    /// A direct target for a place in the part, if it has the place.
    fn place(&self, target: &'a Object) -> Option<Object> {
        let file = self.source;
        let named = match target {
            Object::String(name, _) | Object::Name(name) => {
                self.work.spend(name.len() + ENTRY).then_some(())?;
                let text = self.texts.get(name.as_slice()).copied();
                let old = self.names.and_then(|names| names.get(name).ok());
                let found = match target {
                    Object::Name(_) => old.or(text),
                    _ => text.or(old),
                };
                look(file, found?)?
            }
            target => target,
        };
        let target = match named {
            Object::Dictionary(named) => get(file, named, b"D")?,
            target => target,
        };
        let items = target.as_array().ok()?;
        let page = match items.first()? {
            Object::Reference(page) => *self.pages.get(page)?,
            // Only a target in another file may be a number, but viewers accept it.
            Object::Integer(page) => *self.order.get(usize::try_from(*page).ok()?)?,
            _ => return None,
        };
        let kind = items
            .get(1)
            .and_then(|kind| look(file, kind)?.as_name().ok());
        let (kind, count) = match kind.unwrap_or_default() {
            b"XYZ" => ("XYZ", 3),
            b"FitH" => ("FitH", 1),
            b"FitV" => ("FitV", 1),
            b"FitR" => ("FitR", 4),
            b"FitB" => ("FitB", 0),
            b"FitBH" => ("FitBH", 1),
            b"FitBV" => ("FitBV", 1),
            _ => ("Fit", 0),
        };
        let values = (2..2 + count).map(|at| number(file, items.get(at)?));
        let values: Vec<Object> = values.map(|value| value.unwrap_or(Object::Null)).collect();
        // The others keep what the reader has now for a missing number.
        if kind == "FitR" && values.iter().any(Object::is_null) {
            return Some(vec![page.into(), "Fit".into()].into());
        }
        Some([vec![page.into(), kind.into()], values].concat().into())
    }

    /// Adds the bookmarks behind those of the parts before.
    fn add_outline(&mut self, catalog: &'a Dictionary) -> Result<(), PdfError> {
        let file = self.source;
        let outline = dict(file, catalog, b"Outlines");
        let first = |dict: &Dictionary, key: &[u8]| dict.get(key).ok()?.as_reference().ok();
        let mut pending: Vec<(ObjectId, Option<usize>)> = Vec::new();
        pending.extend(outline.and_then(|outline| Some((first(outline, b"First")?, None))));
        let mut seen: HashSet<ObjectId> = HashSet::new();
        while let Some((id, parent)) = pending.pop() {
            let item = file.objects.get(&id).and_then(|item| item.as_dict().ok());
            let Some(item) = item.filter(|_| seen.insert(id)) else {
                continue;
            };
            let title = self.text(item, b"Title");
            let mut dict = dictionary! {
                "Title" => title.unwrap_or_else(|| Object::string_literal("")),
            };
            if let Some(color) = item.get(b"C").ok().and_then(|it| numbers(file, it, 3)) {
                dict.set("C", color);
            }
            if let Some(style @ Object::Integer(_)) = get(file, item, b"F") {
                dict.set("F", style.clone());
            }
            if let Some((key, target)) = self.target_of(item) {
                dict.set(key, target);
            }
            let count = get(file, item, b"Count").and_then(|count| count.as_i64().ok());
            let id = self.target.file.new_object_id();
            self.built.push(id);
            let at = self.target.bookmarks.len();
            self.target.bookmarks.push(Bookmark {
                id,
                parent,
                is_open: count.is_some_and(|count| count > 0),
                dict,
            });
            // What is below it comes before what is next to it.
            pending.extend(first(item, b"Next").map(|next| (next, parent)));
            pending.extend(first(item, b"First").map(|child| (child, Some(at))));
        }
        Ok(())
    }
}

/// Resolves a relative URI against an HTTP(S) base. Split off the query and
/// fragment before removing literal dot segments (RFC 3986 section 5.2).
fn resolve(base: &str, relative: &str) -> Option<String> {
    let base = base.split('#').next()?;
    let (scheme, rest) = base.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    if relative.is_empty() || relative.starts_with('#') {
        return Some(format!("{base}{relative}"));
    }
    let rest = rest.split('?').next()?;
    if relative.starts_with('?') {
        return Some(format!("{scheme}://{rest}{relative}"));
    }
    let at = relative.find(['?', '#']).unwrap_or(relative.len());
    let (path, suffix) = relative.split_at(at);
    let (authority, path) = if let Some(other) = path.strip_prefix("//") {
        let at = other.find('/').unwrap_or(other.len());
        (&other[..at], other[at..].to_owned())
    } else {
        let at = rest.find('/').unwrap_or(rest.len());
        let path = if path.starts_with('/') {
            path.to_owned()
        } else {
            let directory = rest[at..].rsplit_once('/').map_or("", |(dir, _)| dir);
            format!("{directory}/{path}")
        };
        (&rest[..at], path)
    };
    if authority.is_empty() {
        return None;
    }
    let mut result = format!("{scheme}://{authority}");
    let root = result.len();
    if let Some(path) = path.strip_prefix('/') {
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            match part {
                ".." => {
                    if let Some(at) = result[root..].rfind('/') {
                        result.truncate(root + at);
                    }
                }
                "." => {}
                _ => {
                    result.push('/');
                    result.push_str(part);
                    continue;
                }
            }
            if parts.peek().is_none() {
                result.push('/');
            }
        }
    }
    result.push_str(suffix);
    Some(result)
}

/// The targets in the tree of names. The first one of a name counts.
fn named_targets<'a>(
    file: &'a lopdf::Document,
    catalog: &'a Dictionary,
    work: &Work,
) -> HashMap<&'a [u8], &'a Object> {
    let mut found = HashMap::new();
    let mut seen: HashSet<ObjectId> = HashSet::new();
    let names = dict(file, catalog, b"Names").and_then(|names| names.get(b"Dests").ok());
    let mut pending: Vec<&Object> = names.into_iter().collect();
    while let Some(node) = pending.pop() {
        if node.as_reference().is_ok_and(|id| !seen.insert(id)) {
            continue;
        }
        let Some(node) = look(file, node).and_then(|node| node.as_dict().ok()) else {
            continue;
        };
        let items = |key| {
            let items = list(file, node, key).unwrap_or_default();
            let is_counted = work.spend(items.len().saturating_mul(ENTRY));
            if is_counted { items } else { &[] }
        };
        pending.extend(items(b"Kids").iter().rev());
        for pair in items(b"Names").as_chunks::<2>().0 {
            let name = look(file, &pair[0]).and_then(|name| name.as_str().ok());
            if let Some(name) = name.filter(|name| work.spend(name.len())) {
                found.entry(name).or_insert(&pair[1]);
            }
        }
    }
    found
}

/// Compares the pages in the written file with those of the parts, and every object that
/// they need with its original.
fn check<'a>(
    bytes: &[u8],
    infos: impl Iterator<Item = &'a PageInfo>,
    parts: &[Copied],
) -> Result<(), PdfError> {
    let written = Document::open(bytes.to_vec()).map_err(|error| match error {
        PdfError::TooComplex => error,
        _ => PdfError::CannotRewrite,
    })?;
    let infos = (1..)
        .zip(infos)
        .map(|(number, info)| PageInfo { number, ..*info });
    require(infos.eq(written.pages().iter().copied()))?;

    let written = Watched::open(bytes)?;
    let after = written.pdf.xref();
    let mut seen: HashSet<ObjectId> = HashSet::new();
    let mut pages = written.pdf.pages().iter();
    for part in parts {
        // Every object belongs to one part, so nothing leads from one to another.
        let copies = part.copies.values().flatten();
        let nodes = part.nodes.iter().map(|(_, copy)| copy);
        let all = copies.chain(nodes).chain(&part.pages).chain(&part.built);
        for id in all {
            require(seen.insert(*id))?;
        }
        let before = part.part.xref();
        let mut comparison = Comparison {
            before,
            copies: &part.copies,
            rules: Rules::new(None::<&Dict<'_>>),
            work: Work::new(),
            resources: HashMap::new(),
        };
        comparison.compare_objects(after, &part.nodes)?;
        let mut finder = ResourceFinder {
            xref: before,
            nodes: HashMap::new(),
        };
        require(part.part.pages().len() == part.pages.len())?;
        for (page, id) in part.part.pages().iter().zip(&part.pages) {
            let copy = pages.next().ok_or(PdfError::CannotRewrite)?;
            let (raw, copy) = (page.raw(), copy.raw());
            require(copy.obj_id() == Some(hayro_id(*id)))?;
            for key in [b"Contents".as_slice(), b"Group"] {
                comparison.compare(entry(raw, key)?, entry(copy, key)?, MAX_DEPTH)?;
            }
            comparison.compare_resources(finder.find(page)?, copy)?;
        }
        // Nobody may depend on what was left out alone for this.
        for id in part.pages.iter().chain(&part.built) {
            comparison.check_harmless(after, hayro_id(*id))?;
        }
        comparison.rules.check()?;
        comparison.work.check()?;
    }
    require(pages.next().is_none())?;
    written.check()
}

/// Compares a part with its copy.
struct Comparison<'a> {
    before: &'a XRef,
    copies: &'a HashMap<ObjectId, Option<ObjectId>>,
    rules: Rules,
    /// Many references can lead to something that was left out.
    work: Work,
    /// Where the originals of dictionaries are, by the number of the copy.
    resources: HashMap<ObjectIdentifier, *const u8>,
}

impl<'a> Comparison<'a> {
    fn compare_objects(
        &mut self,
        after: &'a XRef,
        nodes: &[(ObjectId, ObjectId)],
    ) -> Result<(), PdfError> {
        let read = |xref: &'a XRef, id| {
            let object = xref.get::<syntax::Object<'a>>(id);
            object.ok_or(PdfError::CannotRewrite)
        };
        for (from, to) in self.copies {
            let Some(to) = to.map(hayro_id) else {
                continue;
            };
            let original = read(self.before, hayro_id(*from))?;
            if let syntax::Object::Dict(dict) = &original {
                self.resources.insert(to, dict.data().as_ptr());
            }
            let (original, copy) = (MaybeRef::NotRef(original), read(after, to)?);
            self.compare(original, MaybeRef::NotRef(copy), MAX_DEPTH)?;
            self.check_harmless(after, to)?;
        }
        for (node, to) in nodes {
            let to = hayro_id(*to);
            let node = self.before.get::<Dict<'a>>(hayro_id(*node));
            let dict = node.and_then(|node| node.get::<Dict<'a>>("Resources"));
            let (dict, copy) = (dict.ok_or(PdfError::CannotRewrite)?, read(after, to)?);
            self.resources.insert(to, dict.data().as_ptr());
            let original = MaybeRef::NotRef(syntax::Object::Dict(dict));
            self.compare(original, MaybeRef::NotRef(copy), MAX_DEPTH)?;
            self.check_harmless(after, to)?;
        }
        Ok(())
    }

    fn check_harmless(&self, after: &'a XRef, id: ObjectIdentifier) -> Result<(), PdfError> {
        let object = after.get::<syntax::Object<'a>>(id);
        let object = object.ok_or(PdfError::CannotRewrite)?;
        require(!acts(&self.rules, object))
    }

    /// `original` is what the page has or inherits.
    fn compare_resources(&mut self, original: Dict<'a>, copy: &Dict<'a>) -> Result<(), PdfError> {
        match entry(copy, b"Resources")? {
            MaybeRef::Ref(id) => {
                let place = self.resources.get(&id.into());
                require(place == Some(&original.data().as_ptr()))
            }
            copy => {
                let original = syntax::Object::Dict(original);
                self.compare(MaybeRef::NotRef(original), copy, MAX_DEPTH)
            }
        }
    }

    /// Compares two objects with everything written inside them. References have to lead to
    /// the copy of what they led to, which is compared on its own.
    fn compare(&self, original: Item<'a>, copy: Item<'a>, depth: usize) -> Result<(), PdfError> {
        use syntax::Object;

        let depth = depth.checked_sub(1).ok_or(PdfError::TooComplex)?;
        let (original, copy) = match (original, copy) {
            (MaybeRef::Ref(original), copy) => {
                return self.compare_reference(original.into(), copy);
            }
            (_, MaybeRef::Ref(_)) => return Err(PdfError::CannotRewrite),
            (MaybeRef::NotRef(original), MaybeRef::NotRef(copy)) => (original, copy),
        };
        let is_same = match (original, copy) {
            (Object::Array(original), Object::Array(copy)) => {
                let complete = |list| form::check_complete(list);
                let both = complete(&original).and(complete(&copy));
                both.map_err(|_| PdfError::CannotRewrite)?;
                let (mut items, mut copies) = (original.raw_iter(), copy.raw_iter());
                loop {
                    match (items.next(), copies.next()) {
                        (Some(original), Some(copy)) => self.compare(original, copy, depth)?,
                        (None, None) => break true,
                        _ => break false,
                    }
                }
            }
            (Object::Dict(original), Object::Dict(copy)) => {
                return self.compare_entries(&original, &copy, depth);
            }
            (Object::Stream(original), Object::Stream(copy)) => {
                require(original.raw_data() == copy.raw_data())?;
                return self.compare_entries(original.dict(), copy.dict(), depth);
            }
            (Object::Null(_), Object::Null(_)) => true,
            (Object::Boolean(original), Object::Boolean(copy)) => original == copy,
            (Object::Number(original), Object::Number(copy)) => original == copy,
            (Object::String(original), Object::String(copy)) => original == copy,
            (Object::Name(original), Object::Name(copy)) => original == copy,
            _ => false,
        };
        require(is_same)
    }

    fn compare_reference(
        &self,
        original: ObjectIdentifier,
        copy: Item<'a>,
    ) -> Result<(), PdfError> {
        let id = crate::flatten::lopdf_id(original)?;
        let expected = self.copies.get(&id).ok_or(PdfError::CannotRewrite)?;
        match copy {
            MaybeRef::Ref(copy) => require(expected.map(hayro_id) == Some(copy.into())),
            MaybeRef::NotRef(syntax::Object::Null(_)) => {
                require(expected.is_none())?;
                let object = self.before.get::<syntax::Object<'a>>(original);
                let length = object.as_ref().map_or(0, crate::active::length);
                self.work.spend(length + ENTRY);
                self.work.check()?;
                require(match object {
                    None | Some(syntax::Object::Null(_)) => true,
                    Some(syntax::Object::Dict(dict)) => is_structure(&dict),
                    Some(_) => false,
                })
            }
            MaybeRef::NotRef(_) => Err(PdfError::CannotRewrite),
        }
    }

    fn compare_entries(
        &self,
        original: &Dict<'a>,
        copy: &Dict<'a>,
        depth: usize,
    ) -> Result<(), PdfError> {
        let is_layer = is_layer(original);
        let is_left_out = |key: &Name<'a>| {
            (is_layer && !LAYER.contains(&&**key))
                || (is_tag_key(key) && original.get::<syntax::Number>(key).is_some())
        };
        for key in original.keys() {
            if is_left_out(&key) {
                require(!copy.contains_key(&key))?;
            } else if *key != *b"Length" || !is_length(original, copy) {
                self.compare(entry(original, &key)?, entry(copy, &key)?, depth)?;
            }
        }
        let mut added = copy.keys().filter(|key| !original.contains_key(key));
        require(added.all(|key| *key == *b"Length"))
    }
}

/// Whether `/Length` is a number in both, as in a stream. Its data was compared.
fn is_length(original: &Dict<'_>, copy: &Dict<'_>) -> bool {
    let has_number = |dict: &Dict<'_>| dict.get::<syntax::Number>("Length").is_some();
    has_number(original) && has_number(copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discarded_tags_do_not_exhaust_the_budget() {
        let mut part = lopdf::Document::new();
        let kids = vec![Object::Integer(0); 1024];
        part.add_object(dictionary! { "Type" => "StructElem", "S" => "TR", "K" => kids });
        let work = Work::new();
        // Leave enough for two such parts if every direct value costs ENTRY.
        assert!(work.spend(64 * 1024 * 1024 - 2100 * ENTRY));
        for _ in 0..3 {
            count_objects(&part, &work).unwrap();
        }
        assert!(work.spend(2099 * ENTRY));
    }

    #[test]
    fn allowance_is_shared_across_parts() {
        let mib = 1024 * 1024;
        let left = remaining_after(MAX_PART_BYTES, 100 * mib, 120 * mib).unwrap();
        assert_eq!(remaining_after(left, 136 * mib, 90 * mib), Ok(0));
        assert_eq!(
            remaining_after(left, 136 * mib + 1, 90 * mib),
            Err(PdfError::TooComplex)
        );
        assert_eq!(
            remaining_after(left, 0, 136 * mib + 1),
            Err(PdfError::TooComplex)
        );
    }
}
