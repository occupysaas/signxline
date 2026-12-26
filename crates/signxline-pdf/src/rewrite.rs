//! Writes files: the stamp, removing form fields, and what `flatten.rs` and
//! `overlay.rs` change. lopdf loads the original, changes it and saves the whole
//! file again. It can lose or mix up objects of a
//! damaged file without an error. So hayro reads the written file, and
//! everything it finds is compared with what it finds in the original. A
//! difference that the operation didn't ask for is `CannotRewrite`.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::hash::{BuildHasher, RandomState};
use std::{ptr, vec};

use hayro_interpret::kurbo::Affine;
use hayro_syntax::content::{Instruction, UntypedIter};
use hayro_syntax::object::array::ArrayIter;
use hayro_syntax::object::{
    self as syntax, Array, Dict, FromBytes, MaybeRef, Name, ObjRef, ObjectIdentifier,
};
use hayro_syntax::page::{Page, Resources};
use hayro_syntax::xref::XRef;
use hayro_syntax::{Pdf, PdfData};
use lopdf::{Dictionary, Object, ObjectId, Stream, dictionary};
use sha2::{Digest, Sha256};

use crate::active::{Kind, LINK_ACTION, Rules};
use crate::colors::{Parts, Profiles, Spaces};
use crate::document::{Document, has_name};
use crate::filters::spend;
use crate::flatten::{OUTLINE_ITEMS, Role, is_kept_link};
use crate::form;
use crate::geometry::Frame;
use crate::nested;
use crate::text::{self, RawGlyph};
use crate::tokens::Tokens;
use crate::{PdfError, Point};

/// The font size of the stamp.
const SIZE: f64 = 7.0;
/// The left edge of the stamp in the displayed page.
const LEFT: f64 = 18.0;
/// The top of its capitals is at 12, and Helvetica's capitals are 718 units
/// high.
const BASELINE: f64 = 12.0 + 0.718 * SIZE;
/// How far the stamp may be from its place in the written file.
const TOLERANCE: f64 = 0.5;

/// How many operators and references to content streams may be written around
/// the content of all pages. A small file can ask for any number of them.
const MAX_ADDED: usize = 1_000_000;

/// How many bytes the content of all pages may have, each step of a decoding counted. A
/// page can list the same stream any number of times, and pages can share it. The README
/// says how the number was chosen.
pub(crate) const MAX_CONTENT: usize = 128 * 1024 * 1024;

/// How many nodes of the page tree are looked at for inherited resources. lopdf
/// doesn't find pages that are deeper.
pub(crate) const MAX_TREE_DEPTH: usize = 257;

/// References above this number don't push up the numbers of new objects, which
/// other viewers may not load then.
const MAX_RESERVED_NUMBER: u32 = 1_000_000;

pub(crate) fn damaged(_: lopdf::Error) -> PdfError {
    PdfError::CannotRewrite
}

/// Draws a line of text at the top left of every page.
pub(crate) fn stamp_all_pages(data: &PdfData, text: &str) -> Result<Vec<u8>, PdfError> {
    let printable = text.bytes().all(|byte| matches!(byte, 0x20..=0x7E));
    // A blank stamp can't be seen, and can't be checked either.
    if !printable || text.trim().is_empty() {
        return Err(PdfError::UnsupportedText);
    }
    rewrite(
        data,
        |file, pdf| stamp(file, pdf, Layer::new(data), text),
        |written| check_stamp(written, text),
    )
}

/// Deletes the form with its fields, their places on the pages and their
/// values.
pub(crate) fn remove_form_fields(data: &PdfData) -> Result<Vec<u8>, PdfError> {
    rewrite(data, remove_fields, |_| Ok(()))
}

/// What an operation may change. Everything else that can be reached in the
/// original must be the same in the written file.
pub(crate) enum Changes {
    /// For a file that is compared with itself, see `drawn_objects`.
    Nothing,
    /// The widgets in the `/Annots` of pages, and the `/AcroForm` of the
    /// catalog.
    RemovedFields {
        /// Other objects may still refer to these.
        deleted: HashSet<ObjectIdentifier>,
    },
    /// What is drawn over pages, and what `flatten` takes out.
    Edited(Edits),
}

#[derive(Default)]
pub(crate) struct Edits {
    /// For each page, the streams before and after its content, if something is
    /// drawn there.
    pub(crate) wrappers: Vec<Option<[ObjectIdentifier; 2]>>,
    /// New objects that the resources of those pages may name.
    pub(crate) added: HashSet<ObjectIdentifier>,
    /// Forms of the original that they may name. One that isn't marked as a form gets
    /// its `/Subtype`.
    pub(crate) forms: HashSet<ObjectIdentifier>,
    /// The new `/Metadata` of the catalog, or `Some(None)` if it is left out.
    pub(crate) metadata: Option<Option<ObjectIdentifier>>,
    pub(crate) flattened: Option<Flat>,
}

/// What `flatten` takes out of a file.
#[derive(Default)]
pub(crate) struct Flat {
    /// Other objects may still refer to these.
    pub(crate) deleted: HashSet<ObjectIdentifier>,
    /// Dictionaries that keep only the entries of their role.
    pub(crate) roles: HashMap<ObjectIdentifier, Role>,
}

/// A file in hayro that shows whether hayro has repaired its list of objects.
///
/// hayro does that when it meets a wrong offset. It then searches the bytes for
/// objects, and can find other versions of them than before. A comparison would
/// be with a document that nobody has seen. So an object that the file's own list
/// lacks is written after its end: hayro has it only after a repair.
pub(crate) struct Watched {
    pub(crate) pdf: Pdf,
    mark: ObjectIdentifier,
    /// Whether the file was repaired to open it. hayro does it only once.
    was_repaired: bool,
}

impl Watched {
    pub(crate) fn open(bytes: &[u8]) -> Result<Watched, PdfError> {
        // Each `RandomState` has other keys. A file that knew the number could
        // have it in its own list.
        let random = RandomState::new().hash_one(0);
        let number = 1_000_000_000 + (random % 1_000_000_000) as u32;
        let generation = 1 + (random >> 48) as i32 % 65_534;
        let end = format!("\n{number} {generation} obj 1 endobj\n");
        let pdf = Pdf::new([bytes, end.as_bytes()].concat());
        let mut watched = Watched {
            pdf: pdf.map_err(|_| PdfError::CannotRewrite)?,
            mark: ObjectIdentifier::new(number, generation),
            was_repaired: false,
        };
        watched.was_repaired = watched.has_mark();
        Ok(watched)
    }

    /// Looking for an object that isn't in the list repairs nothing.
    fn has_mark(&self) -> bool {
        let mark = self.pdf.xref().get::<syntax::Object<'_>>(self.mark);
        mark.is_some()
    }

    /// An error if the file was repaired after it was opened.
    pub(crate) fn check(&self) -> Result<(), PdfError> {
        require(self.has_mark() == self.was_repaired)
    }
}

/// Loads the file with lopdf, changes it and saves it. The result differs from
/// the original only as `edit` says, and it passes `check`.
pub(crate) fn rewrite(
    data: &PdfData,
    edit: impl FnOnce(&mut lopdf::Document, &Pdf) -> Result<Changes, PdfError>,
    check: impl FnOnce(&Pdf) -> Result<(), PdfError>,
) -> Result<Vec<u8>, PdfError> {
    let original: &[u8] = data.as_ref();
    let before = Watched::open(original)?;
    let mut file = lopdf::Document::load_mem(original).map_err(damaged)?;
    // A file with this name counts as encrypted, even if lopdf missed that. For a
    // plain one, this changes nothing: one with an encryption dictionary among its
    // objects doesn't open, and its signatures are stored as they are read.
    let is_encrypted = file.was_encrypted() || has_name(original, b"/Encrypt");
    if is_encrypted {
        delete_encryption_dicts(&mut file);
    }
    let state = file.encryption_state.as_ref();
    let has_plain_metadata = state.is_some_and(|state| !state.encrypt_metadata());
    let info = file.trailer.get(b"Info").and_then(Object::as_reference);
    let info = info.ok().map(hayro_id);
    reserve_numbers(&mut file);
    if !has_same_pages(&before.pdf, &file) {
        return Err(PdfError::CannotRewrite);
    }
    let changes = edit(&mut file, &before.pdf)?;
    let mut bytes = Vec::new();
    file.save_to(&mut bytes)
        .map_err(|_| PdfError::CannotRewrite)?;
    drop(file);

    Document::open(bytes.clone()).map_err(|_| PdfError::CannotRewrite)?;
    let after = Watched::open(&bytes)?;
    let mut comparison = Comparison::new(&before.pdf, &after.pdf, &changes);
    comparison.is_encrypted = is_encrypted;
    comparison.has_plain_metadata = has_plain_metadata;
    comparison.compare_files(info)?;
    check(&after.pdf)?;
    before.check()?;
    after.check()?;
    Ok(bytes)
}

/// Whether both list the same page objects in the same order. A page that is
/// written inside another object has that object's number in hayro, and isn't
/// in lopdf's list.
fn has_same_pages(pdf: &Pdf, file: &lopdf::Document) -> bool {
    let pages = pdf.pages().iter().map(|page| page.raw().obj_id());
    pages.eq(file.page_iter().map(|id| Some(hayro_id(id))))
}

pub(crate) fn hayro_id((number, generation): ObjectId) -> ObjectIdentifier {
    ObjectIdentifier::new(number, i32::from(generation))
}

/// Makes a decrypted file ready to be saved as a plain one. lopdf deletes the
/// dictionary that the trailer names, but not older ones. Our own check for lost
/// encryption would refuse a file that still has one.
fn delete_encryption_dicts(file: &mut lopdf::Document) {
    file.objects.retain(|_, object| {
        let dict = match object {
            Object::Stream(stream) => Some(&stream.dict),
            _ => object.as_dict().ok(),
        };
        !dict.is_some_and(is_encryption_dict)
    });
}

/// The same test as in `document.rs`, for lopdf's objects.
fn is_encryption_dict(dict: &Dictionary) -> bool {
    let has = |keys: &[&str]| keys.iter().all(|key| dict.has(key.as_bytes()));
    has(&["Filter", "V"]) && (has(&["O", "U", "R"]) || has(&["Recipients"]) || has(&["CF"]))
}

/// Keeps new objects from getting a number that something refers to already,
/// although the file has no such object. A tagged file without its fields has
/// such references, and the stamp would be in their place.
fn reserve_numbers(file: &mut lopdf::Document) {
    let referenced = file.traverse_objects(|_| {});
    let numbers = referenced.into_iter().map(|(number, _)| number);
    let highest = numbers.filter(|number| *number <= MAX_RESERVED_NUMBER);
    file.max_id = file.max_id.max(highest.max().unwrap_or(0));
}

/// An entry of a dictionary or an item of an array, as hayro reads it.
pub(crate) type Item<'a> = MaybeRef<syntax::Object<'a>>;

pub(crate) fn require(condition: bool) -> Result<(), PdfError> {
    if condition {
        Ok(())
    } else {
        Err(PdfError::CannotRewrite)
    }
}

/// An entry of a dictionary, which is `null` if it is missing. hayro doesn't end
/// a dictionary early, but a value can be one that it skips and can't read.
pub(crate) fn entry<'a>(dict: &Dict<'a>, key: &[u8]) -> Result<Item<'a>, PdfError> {
    match dict.get_raw::<syntax::Object<'a>>(key) {
        Some(value) => Ok(value),
        None if dict.contains_key(key) => Err(PdfError::CannotRewrite),
        None => Ok(MaybeRef::NotRef(syntax::Object::Null(syntax::Null))),
    }
}

/// hayro can end an array early. Two that are cut short would look the same.
fn check_complete(array: &Array<'_>) -> Result<(), PdfError> {
    form::check_complete(array).map_err(|_| PdfError::CannotRewrite)
}

pub(crate) fn dictionary_of<'a>(xref: &'a XRef, item: &Item<'a>) -> Option<Dict<'a>> {
    match item {
        MaybeRef::Ref(id) => xref.get::<Dict<'a>>((*id).into()),
        MaybeRef::NotRef(syntax::Object::Dict(dict)) => Some(dict.clone()),
        MaybeRef::NotRef(_) => None,
    }
}

/// Whether this is `null`, or leads to it or nowhere.
fn is_null<'a>(xref: &'a XRef, item: Item<'a>) -> bool {
    let object = match item {
        MaybeRef::Ref(id) => xref.get::<syntax::Object<'a>>(id.into()),
        MaybeRef::NotRef(object) => Some(object),
    };
    matches!(object, None | Some(syntax::Object::Null(_)))
}

fn has_name_entry(dict: &Dict<'_>, key: &str, name: &[u8]) -> bool {
    let entry = dict.get::<Name<'_>>(key);
    entry.is_some_and(|entry| *entry == *name)
}

/// lopdf writes real numbers with the precision of an `f32`, and whole numbers
/// as they are.
fn is_same_number(before: syntax::Number, after: syntax::Number) -> bool {
    if before == after {
        return true;
    }
    let is_real = |number: syntax::Number| {
        let text = number.to_string();
        text.bytes().any(|byte| !matches!(byte, b'-' | b'0'..=b'9'))
    };
    let (a, b) = (before.as_f64(), after.as_f64());
    let tolerance =
        2.0 * f64::from(f32::EPSILON) * a.abs().max(b.abs()) + f64::from(f32::MIN_POSITIVE);
    is_real(before) && is_real(after) && (a - b).abs() <= tolerance
}

/// Whether the `/Contents` of a dictionary is stored unencrypted. The list is
/// the one that lopdf uses, but nothing with a `/Subtype` is a signature.
fn is_signature(dict: &Dict<'_>) -> bool {
    let is_typed = ["Sig", "DocTimeStamp"]
        .iter()
        .any(|name| has_name_entry(dict, "Type", name.as_bytes()));
    (is_typed || dict.contains_key("ByteRange")) && !dict.contains_key("Subtype")
}

/// Whether the written `/Contents` is what the original has in its bytes. Read on
/// its own, without the file around it, the dictionary isn't decrypted.
fn has_stored_contents(before: &Dict<'_>, after: &Dict<'_>) -> bool {
    let Some(stored) = Dict::from_bytes(before.data()) else {
        return false;
    };
    let stored = stored.get_raw::<syntax::Object<'_>>("Contents");
    let written = after.get_raw::<syntax::Object<'_>>("Contents");
    match (stored, written) {
        (
            Some(MaybeRef::NotRef(syntax::Object::String(stored))),
            Some(MaybeRef::NotRef(syntax::Object::String(written))),
        ) => stored.as_bytes() == written.as_bytes(),
        _ => false,
    }
}

/// The streams in the `/Contents` of a page.
#[derive(Default)]
struct PageStreams {
    streams: Vec<ObjectIdentifier>,
    /// References that lead nowhere.
    missing: Vec<ObjectIdentifier>,
}

impl PageStreams {
    fn read<'a>(xref: &'a XRef, page: &Dict<'a>) -> Result<Self, PdfError> {
        let mut found = PageStreams::default();
        let list = match entry(page, b"Contents")? {
            MaybeRef::NotRef(syntax::Object::Array(list)) => list,
            MaybeRef::NotRef(_) => return Ok(found),
            MaybeRef::Ref(id) => match xref.get::<syntax::Object<'a>>(id.into()) {
                Some(syntax::Object::Array(list)) => list,
                object => {
                    found.add(id.into(), object.as_ref())?;
                    return Ok(found);
                }
            },
        };
        check_complete(&list)?;
        for item in list.raw_iter() {
            // A stream is always an object of its own.
            if let MaybeRef::Ref(id) = item {
                let object = xref.get::<syntax::Object<'a>>(id.into());
                found.add(id.into(), object.as_ref())?;
            }
        }
        Ok(found)
    }

    fn add(
        &mut self,
        id: ObjectIdentifier,
        object: Option<&syntax::Object<'_>>,
    ) -> Result<(), PdfError> {
        match object {
            Some(syntax::Object::Stream(_)) => self.streams.push(id),
            None | Some(syntax::Object::Null(_)) => self.missing.push(id),
            Some(_) => return Err(PdfError::CannotRewrite),
        }
        Ok(())
    }
}

/// Finds the whole resource dictionary of a page, which hayro doesn't give.
pub(crate) struct ResourceFinder<'a> {
    pub(crate) xref: &'a XRef,
    /// Many pages can share a parent with a long list of kids.
    pub(crate) nodes: HashMap<ObjRef, Option<Dict<'a>>>,
}

impl<'a> ResourceFinder<'a> {
    /// Follows `/Parent`, and then makes sure that it led to the resources that
    /// hayro inherited on its way down.
    pub(crate) fn find(&mut self, page: &Page<'a>) -> Result<Dict<'a>, PdfError> {
        let mut found = Dict::empty();
        let mut node = page.raw().clone();
        for _ in 0..MAX_TREE_DEPTH {
            if let Some(resources) = node.get::<Dict<'a>>("Resources") {
                found = resources;
                break;
            }
            let Some(parent) = node.get_ref("Parent") else {
                break;
            };
            let xref = self.xref;
            let parent = self.nodes.entry(parent);
            let parent = parent.or_insert_with_key(|id| xref.get::<Dict<'a>>((*id).into()));
            match parent {
                Some(parent) => node = parent.clone(),
                None => break,
            }
        }

        let resources = Resources::new(found.clone());
        let pairs = kinds_of(&resources).into_iter();
        let mut pairs = pairs.zip(kinds_of(page.resources()));
        let is_same = |(found, used): (&Dict<'a>, &Dict<'a>)| {
            (found.is_empty() && used.is_empty()) || ptr::eq(found.data(), used.data())
        };
        require(pairs.all(is_same))?;
        Ok(found)
    }
}

fn kinds_of<'r, 'a>(resources: &'r Resources<'a>) -> [&'r Dict<'a>; 7] {
    [
        &resources.ext_g_states,
        &resources.fonts,
        &resources.properties,
        &resources.color_spaces,
        &resources.x_objects,
        &resources.patterns,
        &resources.shadings,
    ]
}

/// Two lists that are being compared. Their parts are read one by one, because
/// hayro's objects take far more memory than the file.
enum List<'a> {
    Items(ArrayIter<'a>, ArrayIter<'a>),
    Entries {
        before: Dict<'a>,
        after: Dict<'a>,
        keys: vec::IntoIter<Name<'a>>,
        /// Whether `/Metadata` in it can be what the standard means, and not
        /// just the name of something in a list of names.
        has_metadata: bool,
        /// Whether its `/Contents` may be one that hayro decrypts wrongly.
        is_signature: bool,
    },
}

impl<'a> List<'a> {
    /// The next pair, and whether it is the `/Metadata` of its holder.
    fn next_pair(&mut self) -> Result<Option<(Item<'a>, Item<'a>, bool)>, PdfError> {
        match self {
            List::Items(before, after) => match (before.next(), after.next()) {
                (Some(before), Some(after)) => Ok(Some((before, after, false))),
                (None, None) => Ok(None),
                _ => Err(PdfError::CannotRewrite),
            },
            List::Entries {
                before,
                after,
                keys,
                has_metadata,
                is_signature,
            } => {
                let is_exempt = |key: &[u8]| {
                    *is_signature && *key == *b"Contents" && has_stored_contents(before, after)
                };
                let Some(key) = keys.find(|key| !is_exempt(key)) else {
                    return Ok(None);
                };
                let is_metadata = *has_metadata && *key == *b"Metadata";
                let before = entry(before, &key)?;
                Ok(Some((before, entry(after, &key)?, is_metadata)))
            }
        }
    }
}

/// Whether an entry is a dictionary that isn't an object of its own.
fn is_written_inside(dict: &Dict<'_>, key: &str) -> bool {
    let value = dict.get_raw::<syntax::Object<'_>>(key);
    matches!(value, Some(MaybeRef::NotRef(syntax::Object::Dict(_))))
}

/// Compares what hayro reads in two files, from the catalog, the pages and the
/// document information on. Each object is compared with the one that has the
/// same number and generation in the other file. lopdf writes both as it read
/// them, so if the generation changes, the object isn't found.
///
/// hayro doesn't give the trailer. The `/ID` in it isn't compared, and only the
/// usual texts of a `/Info` that isn't an object of its own.
struct Comparison<'a> {
    before: &'a Pdf,
    after: &'a Pdf,
    changes: &'a Changes,
    /// Whether the original is encrypted. The written file never is.
    is_encrypted: bool,
    /// Whether the encryption leaves out the metadata.
    has_plain_metadata: bool,
    pages: HashMap<ObjectIdentifier, usize>,
    resources: ResourceFinder<'a>,
    /// The objects that were reached so far, and whether only as `/Metadata`.
    reached: HashMap<ObjectIdentifier, bool>,
    /// Those of them that weren't compared yet.
    pending: Vec<ObjectIdentifier>,
    /// Metadata that hayro reads differently in the original.
    metadata: Vec<ObjectIdentifier>,
    /// Lists that many pages share: where they are in the original, and which
    /// object they are now.
    shared: HashSet<(*const u8, Option<ObjRef>)>,
    /// What acts in the original.
    rules: Rules,
}

impl<'a> Comparison<'a> {
    fn new(before: &'a Pdf, after: &'a Pdf, changes: &'a Changes) -> Self {
        let pages = before.pages().iter().enumerate();
        let pages = pages.filter_map(|(index, page)| Some((page.raw().obj_id()?, index)));
        Comparison {
            before,
            after,
            changes,
            is_encrypted: false,
            has_plain_metadata: false,
            pages: pages.collect(),
            resources: ResourceFinder {
                xref: before.xref(),
                nodes: HashMap::new(),
            },
            reached: HashMap::new(),
            pending: Vec::new(),
            metadata: Vec::new(),
            shared: HashSet::new(),
            rules: Rules::new(
                before
                    .xref()
                    .get::<Dict<'a>>(before.xref().root_id())
                    .as_ref(),
            ),
        }
    }

    fn compare_files(mut self, info: Option<ObjectIdentifier>) -> Result<(), PdfError> {
        let result = self.compare_all(info);
        // Otherwise, a difference can be a wrong answer.
        self.rules.check()?;
        result
    }

    fn compare_all(&mut self, info: Option<ObjectIdentifier>) -> Result<(), PdfError> {
        let root = self.before.xref().root_id();
        require(root == self.after.xref().root_id())?;
        require(self.before.metadata() == self.after.metadata())?;
        let pages = self.before.pages().iter().map(|page| page.raw().obj_id());
        let written = self.after.pages().iter().map(|page| page.raw().obj_id());
        require(pages.clone().eq(written))?;

        for id in pages.flatten().chain([root]).chain(info) {
            self.follow(id, false);
        }
        self.compare_pending()?;
        // The same stream can be the content of a page as well, where it is
        // encrypted like any other. That can turn up late.
        let reached = &self.reached;
        let is_only_metadata = |id: &ObjectIdentifier| reached.get(id) == Some(&true);
        require(self.metadata.iter().all(is_only_metadata))
    }

    fn follow(&mut self, id: ObjectIdentifier, is_metadata: bool) {
        match self.reached.entry(id) {
            Entry::Occupied(mut only_metadata) => *only_metadata.get_mut() &= is_metadata,
            Entry::Vacant(entry) => {
                entry.insert(is_metadata);
                self.pending.push(id);
            }
        }
    }

    fn compare_pending(&mut self) -> Result<(), PdfError> {
        while let Some(id) = self.pending.pop() {
            self.compare_indirect(id)?;
        }
        Ok(())
    }

    fn compare_indirect(&mut self, id: ObjectIdentifier) -> Result<(), PdfError> {
        if let Some(page) = self.pages.get(&id).copied() {
            return self.compare_page(page);
        }
        // A missing object is the same as `null`.
        let read = |pdf: &'a Pdf| {
            let object = pdf.xref().get::<syntax::Object<'a>>(id);
            object.unwrap_or(syntax::Object::Null(syntax::Null))
        };
        let (before, after) = (read(self.before), read(self.after));
        if let Changes::RemovedFields { deleted } = self.changes {
            if deleted.contains(&id) {
                return require(matches!(after, syntax::Object::Null(_)));
            }
            if id == self.before.xref().root_id()
                && let (syntax::Object::Dict(before), syntax::Object::Dict(after)) =
                    (&before, &after)
            {
                require(!after.contains_key("AcroForm"))?;
                return self.compare_entries(before, after, &[b"AcroForm"]);
            }
        }
        if let Changes::Edited(edits) = self.changes {
            if let Some(flat) = &edits.flattened {
                if flat.deleted.contains(&id) {
                    return require(matches!(after, syntax::Object::Null(_)));
                }
                if let Some(role) = flat.roles.get(&id) {
                    let (syntax::Object::Dict(before), syntax::Object::Dict(after)) =
                        (&before, &after)
                    else {
                        return Err(PdfError::CannotRewrite);
                    };
                    return self.compare_role(before, after, *role);
                }
            }
            if edits.forms.contains(&id)
                && let (syntax::Object::Stream(before), syntax::Object::Stream(after)) =
                    (&before, &after)
            {
                self.compare_data(before, after)?;
                require(has_name_entry(after.dict(), "Subtype", b"Form"))?;
                let without: [&[u8]; 2] = [b"Length", b"Subtype"];
                let entries = self.entries(before.dict(), after.dict(), &without, true)?;
                return self.compare_lists(entries);
            }
            if id == self.before.xref().root_id()
                && edits.metadata.is_some()
                && let (syntax::Object::Dict(before), syntax::Object::Dict(after)) =
                    (&before, &after)
            {
                self.compare_metadata(after)?;
                return self.compare_entries(before, after, &[b"Metadata"]);
            }
        }
        self.compare(MaybeRef::NotRef(before), MaybeRef::NotRef(after))
    }

    /// Compares two objects with everything written inside them. What they refer
    /// to is compared later.
    fn compare(&mut self, before: Item<'a>, after: Item<'a>) -> Result<(), PdfError> {
        match self.compare_item(before, after, false)? {
            Some(list) => self.compare_lists(list),
            None => Ok(()),
        }
    }

    fn compare_entries(
        &mut self,
        before: &Dict<'a>,
        after: &Dict<'a>,
        without: &[&[u8]],
    ) -> Result<(), PdfError> {
        let entries = self.entries(before, after, without, false)?;
        self.compare_lists(entries)
    }

    fn compare_lists(&mut self, list: List<'a>) -> Result<(), PdfError> {
        let mut open = vec![list];
        while let Some(list) = open.last_mut() {
            match list.next_pair()? {
                Some((before, after, is_metadata)) => {
                    let inner = self.compare_item(before, after, is_metadata)?;
                    open.extend(inner);
                }
                None => {
                    open.pop();
                }
            }
        }
        Ok(())
    }

    fn entries(
        &self,
        before: &Dict<'a>,
        after: &Dict<'a>,
        without: &[&[u8]],
        is_stream: bool,
    ) -> Result<List<'a>, PdfError> {
        let mut gone: HashSet<Name<'a>> = HashSet::new();
        if self.is_flattened() {
            // An action that is a link keeps nothing else.
            let is_link = !is_stream && self.rules.kind_of(before) == Kind::Link;
            let is_gone = |key: &Name<'a>| {
                (is_link && !LINK_ACTION.contains(&key.as_str()))
                    || self.rules.is_removed_entry(before, key)
            };
            gone = before.keys().filter(is_gone).collect();
            require(!gone.iter().any(|key| after.contains_key(key)))?;
        }
        // A dictionary can have many entries that go.
        let without: HashSet<&[u8]> = without.iter().copied().collect();
        let without = |key: &Name<'a>| without.contains(&**key) || gone.contains(key);
        let added = after.keys().filter(|key| !before.contains_key(key));
        let keys = before.keys().chain(added);
        let keys: Vec<Name<'a>> = keys.filter(|key| !without(key)).collect();
        Ok(List::Entries {
            keys: keys.into_iter(),
            has_metadata: is_stream || before.get::<Name<'a>>("Type").is_some(),
            is_signature: self.is_encrypted && is_signature(before),
            before: before.clone(),
            after: after.clone(),
        })
    }

    fn is_flattened(&self) -> bool {
        matches!(self.changes, Changes::Edited(edits) if edits.flattened.is_some())
    }

    /// Returns the parts of a list, which are still to be compared.
    fn compare_item(
        &mut self,
        before: Item<'a>,
        after: Item<'a>,
        is_metadata: bool,
    ) -> Result<Option<List<'a>>, PdfError> {
        use syntax::Object;

        let (before, after) = match (before, after) {
            (MaybeRef::Ref(before), MaybeRef::Ref(after)) => {
                require(before == after)?;
                self.follow(before.into(), is_metadata);
                return Ok(None);
            }
            (MaybeRef::NotRef(before), MaybeRef::NotRef(after)) => (before, after),
            // `flatten` takes out resources that lead nowhere.
            (before @ MaybeRef::Ref(_), MaybeRef::NotRef(Object::Null(_))) => {
                require(is_null(self.before.xref(), before))?;
                return Ok(None);
            }
            _ => return Err(PdfError::CannotRewrite),
        };
        let is_same = match (before, after) {
            (Object::Array(before), Object::Array(after)) => {
                check_complete(&before)?;
                check_complete(&after)?;
                return Ok(Some(List::Items(before.raw_iter(), after.raw_iter())));
            }
            (Object::Dict(before), Object::Dict(after)) => {
                return Ok(Some(self.entries(&before, &after, &[], false)?));
            }
            (Object::Stream(before), Object::Stream(after)) => {
                self.compare_data(&before, &after)?;
                // lopdf corrects the length, or writes it in place of a
                // reference.
                let (before, after) = (before.dict(), after.dict());
                return Ok(Some(self.entries(before, after, &[b"Length"], true)?));
            }
            (Object::Dict(before), Object::Null(_)) => {
                self.is_flattened() && self.rules.kind_of(&before).is_removed()
            }
            (Object::Null(_), Object::Null(_)) => true,
            (Object::Boolean(before), Object::Boolean(after)) => before == after,
            (Object::Number(before), Object::Number(after)) => is_same_number(before, after),
            (Object::String(before), Object::String(after)) => before == after,
            (Object::Name(before), Object::Name(after)) => before == after,
            _ => false,
        };
        require(is_same)?;
        Ok(None)
    }

    fn compare_data(
        &mut self,
        before: &syntax::Stream<'a>,
        after: &syntax::Stream<'a>,
    ) -> Result<(), PdfError> {
        // See `drawn_objects`.
        if ptr::eq(self.before, self.after) || before.raw_data() == after.raw_data() {
            return Ok(());
        }
        // hayro decrypts metadata that isn't encrypted.
        let is_metadata = has_name_entry(before.dict(), "Type", b"Metadata")
            && has_name_entry(before.dict(), "Subtype", b"XML");
        require(self.has_plain_metadata && is_metadata)?;
        self.metadata.push(before.obj_id());
        Ok(())
    }

    fn compare_page(&mut self, index: usize) -> Result<(), PdfError> {
        let before = &self.before.pages()[index];
        let after = &self.after.pages()[index];
        match self.changes {
            Changes::Nothing => self.compare_entries(before.raw(), after.raw(), &[]),
            Changes::Edited(edits) => {
                let wrapper = edits.wrappers.get(index).copied().flatten();
                if edits.flattened.is_some() {
                    self.compare_role(before.raw(), after.raw(), Role::Page)?;
                    self.compare_links(before.raw(), after.raw())?;
                } else {
                    let changed: [&[u8]; 2] = [b"Contents", b"Resources"];
                    self.compare_entries(before.raw(), after.raw(), &changed)?;
                }
                match wrapper {
                    Some(wrapper) => {
                        self.compare_contents(before.raw(), after.raw(), wrapper)?;
                        self.compare_resources(before, after, edits)
                    }
                    None => [b"Contents".as_slice(), b"Resources"]
                        .iter()
                        .try_for_each(|key| {
                            self.compare(entry(before.raw(), key)?, entry(after.raw(), key)?)
                        }),
                }
            }
            Changes::RemovedFields { deleted } => {
                self.compare_entries(before.raw(), after.raw(), &[b"Annots"])?;
                self.compare_annotations(before.raw(), after.raw(), deleted)
            }
        }
    }

    /// The written list has the wrapper around the original streams.
    fn compare_contents(
        &mut self,
        before: &Dict<'a>,
        after: &Dict<'a>,
        [start, end]: [ObjectIdentifier; 2],
    ) -> Result<(), PdfError> {
        let streams = PageStreams::read(self.before.xref(), before)?.streams;
        let MaybeRef::NotRef(syntax::Object::Array(list)) = entry(after, b"Contents")? else {
            return Err(PdfError::CannotRewrite);
        };
        check_complete(&list)?;
        let written = list.raw_iter().map(|item| item.as_obj_ref());
        let written = written.map(|id| id.map(ObjectIdentifier::from));
        let expected = [start].into_iter().chain(streams.iter().copied());
        require(written.eq(expected.chain([end]).map(Some)))?;
        for id in streams {
            self.follow(id, false);
        }
        Ok(())
    }

    /// The written resources have more fonts and forms, and only those that were
    /// added.
    fn compare_resources(
        &mut self,
        before: &Page<'a>,
        after: &Page<'a>,
        edits: &Edits,
    ) -> Result<(), PdfError> {
        let place = after.raw().get_ref("Resources");
        let before = self.resources.find(before)?;
        let after = after.raw().get::<Dict<'a>>("Resources");
        let after = after.ok_or(PdfError::CannotRewrite)?;
        if place.is_some() && !self.shared.insert((before.data().as_ptr(), place)) {
            return Ok(());
        }
        self.compare_entries(&before, &after, &[b"Font", b"XObject"])?;

        for kind in [b"Font".as_slice(), b"XObject"] {
            let place = after.get_ref(kind);
            let Some(after) = after.get::<Dict<'a>>(kind) else {
                self.compare(entry(&before, kind)?, entry(&after, kind)?)?;
                continue;
            };
            let before = before.get::<Dict<'a>>(kind).unwrap_or_default();
            if place.is_some() && !self.shared.insert((before.data().as_ptr(), place)) {
                continue;
            }
            let added: Vec<Name<'a>> = after
                .keys()
                .filter(|name| !before.contains_key(name))
                .collect();
            for name in &added {
                let id = after.get_ref(name).ok_or(PdfError::CannotRewrite)?;
                let id = ObjectIdentifier::from(id);
                if edits.forms.contains(&id) {
                    self.follow(id, false);
                } else {
                    require(edits.added.contains(&id))?;
                }
            }
            let added: Vec<&[u8]> = added.iter().map(|name| &**name).collect();
            self.compare_entries(&before, &after, &added)?;
        }
        Ok(())
    }

    /// The written dictionary has only the entries of its role. What else can differ in
    /// those is what `flatten` changes there.
    fn compare_role(
        &mut self,
        before: &Dict<'a>,
        after: &Dict<'a>,
        role: Role,
    ) -> Result<(), PdfError> {
        let is_known =
            |key: &Name<'_>| role.keeps(key) || (role == Role::Link && **key == *b"Border");
        require(after.keys().all(|key| is_known(&key)))?;
        let gone: Vec<Name<'a>> = before.keys().filter(|key| !role.keeps(key)).collect();
        let mut without: Vec<&[u8]> = gone.iter().map(|key| &**key).collect();
        match role {
            Role::Catalog => {
                if let Some(names) = before.get::<Dict<'a>>("Names") {
                    without.push(b"Names");
                    self.compare_names(before, after, &names)?;
                }
                if has_name_entry(before, "PageMode", b"UseAttachments") {
                    without.push(b"PageMode");
                    require(!after.contains_key("PageMode"))?;
                }
                if !self.rules.has_web_base() {
                    without.push(b"URI");
                    require(!after.contains_key("URI"))?;
                }
                if is_written_inside(before, "Outlines") {
                    without.push(b"Outlines");
                    require(!after.contains_key("Outlines"))?;
                }
                if matches!(self.changes, Changes::Edited(edits) if edits.metadata.is_some()) {
                    without.push(b"Metadata");
                    self.compare_metadata(after)?;
                }
            }
            Role::Page => {
                without.extend([b"Contents".as_slice(), b"Resources", b"Annots"]);
            }
            Role::Outline | Role::Link => {
                if !self.rules.has_link(before) {
                    without.push(b"A");
                    require(!after.contains_key("A"))?;
                }
                if role == Role::Outline {
                    for key in OUTLINE_ITEMS {
                        if is_written_inside(before, key) {
                            without.push(key.as_bytes());
                            require(!after.contains_key(key))?;
                        }
                    }
                }
                if role == Role::Link {
                    without.push(b"Border");
                    let border = after.get::<[f32; 3]>("Border");
                    require(border == Some([0.0; 3]))?;
                }
            }
            Role::Names | Role::PageTree => {}
        }
        self.compare_entries(before, after, &without)
    }

    /// Of the names, only those of places are left.
    fn compare_names(
        &mut self,
        before: &Dict<'a>,
        after: &Dict<'a>,
        names: &Dict<'a>,
    ) -> Result<(), PdfError> {
        if !names.contains_key("Dests") {
            return require(!after.contains_key("Names"));
        }
        if before.get_ref("Names").is_some() {
            return self.compare(entry(before, b"Names")?, entry(after, b"Names")?);
        }
        let after = after.get::<Dict<'a>>("Names");
        self.compare_role(names, &after.ok_or(PdfError::CannotRewrite)?, Role::Names)
    }

    fn compare_metadata(&self, after: &Dict<'a>) -> Result<(), PdfError> {
        let Changes::Edited(edits) = self.changes else {
            return Err(PdfError::CannotRewrite);
        };
        let written = after.get_ref("Metadata").map(ObjectIdentifier::from);
        require(
            edits.metadata == Some(written) && written.is_some() == after.contains_key("Metadata"),
        )
    }

    /// The written list has only the links of the original one. With nothing in it, it
    /// is left out.
    fn compare_links(&mut self, before: &Dict<'a>, after: &Dict<'a>) -> Result<(), PdfError> {
        let refused = |_| PdfError::CannotRewrite;
        let list = form::annotations(self.before.xref(), before).map_err(refused)?;
        let list = list.unwrap_or_default();
        let place = after.get_ref("Annots");
        let written = match after.get::<Array<'a>>("Annots") {
            Some(written) => written,
            None if after.contains_key("Annots") => return Err(PdfError::CannotRewrite),
            None => Array::default(),
        };
        let is_shared = place.is_some() || !after.contains_key("Annots");
        if is_shared && !self.shared.insert((list.data().as_ptr(), place)) {
            return Ok(());
        }
        check_complete(&list)?;
        check_complete(&written)?;
        let mut written = written.raw_iter();
        for item in list.raw_iter() {
            let Some(dict) = dictionary_of(self.before.xref(), &item) else {
                continue;
            };
            if !is_kept_link(&dict) {
                continue;
            }
            let after = written.next().and_then(|item| item.as_obj_ref());
            let after = after.ok_or(PdfError::CannotRewrite)?;
            match item {
                MaybeRef::Ref(before) => {
                    require(before == after)?;
                    self.follow(before.into(), false);
                }
                MaybeRef::NotRef(_) => {
                    let after = self.after.xref().get::<Dict<'a>>(after.into());
                    let after = after.ok_or(PdfError::CannotRewrite)?;
                    self.compare_role(&dict, &after, Role::Link)?;
                }
            }
        }
        require(written.next().is_none())
    }

    /// The written list is the original one without its widgets. With nothing in
    /// it, it is left out.
    fn compare_annotations(
        &mut self,
        before: &Dict<'a>,
        after: &Dict<'a>,
        deleted: &HashSet<ObjectIdentifier>,
    ) -> Result<(), PdfError> {
        let Some(list) = before.get::<Array<'a>>("Annots") else {
            return self.compare(entry(before, b"Annots")?, entry(after, b"Annots")?);
        };
        let place = after.get_ref("Annots");
        let is_left_out = !after.contains_key("Annots");
        let written = match after.get::<Array<'a>>("Annots") {
            Some(written) => written,
            None if is_left_out => Array::default(),
            None => return Err(PdfError::CannotRewrite),
        };
        if (place.is_some() || is_left_out) && !self.shared.insert((list.data().as_ptr(), place)) {
            return Ok(());
        }

        check_complete(&list)?;
        check_complete(&written)?;
        let mut written = written.raw_iter();
        for item in list.raw_iter() {
            let dict = dictionary_of(self.before.xref(), &item);
            if dict.is_some_and(|dict| has_name_entry(&dict, "Subtype", b"Widget")) {
                let id = item.as_obj_ref().map(ObjectIdentifier::from);
                require(id.is_none_or(|id| deleted.contains(&id)))?;
            } else {
                let after = written.next().ok_or(PdfError::CannotRewrite)?;
                self.compare(item, after)?;
            }
        }
        require(written.next().is_none())
    }

    /// Follows an entry without comparing it, for a file beside itself.
    fn follow_entry(&mut self, dict: &Dict<'a>, key: &[u8]) -> Result<(), PdfError> {
        self.compare(entry(dict, key)?, entry(dict, key)?)
    }
}

/// Everything that can be reached from what the pages draw: their content, their
/// resources and the appearances of their annotations, without the widgets. The
/// pages, their tree and the catalog are in it as well, but what they refer to
/// isn't, unless it is drawn.
///
/// The walk is the one that compares two files, with the same file twice.
fn drawn_objects(pdf: &Pdf) -> Result<HashSet<ObjectIdentifier>, PdfError> {
    let (xref, nothing) = (pdf.xref(), Changes::Nothing);
    let mut walk = Comparison::new(pdf, pdf, &nothing);
    let root = xref.root_id();
    let pages: HashSet<ObjectIdentifier> = walk.pages.keys().copied().collect();
    for id in pages.iter().copied().chain([root]) {
        walk.reached.insert(id, false);
    }

    // Pages can share a list of annotations.
    let mut lists = HashSet::new();
    for page in pdf.pages().iter() {
        let page = page.raw();
        walk.follow_entry(page, b"Contents")?;
        walk.follow_entry(page, b"Resources")?;
        // `remove_widgets` passes over an entry that isn't a list. A widget that is
        // written there, or that is a stream, would stay, and the comparison would
        // find no difference.
        let annotations = form::annotations(xref, page).map_err(|_| PdfError::CannotRewrite)?;
        let annotations = annotations.filter(|list| lists.insert(list.data().as_ptr()));
        let Some(annotations) = annotations else {
            continue;
        };
        for item in annotations.raw_iter() {
            let Some(dict) = dictionary_of(xref, &item) else {
                // The same for an item, which can be another list with widgets.
                require(is_null(xref, item))?;
                continue;
            };
            if !has_name_entry(&dict, "Subtype", b"Widget") {
                walk.follow_entry(&dict, b"AP")?;
            }
        }
    }

    // Pages inherit resources from any node above them.
    let mut seen = pages;
    let mut nodes: Vec<Item<'_>> = Vec::new();
    if let Some(catalog) = xref.get::<Dict<'_>>(root) {
        nodes.push(entry(&catalog, b"Pages")?);
    }
    while let Some(node) = nodes.pop() {
        if let MaybeRef::Ref(id) = &node {
            walk.reached.insert((*id).into(), false);
        }
        let Some(node) = dictionary_of(xref, &node) else {
            continue;
        };
        walk.follow_entry(&node, b"Resources")?;
        if let Some(kids) = node.get::<Array<'_>>("Kids") {
            nodes.extend(kids.raw_iter().filter(|kid| match kid {
                MaybeRef::Ref(id) => seen.insert((*id).into()),
                MaybeRef::NotRef(kid) => matches!(kid, syntax::Object::Dict(_)),
            }));
        }
    }
    walk.compare_pending()?;
    Ok(walk.reached.into_keys().collect())
}

pub(crate) fn add(
    file: &mut lopdf::Document,
    object: impl Into<Object>,
) -> Result<ObjectId, PdfError> {
    file.try_add_object(object).map_err(damaged)
}

fn stamp(
    file: &mut lopdf::Document,
    pdf: &Pdf,
    mut layer: Layer,
    text: &str,
) -> Result<Changes, PdfError> {
    nested::check(file, pdf)?.check_complete()?;
    let font = add_stamp_font(file)?;
    let mut wrappers = Vec::new();
    let mut added = HashSet::from([hayro_id(font)]);
    let pages: Vec<ObjectId> = file.page_iter().collect();
    for (id, page) in pages.into_iter().zip(pdf.pages().iter()) {
        let content = layer.stamp(file, id, page, font, text, &mut added)?;
        wrappers.push(Some(layer.draw(
            file,
            pdf,
            id,
            page,
            content,
            Leaves::Anything,
        )?));
    }
    Ok(Changes::Edited(Edits {
        wrappers,
        added,
        ..Default::default()
    }))
}

pub(crate) fn add_stamp_font(file: &mut lopdf::Document) -> Result<ObjectId, PdfError> {
    let font = dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    };
    add(file, font)
}

/// A name that no page of the file can use already, since it depends on every byte of the
/// file. Otherwise a page could draw what is added to it a second time, in another place.
pub(crate) fn unique_name(file: &[u8]) -> String {
    let hash = Sha256::digest(file);
    let mut name = String::from("Signxline");
    for byte in &hash[..16] {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

/// Whether the page has other colours for those of the device. They apply to what is drawn
/// on the page itself, and some viewers use them in its forms too, unless a form has its own.
pub(crate) fn replaces_colors(page: &Page<'_>) -> bool {
    let spaces = &page.resources().color_spaces;
    DEFAULTS.iter().any(|(name, _)| spaces.contains_key(*name))
}

/// Colour spaces with which the colours of the device are what they are.
pub(crate) fn plain_colors() -> Dictionary {
    let spaces = DEFAULTS.iter();
    spaces
        .map(|(name, space)| (*name, Object::from(*space)))
        .collect()
}

/// Whether a colour space has the name of one that replaces a colour of the device.
pub(crate) fn is_default_space(name: &[u8]) -> bool {
    DEFAULTS.iter().any(|(space, _)| space.as_bytes() == name)
}

const DEFAULTS: [(&str, &str); 3] = [
    ("DefaultGray", "DeviceGray"),
    ("DefaultRGB", "DeviceRGB"),
    ("DefaultCMYK", "DeviceCMYK"),
];

/// Draws over the pages of one file.
pub(crate) struct Layer {
    names: Additions,
    /// How many operators, and how much content of pages, may still be read.
    operators: usize,
    content: usize,
    /// What was found for a list of streams, and how much content it has. Pages can share it.
    /// It is counted once, but charged for each page, since hayro reads it for each when the
    /// written file is checked.
    /// The names of colour spaces belong to the page, so its list of them is a part of the key.
    wrappers: HashMap<(Vec<ObjectId>, *const u8), (Wrapper, usize)>,
    profiles: Profiles,
}

impl Layer {
    /// `file` is the original, which the names of what is added depend on.
    pub(crate) fn new(file: &PdfData) -> Self {
        let names = Additions {
            prefix: unique_name(file.as_ref()),
            ..Default::default()
        };
        Layer {
            names,
            operators: MAX_ADDED,
            content: MAX_CONTENT,
            wrappers: HashMap::new(),
            profiles: Profiles::default(),
        }
    }

    /// Adds an object to the resources of a page and returns its name there.
    pub(crate) fn name(
        &mut self,
        file: &mut lopdf::Document,
        id: ObjectId,
        page: &Page<'_>,
        kind: &str,
        object: ObjectId,
    ) -> Result<String, PdfError> {
        self.names
            .add_to_page(file, id, page.resources(), kind, object)
    }

    /// The operators that draw the stamp on a page.
    pub(crate) fn stamp(
        &mut self,
        file: &mut lopdf::Document,
        id: ObjectId,
        page: &Page<'_>,
        font: ObjectId,
        text: &str,
        added: &mut HashSet<ObjectIdentifier>,
    ) -> Result<String, PdfError> {
        let frame = Frame::new(page)?;
        if replaces_colors(page) {
            let area = page.media_box();
            let area = [area.x0, area.y0, area.x1, area.y1].map(Object::from);
            let form = dictionary! {
                "Type" => "XObject",
                "Subtype" => "Form",
                "BBox" => area.to_vec(),
                "Resources" => dictionary! {
                    "ColorSpace" => plain_colors(),
                    "Font" => dictionary! { "F" => font },
                },
            };
            let content = stamp_content(frame, "F", text).into_bytes();
            let form = add(file, Stream::new(form, content))?;
            added.insert(hayro_id(form));
            let name = self.name(file, id, page, "XObject", form)?;
            return Ok(format!("q\n/{name} Do\nQ\n"));
        }
        let name = self.name(file, id, page, "Font", font)?;
        Ok(stamp_content(frame, &name, text))
    }

    /// Refuses a page whose content viewers don't read alike, as `draw` does.
    pub(crate) fn check(
        &mut self,
        file: &lopdf::Document,
        pdf: &Pdf,
        page: &Page<'_>,
    ) -> Result<(), PdfError> {
        let streams = listed_streams(file, pdf.xref(), page.raw())?;
        self.read(file, pdf, page, streams).map(|_| ())
    }

    fn read(
        &mut self,
        file: &lopdf::Document,
        pdf: &Pdf,
        page: &Page<'_>,
        streams: Vec<ObjectId>,
    ) -> Result<Wrapper, PdfError> {
        let named = &page.resources().color_spaces;
        let key = (streams, named.data().as_ptr());
        if let Some((wrapper, size)) = self.wrappers.get(&key) {
            spend(&mut self.content, *size)?;
            return Ok(*wrapper);
        }
        let (before, spent) = (self.content, self.profiles.spent);
        let mut spaces = Spaces::new(file, pdf.xref(), named.clone(), Some(&mut self.profiles));
        let wrapper = wrapper_for(file, pdf.xref(), &key.0, &mut spaces, &mut self.content)?;
        // Another page doesn't read the profiles again.
        let spent = self.profiles.spent - spent;
        let found = (wrapper, before - self.content - spent);
        self.wrappers.insert(key, found);
        Ok(wrapper)
    }

    /// Draws `drawing` after the content of a page, with the state that the page
    /// starts with. Returns the streams around the old content. Once for each page. A page
    /// that leaves more than it may is `CannotRewrite`. `nested::check` has to come first.
    pub(crate) fn draw(
        &mut self,
        file: &mut lopdf::Document,
        pdf: &Pdf,
        id: ObjectId,
        page: &Page<'_>,
        drawing: String,
        leaves: Leaves,
    ) -> Result<[ObjectIdentifier; 2], PdfError> {
        let streams = listed_streams(file, pdf.xref(), page.raw())?;
        let without_streams = self.operators.checked_sub(streams.len());
        self.operators = without_streams.ok_or(PdfError::TooComplex)?;
        let wrapper = self.read(file, pdf, page, streams.clone())?;
        let leaves_nothing = wrapper.before == 1 && wrapper.marks == 0;
        require(leaves == Leaves::Anything || leaves_nothing)?;
        let without_wrapper = self.operators.checked_sub(wrapper.operators());
        self.operators = without_wrapper.ok_or(PdfError::TooComplex)?;

        let stream = |content: String| Stream::new(Dictionary::new(), content.into_bytes());
        let start = add(file, stream(wrapper.start()))?;
        let end = add(file, stream(wrapper.end() + &drawing))?;
        let contents = [start].into_iter().chain(streams).chain([end]);
        let contents: Vec<Object> = contents.map(Object::Reference).collect();
        let page = file.get_dictionary_mut(id).map_err(damaged)?;
        page.set("Contents", contents);
        Ok([start, end].map(hayro_id))
    }
}

/// The operators that draw the stamp. The matrix turns the text so that it is
/// upright in the displayed page. The text is written in hexadecimal, which
/// needs no escapes.
pub(crate) fn stamp_content(frame: Frame, font: &str, text: &str) -> String {
    let at = |x, y| frame.to_user(Point { x, y });
    let origin = at(LEFT, BASELINE);
    let right = at(LEFT + 1.0, BASELINE);
    let up = at(LEFT, BASELINE - 1.0);
    let [a, b, c, d] = [
        right.x - origin.x,
        right.y - origin.y,
        up.x - origin.x,
        up.y - origin.y,
    ]
    .map(f64::round);
    let Point { x, y } = origin;
    let codes: String = text.bytes().map(|byte| format!("{byte:02X}")).collect();
    format!("BT\n/{font} {SIZE} Tf\n0 g\n{a} {b} {c} {d} {x:.3} {y:.3} Tm\n<{codes}> Tj\nET\n")
}

/// The content streams of a page, which are streams in lopdf as well.
fn listed_streams<'a>(
    file: &lopdf::Document,
    xref: &'a XRef,
    page: &Dict<'a>,
) -> Result<Vec<ObjectId>, PdfError> {
    let lopdf_id = |id: &ObjectIdentifier| {
        let generation = u16::try_from(id.gen_number).ok()?;
        Some((id.obj_number, generation))
    };
    let stream_id = |id: &ObjectIdentifier| {
        let id = lopdf_id(id)?;
        matches!(file.get_object(id), Ok(Object::Stream(_))).then_some(id)
    };
    let found = PageStreams::read(xref, page)?;
    require(found.missing.iter().all(|id| stream_id(id).is_none()))?;
    let streams: Option<Vec<ObjectId>> = found.streams.iter().map(stream_id).collect();
    streams.ok_or(PdfError::CannotRewrite)
}

/// Use the same stream boundaries and token checks as the page wrapper.
pub(crate) fn page_calls(
    file: &lopdf::Document,
    pdf: &Pdf,
    page: &Page<'_>,
    profiles: &mut Profiles,
    left: &mut usize,
) -> Result<Vec<nested::Call>, PdfError> {
    let streams = listed_streams(file, pdf.xref(), page.raw())?;
    let resources = page.resources();
    let mut spaces = Spaces::new(
        file,
        pdf.xref(),
        resources.color_spaces.clone(),
        Some(profiles),
    );
    spaces.calls = Some(nested::Calls::new(resources));
    wrapper_for(file, pdf.xref(), &streams, &mut spaces, left)?;
    Ok(spaces.calls.unwrap().pending)
}

/// Counts in the content of a page. hayro leaves out a stream that it can't
/// decode. Another viewer may show a part of it, with operators that weren't
/// counted, so that is an error here.
fn wrapper_for(
    file: &lopdf::Document,
    xref: &XRef,
    streams: &[ObjectId],
    spaces: &mut Spaces<'_>,
    content_left: &mut usize,
) -> Result<Wrapper, PdfError> {
    let mut decoded: HashMap<ObjectId, Vec<u8>> = HashMap::new();
    let mut size = 0_usize;
    for id in streams {
        // Decoding counts too. A stream that is used again isn't decoded again.
        let more = match decoded.entry(*id) {
            Entry::Occupied(data) => {
                let more = data.get().len() + 1;
                spend(content_left, more)?;
                more
            }
            Entry::Vacant(place) => {
                let data = nested::decode(file, xref, *id, content_left)?;
                place.insert(data.ok_or(PdfError::CannotRewrite)?).len() + 1
            }
        };
        size += more;
    }

    let mut content = Vec::with_capacity(size + Wrapper::MARK.len() + 1);
    let mut gaps = Vec::with_capacity(streams.len());
    for id in streams {
        content.extend_from_slice(&decoded[id]);
        gaps.push(content.len());
        content.push(b' ');
    }
    drop(decoded);
    Wrapper::new(content, &gaps, Some(spaces), content_left)
}

/// What is written around the content of a page, so that what is drawn after it starts with
/// the state the page started with. That includes the matrix, the clip, the
/// colour and everything that changes how text is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Wrapper {
    /// The number of `q` before the content.
    before: usize,
    /// The number of `Q` after it.
    after: usize,
    /// Whether the content ends inside a text object.
    in_text: bool,
    /// The number of marked-content sequences that the content leaves open. One
    /// in a hidden layer would hide the stamp, and `Q` doesn't end it.
    marks: usize,
    /// Whether the content ends marked content that it didn't begin.
    ends_marks: bool,
    /// Whether there are inline images.
    has_images: bool,
    /// Whether a path is open. A clip that waits for its end would come into effect with
    /// what is drawn next.
    in_path: bool,
}

/// Whether content that other content draws ends as it began. Viewers don't agree on what
/// happens if it takes back a state that its user saved, or leaves something open. An error
/// if hayro doesn't get to its end. Decoding its images counts towards what is `left`.
/// It can't have inline images if resources rename the colour spaces of the device.
pub(crate) fn ends_as_it_began(
    content: Vec<u8>,
    renames_device: bool,
    spaces: &mut Spaces<'_>,
    left: &mut usize,
) -> Result<bool, PdfError> {
    const MARKS: [&[u8]; 3] = [b"BMC", b"BDC", b"EMC"];
    let has_marks = content.windows(3).any(|word| MARKS.contains(&word));
    let end = Wrapper::new(content, &[], Some(spaces), left)?;
    // Ghostscript takes the data of an inline image for operators where its user hides it or
    // makes it too large. Then a part of the data, or of a text after it, could begin a layer.
    // It takes back everything else itself.
    if end.has_images && (has_marks || renames_device) {
        return Ok(false);
    }
    // States that it saves and leaves end with it.
    Ok(end.before == 1 && end.marks == 0 && !end.ends_marks && !end.in_text && !end.in_path)
}

/// Whether there is an operator that can leave a mark.
pub(crate) fn paints(content: &[u8]) -> bool {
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

/// What the content of a page may leave behind.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Leaves {
    /// Any state, which doesn't reach what is drawn afterwards.
    Anything,
    /// Nothing that an annotation would be shown with: a state that is changed below the
    /// first one, or open marked content.
    Nothing,
}

impl Wrapper {
    /// An operator at the end of the content, which shows that the parser got
    /// there.
    const MARK: &[u8] = b"SignxlineEnd";

    /// Counts in the streams of a page, which are joined with a space at each of
    /// the `gaps`, as hayro does it. Other viewers use a line break. That ends a
    /// comment, so they can see other operators. No wrapper is right for both
    /// then.
    ///
    /// `spaces` are the colour spaces that the content has names for.
    fn new(
        mut content: Vec<u8>,
        gaps: &[usize],
        mut spaces: Option<&mut Spaces<'_>>,
        left: &mut usize,
    ) -> Result<Wrapper, PdfError> {
        content.push(b'\n');
        content.extend_from_slice(Wrapper::MARK);
        let wrapper = Wrapper::count(&content, gaps, spaces.as_deref_mut(), left)?;
        if gaps.len() > 1 {
            for gap in gaps {
                content[*gap] = b'\n';
            }
            require(Wrapper::count(&content, gaps, spaces, left)? == wrapper)?;
        }
        Ok(wrapper)
    }

    /// Counts with hayro's parser, not with lopdf's `Content`. It is the one
    /// that shows the page, it goes on after damage, where lopdf's stops
    /// without an error, and it finds the end of compressed inline images the
    /// same way. It also stops without an error, but only when it is lost.
    fn count(
        content: &[u8],
        gaps: &[usize],
        mut spaces: Option<&mut Spaces<'_>>,
        left: &mut usize,
    ) -> Result<Wrapper, PdfError> {
        // The depth is counted from the lowest point so far, which is `below`
        // the start.
        let (mut below, mut depth) = (0, 0);
        let (mut in_text, mut marks, mut in_path) = (false, 0_usize, false);
        let (mut ends_marks, mut has_images) = (false, false);
        // How many marks were open where the outermost layer began.
        let mut layer = None;
        let mut frames = Frames::default();
        let first = spaces.as_ref().map(|spaces| spaces.first);
        let mut colors = Colors::new(first.unwrap_or([Parts::Numbers(1); 2]));
        let mut at_end = false;
        let mut operators = UntypedIter::new(content);
        // Other viewers have to find the same operators.
        let mut tokens = Tokens::new(content, Wrapper::MARK, gaps);
        while let Some(instruction) = operators.next() {
            let operator: &[u8] = instruction.operator;
            tokens.expect(&instruction)?;
            at_end = operator == Wrapper::MARK;
            colors.follow(depth, &instruction, spaces.as_deref_mut(), left)?;
            match operator {
                // Without an `EI`, hayro gives no image and goes on inside its
                // data. Other viewers can take the rest of the page as data, and
                // the stamp with it.
                b"BI" => {
                    let image = instruction.operands().last();
                    let Some(syntax::Object::Stream(image)) = image else {
                        return Err(PdfError::CannotRewrite);
                    };
                    // Ghostscript takes the data for operators if the layer is hidden, or if
                    // the image is too large for its numbers.
                    require(layer.is_none() && frames.is_drawable())?;
                    has_images = true;
                    tokens.skip_image(image, spaces.as_deref_mut(), left)?;
                }
                b"q" => depth += 1,
                b"Q" => {
                    if depth == 0 {
                        below += 1;
                        frames = Frames::default();
                        colors.go_below();
                    } else {
                        depth -= 1;
                        frames.0.restore(depth);
                        colors.changed.restore(depth);
                    }
                }
                b"cm" => frames.concat(depth, &instruction),
                b"BT" => in_text = true,
                b"ET" => in_text = false,
                b"BMC" | b"BDC" => {
                    let is_layer = |operand: &syntax::Object<'_>| matches!(operand, syntax::Object::Name(tag) if **tag == *b"OC");
                    if layer.is_none() && instruction.operands().any(is_layer) {
                        layer = Some(marks);
                    }
                    marks += 1;
                }
                b"EMC" if marks == 0 => ends_marks = true,
                b"EMC" => {
                    marks -= 1;
                    layer = layer.filter(|outside| *outside < marks);
                }
                b"m" | b"l" | b"c" | b"v" | b"y" | b"re" | b"h" | b"W" | b"W*" => in_path = true,
                b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"n" => {
                    in_path = false;
                }
                _ => {}
            }
        }
        require(at_end && tokens.is_at_end()?)?;
        Ok(Wrapper {
            before: below + 1,
            after: depth + 1,
            in_text,
            marks,
            ends_marks,
            has_images,
            in_path,
        })
    }

    fn operators(&self) -> usize {
        self.before + self.after + self.marks + usize::from(self.in_path)
    }

    fn start(&self) -> String {
        "q\n".repeat(self.before)
    }

    /// Starts with a line break, which ends a comment.
    fn end(&self) -> String {
        let path = if self.in_path { "n\n" } else { "" };
        let text = if self.in_text { "ET\n" } else { "" };
        let marks = "EMC\n".repeat(self.marks);
        format!("\n{path}{text}{marks}{}", "Q\n".repeat(self.after))
    }
}

/// A part of the graphics state, for the depths of `q` where the content changes it.
struct Saved<T>(Vec<(u32, T)>);

impl<T: Copy + PartialEq> Saved<T> {
    /// `None` is what the content started with.
    fn last(&self) -> Option<T> {
        self.0.last().map(|(_, state)| *state)
    }

    fn set(&mut self, depth: usize, state: T) {
        // The limit for content is far below it.
        let depth = u32::try_from(depth).unwrap_or(u32::MAX);
        match self.0.last_mut() {
            Some((_, last)) if *last == state => {}
            Some((changed, last)) if *changed == depth => *last = state,
            _ => self.0.push((depth, state)),
        }
    }

    /// `depth` is what is left after a `Q`.
    fn restore(&mut self, depth: usize) {
        while matches!(self.0.last(), Some((changed, _)) if *changed as usize > depth) {
            self.0.pop();
        }
    }
}

/// What the colours for areas and for lines have to have.
struct Colors {
    first: [Parts; 2],
    changed: Saved<[Parts; 2]>,
}

impl Colors {
    fn new(first: [Parts; 2]) -> Self {
        Colors {
            first,
            changed: Saved(Vec::new()),
        }
    }

    fn last(&self) -> [Parts; 2] {
        self.changed.last().unwrap_or(self.first)
    }

    /// A `Q` takes back more than the content saved. Some viewers pass over it, and keep the
    /// colour spaces.
    fn go_below(&mut self) {
        for (first, last) in self
            .first
            .iter_mut()
            .zip(self.changed.last().into_iter().flatten())
        {
            if *first != last {
                *first = Parts::Unknown;
            }
        }
        self.changed.0.clear();
    }

    /// Whether an operator sets a colour with what it has to have.
    fn follow(
        &mut self,
        depth: usize,
        found: &Instruction<'_, '_>,
        spaces: Option<&mut Spaces<'_>>,
        left: &mut usize,
    ) -> Result<(), PdfError> {
        let operator: &[u8] = found.operator;
        let mut colors = self.last();
        let color = &mut colors[usize::from(operator.first().is_some_and(u8::is_ascii_uppercase))];
        let last = found.operands().last();
        *color = match (operator, last) {
            (b"Do" | b"gs", Some(syntax::Object::Name(name))) => {
                if let Some(calls) = spaces.and_then(|spaces| spaces.calls.as_mut()) {
                    calls.record(operator, name, colors, left)?;
                }
                return Ok(());
            }
            (b"g" | b"G", Some(syntax::Object::Number(black)))
                if *color == Parts::Stencil && black.as_f64() == 0. =>
            {
                return Ok(());
            }
            (b"g" | b"G", _) => Parts::Numbers(1),
            (b"rg" | b"RG", _) => Parts::Numbers(3),
            (b"k" | b"K", _) => Parts::Numbers(4),
            (b"cs" | b"CS", Some(syntax::Object::Name(name))) => {
                spaces.map_or(Ok(Parts::Unknown), |spaces| spaces.color(name, left))?
            }
            (b"sc" | b"scn" | b"SC" | b"SCN", last) => {
                let has_pattern = matches!(last, Some(syntax::Object::Name(_)));
                return require(color.fit(found.operands().count(), has_pattern));
            }
            _ => return Ok(()),
        };
        require(!self.first.contains(&Parts::Stencil))?;
        self.changed.set(depth, colors);
        Ok(())
    }
}

/// The matrices of content.
struct Frames(Saved<Affine>);

impl Default for Frames {
    fn default() -> Self {
        Frames(Saved(Vec::new()))
    }
}

impl Frames {
    fn last(&self) -> Affine {
        self.0.last().unwrap_or(Affine::IDENTITY)
    }

    /// Six numbers, or more before them, come with a `cm`.
    fn concat(&mut self, depth: usize, found: &Instruction<'_, '_>) {
        let extra = found.operands().count().saturating_sub(6);
        let mut parts = [0.0; 6];
        for (part, operand) in parts.iter_mut().zip(found.operands().skip(extra)) {
            if let syntax::Object::Number(number) = operand {
                *part = number.as_f64();
            }
        }
        self.0.set(depth, self.last() * Affine::new(parts));
    }

    /// Whether a place in the unit square, where images are drawn, is so far away that a
    /// viewer can't count its pixels.
    fn is_drawable(&self) -> bool {
        const FARTHEST: f64 = 100_000.0;
        let [a, b, c, d, e, f] = self.last().as_coeffs().map(f64::abs);
        a + c + e <= FARTHEST && b + d + f <= FARTHEST
    }
}

/// Where a resource dictionary is written: an object of its own, or the
/// `/Resources` entry of a page or a node of the page tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Place {
    object: ObjectId,
    is_entry: bool,
}

impl Place {
    /// Finds the resources of a page, which can be inherited.
    fn of_page(file: &lopdf::Document, page: ObjectId) -> Option<Place> {
        let mut node = page;
        for _ in 0..MAX_TREE_DEPTH {
            let dict = file.get_dictionary(node).ok()?;
            let entry = dict.get(b"Resources");
            let found = entry.and_then(|entry| file.dereference(entry));
            if let Ok((id, Object::Dictionary(_))) = found {
                return Some(Place {
                    object: id.unwrap_or(node),
                    is_entry: id.is_none(),
                });
            }
            node = dict.get(b"Parent").and_then(Object::as_reference).ok()?;
        }
        None
    }

    fn dictionary(self, file: &lopdf::Document) -> Option<&Dictionary> {
        let dict = file.get_dictionary(self.object).ok()?;
        if self.is_entry {
            dict.get(b"Resources").and_then(Object::as_dict).ok()
        } else {
            Some(dict)
        }
    }

    fn dictionary_mut(self, file: &mut lopdf::Document) -> Option<&mut Dictionary> {
        let dict = file.get_dictionary_mut(self.object).ok()?;
        if self.is_entry {
            let resources = dict.get_mut(b"Resources");
            resources.and_then(Object::as_dict_mut).ok()
        } else {
            Some(dict)
        }
    }

    /// The object that holds a kind of resources, such as `/Font`.
    fn holder(self, file: &lopdf::Document, kind: &[u8]) -> Option<ObjectId> {
        let entry = self.dictionary(file)?.get(kind).ok()?;
        match file.dereference(entry) {
            Ok((id, Object::Dictionary(_))) => Some(id.unwrap_or(self.object)),
            _ => None,
        }
    }
}

/// Whether these are the resources that hayro uses for the page. It inherits
/// them on the way down the page tree, and lopdf has only `/Parent`, which can
/// be wrong. The page would lose its fonts and images then.
fn is_same_resources(
    file: &lopdf::Document,
    place: Option<Place>,
    resources: &Resources<'_>,
) -> bool {
    let kinds = [
        ("ExtGState", &resources.ext_g_states),
        ("Font", &resources.fonts),
        ("Properties", &resources.properties),
        ("ColorSpace", &resources.color_spaces),
        ("XObject", &resources.x_objects),
        ("Pattern", &resources.patterns),
        ("Shading", &resources.shadings),
    ];
    kinds.into_iter().all(|(kind, read)| {
        let holder = place.and_then(|place| place.holder(file, kind.as_bytes()));
        holder.map(hayro_id) == read.obj_id()
    })
}

/// Adds fonts and forms to the resources of pages. A dictionary that several pages or
/// other objects can share isn't changed but copied, once for all pages that use it:
/// with a copy for each page, the file could grow without bounds.
#[derive(Default)]
struct Additions {
    /// The copies of shared resources, and of the dictionaries of one kind in them.
    resources: HashMap<Place, ObjectId>,
    kinds: HashMap<(ObjectId, String), ObjectId>,
    copies: HashSet<ObjectId>,
    /// The pages that have resources of their own, or a copy.
    done: HashSet<ObjectId>,
    /// The names that were given, by the dictionary that has them.
    names: HashMap<(Place, ObjectId), String>,
    /// What the names start with.
    prefix: String,
    count: u32,
}

impl Additions {
    /// Returns the name of the object on the page.
    fn add_to_page(
        &mut self,
        file: &mut lopdf::Document,
        page: ObjectId,
        read: &Resources<'_>,
        kind: &str,
        object: ObjectId,
    ) -> Result<String, PdfError> {
        if !self.done.contains(&page) {
            self.own_resources(file, page, read)?;
            self.done.insert(page);
        }
        let place = Place::of_page(file, page).ok_or(PdfError::CannotRewrite)?;
        if let Some(name) = self.names.get(&(place, object)) {
            return Ok(name.clone());
        }

        let resources = place.dictionary(file).ok_or(PdfError::CannotRewrite)?;
        let entry = resources.get(kind.as_bytes());
        let found = entry.and_then(|entry| file.dereference(entry));
        let (shared, mut named) = match found {
            Ok((id, Object::Dictionary(named))) => (id, Some(named)),
            _ => (None, None),
        };
        let is_ours = shared.is_some_and(|id| self.copies.contains(&id));
        let copy = shared.and_then(|id| self.kinds.get(&(id, kind.to_owned())).copied());
        if let Some(copy) = copy {
            named = file.get_dictionary(copy).ok();
        }
        let is_free = |name: &String| named.is_none_or(|named| !named.has(name.as_bytes()));
        let name = loop {
            self.count = self.count.checked_add(1).ok_or(PdfError::CannotRewrite)?;
            let name = format!("{}n{}", self.prefix, self.count);
            if is_free(&name) {
                break name;
            }
        };

        let target = match (copy, shared) {
            (Some(copy), _) => Some(copy),
            (None, Some(id)) if is_ours => Some(id),
            (None, Some(id)) => {
                let named = named.cloned().unwrap_or_default();
                let copy = add(file, named)?;
                self.kinds.insert((id, kind.to_owned()), copy);
                self.copies.insert(copy);
                Some(copy)
            }
            (None, None) => None,
        };
        match target {
            Some(target) => {
                let named = file.get_dictionary_mut(target).map_err(damaged)?;
                named.set(name.as_str(), object);
                let resources = place.dictionary_mut(file).ok_or(PdfError::CannotRewrite)?;
                resources.set(kind, target);
            }
            None => {
                let resources = place.dictionary_mut(file).ok_or(PdfError::CannotRewrite)?;
                let named = resources
                    .get_mut(kind.as_bytes())
                    .and_then(Object::as_dict_mut);
                match named {
                    Ok(named) => named.set(name.as_str(), object),
                    Err(_) => resources.set(kind, dictionary! { name.as_str() => object }),
                }
            }
        }
        self.names.insert((place, object), name.clone());
        Ok(name)
    }

    /// Gives the page resources that can be changed without changing those of anything
    /// else in the original.
    fn own_resources(
        &mut self,
        file: &mut lopdf::Document,
        page: ObjectId,
        read: &Resources<'_>,
    ) -> Result<(), PdfError> {
        let place = Place::of_page(file, page);
        require(is_same_resources(file, place, read))?;
        let resources = match place {
            Some(place) if place.is_entry && place.object == page => return Ok(()),
            Some(place) => {
                let copy = match self.resources.get(&place) {
                    Some(copy) => *copy,
                    None => {
                        let resources = place.dictionary(file).cloned().unwrap_or_default();
                        let copy = add(file, resources)?;
                        self.resources.insert(place, copy);
                        copy
                    }
                };
                Object::Reference(copy)
            }
            None => Object::Dictionary(Dictionary::new()),
        };
        let page = file.get_dictionary_mut(page).map_err(damaged)?;
        page.set("Resources", resources);
        Ok(())
    }
}

/// Looks for the stamp in the written file. It is what each page draws last.
pub(crate) fn check_stamp(written: &Pdf, text: &str) -> Result<(), PdfError> {
    let pages = text::extract(written, text::Limits::default())?;
    if pages.iter().all(|glyphs| ends_with_stamp(glyphs, text)) {
        Ok(())
    } else {
        Err(PdfError::CannotRewrite)
    }
}

/// Whether the last glyphs are the stamp: these characters, each starting where
/// the one before it ends, from left to right. The text is ASCII, so there is a
/// glyph for each byte.
fn ends_with_stamp(glyphs: &[RawGlyph], text: &str) -> bool {
    let Some(start) = glyphs.len().checked_sub(text.len()) else {
        return false;
    };
    let mut x = LEFT;
    glyphs[start..]
        .iter()
        .zip(text.chars())
        .all(|(glyph, character)| {
            let is_placed = glyph.origin.is_some_and(|origin| {
                (origin.x - x).abs() <= TOLERANCE && (origin.y - BASELINE).abs() <= TOLERANCE
            });
            x = glyph.pen.end.x;
            is_placed
                && glyph.text.chars().eq([character])
                && glyph.pen.direction.0 > 0.99
                && (glyph.pen.em - SIZE).abs() < 0.1
        })
}

fn remove_fields(file: &mut lopdf::Document, pdf: &Pdf) -> Result<Changes, PdfError> {
    let drawn = drawn_objects(pdf)?;
    let fields = FieldSearch::run(file, &drawn)?;
    remove_widgets(file)?;
    for id in &fields {
        file.objects.remove(id);
    }
    file.catalog_mut().map_err(damaged)?.remove(b"AcroForm");
    // This keeps what can be reached from the trailer, so an appearance or a
    // font that is also used elsewhere stays.
    file.prune_objects();
    Ok(Changes::RemovedFields {
        deleted: fields.into_iter().map(hayro_id).collect(),
    })
}

fn is_widget(file: &lopdf::Document, dict: &Dictionary) -> bool {
    let subtype = dict.get_deref(b"Subtype", file);
    subtype
        .and_then(Object::as_name)
        .is_ok_and(|name| name == b"Widget")
}

/// Takes the widgets out of the pages' lists of annotations. Pages can share a
/// list.
fn remove_widgets(file: &mut lopdf::Document) -> Result<(), PdfError> {
    let pages: Vec<ObjectId> = file.page_iter().collect();
    // Whether a list that is an object of its own is empty now.
    let mut done: HashMap<ObjectId, bool> = HashMap::new();
    for page in pages {
        let dict = file.get_dictionary(page).map_err(damaged)?;
        let entry = dict.get(b"Annots");
        let found = entry.and_then(|entry| file.dereference(entry));
        let Ok((list, Object::Array(items))) = found else {
            continue;
        };
        let is_empty = match list.and_then(|list| done.get(&list)) {
            Some(is_empty) => *is_empty,
            None => {
                let is_kept = |item: &&Object| match file.dereference(item) {
                    Ok((_, Object::Dictionary(dict))) => !is_widget(file, dict),
                    _ => true,
                };
                let kept: Vec<Object> = items.iter().filter(is_kept).cloned().collect();
                let is_empty = kept.is_empty();
                match list {
                    Some(list) => {
                        file.set_object(list, kept);
                        done.insert(list, is_empty);
                    }
                    None => {
                        let page = file.get_dictionary_mut(page).map_err(damaged)?;
                        page.set("Annots", kept);
                    }
                }
                is_empty
            }
        };
        if is_empty {
            let page = file.get_dictionary_mut(page).map_err(damaged)?;
            page.remove(b"Annots");
        }
    }
    Ok(())
}

/// Finds the objects of the form: fields, widgets and the values of signatures.
/// They are deleted even if something else refers to them.
struct FieldSearch<'a> {
    file: &'a lopdf::Document,
    /// The catalog and the pages, which a damaged field can lead to.
    protected: HashSet<ObjectId>,
    /// What the pages draw, which is never deleted.
    drawn: &'a HashSet<ObjectIdentifier>,
    /// Whether a part of the form is also drawn. It can neither be deleted nor
    /// stay in the file.
    is_drawn: bool,
    found: HashSet<ObjectId>,
    /// Lists that were looked at.
    lists: HashSet<ObjectId>,
    /// The same for dictionaries of appearances, and of their states. One object
    /// can be both in a damaged file.
    appearances: HashSet<ObjectId>,
    states: HashSet<ObjectId>,
    /// What was found, but not yet followed.
    pending: Vec<&'a Dictionary>,
}

impl<'a> FieldSearch<'a> {
    fn run(
        file: &'a lopdf::Document,
        drawn: &'a HashSet<ObjectIdentifier>,
    ) -> Result<HashSet<ObjectId>, PdfError> {
        let catalog = file.catalog().map_err(damaged)?;
        let root = file.trailer.get(b"Root").and_then(Object::as_reference);
        let tree = catalog.get(b"Pages").and_then(Object::as_reference);
        let mut search = FieldSearch {
            file,
            protected: file.page_iter().chain(root).chain(tree).collect(),
            drawn,
            is_drawn: false,
            found: HashSet::new(),
            lists: HashSet::new(),
            appearances: HashSet::new(),
            states: HashSet::new(),
            pending: Vec::new(),
        };

        // All widgets, also those that are on no page and in no field.
        for (id, object) in &file.objects {
            if let Object::Dictionary(dict) = object
                && is_widget(file, dict)
            {
                search.add(Some(*id), dict);
            }
        }
        // Widgets that are written inside a page or its list.
        for page in file.page_iter() {
            let page = file.get_dictionary(page).map_err(damaged)?;
            for item in search.list(page, b"Annots") {
                if let Object::Dictionary(dict) = item
                    && is_widget(file, dict)
                {
                    search.add(None, dict);
                }
            }
        }
        let form = catalog.get(b"AcroForm");
        if let Ok((id, Object::Dictionary(form))) = form.and_then(|form| file.dereference(form)) {
            let is_kept =
                |id: &ObjectId| search.protected.contains(id) || drawn.contains(&hayro_id(*id));
            let id = id.filter(|id| !is_kept(id));
            search.found.extend(id);
            search.follow_list(form, b"Fields");
            search.follow_list(form, b"CO");
        }

        while let Some(dict) = search.pending.pop() {
            for key in [b"Parent".as_slice(), b"V"] {
                if let Ok(object) = dict.get(key) {
                    search.follow(object);
                }
            }
            search.follow_list(dict, b"Kids");
            search.add_appearances(dict);
        }
        require(!search.is_drawn)?;
        Ok(search.found)
    }

    /// The items of a list. Empty if it was looked at before.
    fn list(&mut self, dict: &'a Dictionary, key: &[u8]) -> &'a [Object] {
        let entry = dict.get(key);
        match entry.and_then(|entry| self.file.dereference(entry)) {
            Ok((id, Object::Array(items))) if id.is_none_or(|id| self.lists.insert(id)) => items,
            _ => &[],
        }
    }

    fn follow_list(&mut self, dict: &'a Dictionary, key: &[u8]) {
        for item in self.list(dict, key) {
            self.follow(item);
        }
    }

    fn follow(&mut self, object: &'a Object) {
        if let Ok((id, Object::Dictionary(dict))) = self.file.dereference(object)
            && belongs_to_form(self.file, dict)
        {
            self.add(id, dict);
        }
    }

    /// The appearances of a widget show its value, and the structure tree of a
    /// tagged file can refer to them. One that is also drawn elsewhere is kept.
    fn add_appearances(&mut self, dict: &'a Dictionary) {
        let file = self.file;
        let appearance = dict.get(b"AP").ok();
        let Some(appearance) = new_dictionary(file, appearance, &mut self.appearances) else {
            return;
        };
        for (_, object) in appearance {
            // A stream, or a dictionary with a stream for each state.
            let states = new_dictionary(file, Some(object), &mut self.states);
            let states = states.into_iter().flatten().map(|(_, state)| state);
            for id in states
                .chain([object])
                .filter_map(|item| item.as_reference().ok())
            {
                let is_stream = matches!(self.file.get_object(id), Ok(Object::Stream(_)));
                if is_stream && !self.drawn.contains(&hayro_id(id)) {
                    self.found.insert(id);
                }
            }
        }
    }

    fn add(&mut self, id: Option<ObjectId>, dict: &'a Dictionary) {
        if let Some(id) = id {
            if self.protected.contains(&id) {
                return;
            }
            if self.drawn.contains(&hayro_id(id)) {
                self.is_drawn = true;
                return;
            }
            if !self.found.insert(id) {
                return;
            }
        }
        self.pending.push(dict);
    }
}

/// `None` if it was looked at before, because many widgets can share it.
fn new_dictionary<'a>(
    file: &'a lopdf::Document,
    object: Option<&'a Object>,
    seen: &mut HashSet<ObjectId>,
) -> Option<&'a Dictionary> {
    match file.dereference(object?) {
        Ok((id, Object::Dictionary(dict))) if id.is_none_or(|id| seen.insert(id)) => Some(dict),
        _ => None,
    }
}

/// Entries of fields, widgets and signatures. Few other dictionaries have one of
/// them, and those have a `/Subtype`, or an `/S` like a structure element.
const FORM_KEYS: [&str; 12] = [
    "FT",
    "T",
    "TU",
    "TM",
    "Ff",
    "V",
    "DV",
    "DA",
    "MaxLen",
    "Opt",
    "ByteRange",
    "SubFilter",
];

/// Whether a dictionary that a field refers to can be a field, a widget or a
/// signature. A damaged field can refer to anything else. `/Type` is optional in
/// all three, so without it, an entry must show what the dictionary is.
fn belongs_to_form(file: &lopdf::Document, dict: &Dictionary) -> bool {
    if dict.has(b"Subtype") {
        return is_widget(file, dict);
    }
    let has_all = |keys: &[&str]| keys.iter().all(|key| dict.has(key.as_bytes()));
    let kind = dict.get_deref(b"Type", file).and_then(Object::as_name);
    match kind {
        Ok(b"Sig" | b"DocTimeStamp") => true,
        Ok(kind) if kind != b"Annot" => dict.has(b"FT"),
        _ if dict.has(b"S") => false,
        _ => {
            FORM_KEYS.iter().any(|key| dict.has(key.as_bytes()))
                // A signature of the oldest kind.
                || has_all(&["Filter", "Contents"])
                // A field without a name. A node of the page tree has a count.
                || (has_all(&["Kids", "Parent"]) && !dict.has(b"Count"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common;

    fn page(content: &str) -> common::Page {
        common::Page {
            content: content.into(),
            ..Default::default()
        }
    }

    fn open(doc: lopdf::Document) -> Pdf {
        Pdf::new(common::save_classic(doc)).expect("the file must open")
    }

    /// Rewrites without a change that the comparison allows.
    fn rewrite(
        pdf: &Pdf,
        edit: impl FnOnce(&mut lopdf::Document) -> Result<(), PdfError>,
    ) -> Result<Vec<u8>, PdfError> {
        let edit = |file: &mut lopdf::Document, _: &Pdf| edit(file).map(|()| Changes::Nothing);
        super::rewrite(pdf.data(), edit, |_| Ok(()))
    }

    /// The charge is the same for each page, but the content is counted once.
    #[test]
    fn content_is_charged_for_each_page() {
        let mut doc = common::document(&vec![page(&" ".repeat(900)); 3]);
        let shared = common::page_mut(&mut doc, 1)
            .get(b"Contents")
            .expect("content")
            .clone();
        common::page_mut(&mut doc, 2).set("Contents", shared);
        let draw = |content: usize| {
            let pdf = open(doc.clone());
            let mut file = lopdf::Document::load_mem(pdf.data().as_ref()).expect("the file");
            let mut layer = Layer::new(pdf.data());
            layer.content = content;
            let ids: Vec<ObjectId> = file.page_iter().collect();
            for (id, page) in ids.into_iter().zip(pdf.pages().iter()) {
                let nothing = String::new();
                layer.draw(&mut file, &pdf, id, page, nothing, Leaves::Anything)?;
            }
            Ok((layer.wrappers.len(), layer.content))
        };
        assert_eq!(draw(3 * 900), Ok((2, 0)));
        assert_eq!(draw(3 * 900 - 1), Err(PdfError::TooComplex));
    }

    /// Pages share a profile, with one list of colour spaces or with several.
    #[test]
    fn profile_is_charged_once() {
        let content = "BI /W 1 /H 1 /BPC 8 /CS /R8 ID a EI";
        let mut doc = common::document(&vec![page(content); 3]);
        let mut profile = vec![0; 10_000];
        profile[..4].copy_from_slice(&10_000_u32.to_be_bytes());
        profile[16..20].copy_from_slice(b"GRAY");
        profile[36..40].copy_from_slice(b"acsp");
        let profile = Stream::new(dictionary! { "N" => 1 }, profile);
        let profile = doc.add_object(profile);
        for page in 1..=3 {
            let space = Object::from(vec!["ICCBased".into(), profile.into()]);
            let space = doc.add_object(space);
            common::add_resource(&mut doc, page, "ColorSpace", "R8", space);
        }
        // The first two are the same page twice.
        let first = common::page_mut(&mut doc, 1).clone();
        *common::page_mut(&mut doc, 2) = first;
        let pdf = open(doc);
        let file = lopdf::Document::load_mem(pdf.data().as_ref()).expect("the file");
        let mut layer = Layer::new(pdf.data());
        let mut left = vec![layer.content];
        for page in pdf.pages().iter() {
            layer.check(&file, &pdf, page).expect("the page");
            left.push(layer.content);
        }
        let spent: Vec<usize> = left.windows(2).map(|two| two[0] - two[1]).collect();
        assert!(spent[0] > 10_000 && spent[0] < 11_000, "{spent:?}");
        assert!(spent[1] < 1_000 && spent[2] < 1_000, "{spent:?}");
    }

    fn wrapper(content: &[u8]) -> Result<Wrapper, PdfError> {
        Wrapper::new(content.to_vec(), &[], None, &mut MAX_CONTENT.clone())
    }

    #[test]
    fn inline_image_without_end_is_refused() {
        let start = "q BI /W 1 /H 1 /BPC 8 /CS /G ID x";
        for (end, is_complete) in [(" EI Q", true), (" Q", false), (" Q EIQ", false)] {
            let content = format!("{start}{end}");
            assert_eq!(wrapper(content.as_bytes()).is_ok(), is_complete, "{end}");
        }
    }

    /// Some viewers read as much as an image needs, and others look for the `EI`.
    #[test]
    fn inline_images_that_end_in_several_places_are_refused() {
        let image = |entries: &str, data: &[u8]| {
            let start = format!("BI /W 8 /H 2 {entries} ID ");
            wrapper(&[start.as_bytes(), data, b" EI Q"].concat()).is_ok()
        };
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        std::io::Write::write_all(&mut encoder, &[7; 16]).expect("the data");
        let flate = encoder.finish().expect("the data");
        let gray = |filter: &str| format!("/BPC 8 /CS /G /F {filter}");
        assert!(image(&gray("/Fl"), &flate));
        assert!(image(&gray("/Fl"), &[&flate[..], b"\n"].concat()));
        assert!(!image(&gray("/Fl"), &flate[..flate.len() - 5]));
        assert!(!image(&gray("/Fl"), &[&flate[..], b"EIx"].concat()));
        let hex: String = flate.iter().map(|byte| format!("{byte:02x} ")).collect();
        assert!(image(&gray("[/AHx /Fl]"), format!("{hex}>").as_bytes()));
        assert!(!image(&gray("[/AHx /Fl]"), b"00 11>"));
        assert!(!image(&gray("/AHx"), b"00 11"));
        assert!(!image(&gray("/AHx"), b"00>11>"));
        assert!(image(&gray("/A85"), b"zzzz~>"));
        // Fewer than the image needs, or more.
        assert!(!image(&gray("/A85"), b"zzz~>"));
        assert!(!image(&gray("/A85"), b"zzzzz~>"));
        assert!(!image(&gray("/A85"), b"abcde"));
        assert!(image(&gray("/RL"), &[241, 7, 128]));
        // The last byte is one of the data.
        assert!(!image(&gray("/RL"), &[1, 7, 128]));
        // Without the code for the end.
        assert!(!image(&gray("/LZW"), &[0x80, 0x0b, 0x60, 0x50]));

        // Two white rows, and then the end of the block.
        let fax = "/IM true /F /CCF /DP << /K -1 /Columns 8 >>";
        assert!(image(fax, &[0b1100_0000, 0x04, 0x00, 0x40]));
        assert!(!image(fax, &[0b0010_0000]));

        assert!(image("/BPC 8 /CS /G", &[7; 16]));
        assert!(!image("/BPC 8 /CS /G", &[7; 14]));
        assert!(!image("/BPC 8 /CS /G", &[7; 17]));
        assert!(!image("/BPC 8 /CS /Named", &[7; 16]));
    }

    /// What is decompressed is counted, and stops at the limit.
    #[test]
    fn inline_images_are_limited() {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        std::io::Write::write_all(&mut encoder, &[0; 100_000]).expect("the data");
        let data = encoder.finish().expect("the data");
        let start = b"BI /W 1000 /H 100 /BPC 8 /CS /G /F /Fl ID ";
        let content = [&start[..], &data, b" EI"].concat();
        let mut left = 200_000;
        assert!(Wrapper::new(content.clone(), &[], None, &mut left).is_ok());
        assert!((90_000..=100_000).contains(&left));
        let result = Wrapper::new(content, &[], None, &mut left);
        assert_eq!(result, Err(PdfError::TooComplex));
    }

    #[test]
    fn streams_are_joined_in_both_ways() {
        let join = |first: &str, second: &str| {
            let gaps = [first.len(), first.len() + 1 + second.len()];
            let content = format!("{first} {second} ").into_bytes();
            Wrapper::new(content, &gaps, None, &mut MAX_CONTENT.clone())
        };
        assert!(join("q 0 g", "Q 1 g").is_ok());
        assert!(join("q 0 g % a", "\n1 g Q").is_ok());
        let refused = Err(PdfError::CannotRewrite);
        assert_eq!(join("q 0 g % a", "1 g\nQ"), refused);
        assert_eq!(join("q 0 g % a", "Q 1 g"), refused);
    }

    /// If there is nothing to take back, some viewers keep the colour space.
    #[test]
    fn colours_of_an_outer_state_are_not_known() {
        for (content, expected) in [
            ("Q 1 sc", true),
            ("0 0 0 rg q Q 1 0 0 sc", true),
            ("0 0 0 rg Q 1 0 0 sc", false),
            ("0 0 0 rg Q 1 sc", false),
            ("0 0 0 rg Q 1 SC 0 g 1 sc", true),
        ] {
            assert_eq!(wrapper(content.as_bytes()).is_ok(), expected, "{content}");
        }
    }

    /// Ghostscript passes over an image that is hidden or too large, and takes its data for
    /// operators.
    #[test]
    fn inline_images_are_drawn_by_all() {
        let table = [
            ("/A BMC I EMC", true),
            ("/OC /A BDC EMC I", true),
            ("/OC /A BDC I EMC", false),
            ("/B BMC /OC /A BDC /C BMC EMC I EMC EMC", false),
            ("/B BMC /OC /A BDC /C BMC EMC EMC I EMC", true),
            ("300 0 0 -300 5000 9999 cm I", true),
            ("0 0 0 0 0 0 cm I", true),
            ("9999 0 0 9999 0 0 cm 9999 0 0 9999 0 0 cm I", false),
            ("q 1 0 0 1 0 999999 cm I Q", false),
            ("q 1 0 0 1 0 999999 cm q Q I Q", false),
            ("q 1 0 0 1 0 999999 cm Q I", true),
            ("1 0 0 1 0 999999 cm Q I", true),
            ("q 1 0 0 1 0 999999 cm q 1 0 0 1 0 -999999 cm I Q Q", true),
        ];
        for (content, expected) in table {
            let content = content.replace('I', "BI /W 1 /H 1 /BPC 8 /CS /G ID a EI");
            assert_eq!(wrapper(content.as_bytes()).is_ok(), expected, "{content}");
        }
    }

    fn number(text: &str) -> syntax::Number {
        syntax::Number::from_bytes(text.as_bytes()).expect("a number")
    }

    #[test]
    fn numbers_are_compared_as_lopdf_writes_them() {
        let table = [
            ("0.1234567891", "0.12345679", true),
            ("-16777217.0", "-16777216.0", true),
            ("0.1", "0.1001", false),
            ("1.5", "-1.5", false),
            // Whole numbers are exact.
            ("16777217", "16777217", true),
            ("16777217", "16777216", false),
        ];
        for (before, after, expected) in table {
            let is_same = is_same_number(number(before), number(after));
            assert_eq!(is_same, expected, "{before}, {after}");
        }
    }

    #[test]
    fn wrapper_counts() {
        let table: [(&str, usize, usize); 10] = [
            ("q Q", 1, 1),
            ("2 0 0 2 0 0 cm", 1, 1),
            ("q q", 1, 3),
            ("Q 2 0 0 2 0 0 cm", 2, 1),
            ("q Q 2 0 0 2 0 0 cm Q", 2, 1),
            ("Q Q q", 3, 2),
            ("(q Q Q) Tj", 1, 1),
            // Names, comments, arrays and the data of an inline image.
            ("/q /Q gs % q Q Q\n[(q) (Q)] TJ", 1, 1),
            ("q BI /W 3 /H 1 /BPC 8 /CS /G ID Q Q EI Q", 1, 1),
            ("", 1, 1),
        ];
        for (content, before, after) in table {
            let expected = Wrapper {
                before,
                after,
                in_text: false,
                marks: 0,
                ends_marks: false,
                has_images: content.contains("BI"),
                in_path: false,
            };
            assert_eq!(wrapper(content.as_bytes()), Ok(expected), "{content}");
        }
    }

    #[test]
    fn open_text_and_marks_are_ended() {
        let table = [
            ("BT ET", false, 0, false),
            ("BT", true, 0, false),
            ("/A BMC /B <</C 1>> BDC EMC", false, 1, false),
            ("/A BMC BT /B BMC", true, 2, false),
            ("EMC /A BMC", false, 1, true),
        ];
        for (content, in_text, marks, ends_marks) in table {
            let expected = Wrapper {
                before: 1,
                after: 1,
                in_text,
                marks,
                ends_marks,
                has_images: false,
                in_path: false,
            };
            assert_eq!(wrapper(content.as_bytes()), Ok(expected), "{content}");
        }
        let wrapper = wrapper(b"q /A BMC BT").expect("the counts");
        assert_eq!(wrapper.start(), "q\n");
        assert_eq!(wrapper.end(), "\nET\nEMC\nQ\nQ\n");
        for (content, in_path) in [("9 9 m f", false), ("0 0 9 9 re", true), ("W", true)] {
            let found = self::wrapper(content.as_bytes()).expect("the counts");
            assert_eq!(found.in_path, in_path, "{content}");
        }
    }

    #[test]
    fn content_that_is_not_read_to_its_end_is_refused() {
        let many_operands = format!("q {} Q", "1 ".repeat(40));
        let contents = ["q (open", "q <41", "q [(a)", "q ) Q", &many_operands];
        for content in contents {
            let result = wrapper(content.as_bytes());
            assert_eq!(result, Err(PdfError::CannotRewrite), "{content}");
        }
    }

    #[test]
    fn too_many_operators_are_refused() {
        let doc = open(common::document(&[page(&"q ".repeat(MAX_ADDED))]));
        let result = stamp_all_pages(doc.data(), "a");
        assert_eq!(result, Err(PdfError::TooComplex));
    }

    #[test]
    fn changed_page_count_is_refused() {
        let doc = open(common::document(&[page(""), page("")]));
        let unchanged = rewrite(&doc, |_| Ok(())).expect("a file");
        let unchanged = Document::open(unchanged).expect("the file must open");
        assert_eq!(unchanged.pages().len(), 2);

        let deleted = rewrite(&doc, |file| {
            file.delete_pages(&[2]);
            Ok(())
        });
        assert_eq!(deleted, Err(PdfError::CannotRewrite));
    }

    #[test]
    fn error_of_the_edit_is_returned() {
        let doc = open(common::document(&[page("")]));
        let result = rewrite(&doc, |_| Err(PdfError::TooComplex));
        assert_eq!(result, Err(PdfError::TooComplex));
    }

    /// Only the first page gets the font here.
    #[test]
    fn other_pages_do_not_get_the_font() {
        // Resources that both pages refer to, that both inherit, and a `/Font`
        // dictionary that both refer to.
        for case in ["shared", "inherited", "shared fonts"] {
            let mut doc = common::document(&[page(""), page("")]);
            let resources = common::page_mut(&mut doc, 1).remove(b"Resources");
            let resources = resources.expect("the resources");
            let tree = common::page_tree(&doc);
            common::page_mut(&mut doc, 2).remove(b"Resources");
            let shared = match case {
                "shared" => Some(resources.clone()),
                "shared fonts" => {
                    let fonts = resources.as_dict().and_then(|dict| dict.get(b"Font"));
                    let fonts = fonts.expect("the fonts").clone();
                    let fonts = doc.add_object(fonts);
                    for number in [1, 2] {
                        let own = dictionary! { "Font" => fonts };
                        common::page_mut(&mut doc, number).set("Resources", own);
                    }
                    None
                }
                _ => {
                    let tree = doc.get_dictionary_mut(tree).expect("the tree");
                    tree.set("Resources", resources.clone());
                    None
                }
            };
            if let Some(shared) = shared {
                let shared = doc.add_object(shared);
                for number in [1, 2] {
                    common::page_mut(&mut doc, number).set("Resources", shared);
                }
            }

            let read = open(doc.clone());
            let pages = doc.get_pages();
            let font = doc.add_object(common::helvetica());
            let mut additions = Additions::default();
            let resources = read.pages()[0].resources();
            let name = additions.add_to_page(&mut doc, pages[&1], resources, "Font", font);
            let name = name.expect("the name");

            let names = |page: u32| -> Vec<Vec<u8>> {
                let place = Place::of_page(&doc, pages[&page]).expect("the resources");
                let fonts = place.dictionary(&doc).expect("the dictionary");
                let fonts = fonts.get_deref(b"Font", &doc).and_then(Object::as_dict);
                let fonts = fonts.expect("the fonts").iter();
                fonts.map(|(name, _)| name.clone()).collect()
            };
            assert_eq!(names(1), [b"F1".to_vec(), name.into_bytes()], "{case}");
            assert_eq!(names(2), [b"F1".to_vec()], "{case}");
        }
    }

    #[test]
    fn stamp_must_be_at_its_place() {
        let check = |content: &str| check_stamp(&open(common::document(&[page(content)])), "ab c");
        let table = [
            ("BT /F1 7 Tf 18 774.974 Td (ab c) Tj ET", true),
            // After the same text elsewhere.
            (
                "BT /F1 7 Tf 72 720 Td (ab c) Tj ET BT /F1 7 Tf 18 774.974 Td (ab c) Tj ET",
                true,
            ),
            ("BT /F1 7 Tf 72 720 Td (ab c) Tj ET", false),
            ("BT /F1 7 Tf 19 774.974 Td (ab c) Tj ET", false),
            ("BT /F1 7 Tf 18 774 Td (ab c) Tj ET", false),
            ("BT /F1 7 Tf 18 774.974 Td (ab d) Tj ET", false),
            ("BT /F1 7 Tf 18 774.974 Td (b c) Tj ET", false),
            // Another size, spacing and direction.
            ("BT /F1 8 Tf 18 774.974 Td (ab c) Tj ET", false),
            ("BT /F1 7 Tf 2 Tc 18 774.974 Td (ab c) Tj ET", false),
            ("BT /F1 7 Tf 0 1 -1 0 18 774.974 Tm (ab c) Tj ET", false),
            ("", false),
        ];
        for (content, expected) in table {
            assert_eq!(check(content).is_ok(), expected, "{content}");
        }
    }

    #[test]
    fn repair_is_noticed() {
        let mut doc = common::document(&[page("")]);
        let lost = doc.add_object(dictionary! { "Lost" => 1 });
        let mut bytes = common::save_classic(doc);
        let healthy = Watched::open(&bytes).expect("the file must open");
        healthy.pdf.objects().into_iter().for_each(drop);
        assert!(!healthy.was_repaired);
        assert_eq!(healthy.check(), Ok(()));

        // A wrong offset is noticed when the object is read, and not before.
        let table = bytes.windows(6).rposition(|window| window == b"\nxref\n");
        let table = table.expect("the table") + 6;
        let first = bytes[table..].iter().position(|byte| *byte == b'\n');
        let entry = table + first.expect("an entry") + 1 + 20 * lost.0 as usize;
        bytes[entry..][..10].copy_from_slice(b"0000000003");
        let damaged = Watched::open(&bytes).expect("the file must open");
        assert_eq!(damaged.check(), Ok(()));
        let found = damaged.pdf.xref().get::<syntax::Object<'_>>(hayro_id(lost));
        assert!(found.is_some());
        assert_eq!(damaged.check(), Err(PdfError::CannotRewrite));

        // Without a table, it is repaired to open it, and never again.
        bytes.truncate(table - 6);
        let repaired = Watched::open(&bytes).expect("the file must open");
        assert!(repaired.was_repaired);
        repaired.pdf.objects().into_iter().for_each(drop);
        assert_eq!(repaired.check(), Ok(()));
    }

    /// A file can't be made for a mark that it doesn't know.
    #[test]
    fn mark_is_different_each_time() {
        let bytes = common::save_classic(common::document(&[page("")]));
        let marks: HashSet<ObjectIdentifier> = (0..20)
            .map(|_| Watched::open(&bytes).expect("the file must open").mark)
            .collect();
        assert_eq!(marks.len(), 20);
    }
}
