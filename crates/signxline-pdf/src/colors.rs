//! The number of components of the colour spaces that a page has names for. The size of an
//! inline image follows from it, and Ghostscript takes the data of an image for operators if
//! it can't use the colour space. So only what all viewers can use counts here.

use std::collections::HashMap;

use hayro_syntax::object::{Array, Dict, Object, Stream};
use hayro_syntax::xref::XRef;

use crate::PdfError;
use crate::filters::whole;
use crate::flatten::lopdf_id;
use crate::nested;

/// The colour spaces of a page, by the names that its content uses.
pub(crate) struct Spaces<'a> {
    file: &'a lopdf::Document,
    xref: &'a XRef,
    named: Dict<'a>,
    /// What was found for a name.
    parts: HashMap<Vec<u8>, Option<usize>>,
}

impl<'a> Spaces<'a> {
    pub(crate) fn new(file: &'a lopdf::Document, xref: &'a XRef, named: Dict<'a>) -> Self {
        Spaces {
            file,
            xref,
            named,
            parts: HashMap::new(),
        }
    }

    /// How many components it has, or `None` if that isn't certain. Reading a profile or a
    /// list of colours counts towards what is `left`.
    pub(crate) fn parts(
        &mut self,
        name: &[u8],
        left: &mut usize,
    ) -> Result<Option<usize>, PdfError> {
        if let Some(parts) = self.parts.get(name) {
            return Ok(*parts);
        }
        let parts = match self.named.get::<Object<'_>>(name) {
            // Some viewers take the one of the page, and others that of the device.
            Some(_) if inline_device(name).is_some() => None,
            Some(Object::Array(space)) => match self.indexed(&space, left)? {
                Some(parts) => Some(parts),
                None => self.direct(&Object::Array(space), left)?,
            },
            Some(space) => self.direct(&space, left)?,
            None => inline_device(name),
        };
        self.parts.insert(name.to_vec(), parts);
        Ok(parts)
    }

    fn indexed(&self, space: &Array<'_>, left: &mut usize) -> Result<Option<usize>, PdfError> {
        let items: Vec<Object<'_>> = space.iter().take(5).collect();
        let [Object::Name(kind), base, highest, colors] = &items[..] else {
            return Ok(None);
        };
        let highest = whole(highest).filter(|highest| *highest < 256);
        let (Some(highest), true) = (highest, **kind == *b"Indexed") else {
            return Ok(None);
        };
        let Some(parts) = self.direct(base, left)? else {
            return Ok(None);
        };
        let size = match colors {
            Object::String(colors) => colors.as_bytes().len(),
            Object::Stream(colors) => self.read(colors, left)?.map_or(0, |colors| colors.len()),
            _ => 0,
        };
        Ok((size >= (highest + 1) * parts).then_some(1))
    }

    /// One that isn't made of others.
    fn direct(&self, space: &Object<'_>, left: &mut usize) -> Result<Option<usize>, PdfError> {
        let Object::Array(items) = space else {
            return Ok(simple(space));
        };
        let items: Vec<Object<'_>> = items.iter().take(3).collect();
        let [Object::Name(kind), Object::Stream(profile)] = &items[..] else {
            return Ok(simple(space));
        };
        let (signature, parts): (&[u8], usize) = match profile.dict().get::<Object<'_>>("N") {
            Some(parts) => match whole(&parts) {
                Some(1) => (b"GRAY", 1),
                Some(3) => (b"RGB ", 3),
                Some(4) => (b"CMYK", 4),
                _ => return Ok(None),
            },
            None => return Ok(None),
        };
        let other = profile.dict().get::<Object<'_>>("Alternate");
        if **kind != *b"ICCBased"
            || other.is_some_and(|other| simple(&other) != Some(parts))
            || !has_numbers(profile.dict(), "Range", 2 * parts)
        {
            return Ok(None);
        }
        // Viewers do different things with a profile that is damaged, or for other colours.
        let is_whole = self.read(profile, left)?.is_some_and(|profile| {
            let size = profile.first_chunk().map(|size| u32::from_be_bytes(*size));
            size.and_then(|size| usize::try_from(size).ok()) == Some(profile.len())
                && has_tag_table(&profile)
                && profile.get(16..20) == Some(signature)
                && profile.get(36..40) == Some(b"acsp")
        });
        Ok(is_whole.then_some(parts))
    }

    fn read(&self, stream: &Stream<'_>, left: &mut usize) -> Result<Option<Vec<u8>>, PdfError> {
        nested::decode(self.file, self.xref, lopdf_id(stream.obj_id())?, left)
    }
}

/// The 128-byte ICC header is followed by a count and 12 bytes per tag.
/// Every tag must point into the data following the table.
fn has_tag_table(profile: &[u8]) -> bool {
    let word = |bytes: &[u8]| bytes.first_chunk().map(|n| u32::from_be_bytes(*n) as usize);
    let Some(table) = profile.get(128..) else {
        return false;
    };
    let Some(count) = word(table) else {
        return false;
    };
    if count > (table.len() - 4) / 12 {
        return false;
    }
    let start = 132 + count * 12;
    table[4..]
        .as_chunks::<12>()
        .0
        .iter()
        .take(count)
        .all(|tag| {
            let offset = word(&tag[4..]).unwrap_or_default();
            let size = word(&tag[8..]).unwrap_or_default();
            offset >= start
                && size >= 8
                && offset
                    .checked_add(size)
                    .is_some_and(|end| end <= profile.len())
        })
}

/// A colour space of the device, or one that is written with numbers.
fn simple(space: &Object<'_>) -> Option<usize> {
    let items = match space {
        Object::Name(name) => return device(name),
        Object::Array(items) => items.iter().take(3).collect::<Vec<Object<'_>>>(),
        _ => return None,
    };
    match &items[..] {
        [Object::Name(name)] => device(name),
        [Object::Name(kind), Object::Dict(entries)] => {
            let (parts, matrix) = match &**kind {
                b"CalGray" => (1, 0),
                b"CalRGB" => (3, 9),
                _ => return None,
            };
            let white = numbers(entries.get("WhitePoint")?, 3)?;
            let is_white = white[0] > 0.0 && white[1] == 1.0 && white[2] > 0.0;
            // Ghostscript can't use one with less than nothing.
            let is_positive = |key: &str, count: usize| {
                let value = entries.get::<Object<'_>>(key);
                let numbers = value.map(|value| numbers(value, count));
                numbers.is_none_or(|numbers| {
                    numbers.is_some_and(|numbers| numbers.iter().all(|number| *number >= 0.0))
                })
            };
            let is_usable = is_white
                && is_positive("BlackPoint", 3)
                && is_positive("Gamma", parts)
                && (matrix == 0 || has_numbers(entries, "Matrix", matrix));
            is_usable.then_some(parts)
        }
        _ => None,
    }
}

/// Whether an entry has as many numbers as it should, or isn't there.
fn has_numbers(entries: &Dict<'_>, key: &str, count: usize) -> bool {
    let value = entries.get::<Object<'_>>(key);
    value.is_none_or(|value| numbers(value, count).is_some())
}

/// One number, or a list of several.
fn numbers(value: Object<'_>, count: usize) -> Option<Vec<f64>> {
    let number = |value: &Object<'_>| match value {
        Object::Number(number) => Some(number.as_f64()),
        _ => None,
    };
    match value {
        Object::Array(items) if count > 1 && items.raw_iter().take(count + 1).count() == count => {
            let numbers = items.iter::<Object<'_>>().map(|item| number(&item));
            numbers.collect::<Option<Vec<f64>>>()
        }
        value if count == 1 => number(&value).map(|number| vec![number]),
        _ => None,
    }
    .filter(|numbers| numbers.len() == count)
}

pub(crate) fn device(name: &[u8]) -> Option<usize> {
    match name {
        b"DeviceGray" => Some(1),
        b"DeviceRGB" => Some(3),
        b"DeviceCMYK" => Some(4),
        _ => None,
    }
}

/// Inline images have short names for them too.
pub(crate) fn inline_device(name: &[u8]) -> Option<usize> {
    match name {
        b"G" => Some(1),
        b"RGB" => Some(3),
        b"CMYK" => Some(4),
        _ => device(name),
    }
}
