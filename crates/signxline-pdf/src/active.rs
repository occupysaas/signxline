//! What in a file can act, by the shape of its dictionaries. lopdf's objects are looked
//! at to take it out, and hayro's to check the written file. So both go through the same
//! rules, and a difference between the two readers is noticed.
//!
//! Where a viewer looks for actions, `flatten.rs` keeps only the entries that it knows.
//! These rules are for all other places, which nothing should look at.

use std::cell::Cell;

use hayro_syntax::object::{self as syntax, Array, Dict, MaybeRef, Name};
use lopdf::{Dictionary, Object};

use crate::PdfError;

/// How much may be read through references while one file is looked at, in bytes or what
/// comes near them. Many objects can share a long list, and each of them asks for it.
const MAX_WORK: usize = 64 * 1024 * 1024;
/// What an entry of lopdf's lists and dictionaries counts for.
pub(crate) const ENTRY: usize = 16;

/// What is left of `MAX_WORK`. When nothing is, all answers come at once and are wrong, so
/// `check` must be asked before anything is made of them.
pub(crate) struct Work(Cell<usize>);

impl Work {
    pub(crate) fn new() -> Self {
        Work(Cell::new(MAX_WORK))
    }

    /// Whether there was enough left.
    pub(crate) fn spend(&self, amount: usize) -> bool {
        self.0.set(self.0.get().saturating_sub(amount));
        self.0.get() > 0
    }

    pub(crate) fn check(&self) -> Result<(), PdfError> {
        if self.0.get() == 0 {
            return Err(PdfError::TooComplex);
        }
        Ok(())
    }
}

/// A dictionary in one of the two readers. All entries are looked up through references.
pub(crate) trait Look: Sized {
    fn has(&self, key: &str) -> bool;
    /// Whether there is a dictionary, or a reference to anything.
    fn leads_on(&self, key: &str) -> bool;
    fn name(&self, key: &str) -> Option<Vec<u8>>;
    fn text(&self, key: &str, work: &Work) -> Option<Vec<u8>>;
    fn dict(&self, key: &str, work: &Work) -> Option<Self>;
    fn is_stream(&self, key: &str, work: &Work) -> bool;
    /// The dictionaries in a list, or the one that is there without a list.
    fn dicts(&self, key: &str, work: &Work) -> Vec<Self>;
    /// Whether it is a name or a list, as a colour space is. Something else can be called
    /// like one.
    fn is_color_space(&self, key: &str, work: &Work) -> bool;
    /// The dictionaries among the values.
    fn values(&self, work: &Work) -> Vec<Self>;
    /// Whether a value is a stream.
    fn has_stream(&self, work: &Work) -> bool;
}

/// A dictionary of lopdf, with the file that its references lead into.
#[derive(Clone, Copy)]
pub(crate) struct Seen<'a> {
    pub(crate) file: &'a lopdf::Document,
    pub(crate) dict: &'a Dictionary,
}

impl<'a> Seen<'a> {
    fn get(&self, key: &str) -> Option<&'a Object> {
        self.dict.get_deref(key.as_bytes(), self.file).ok()
    }

    fn at(&self, object: &'a Object) -> Option<Self> {
        let (_, object) = self.file.dereference(object).ok()?;
        let dict = object.as_dict().ok()?;
        Some(Seen { dict, ..*self })
    }
}

impl Look for Seen<'_> {
    fn has(&self, key: &str) -> bool {
        self.dict.has(key.as_bytes())
    }

    fn leads_on(&self, key: &str) -> bool {
        let value = self.dict.get(key.as_bytes());
        matches!(value, Ok(Object::Reference(_) | Object::Dictionary(_)))
    }

    fn name(&self, key: &str) -> Option<Vec<u8>> {
        Some(self.get(key)?.as_name().ok()?.to_vec())
    }

    fn text(&self, key: &str, work: &Work) -> Option<Vec<u8>> {
        match self.get(key)? {
            Object::String(text, _) if work.spend(text.len()) => Some(text.clone()),
            _ => None,
        }
    }

    fn dict(&self, key: &str, work: &Work) -> Option<Self> {
        self.at(self.get(key)?).filter(|_| work.spend(ENTRY))
    }

    fn is_stream(&self, key: &str, work: &Work) -> bool {
        work.spend(ENTRY) && matches!(self.get(key), Some(Object::Stream(_)))
    }

    fn is_color_space(&self, key: &str, work: &Work) -> bool {
        work.spend(ENTRY) && matches!(self.get(key), Some(Object::Name(_) | Object::Array(_)))
    }

    fn dicts(&self, key: &str, work: &Work) -> Vec<Self> {
        match self.get(key) {
            Some(Object::Array(items)) if work.spend(items.len().saturating_mul(ENTRY)) => {
                items.iter().filter_map(|item| self.at(item)).collect()
            }
            Some(object) => self.at(object).into_iter().collect(),
            None => Vec::new(),
        }
    }

    fn values(&self, work: &Work) -> Vec<Self> {
        if !work.spend(self.dict.len().saturating_mul(ENTRY)) {
            return Vec::new();
        }
        let values = self.dict.iter().map(|(_, value)| value);
        values.filter_map(|value| self.at(value)).collect()
    }

    fn has_stream(&self, work: &Work) -> bool {
        let is_stream = |value: &Object| {
            let value = self.file.dereference(value);
            matches!(value, Ok((_, Object::Stream(_))))
        };
        work.spend(self.dict.len().saturating_mul(ENTRY))
            && self.dict.iter().any(|(_, value)| is_stream(value))
    }
}

/// hayro reads an object anew each time, so what counts is how long it is.
fn read<'a>(dict: &Dict<'a>, key: &[u8], work: &Work) -> Option<syntax::Object<'a>> {
    let object = dict.get::<syntax::Object<'a>>(key)?;
    work.spend(length(&object)).then_some(object)
}

pub(crate) fn length(object: &syntax::Object<'_>) -> usize {
    let length = match object {
        syntax::Object::Dict(dict) => dict.data().len(),
        syntax::Object::Stream(stream) => stream.dict().data().len(),
        syntax::Object::Array(items) => items.data().len(),
        syntax::Object::String(text) => text.as_bytes().len(),
        _ => 0,
    };
    length + ENTRY
}

impl Look for Dict<'_> {
    fn has(&self, key: &str) -> bool {
        self.contains_key(key)
    }

    fn leads_on(&self, key: &str) -> bool {
        let value = self.get_raw::<syntax::Object<'_>>(key);
        matches!(
            value,
            Some(MaybeRef::Ref(_) | MaybeRef::NotRef(syntax::Object::Dict(_)))
        )
    }

    fn name(&self, key: &str) -> Option<Vec<u8>> {
        Some(self.get::<Name<'_>>(key)?.to_vec())
    }

    fn text(&self, key: &str, work: &Work) -> Option<Vec<u8>> {
        match read(self, key.as_bytes(), work)? {
            syntax::Object::String(text) => Some(text.as_bytes().to_vec()),
            _ => None,
        }
    }

    fn dict(&self, key: &str, work: &Work) -> Option<Self> {
        match read(self, key.as_bytes(), work)? {
            syntax::Object::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    fn is_color_space(&self, key: &str, work: &Work) -> bool {
        let value = read(self, key.as_bytes(), work);
        matches!(
            value,
            Some(syntax::Object::Name(_) | syntax::Object::Array(_))
        )
    }

    fn is_stream(&self, key: &str, work: &Work) -> bool {
        let value = read(self, key.as_bytes(), work);
        matches!(value, Some(syntax::Object::Stream(_)))
    }

    fn dicts(&self, key: &str, work: &Work) -> Vec<Self> {
        match read(self, key.as_bytes(), work) {
            Some(syntax::Object::Array(items)) => only_dicts(&items, work),
            Some(syntax::Object::Dict(dict)) => vec![dict],
            _ => Vec::new(),
        }
    }

    fn values(&self, work: &Work) -> Vec<Self> {
        let values = self.keys().map_while(|key| {
            let value = read(self, &key, work);
            work.spend(ENTRY).then_some(value)
        });
        let values = values.flatten();
        values.filter_map(syntax::Object::into_dict).collect()
    }

    fn has_stream(&self, work: &Work) -> bool {
        let is_stream =
            |key: Name<'_>| matches!(read(self, &key, work), Some(syntax::Object::Stream(_)));
        self.keys().take_while(|_| work.spend(ENTRY)).any(is_stream)
    }
}

fn only_dicts<'a>(items: &Array<'a>, work: &Work) -> Vec<Dict<'a>> {
    let items = items.iter::<syntax::Object<'a>>();
    items
        .take_while(|item| work.spend(length(item)))
        .filter_map(syntax::Object::into_dict)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Does nothing.
    Inert,
    /// An action that leads to a web address or to a place in the document.
    Link,
    /// An annotation, which only the list of a page may have.
    Annotation,
    /// An embedded file with its name.
    File,
    /// Anything else that acts, or a part of it.
    Active,
}

impl Kind {
    /// Whether it may not be in a written file, wherever it is.
    pub(crate) fn is_removed(self) -> bool {
        matches!(self, Kind::Annotation | Kind::File | Kind::Active)
    }
}

/// The entries of an action that is a link.
pub(crate) const LINK_ACTION: &[&str] = &["Type", "S", "URI", "IsMap", "D", "SD"];

/// All kinds of actions but `/URI` and `/GoTo`.
const ACTIONS: &[&[u8]] = &[
    b"JavaScript",
    b"Launch",
    b"SubmitForm",
    b"ResetForm",
    b"ImportData",
    b"GoToR",
    b"GoToE",
    b"GoToDp",
    b"Thread",
    b"Sound",
    b"Movie",
    b"Hide",
    b"Named",
    b"NOP",
    b"SetState",
    b"SetOCGState",
    b"Rendition",
    b"Trans",
    b"GoTo3DView",
    b"RichMediaExecute",
];

/// Parts of what plays or is computed.
const ACTIVE_TYPES: &[&[u8]] = &[
    b"Rendition",
    b"MediaClip",
    b"RichMediaContent",
    b"NavNode",
    b"Collection",
];

const FILE_KEYS: [&str; 5] = ["F", "UF", "DOS", "Mac", "Unix"];

/// What says that something is an action and not an element of the structure. Elements have
/// none of these entries, and some that actions have too.
const ACTION_ENTRIES: [&str; 26] = [
    "JS",
    "F",
    "Win",
    "Mac",
    "Unix",
    "Fields",
    "Flags",
    "D",
    "SD",
    "Dp",
    "B",
    "Sound",
    "Annotation",
    "Operation",
    "H",
    "N",
    "State",
    "AN",
    "OP",
    "Trans",
    "TA",
    "V",
    "TI",
    "CMD",
    "URI",
    "Next",
];

/// Tells what acts in one file. It reads only so much, see `Work`.
pub(crate) struct Rules {
    has_web_base: bool,
    work: Work,
}

impl Rules {
    pub(crate) fn new(catalog: Option<&impl Look>) -> Self {
        let work = Work::new();
        let base = catalog.and_then(|catalog| catalog.dict("URI", &work)?.text("Base", &work));
        Rules {
            has_web_base: base.is_some_and(|base| is_web_base(&base)),
            work,
        }
    }

    /// Whether the document says that its links are relative to an address of the web.
    /// Without one, they are relative to where the document is.
    pub(crate) fn has_web_base(&self) -> bool {
        self.has_web_base
    }

    /// An error if the answers can't be trusted.
    pub(crate) fn check(&self) -> Result<(), PdfError> {
        self.work.check()
    }

    pub(crate) fn kind_of(&self, dict: &impl Look) -> Kind {
        let kind = dict.name("Type");
        let kind = kind.as_deref();
        if kind == Some(b"Annot") || (dict.has("Rect") && dict.name("Subtype").is_some()) {
            return Kind::Annotation;
        }
        if self.has_file(dict) || (kind == Some(b"Filespec") && dict.has("EF")) {
            return Kind::File;
        }
        let is_field = |kind: Vec<u8>| matches!(&*kind, b"Tx" | b"Btn" | b"Ch" | b"Sig");
        if kind.is_some_and(|kind| ACTIVE_TYPES.contains(&kind))
            || dict.name("FT").is_some_and(is_field)
        {
            return Kind::Active;
        }
        let Some(action) = dict.name("S") else {
            return if kind == Some(b"Action") {
                Kind::Active
            } else {
                Kind::Inert
            };
        };
        // The element of a structure tree can have any name there.
        let is_like_an_element = kind == Some(b"StructElem")
            || (kind.is_none() && dict.leads_on("P") && (dict.has("K") || dict.has("Pg")));
        if is_like_an_element && !ACTION_ENTRIES.iter().any(|key| dict.has(key)) {
            return Kind::Inert;
        }
        match &*action {
            b"GoTo" => Kind::Link,
            b"URI" if self.is_web_link(dict) => Kind::Link,
            b"URI" => Kind::Active,
            other if kind == Some(b"Action") || ACTIONS.contains(&other) => Kind::Active,
            _ => Kind::Inert,
        }
    }

    fn is_web_link(&self, action: &impl Look) -> bool {
        let address = action.text("URI", &self.work);
        address.is_some_and(|address| is_web_address(&address, self.has_web_base))
    }

    /// Whether the action of a link or of an item of the outline is one that stays.
    pub(crate) fn has_link(&self, holder: &impl Look) -> bool {
        let action = holder.dict("A", &self.work);
        action.is_some_and(|action| self.kind_of(&action) == Kind::Link)
    }

    /// Whether it names an embedded file. Resources can be called `/EF` too, so under other
    /// keys than the known ones, there must be more that says so.
    fn has_file(&self, dict: &impl Look) -> bool {
        let Some(files) = dict.dict("EF", &self.work) else {
            return false;
        };
        let is_known = |key: &&str| files.is_stream(key, &self.work);
        FILE_KEYS.iter().any(is_known)
            || (is_file_name(dict, &self.work) && files.has_stream(&self.work))
    }

    /// Whether an entry is taken out of any dictionary: the actions that a viewer does on
    /// its own, files that belong to a part of the document, PostScript for printers, and
    /// other colours for those of the device.
    /// Resources can have these names too, so it depends on the value.
    pub(crate) fn is_removed_entry(&self, dict: &impl Look, key: &[u8]) -> bool {
        let work = &self.work;
        let is_action = |dict: &_| matches!(self.kind_of(dict), Kind::Link | Kind::Active);
        let is_form = || dict.name("Subtype").as_deref() == Some(b"Form");
        match key {
            b"AA" => dict.dict("AA", work).is_some_and(|actions| {
                is_action(&actions) || actions.values(work).iter().any(is_action)
            }),
            b"PA" => dict.dict("PA", work).as_ref().is_some_and(is_action),
            b"AF" => dict.dicts("AF", work).iter().any(|file| {
                self.kind_of(file) == Kind::File
                    || file.name("Type").as_deref() == Some(b"Filespec")
            }),
            b"PS" => is_form() && dict.is_stream("PS", work),
            // The colours of the device mean something else then, but not in hayro. So a page
            // image could show what nobody else sees.
            b"DefaultGray" | b"DefaultRGB" | b"DefaultCMYK" => {
                let key = std::str::from_utf8(key).unwrap_or_default();
                dict.is_color_space(key, work)
            }
            b"Subtype2" => is_form() && dict.name("Subtype2").as_deref() == Some(b"PS"),
            _ => false,
        }
    }
}

/// Whether a dictionary with `/EF` is the name of a file.
pub(crate) fn is_file_name(dict: &impl Look, work: &Work) -> bool {
    matches!(dict.name("Type").as_deref(), Some(b"Filespec" | b"F"))
        || dict.text("F", work).is_some()
        || dict.text("UF", work).is_some()
}

/// Whether the dictionary of a stream says that it acts. An image or a form of a page is
/// drawn, whatever else it says that it is.
pub(crate) fn is_active_stream(dict: &impl Look) -> bool {
    let (kind, subtype) = (dict.name("Type"), dict.name("Subtype"));
    let is_drawn = matches!(subtype.as_deref(), Some(b"Image" | b"Form"));
    let is_active = matches!(kind.as_deref(), Some(b"EmbeddedFile" | b"Sound" | b"3D"))
        || matches!(subtype.as_deref(), Some(b"U3D" | b"PRC" | b"PS"));
    is_active && !is_drawn
}

/// The scheme of an address, in lower case. `None` if the address is relative. Viewers
/// ignore white space and control characters in it.
pub(crate) fn scheme(address: &[u8]) -> Option<Vec<u8>> {
    let visible = address.iter().filter(|byte| **byte > b' ');
    let mut start: Vec<u8> = visible
        .take_while(|byte| !matches!(byte, b'/' | b'?' | b'#'))
        .map(u8::to_ascii_lowercase)
        .collect();
    let end = start.iter().position(|byte| *byte == b':')?;
    start.truncate(end);
    Some(start)
}

/// Whether a link may lead there: to an address of the web or of mail, or to one that is
/// relative to an address of the web. Programs on Windows take one with a backslash for a
/// file on a server.
fn is_web_address(address: &[u8], has_web_base: bool) -> bool {
    if address.starts_with(b"\xFE\xFF") || address.starts_with(b"\xFF\xFE") {
        return false;
    }
    match scheme(address) {
        Some(scheme) => matches!(&*scheme, b"http" | b"https" | b"mailto"),
        None => has_web_base && !address.contains(&b'\\'),
    }
}

fn is_web_base(base: &[u8]) -> bool {
    matches!(scheme(base).as_deref(), Some(b"http" | b"https")) && !base.contains(&b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_addresses() {
        // The address, and whether it is one without a base and with one.
        let table = [
            ("https://example.com/a:b", true, true),
            ("HTTP://example.com", true, true),
            (" mailto:ada@example.com", true, true),
            ("page.html?a=b:c", false, true),
            ("/a:b", false, true),
            ("#a:b", false, true),
            ("", false, true),
            ("..\\a.exe", false, false),
            ("\\\\server\\share\\a.exe", false, false),
            ("tel:+1", false, false),
            ("ftp://example.com", false, false),
            ("javascript:alert(1)", false, false),
            (" java\n\tscript\0:alert(1)", false, false),
            ("file:///etc/passwd", false, false),
            ("data:text/html,a", false, false),
            ("C:\\a.exe", false, false),
            (":a", false, false),
            ("\u{a0}javascript:a", false, false),
        ];
        for (address, alone, with_base) in table {
            let bytes = address.as_bytes();
            assert_eq!(is_web_address(bytes, false), alone, "{address}");
            assert_eq!(is_web_address(bytes, true), with_base, "{address}");
        }
        assert!(!is_web_address(b"\xFE\xFF\0h\0t\0t\0p", true));
    }
}
