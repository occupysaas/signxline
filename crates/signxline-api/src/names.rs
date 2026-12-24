//! Field names in any case (D-0180).
//!
//! A request may spell a field name of the contract in any case. [`canonical`]
//! puts the contract's spelling in place of each before anything reads the
//! body, so that the check of the refused fields ([`crate::fields`]) and the
//! typed parser see the same names: both go through
//! [`parse_json`](crate::json::parse_json), which calls it once.
//!
//! - A name is matched only where the contract has it. The body's
//!   [`ContractType`] says which names it has and what each field holds
//!   ([`crate::contract_names`], generated from the contract), and so on down.
//! - Everything else is copied as it is: values, names the contract doesn't
//!   have, and all below a field that holds no type of the contract, such as a
//!   map whose keys the caller chooses.
//! - The same name twice in one object is refused, before a reader could keep
//!   one of the two and drop the other. In an object of the contract, names
//!   that differ in case only are the same. Elsewhere only equal ones are:
//!   there the caller chose them, and no reader takes one for the other.
//!
//! This is one pass over the text and not a serde visitor. A visitor gets
//! values, not their text, so it would write a number like `1.50` back in
//! another form. It also couldn't skip a deeply nested field that nobody
//! reads, which serde does. The pass checks no syntax. It changes nothing but
//! names, each into another name, so what is no JSON stays no JSON, and the
//! parser that runs after it refuses it.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashSet;

use serde::de::DeserializeOwned;

pub use crate::contract_names::{ContractType, Shape};

/// A type that a JSON request body is read into: a request type, or a probe
/// of [`crate::fields`]. All types that read the body of one operation name
/// the same [`ContractType`], that of the operation's body in the contract.
pub trait RequestBody: DeserializeOwned {
    const CONTRACT: ContractType;
}

/// An object has the same name twice.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Double<'a> {
    /// The text up to and with the second of them. It is no complete JSON, so
    /// a parser finds an error in it: the one it would have found first in
    /// the whole text.
    pub(crate) read: Cow<'a, [u8]>,
}

/// `bytes` with every known field name in the contract's spelling; borrowed
/// when they all are already. `body` is the type of the outermost object.
pub(crate) fn canonical(bytes: &[u8], body: ContractType) -> Result<Cow<'_, [u8]>, Double<'_>> {
    let mut out = Rewrite::new(bytes);
    let mut seen = Seen::default();
    let mut open: Vec<Open> = Vec::new();
    // What the next value holds, and whether a string would be a name.
    let mut shape = Shape::Object(body);
    let mut name_next = false;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' => {
                let Some(end) = string_end(bytes, at) else {
                    break;
                };
                if name_next {
                    name_next = false;
                    let object = match open.last() {
                        Some(&Open::Object(object)) => object,
                        _ => None,
                    };
                    let name = decode(&bytes[at..end]);
                    let known = name.as_deref().and_then(|name| field(object?, name));
                    shape = known.map_or(Shape::Value, |(_, shape)| shape);
                    let name = match (known, name) {
                        (Some((name, _)), _) => {
                            out.name(at..end, name);
                            Some(Cow::Borrowed(name))
                        }
                        (None, Some(name)) if object.is_some() => Some(lowercase(name)),
                        // No text, such as half of a surrogate pair. A reader
                        // of this name refuses it, so it can't have two.
                        (None, name) => name,
                    };
                    if name.is_some_and(|name| !seen.insert(name)) {
                        return Err(Double {
                            read: out.finish(end),
                        });
                    }
                }
                at = end;
                continue;
            }
            b'{' => {
                open.push(Open::Object(match shape {
                    Shape::Object(object) => Some(object),
                    _ => None,
                }));
                seen.open();
                name_next = true;
            }
            b'[' => {
                let items = match shape {
                    Shape::List(items) => Some(items),
                    _ => None,
                };
                open.push(Open::List(items));
                shape = items.map_or(Shape::Value, Shape::Object);
            }
            b'}' | b']' => {
                if let Some(Open::Object(_)) = open.pop() {
                    seen.close();
                }
                name_next = false;
            }
            b',' => match open.last() {
                Some(Open::Object(_)) => name_next = true,
                Some(Open::List(items)) => shape = items.map_or(Shape::Value, Shape::Object),
                None => break,
            },
            _ => {}
        }
        at += 1;
    }
    Ok(out.finish(bytes.len()))
}

/// An object or a list the pass is inside of, and its type in the contract:
/// for a list, that of its items. As small as can be, because a body can have
/// as many levels as bytes.
#[derive(Clone, Copy)]
enum Open {
    Object(Option<ContractType>),
    List(Option<ContractType>),
}

/// The end of the string that starts at `start`, after its closing quote;
/// none if it isn't closed.
fn string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut at = start + 1;
    loop {
        at += memchr::memchr2(b'"', b'\\', bytes.get(at..)?)?;
        if bytes[at] == b'"' {
            return Some(at + 1);
        }
        // The backslash and what it escapes.
        at += 2;
    }
}

/// The text of a JSON string, given with its quotes.
fn decode(string: &[u8]) -> Option<Cow<'_, str>> {
    if string.contains(&b'\\') {
        return serde_json::from_slice(string).ok().map(Cow::Owned);
    }
    let text = std::str::from_utf8(&string[1..string.len() - 1]).ok()?;
    Some(Cow::Borrowed(text))
}

/// The field of `object` with this name in any case.
fn field(object: ContractType, name: &str) -> Option<(&'static str, Shape)> {
    let fields = object.fields();
    let found = fields.binary_search_by(|(field, _)| cmp_in_any_case(field, name));
    found.ok().map(|i| fields[i])
}

fn cmp_in_any_case(a: &str, b: &str) -> Ordering {
    let lower = |b: u8| b.to_ascii_lowercase();
    a.bytes().map(lower).cmp(b.bytes().map(lower))
}

fn lowercase(name: Cow<'_, str>) -> Cow<'_, str> {
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(name.to_ascii_lowercase())
    } else {
        name
    }
}

/// The text written so far. It is copied from the first changed name on.
struct Rewrite<'a> {
    bytes: &'a [u8],
    out: Vec<u8>,
    /// How much of `bytes` is in `out`.
    copied: usize,
}

impl<'a> Rewrite<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Rewrite {
            bytes,
            out: Vec::new(),
            copied: 0,
        }
    }

    /// The string at `place` becomes `name`, a name of the contract, which
    /// has nothing to escape.
    fn name(&mut self, place: std::ops::Range<usize>, name: &str) {
        if self.bytes[place.start + 1..place.end - 1] == *name.as_bytes() {
            return;
        }
        if self.out.is_empty() {
            // Only an escaped name gets shorter, and none gets longer.
            self.out.reserve_exact(self.bytes.len());
        }
        self.out
            .extend_from_slice(&self.bytes[self.copied..place.start]);
        self.out.push(b'"');
        self.out.extend_from_slice(name.as_bytes());
        self.out.push(b'"');
        self.copied = place.end;
    }

    /// The text up to `end`.
    fn finish(mut self, end: usize) -> Cow<'a, [u8]> {
        if self.copied == 0 {
            return Cow::Borrowed(&self.bytes[..end]);
        }
        self.out.extend_from_slice(&self.bytes[self.copied..end]);
        Cow::Owned(self.out)
    }
}

/// The names each open object has so far.
#[derive(Default)]
struct Seen<'a> {
    /// The names of all open objects, the innermost last, each with where its
    /// own start. So a small object, as nearly all are, allocates nothing.
    names: Vec<Cow<'a, str>>,
    starts: Vec<usize>,
    /// The names of objects with more than [`Seen::SMALL`], with how many
    /// objects were open: comparing each name with all others would take too
    /// long there.
    large: Vec<(usize, HashSet<Cow<'a, str>>)>,
}

impl<'a> Seen<'a> {
    const SMALL: usize = 16;

    fn open(&mut self) {
        self.starts.push(self.names.len());
    }

    fn close(&mut self) {
        if self.large.last().is_some_and(|l| l.0 == self.starts.len()) {
            self.large.pop();
        }
        if let Some(start) = self.starts.pop() {
            self.names.truncate(start);
        }
    }

    /// Adds a name to the innermost object. False if it has it already.
    fn insert(&mut self, name: Cow<'a, str>) -> bool {
        let level = self.starts.len();
        if let Some((at, names)) = self.large.last_mut()
            && *at == level
        {
            return names.insert(name);
        }
        let start = self.starts.last().copied().unwrap_or_default();
        if self.names[start..].contains(&name) {
            return false;
        }
        self.names.push(name);
        if self.names.len() - start > Self::SMALL {
            self.large
                .push((level, self.names.drain(start..).collect()));
        }
        true
    }
}

/// What the fuzz target `json` checks: `canonical` twice gives the same as
/// once, and what is JSON stays JSON, and nothing else becomes it.
#[cfg(fuzzing)]
pub fn fuzz(bytes: &[u8], body: ContractType) {
    let is_json = |text: &[u8]| serde_json::from_slice::<serde::de::IgnoredAny>(text).is_ok();
    match canonical(bytes, body) {
        Ok(once) => {
            assert_eq!(is_json(bytes), is_json(&once));
            let twice = canonical(&once, body);
            assert!(twice.is_ok_and(|twice| twice == once));
        }
        Err(Double { read }) => assert!(!is_json(&read)),
    }
}

/// Reads a request type or a probe as serde would, but from its body's
/// [`ContractType`] in place of a text, to compare the names of the two.
#[cfg(test)]
pub(crate) mod walk {
    use std::cell::RefCell;

    use serde::de::value::{Error, MapDeserializer, SeqDeserializer};
    use serde::de::{Deserializer, IntoDeserializer, Visitor};
    use serde::forward_to_deserialize_any;

    use super::{RequestBody, Shape};

    /// The fields `T` reads that the contract doesn't have there, as
    /// `Type.field`: a request must spell them exactly. There are a few where
    /// one Rust type reads several types of the contract, and none else should
    /// be: a slip in a name shows here.
    pub(crate) fn unknown<T: RequestBody>() -> Vec<String> {
        let unknown = RefCell::default();
        if let Err(e) = T::deserialize(Walk(Shape::Object(T::CONTRACT), &unknown)) {
            panic!("{}: {e}", std::any::type_name::<T>());
        }
        unknown.into_inner()
    }

    /// A value of this shape. A plain one is the text `true`, which every
    /// field that isn't a list or an object takes.
    #[derive(Clone, Copy)]
    struct Walk<'a>(Shape, &'a RefCell<Vec<String>>);

    impl IntoDeserializer<'_, Error> for Walk<'_> {
        type Deserializer = Self;

        fn into_deserializer(self) -> Self {
            self
        }
    }

    impl<'de> Deserializer<'de> for Walk<'_> {
        type Error = Error;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.visit_str("true")
        }

        fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.visit_some(self)
        }

        fn deserialize_newtype_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            visitor: V,
        ) -> Result<V::Value, Error> {
            visitor.visit_newtype_struct(self)
        }

        fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            let item = match self.0 {
                Shape::List(items) => Walk(Shape::Object(items), self.1),
                Shape::Value => self,
                Shape::Object(object) => panic!("{object:?} is read as a list"),
            };
            visitor.visit_seq(SeqDeserializer::new([item].into_iter()))
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            name: &'static str,
            fields: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Error> {
            let Shape::Object(object) = self.0 else {
                panic!("{name} is read from {:?}", self.0);
            };
            let known = object.fields();
            let fields = fields.iter().map(|field| {
                let known = known.iter().find(|(known, _)| known == field);
                let shape = known.map_or(Shape::Value, |(_, shape)| *shape);
                if known.is_none() {
                    self.1.borrow_mut().push(format!("{object:?}.{field}"));
                }
                (*field, Walk(shape, self.1))
            });
            visitor.visit_map(MapDeserializer::new(fields))
        }

        /// The caller asks for an object without its fields: there is none.
        fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.visit_map(MapDeserializer::new(std::iter::empty::<(&str, Walk)>()))
        }

        forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
            unit unit_struct tuple tuple_struct enum identifier ignored_any
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::{ContractType, Double, RequestBody, canonical, walk};
    use crate::connect::ConfigInput;
    use crate::custom_fields::{CustomFieldRef, CustomFieldsInput};
    use crate::disclosure::DisclosureInput;
    use crate::folders::FoldersRequest;
    use crate::model::{
        DocumentRefs, DocumentsDefinition, EnvelopeDefinition, EnvelopeIdsRequest, EnvelopeUpdate,
    };
    use crate::recipients::{RecipientRef, RecipientsInput};

    /// `body` as an envelope definition, or none if it has a double.
    fn read(body: &str) -> Option<String> {
        let read = canonical(body.as_bytes(), ContractType::EnvelopeDefinition).ok()?;
        Some(String::from_utf8(read.into_owned()).unwrap())
    }

    /// Every operation with a JSON body, with the type its body is read into.
    /// An operation that the contract gets must be added here.
    #[test]
    fn each_body_is_read_as_the_contracts_type() {
        fn of<T: RequestBody>(operation: &str, unknown: &mut BTreeSet<String>) -> (String, String) {
            unknown.extend(walk::unknown::<T>());
            (operation.to_owned(), format!("{:?}", T::CONTRACT))
        }
        let mut unknown = BTreeSet::new();
        let mut ours = vec![
            of::<ConfigInput>("Connect_PostConnectConfiguration", &mut unknown),
            of::<ConfigInput>("Connect_PutConnectConfiguration", &mut unknown),
            of::<DisclosureInput>("ConsumerDisclosure_PutConsumerDisclosure", &mut unknown),
            of::<CustomFieldsInput<CustomFieldRef>>(
                "CustomFields_DeleteCustomFields",
                &mut unknown,
            ),
            of::<CustomFieldsInput>("CustomFields_PostCustomFields", &mut unknown),
            of::<CustomFieldsInput>("CustomFields_PutCustomFields", &mut unknown),
            of::<DocumentRefs>("Documents_DeleteDocuments", &mut unknown),
            of::<DocumentsDefinition>("Documents_PutDocuments", &mut unknown),
            of::<EnvelopeDefinition>("Envelopes_PostEnvelopes", &mut unknown),
            of::<EnvelopeUpdate>("Envelopes_PutEnvelope", &mut unknown),
            of::<EnvelopeIdsRequest>("Envelopes_PutStatus", &mut unknown),
            of::<FoldersRequest>("Folders_PutFolderById", &mut unknown),
            of::<RecipientsInput<RecipientRef>>("Recipients_DeleteRecipients", &mut unknown),
            of::<RecipientsInput>("Recipients_PostRecipients", &mut unknown),
            of::<RecipientsInput>("Recipients_PutRecipients", &mut unknown),
        ];
        ours.sort();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../api/esignature.yaml");
        let theirs: Vec<_> = signxline_apitool::Contract::load(&path)
            .unwrap()
            .request_bodies()
            .into_iter()
            .map(|(operation, body)| (operation, signxline_apitool::variant(&body)))
            .collect();
        assert_eq!(ours, theirs);
        // One type reads both kinds of custom field, and only a list has items.
        assert_eq!(Vec::from_iter(unknown), ["TextCustomField.listItems"]);
    }

    #[test]
    fn names_get_the_contracts_spelling() {
        for (body, expected) in [
            (r#"{"STATUS": "Sent"}"#, r#"{"status": "Sent"}"#),
            (r#"{ "\u0053tatus" :1}"#, r#"{ "status" :1}"#),
            // Spelled right, but with an escape.
            (r#"{"stat\u0075s": 1}"#, r#"{"status": 1}"#),
            (
                r#"{"Documents":[{"DocumentId":1},{"NAME":"a"}],"EmailSubject":"b"}"#,
                r#"{"documents":[{"documentId":1},{"name":"a"}],"emailSubject":"b"}"#,
            ),
            (
                r#"{"recipients":{"Signers":[{"Tabs":{"SignHereTabs":[{"XPosition":"1"}]}}]}}"#,
                r#"{"recipients":{"signers":[{"tabs":{"signHereTabs":[{"xPosition":"1"}]}}]}}"#,
            ),
            // Three types deep, below a field that nothing here reads.
            (
                r#"{"powerForm":{"Recipients":[{"RoleName":"a"}],"Name":"b"}}"#,
                r#"{"powerForm":{"recipients":[{"roleName":"a"}],"name":"b"}}"#,
            ),
        ] {
            assert_eq!(read(body).as_deref(), Some(expected));
        }
    }

    #[test]
    fn values_are_untouched() {
        for body in [
            // Names the contract doesn't have, and what is below them.
            r#"{"MadeUp": {"Status": 1, "status": 2}, "Zwölf": [{"Name": "x"}]}"#,
            // A name of another type.
            r#"{"DocumentId": 1, "documents": [{"EmailSubject": "x"}]}"#,
            // Below a plain field and in a list of plain values.
            r#"{"status": {"Status": 1, "status": 2}}"#,
            r#"{"envelopeId": [{"Status": {"Name": 1}}]}"#,
            // An object where the contract has a list, and the reverse.
            r#"{"documents": {"DocumentId": 1}, "recipients": [{"Signers": []}]}"#,
            r#"{"documents": [[{"DocumentId": 1}]]}"#,
            // Values that look like names, and numbers in every form.
            r#"{"status": "Status", "emailSubject": "{\"Status\": \\\"", "documents": ["Name"]}"#,
            "{\"x\":\t[1.50, 1e400, -0, 123456789012345678901234567890, 0.1000]\r\n}",
            r#"{"x": "\u0053\ud83d\ude00é", "\u0059": null, "\ud800": 1, "\ud800": 2}"#,
            // No JSON, and nothing made of it.
            r#"{"status": "a"#,
            r#"{"status"#,
            r#"{"status": "a\"#,
            r#"{},{"Status": 1}"#,
            "",
        ] {
            assert_eq!(read(body).as_deref(), Some(body));
        }
        // Not even copied, if there is nothing to change.
        let body = br#"{"status": "sent", "documents": [{"name": "Name"}]}"#;
        assert!(matches!(
            canonical(body, ContractType::EnvelopeDefinition),
            Ok(Cow::Borrowed(_))
        ));
        // A name that is no UTF-8 is copied too.
        let body = b"{\"Status\xff\": 1, \"x\": \"\xff\"}";
        assert_eq!(
            canonical(body, ContractType::EnvelopeDefinition).unwrap(),
            &body[..]
        );
    }

    /// Keys that the caller chose may differ in case only; equal ones are a
    /// double there too.
    #[test]
    fn a_map_of_the_callers_keys() {
        assert!(read(r#"{"x": {"a": 1, "A": 2}}"#).is_some());
        assert!(read(r#"{"x": {"a": 1, "a": 2}}"#).is_none());
        assert!(read(r#"{"x": {"a": 1, "\u0061": 2}}"#).is_none());
        // The same name in two objects is no double.
        assert!(read(r#"{"x": {"a": {"a": 1}, "b": {"a": 1}}, "a": {"a": 1}}"#).is_some());
        assert!(read(r#"{"documents": [{"name": 1}, {"Name": 1}], "x": "x"}"#).is_some());
    }

    #[test]
    fn a_double_ends_the_reading() {
        let double = canonical(
            br#"{"Status": "a", "x": 1, "status": "b"}"#,
            ContractType::EnvelopeDefinition,
        );
        assert_eq!(
            double,
            Err(Double {
                read: Cow::Borrowed(br#"{"status": "a", "x": 1, "status""#)
            })
        );
    }

    /// An object with many names is looked through in another way.
    #[test]
    fn doubles_among_many_names() {
        for count in [1, 15, 16, 17, 18, 1000] {
            let mut body = "{".to_owned();
            for i in 0..count {
                // Objects inside, small and large, with names of their own.
                body += &format!(r#""Name{i}": {{"a": 1, "x": {{"Name{i}": 1}}}}, "#);
            }
            for last in [0, count / 2, count - 1] {
                assert!(read(&format!(r#"{body}"naME{last}": 1}}"#)).is_none());
            }
            assert!(read(&format!(r#"{body}"b": {body}"b": 1}}, "c": 1}}"#)).is_some());
            assert!(read(&format!(r#"{body}"b": {body}"b": 1}}, "NAME0": 1}}"#)).is_none());
        }
    }
}
