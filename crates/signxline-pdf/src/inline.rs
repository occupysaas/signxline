//! Inline images. The content doesn't say how long their data is. Some viewers read as much
//! as the image needs, and others look for the `EI`. All of them must find the same end, or
//! they take a part of the data for operators, or operators for data.

use hayro_syntax::object::{self as syntax, Dict};

use crate::PdfError;
use crate::filters::Filter;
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
    left: &mut usize,
) -> Result<bool, PdfError> {
    // Viewers take the first or the last of two, and either name before the other.
    let is_named_once =
        |(short, long): &(&str, &str)| !(dict.contains_key(short) && dict.contains_key(long));
    if !has_each_once(dict, operands) || !ENTRIES.iter().all(is_named_once) {
        return Ok(false);
    }
    let params = match entry(dict, "DP", "DecodeParms") {
        Some(syntax::Object::Dict(params)) => vec![params],
        Some(syntax::Object::Array(items)) => items.iter().collect(),
        _ => Vec::new(),
    };
    for params in params {
        let inside = params.data().get(2..params.data().len().saturating_sub(2));
        if !has_each_once(&params, count_operands(inside.unwrap_or_default())?) {
            return Ok(false);
        }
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
    let Some(size) = size(dict) else {
        return Ok(false);
    };
    let Some((_, first)) = filters.split_last() else {
        let rest = data.get(size..);
        return Ok(rest.is_some_and(|rest| rest.iter().all(|byte| is_white_space(*byte))));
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

/// How many bytes the data has when it is decoded, or `None` if that can't be told from the
/// image alone. A viewer that finds something wrong here reads no data at all.
fn size(dict: &Dict<'_>) -> Option<usize> {
    use syntax::Object::{Array, Boolean, Name, Null, Number, String};
    let number = |short: &str, long: &str| match entry(dict, short, long)? {
        Number(number) => usize::try_from(number.as_i64()).ok(),
        _ => None,
    };
    let parts_of = |space: &syntax::Object<'_>| match space {
        Name(name) => match &**name {
            b"G" | b"DeviceGray" => Some(1),
            b"RGB" | b"DeviceRGB" => Some(3),
            b"CMYK" | b"DeviceCMYK" => Some(4),
            _ => None,
        },
        _ => None,
    };
    let is_mask = match entry(dict, "IM", "ImageMask") {
        Some(Boolean(is_mask)) => is_mask,
        None => false,
        Some(_) => return None,
    };
    let (parts, bits) = if is_mask {
        let has_bits = entry(dict, "BPC", "BitsPerComponent").is_some();
        (
            1,
            if has_bits {
                number("BPC", "BitsPerComponent")?
            } else {
                1
            },
        )
    } else {
        let parts = match entry(dict, "CS", "ColorSpace")? {
            Array(items) => {
                let items: Vec<syntax::Object<'_>> = items.iter().collect();
                let [Name(kind), base, Number(highest), String(colors)] = &items[..] else {
                    return None;
                };
                let highest = u8::try_from(highest.as_i64()).ok()?;
                let is_long =
                    colors.as_bytes().len() >= (usize::from(highest) + 1) * parts_of(base)?;
                (matches!(&**kind, b"I" | b"Indexed") && is_long).then_some(1)?
            }
            space => parts_of(&space)?,
        };
        (parts, number("BPC", "BitsPerComponent")?)
    };
    let is_decodable = match entry(dict, "D", "Decode") {
        None | Some(Null(_)) => true,
        Some(Array(range)) => {
            range.raw_iter().count() == 2 * parts && range.iter::<f32>().count() == 2 * parts
        }
        Some(_) => false,
    };
    let bits = match bits {
        1 => 1,
        2 | 4 | 8 | 16 if !is_mask => bits,
        _ => return None,
    };
    let (width, height) = (number("W", "Width")?, number("H", "Height")?);
    let row = width.checked_mul(bits * parts)?.div_ceil(8);
    row.checked_mul(height)
        .filter(|size| *size > 0 && is_decodable)
}
