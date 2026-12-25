//! The number of components of the colour spaces that content has names for. A colour with
//! more or fewer is another one in each viewer, and can hide what is drawn in it. The size of
//! an inline image follows from the number too, and Ghostscript takes the data of an image for
//! operators if it can't use the colour space. So for images only what all viewers can use
//! counts here.

use std::collections::HashMap;

use hayro_syntax::object::{Array, Dict, MaybeRef, Name, ObjRef, Object, Stream};
use hayro_syntax::xref::XRef;
use lopdf::ObjectId;

use crate::PdfError;
use crate::filters::{spend, whole};
use crate::flatten::lopdf_id;
use crate::nested;

/// What the operands of a colour have to be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Parts {
    /// The content takes the colour space from what draws it. That starts as gray.
    Inherited,
    /// Viewers may not agree on them.
    Unknown,
    Numbers(usize),
    /// The name of a pattern, after the parts of its colour space if it has one.
    Pattern(usize),
}

impl Parts {
    /// Of a colour space in resources.
    fn of(
        space: &Object<'_>,
        allow_pattern: bool,
        xref: &XRef,
        left: &mut usize,
    ) -> Result<Parts, PdfError> {
        let array = match space {
            Object::Name(name) => return Ok(Parts::of_name(name)),
            Object::Array(array) => array,
            _ => return Ok(Parts::Unknown),
        };
        spend(left, array.data().len())?;
        let mut items = array.iter::<Object<'_>>();
        let Some(Object::Name(kind)) = items.next() else {
            return Ok(Parts::Unknown);
        };
        if array.raw_iter().nth(1).is_none() {
            return Ok(Parts::of_name(&kind));
        }
        // The base of an Indexed space can even refer back to itself. Only resolve
        // the second entry when it determines the number of components.
        Ok(match &*kind {
            b"CalGray" | b"Indexed" | b"Separation" => Parts::Numbers(1),
            b"CalRGB" | b"Lab" => Parts::Numbers(3),
            b"ICCBased" => {
                let Some(Object::Stream(profile)) = items.next() else {
                    return Ok(Parts::Unknown);
                };
                let parts = profile.dict().get::<Object<'_>>("N");
                match parts.and_then(|parts| whole(&parts)) {
                    Some(parts @ (1 | 3 | 4)) => Parts::Numbers(parts),
                    _ => Parts::Unknown,
                }
            }
            b"DeviceN" => match items.next() {
                Some(Object::Array(inks)) => Self::inks(&inks, xref, left)?,
                _ => Parts::Unknown,
            },
            // A pattern cannot have another pattern as its base.
            b"Pattern" if allow_pattern => match items
                .next()
                .map(|base| Parts::of(&base, false, xref, left))
                .transpose()?
            {
                Some(Parts::Numbers(parts)) => Parts::Pattern(parts),
                _ => Parts::Unknown,
            },
            _ => Parts::Unknown,
        })
    }

    fn inks(inks: &Array<'_>, xref: &XRef, left: &mut usize) -> Result<Parts, PdfError> {
        // The renderer stops at the first non-name and supports at most 32 inks.
        // Check every raw entry so a broken reference cannot look like the end.
        spend(left, inks.data().len())?;
        let mut count = 0;
        for ink in inks.raw_iter() {
            match ink {
                MaybeRef::NotRef(Object::Name(_)) => {}
                MaybeRef::Ref(id) => {
                    let Some(name) = xref.get::<Name<'_>>(id.into()) else {
                        return Ok(Parts::Unknown);
                    };
                    spend(left, name.len())?;
                }
                _ => return Ok(Parts::Unknown),
            }
            count += 1;
            if count > 32 {
                return Ok(Parts::Unknown);
            }
        }
        Ok(if count == 0 {
            Parts::Unknown
        } else {
            Parts::Numbers(count)
        })
    }

    fn of_name(name: &[u8]) -> Parts {
        match name {
            b"Pattern" => Parts::Pattern(0),
            _ => device(name).map_or(Parts::Unknown, Parts::Numbers),
        }
    }

    /// Whether a colour with these operands is the same one in all viewers. `has_pattern` is
    /// whether the last one is a name.
    pub(crate) fn fit(self, count: usize, has_pattern: bool) -> bool {
        match self {
            // Real files rely on the gray.
            Parts::Inherited => count == 1 && !has_pattern,
            Parts::Unknown => false,
            Parts::Numbers(parts) => count == parts && !has_pattern,
            Parts::Pattern(parts) => has_pattern && count == parts + 1,
        }
    }
}

/// Which colour profiles inline images can use. Pages share them, so each is read once.
#[derive(Default)]
pub(crate) struct Profiles {
    usable: HashMap<ObjectId, bool>,
    /// What reading them has cost.
    pub(crate) spent: usize,
}

/// The colour spaces of content, by the names that it uses.
pub(crate) struct Spaces<'a> {
    file: &'a lopdf::Document,
    xref: &'a XRef,
    named: Dict<'a>,
    /// Those of a page. Other content can have none for its inline images.
    profiles: Option<&'a mut Profiles>,
    /// What was found for a name, for images and for colours.
    parts: HashMap<Vec<u8>, Option<usize>>,
    colors: HashMap<Vec<u8>, Parts>,
    indirect: HashMap<ObjRef, Parts>,
}

impl<'a> Spaces<'a> {
    /// `profiles` is there for the content of a page.
    pub(crate) fn new(
        file: &'a lopdf::Document,
        xref: &'a XRef,
        named: Dict<'a>,
        profiles: Option<&'a mut Profiles>,
    ) -> Self {
        Spaces {
            file,
            xref,
            named,
            profiles,
            parts: HashMap::new(),
            colors: HashMap::new(),
            indirect: HashMap::new(),
        }
    }

    /// The colour space that the content starts with.
    pub(crate) fn first(&self) -> Parts {
        match self.profiles {
            Some(_) => Parts::Numbers(1),
            None => Parts::Inherited,
        }
    }

    /// What a colour in this colour space has to have.
    pub(crate) fn color(&mut self, name: &[u8], left: &mut usize) -> Result<Parts, PdfError> {
        if let Some(parts) = self.colors.get(name) {
            return Ok(*parts);
        }
        let mut parts = Parts::of_name(name);
        if parts == Parts::Unknown {
            // Look up the reference before parsing a possibly large array again.
            let id = self.named.get_ref(name);
            if let Some(found) = id.and_then(|id| self.indirect.get(&id)) {
                parts = *found;
            } else {
                if let Some(space) = self.named.get::<Object<'_>>(name) {
                    parts = Parts::of(&space, true, self.xref, left)?;
                }
                if let Some(id) = id {
                    self.indirect.insert(id, parts);
                }
            }
        }
        self.colors.insert(name.to_vec(), parts);
        Ok(parts)
    }

    /// How many components it has for an inline image, or `None` if that isn't certain. Reading a profile or a
    /// list of colours counts towards what is `left`.
    pub(crate) fn parts(
        &mut self,
        name: &[u8],
        left: &mut usize,
    ) -> Result<Option<usize>, PdfError> {
        if self.profiles.is_none() {
            return Ok(inline_device(name));
        }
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

    fn indexed(&mut self, space: &Array<'_>, left: &mut usize) -> Result<Option<usize>, PdfError> {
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
    fn direct(&mut self, space: &Object<'_>, left: &mut usize) -> Result<Option<usize>, PdfError> {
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
        let id = lopdf_id(profile.obj_id())?;
        let profiles = self.profiles.as_ref();
        if let Some(is_usable) = profiles.and_then(|profiles| profiles.usable.get(&id)) {
            return Ok(is_usable.then_some(parts));
        }
        let before = *left;
        // Viewers do different things with a profile that is damaged, or for other colours.
        let is_usable = self.read(profile, left)?.is_some_and(|profile| {
            let size = profile.first_chunk().map(|size| u32::from_be_bytes(*size));
            size.and_then(|size| usize::try_from(size).ok()) == Some(profile.len())
                && has_tag_table(&profile)
                && profile.get(16..20) == Some(signature)
                && profile.get(36..40) == Some(b"acsp")
        });
        if let Some(profiles) = &mut self.profiles {
            profiles.usable.insert(id, is_usable);
            profiles.spent += before - *left;
        }
        Ok(is_usable.then_some(parts))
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
