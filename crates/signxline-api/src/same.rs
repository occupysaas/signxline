//! Whether two JSON values are exactly the same, for a name that a request
//! repeats ([`crate::names`], D-0180).
//!
//! The same is: the same type and the same content. Strings are compared by
//! their text, however it is escaped, and numbers as they are written, so `1`
//! and `1.0` differ. Lists have the same items in the same order, and objects
//! the same names with the same values in any order.
//!
//! Each value is written again in one form: without white space, its strings
//! escaped in one way, then the fields of each object sorted by name. The two
//! are the same if these texts are. Work is `n log n` for values of `n` bytes,
//! and memory a fixed multiple of `n`: nothing here calls itself, and no part
//! of a value is written again for each level it is nested in.

use std::ops::Range;

use serde::de::IgnoredAny;

/// Whether the JSON texts `a` and `b` hold the same value. Neither has two
/// fields of the same name in one object.
pub(crate) fn same(a: &[u8], b: &[u8]) -> bool {
    if a == b {
        return true;
    }
    let (a, b) = (compact(a), compact(b));
    // Sorting doesn't change the length.
    a == b || (a.len() == b.len() && sorted(&a) == sorted(&b))
}

/// Whether JSON allows this byte between its tokens.
pub(crate) fn is_space(byte: &u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

/// The value of the field whose name ends where `rest` starts, and how much of
/// `rest` it takes with its colon. None if that is no JSON.
pub(crate) fn value(rest: &[u8]) -> Option<(&[u8], usize)> {
    let colon = rest.iter().position(|b| !is_space(b))?;
    let text = rest[colon..].strip_prefix(b":")?;
    let mut values = serde_json::Deserializer::from_slice(text).into_iter::<IgnoredAny>();
    values.next()?.ok()?;
    let end = values.byte_offset();
    Some((&text[..end], colon + 1 + end))
}

/// The end of the string that starts at `start`, after its closing quote;
/// none if it isn't closed.
pub(crate) fn string_end(bytes: &[u8], start: usize) -> Option<usize> {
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

/// `json` without white space, and with each string escaped in one way.
fn compact(json: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len());
    let mut at = 0;
    while let Some(&byte) = json.get(at) {
        if byte != b'"' {
            if !is_space(&byte) {
                out.push(byte);
            }
            at += 1;
            continue;
        }
        let end = string_end(json, at).unwrap_or(json.len());
        let string = &json[at..end];
        at = end;
        let text = if string.contains(&b'\\') {
            serde_json::from_slice::<String>(string).ok()
        } else {
            None
        };
        // One with half of a surrogate pair has no text. It stays as it is,
        // and is no other string: none is written with such an escape.
        match text.and_then(|text| serde_json::to_vec(&text).ok()) {
            Some(text) => out.extend_from_slice(&text),
            None => out.extend_from_slice(string),
        }
    }
    out
}

/// An object with two fields or more.
struct Object {
    /// Its braces are the first and the last byte of this.
    place: Range<usize>,
    /// Its fields in [`Index::fields`], sorted by name.
    fields: Range<usize>,
}

/// What [`compact`] gave, with the fields of each object sorted by name and
/// the commas between them left out.
fn sorted(json: &[u8]) -> Vec<u8> {
    let (objects, fields) = index(json);
    let mut out = Vec::with_capacity(json.len());
    // The parts still to write, the next one last.
    let mut parts = Vec::from([Range {
        start: 0,
        end: json.len(),
    }]);
    while let Some(part) = parts.pop() {
        let next = objects.partition_point(|object| object.place.start < part.start);
        match objects.get(next) {
            Some(object) if object.place.start < part.end => {
                out.extend_from_slice(&json[part.start..=object.place.start]);
                parts.push(object.place.end - 1..part.end);
                parts.extend(fields[object.fields.clone()].iter().rev().cloned());
            }
            _ => out.extend_from_slice(&json[part]),
        }
    }
    out
}

/// The objects of two fields or more in the order they start in, and the
/// places of their fields, each a name with its value.
fn index(json: &[u8]) -> (Vec<Object>, Vec<Range<usize>>) {
    let mut objects = Vec::new();
    let mut fields = Vec::new();
    // The open objects: where each starts, and its first name in `names`.
    let mut open: Vec<(usize, usize)> = Vec::new();
    // Where the names of the open objects start, the innermost object's last.
    let mut names: Vec<usize> = Vec::new();
    let mut at = 0;
    while let Some(&byte) = json.get(at) {
        match byte {
            b'"' => {
                let end = string_end(json, at).unwrap_or(json.len());
                if json.get(end) == Some(&b':') {
                    names.push(at);
                }
                at = end;
                continue;
            }
            b'{' => open.push((at, names.len())),
            b'}' => {
                let Some((start, first)) = open.pop() else {
                    break;
                };
                let own = &names[first..];
                if own.len() > 1 {
                    let from = fields.len();
                    // A field ends at the comma before the next one.
                    fields.extend(own.windows(2).map(|two| two[0]..two[1] - 1));
                    fields.push(own[own.len() - 1]..at);
                    fields[from..].sort_by(|a, b| name(json, a).cmp(name(json, b)));
                    objects.push(Object {
                        place: start..at + 1,
                        fields: from..fields.len(),
                    });
                }
                names.truncate(first);
            }
            _ => {}
        }
        at += 1;
    }
    objects.sort_unstable_by_key(|object| object.place.start);
    (objects, fields)
}

fn name<'a>(json: &'a [u8], field: &Range<usize>) -> &'a [u8] {
    let end = string_end(json, field.start).unwrap_or(field.end);
    &json[field.start..end]
}
