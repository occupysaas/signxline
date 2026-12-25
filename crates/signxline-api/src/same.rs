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
//! are the same if these texts are. For values of `n` bytes this looks at a
//! fixed multiple of `n` bytes, and at up to `log n` times as many to sort the
//! names: comparing two names looks at no more than the shorter one. Memory is
//! a fixed multiple of `n`. Nothing here calls itself, and no part of a value
//! is written again for each level it is nested in.

use std::ops::Range;

use serde::de::IgnoredAny;

#[cfg(test)]
thread_local! {
    /// How many bytes this thread has looked at to compare values, each as
    /// often as it was looked at.
    pub(crate) static LOOKED_AT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts `bytes` as looked at, in a test.
fn look_at(bytes: usize) {
    #[cfg(test)]
    LOOKED_AT.set(LOOKED_AT.get() + bytes);
    #[cfg(not(test))]
    let _ = bytes;
}

/// Whether the JSON texts `a` and `b` hold the same value. Neither has two
/// fields of the same name in one object.
pub(crate) fn same(a: &[u8], b: &[u8]) -> bool {
    look_at(a.len().min(b.len()));
    if a == b {
        return true;
    }
    let (a, b) = (compact(a), compact(b));
    look_at(a.len().min(b.len()));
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
    look_at(end);
    Some((&text[..end], colon + 1 + end))
}

/// The end of the string that starts at `start`, after its closing quote;
/// none if it isn't closed.
pub(crate) fn string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut at = start + 1;
    loop {
        at += memchr::memchr2(b'"', b'\\', bytes.get(at..)?)?;
        if bytes[at] == b'"' {
            look_at(at + 1 - start);
            return Some(at + 1);
        }
        // The backslash and what it escapes.
        at += 2;
    }
}

/// `json` without white space, and with each string escaped in one way.
fn compact(json: &[u8]) -> Vec<u8> {
    look_at(json.len());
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
    /// Which of the fields that [`index`] gives are its own.
    fields: Range<usize>,
}

/// A name with its value.
struct Field {
    start: usize,
    /// Kept, because looking for it again in each comparison would look at the
    /// whole name each time.
    name_end: usize,
    end: usize,
}

/// What [`compact`] gave, with the fields of each object sorted by name and
/// the commas between them left out.
fn sorted(json: &[u8]) -> Vec<u8> {
    look_at(json.len());
    let (objects, fields) = index(json);
    let mut out = Vec::with_capacity(json.len());
    // The parts still to write, the next one last.
    let mut parts = Vec::from([Range {
        start: 0,
        end: json.len(),
    }]);
    while let Some(part) = parts.pop() {
        let next = objects.partition_point(|object| {
            look_at(1);
            object.place.start < part.start
        });
        match objects.get(next) {
            Some(object) if object.place.start < part.end => {
                out.extend_from_slice(&json[part.start..=object.place.start]);
                parts.push(object.place.end - 1..part.end);
                let fields = fields[object.fields.clone()].iter();
                parts.extend(fields.rev().map(|field| field.start..field.end));
            }
            _ => out.extend_from_slice(&json[part]),
        }
    }
    out
}

/// The objects of two fields or more in the order they start in, and their
/// fields, those of each object sorted by name.
fn index(json: &[u8]) -> (Vec<Object>, Vec<Field>) {
    let mut objects = Vec::new();
    let mut fields = Vec::new();
    // The open objects: where each starts, and its first name in `names`.
    let mut open: Vec<(usize, usize)> = Vec::new();
    // The names of the open objects, the innermost object's last.
    let mut names: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    while let Some(&byte) = json.get(at) {
        match byte {
            b'"' => {
                let end = string_end(json, at).unwrap_or(json.len());
                if json.get(end) == Some(&b':') {
                    names.push(at..end);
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
                    fields.extend(own.iter().enumerate().map(|(i, name)| Field {
                        start: name.start,
                        name_end: name.end,
                        // The comma before the next one, or the brace.
                        end: own.get(i + 1).map_or(at, |next| next.start - 1),
                    }));
                    let name = |field: &Field| &json[field.start..field.name_end];
                    fields[from..].sort_by(|a, b| {
                        let (a, b) = (name(a), name(b));
                        look_at(a.len().min(b.len()));
                        a.cmp(b)
                    });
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
    objects.sort_unstable_by_key(|object| {
        look_at(1);
        object.place.start
    });
    (objects, fields)
}
