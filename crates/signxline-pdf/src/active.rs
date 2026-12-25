//! What in a file can act, by the shape of its dictionaries. lopdf's objects are looked
//! at to take it out, and hayro's to check the written file. So both go through the same
//! rules, and a difference between the two readers is noticed.
//!
//! Where a viewer looks for actions, `flatten.rs` keeps only the entries that it knows.
//! These rules are for all other places, which nothing should look at.

use hayro_syntax::object::{self as syntax, Array, Dict, Name};
use lopdf::{Dictionary, Object};

/// A dictionary in one of the two readers. All entries are looked up through references.
pub(crate) trait Look: Sized {
    fn has(&self, key: &str) -> bool;
    fn name(&self, key: &str) -> Option<Vec<u8>>;
    fn text(&self, key: &str) -> Option<Vec<u8>>;
    fn dict(&self, key: &str) -> Option<Self>;
    fn is_stream(&self, key: &str) -> bool;
    /// The dictionaries in a list, or the one that is there without a list.
    fn dicts(&self, key: &str) -> Vec<Self>;
    /// The dictionaries among the values.
    fn values(&self) -> Vec<Self>;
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

    fn name(&self, key: &str) -> Option<Vec<u8>> {
        Some(self.get(key)?.as_name().ok()?.to_vec())
    }

    fn text(&self, key: &str) -> Option<Vec<u8>> {
        match self.get(key)? {
            Object::String(text, _) => Some(text.clone()),
            _ => None,
        }
    }

    fn dict(&self, key: &str) -> Option<Self> {
        self.at(self.get(key)?)
    }

    fn is_stream(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Object::Stream(_)))
    }

    fn dicts(&self, key: &str) -> Vec<Self> {
        match self.get(key) {
            Some(Object::Array(items)) => items.iter().filter_map(|item| self.at(item)).collect(),
            Some(object) => self.at(object).into_iter().collect(),
            None => Vec::new(),
        }
    }

    fn values(&self) -> Vec<Self> {
        let values = self.dict.iter().map(|(_, value)| value);
        values.filter_map(|value| self.at(value)).collect()
    }
}

impl Look for Dict<'_> {
    fn has(&self, key: &str) -> bool {
        self.contains_key(key)
    }

    fn name(&self, key: &str) -> Option<Vec<u8>> {
        Some(self.get::<Name<'_>>(key)?.to_vec())
    }

    fn text(&self, key: &str) -> Option<Vec<u8>> {
        Some(self.get::<syntax::String<'_>>(key)?.as_bytes().to_vec())
    }

    fn dict(&self, key: &str) -> Option<Self> {
        match self.get::<syntax::Object<'_>>(key)? {
            syntax::Object::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    fn is_stream(&self, key: &str) -> bool {
        let value = self.get::<syntax::Object<'_>>(key);
        matches!(value, Some(syntax::Object::Stream(_)))
    }

    fn dicts(&self, key: &str) -> Vec<Self> {
        match self.get::<syntax::Object<'_>>(key) {
            Some(syntax::Object::Array(items)) => only_dicts(&items),
            Some(syntax::Object::Dict(dict)) => vec![dict],
            _ => Vec::new(),
        }
    }

    fn values(&self) -> Vec<Self> {
        let keys = self.keys();
        let values = keys.filter_map(|key| self.get::<syntax::Object<'_>>(&*key));
        values.filter_map(syntax::Object::into_dict).collect()
    }
}

fn only_dicts<'a>(items: &Array<'a>) -> Vec<Dict<'a>> {
    let items = items.iter::<syntax::Object<'a>>();
    items.filter_map(syntax::Object::into_dict).collect()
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

pub(crate) fn kind_of(dict: &impl Look) -> Kind {
    let kind = dict.name("Type");
    let kind = kind.as_deref();
    if kind == Some(b"Annot") || (dict.has("Rect") && dict.name("Subtype").is_some()) {
        return Kind::Annotation;
    }
    if has_file(dict) || (kind == Some(b"Filespec") && dict.has("EF")) {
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
    let is_element = kind == Some(b"StructElem")
        || (kind.is_none() && dict.has("P") && (dict.has("K") || dict.has("Pg")));
    if is_element {
        return Kind::Inert;
    }
    match &*action {
        b"GoTo" => Kind::Link,
        b"URI"
            if dict
                .text("URI")
                .is_some_and(|address| is_web_address(&address)) =>
        {
            Kind::Link
        }
        b"URI" => Kind::Active,
        other if kind == Some(b"Action") || ACTIONS.contains(&other) => Kind::Active,
        _ => Kind::Inert,
    }
}

/// The same for the dictionary of a stream. An image or a form of a page is drawn,
/// whatever else it says that it is.
pub(crate) fn is_active_stream(dict: &impl Look) -> bool {
    let (kind, subtype) = (dict.name("Type"), dict.name("Subtype"));
    let is_drawn = matches!(subtype.as_deref(), Some(b"Image" | b"Form"));
    let is_active = matches!(kind.as_deref(), Some(b"EmbeddedFile" | b"Sound" | b"3D"))
        || matches!(subtype.as_deref(), Some(b"U3D" | b"PRC"));
    is_active && !is_drawn
}

fn has_file(dict: &impl Look) -> bool {
    let files = dict.dict("EF");
    files.is_some_and(|files| FILE_KEYS.iter().any(|key| files.is_stream(key)))
}

/// Whether an entry is taken out of any dictionary: the actions that a viewer does on its
/// own, and files that belong to a part of the document. Resources can have these names
/// too, so it depends on the value.
pub(crate) fn is_removed_entry(dict: &impl Look, key: &[u8]) -> bool {
    let is_action = |dict: &_| matches!(kind_of(dict), Kind::Link | Kind::Active);
    match key {
        b"AA" => dict
            .dict("AA")
            .is_some_and(|actions| is_action(&actions) || actions.values().iter().any(is_action)),
        b"PA" => dict.dict("PA").as_ref().is_some_and(is_action),
        b"AF" => dict.dicts("AF").iter().any(|file| {
            kind_of(file) == Kind::File || file.name("Type").as_deref() == Some(b"Filespec")
        }),
        _ => false,
    }
}

/// Whether a link may lead there: to an address of the web, of mail or of a telephone, or
/// to one that is relative to the document's base address. Viewers ignore white space and
/// control characters in it.
pub(crate) fn is_web_address(address: &[u8]) -> bool {
    const SCHEMES: [&[u8]; 5] = [b"http", b"https", b"mailto", b"tel", b"ftp"];
    let visible = address.iter().filter(|byte| **byte > b' ');
    let start: Vec<u8> = visible
        .take_while(|byte| !matches!(byte, b'/' | b'?' | b'#'))
        .map(u8::to_ascii_lowercase)
        .collect();
    let is_text = !address.starts_with(b"\xFE\xFF") && !address.starts_with(b"\xFF\xFE");
    let scheme = start.iter().position(|byte| *byte == b':');
    is_text && scheme.is_none_or(|end| SCHEMES.contains(&&start[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_addresses() {
        let good = [
            "https://example.com/a:b",
            "HTTP://example.com",
            "mailto:ada@example.com",
            "tel:+1",
            "page.html?a=b:c",
            "/a:b",
            "#a:b",
            "",
        ];
        for address in good {
            assert!(is_web_address(address.as_bytes()), "{address}");
        }
        let bad = [
            "javascript:alert(1)",
            " java\n\tscript\0:alert(1)",
            "file:///etc/passwd",
            "data:text/html,a",
            "C:\\a.exe",
            ":a",
            "\u{a0}javascript:a",
        ];
        for address in bad {
            assert!(!is_web_address(address.as_bytes()), "{address}");
        }
        assert!(!is_web_address(b"\xFE\xFF\0h\0t\0t\0p"));
    }
}
