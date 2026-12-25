//! Inline images. The content doesn't say how long their data is. Some viewers read as much
//! as the image needs, and others look for the `EI`. All of them must find the same end, or
//! they take a part of the data for operators, or operators for data.

use hayro_syntax::object::{self as syntax, Dict};

use crate::PdfError;
use crate::active::length;
use crate::colors::{Spaces, inline_device};
use crate::filters::{Filter, is_whole, spend, whole};
use crate::rewrite::is_default_space;
use crate::tokens::{count_operands, is_white_space};

/// The entries with a short name.
const ENTRIES: [(&str, &str); 10] = [
    ("BPC", "BitsPerComponent"),
    ("CS", "ColorSpace"),
    ("D", "Decode"),
    ("DP", "DecodeParms"),
    ("F", "Filter"),
    ("H", "Height"),
    ("I", "Interpolate"),
    ("IM", "ImageMask"),
    ("L", "Length"),
    ("W", "Width"),
];

/// Whether all viewers read the same image, and find its end at the end of the data.
/// `operands` is how many names and values its dictionary is written with, and `has_two`
/// whether `\r\n` comes before the data. What is decoded counts towards what is `left`.
pub(crate) fn is_certain(
    dict: &Dict<'_>,
    operands: usize,
    has_two: bool,
    data: &[u8],
    spaces: Option<&mut Spaces<'_>>,
    left: &mut usize,
) -> Result<bool, PdfError> {
    // Viewers take the first or the last of two, and either name before the other.
    let is_named_once =
        |(short, long): &(&str, &str)| !(dict.contains_key(short) && dict.contains_key(long));
    if !has_each_once(dict, operands)
        || !ENTRIES.iter().all(is_named_once)
        || !has_known_entries(dict)
    {
        return Ok(false);
    }
    let is_certain = |params: &Dict<'_>| {
        let inside = params.data().get(2..params.data().len().saturating_sub(2));
        let operands = count_operands(inside.unwrap_or_default())?;
        Ok(has_each_once(params, operands))
    };
    match entry(dict, "DP", "DecodeParms") {
        Some(syntax::Object::Dict(params)) if !is_certain(&params)? => return Ok(false),
        Some(syntax::Object::Array(items)) => {
            for item in items.iter::<syntax::Object<'_>>() {
                spend(left, length(&item))?;
                if matches!(item, syntax::Object::Dict(params) if !is_certain(&params)?) {
                    return Ok(false);
                }
            }
        }
        _ => {}
    }
    if entry(dict, "CS", "ColorSpace").is_some_and(|space| names_default_space(&space)) {
        return Ok(false);
    }
    let has_end = |data: &[u8]| data.windows(2).any(|two| two == b"EI");
    let mut threes = data.windows(3);
    if threes.any(|three| three.starts_with(b"EI") && is_white_space(three[2])) {
        return Ok(false);
    }
    let Some(filters) = Filter::list(dict, true, left)? else {
        return Ok(false);
    };
    // Some viewers take the second one for the first byte of the data. In text it is nothing.
    if has_two && !filters.first().is_some_and(Filter::is_text) {
        return Ok(false);
    }
    // Ghostscript takes the data of an image that it can't draw for operators.
    let Some(size) = size(dict, spaces, left)? else {
        return Ok(false);
    };
    let Some((_, first)) = filters.split_last() else {
        let rest = data.get(size..);
        return Ok(rest.is_some_and(is_space));
    };
    // The data for each filter.
    let mut inputs = vec![data.to_vec()];
    for filter in first {
        let input = inputs.last().cloned().unwrap_or_default();
        match filter.decode(input, left)? {
            Some(output) => inputs.push(output),
            None => return Ok(false),
        }
    }
    let mut bytes = size;
    for (filter, input) in filters.iter().zip(&inputs).rev() {
        if !filter.gives(input, bytes, left)? {
            return Ok(false);
        }
        bytes = input.len();
    }
    if !has_end(data) {
        return Ok(true);
    }
    // A viewer that has the whole image looks for the `EI` from there.
    let mut needed = size;
    for (filter, input) in filters.iter().zip(&inputs).rev() {
        needed = filter.needs(input, needed, left)?;
    }
    Ok(!has_end(&data[needed.saturating_sub(1)..]))
}

/// Whether something separates the data from the `EI`, and nothing else is there. Some viewers
/// look for an `EI` that stands alone.
pub(crate) fn is_space(rest: &[u8]) -> bool {
    !rest.is_empty() && rest.iter().all(|byte| is_white_space(*byte))
}

/// Whether there is nothing but entries of inline images, each with a value of its type.
/// Ghostscript passes over the image otherwise, also for an entry that only other images have,
/// and takes its data for operators.
fn has_known_entries(dict: &Dict<'_>) -> bool {
    use syntax::Object::{Array, Boolean, Name, Number};
    dict.keys().all(|key| {
        let is_key =
            |(short, long): &&(&str, &str)| [short.as_bytes(), long.as_bytes()].contains(&&*key);
        let long = ENTRIES.iter().find(is_key).map(|(_, long)| *long);
        match (long, dict.get::<syntax::Object<'_>>(&*key)) {
            (Some("Interpolate" | "ImageMask"), Some(Boolean(_)))
            | (Some("ColorSpace" | "Filter"), Some(Name(_) | Array(_)))
            | (Some("Decode" | "DecodeParms"), Some(Array(_)))
            | (Some("DecodeParms"), Some(syntax::Object::Dict(_))) => true,
            (Some("BitsPerComponent" | "Height" | "Length" | "Width"), Some(Number(number))) => {
                is_whole(&number)
            }
            (None, Some(Name(_))) => *key == *b"Intent",
            _ => false,
        }
    })
}

fn has_each_once(dict: &Dict<'_>, operands: usize) -> bool {
    dict.keys().count() * 2 == operands
}

fn entry<'a>(dict: &Dict<'a>, short: &str, long: &str) -> Option<syntax::Object<'a>> {
    dict.get(short).or_else(|| dict.get(long))
}

/// Whether it is or has the name of a colour space that `flatten` removes.
fn names_default_space(space: &syntax::Object<'_>) -> bool {
    match space {
        syntax::Object::Name(name) => is_default_space(name),
        syntax::Object::Array(items) => items.iter().any(|item| names_default_space(&item)),
        _ => false,
    }
}

/// How many bytes the data has when it is decoded, or `None` if that isn't certain. A viewer
/// that finds something wrong here reads no data at all.
fn size(
    dict: &Dict<'_>,
    spaces: Option<&mut Spaces<'_>>,
    left: &mut usize,
) -> Result<Option<usize>, PdfError> {
    let is_mask = matches!(
        entry(dict, "IM", "ImageMask"),
        Some(syntax::Object::Boolean(true))
    );
    let parts = match entry(dict, "CS", "ColorSpace") {
        _ if is_mask => Some(1),
        Some(syntax::Object::Name(name)) => match spaces {
            Some(spaces) => spaces.parts(&name, left)?,
            None => inline_device(&name),
        },
        Some(syntax::Object::Array(space)) => is_indexed(&space).then_some(1),
        _ => None,
    };
    Ok(parts.and_then(|parts| size_of(dict, is_mask, parts)))
}

/// Whether it is a list of colours that has them all.
fn is_indexed(space: &syntax::Array<'_>) -> bool {
    use syntax::Object::{Name, String};
    let items: Vec<syntax::Object<'_>> = space.iter().collect();
    let [Name(kind), Name(base), highest, String(colors)] = &items[..] else {
        return false;
    };
    let highest = whole(highest).filter(|highest| *highest < 256);
    let needed = highest.zip(inline_device(base));
    matches!(&**kind, b"I" | b"Indexed")
        && needed.is_some_and(|(highest, parts)| colors.as_bytes().len() >= (highest + 1) * parts)
}

fn size_of(dict: &Dict<'_>, is_mask: bool, parts: usize) -> Option<usize> {
    let number = |short: &str, long: &str| entry(dict, short, long).map(|value| whole(&value));
    let bits = match number("BPC", "BitsPerComponent") {
        Some(Some(1)) => 1,
        None if is_mask => 1,
        Some(Some(bits @ (2 | 4 | 8 | 16))) if !is_mask => bits,
        _ => return None,
    };
    if let Some(range) = entry(dict, "D", "Decode") {
        let syntax::Object::Array(range) = range else {
            return None;
        };
        let count = range.raw_iter().count();
        if count != 2 * parts || range.iter::<f32>().count() != count {
            return None;
        }
    }
    let (width, height) = (number("W", "Width")??, number("H", "Height")??);
    let row = width.checked_mul(bits * parts)?.div_ceil(8);
    row.checked_mul(height).filter(|size| *size > 0)
}
