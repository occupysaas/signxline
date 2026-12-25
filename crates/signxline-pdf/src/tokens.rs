//! Reads content by the letter of the standard, and refuses what viewers take apart in
//! different ways. hayro reads `-EMC` as a number and the operator that ends marked content.
//! Ghostscript finds no such operator there, and hides all that follows.

use std::io::Read;

use hayro_ccitt::{DecodeSettings, DecoderContext, EncodingMode};
use hayro_syntax::object::{self as syntax, Dict};

use crate::PdfError;
use crate::rewrite::require;

/// All operators of ISO 32000-1. `ID` and `EI` belong to `BI`.
const OPERATORS: [&[u8]; 71] = [
    b"b", b"B", b"b*", b"B*", b"BDC", b"BI", b"BMC", b"BT", b"BX", b"c", b"cm", b"CS", b"cs", b"d",
    b"d0", b"d1", b"Do", b"DP", b"EMC", b"ET", b"EX", b"f", b"F", b"f*", b"G", b"g", b"gs", b"h",
    b"i", b"j", b"J", b"K", b"k", b"l", b"m", b"M", b"MP", b"n", b"q", b"Q", b"re", b"RG", b"rg",
    b"ri", b"s", b"S", b"SC", b"sc", b"SCN", b"scn", b"sh", b"T*", b"Tc", b"Td", b"TD", b"Tf",
    b"Tj", b"TJ", b"TL", b"Tm", b"Tr", b"Ts", b"Tw", b"Tz", b"v", b"w", b"W", b"W*", b"y", b"'",
    b"\"",
];

pub(crate) struct Tokens<'a> {
    content: &'a [u8],
    at: usize,
    /// An operator that isn't in the standard, and shows where the content ends.
    end: &'static [u8],
}

impl<'a> Tokens<'a> {
    pub(crate) fn new(content: &'a [u8], end: &'static [u8]) -> Self {
        Tokens {
            content,
            at: 0,
            end,
        }
    }

    /// The next operator, which must be the one that hayro has found.
    pub(crate) fn expect(&mut self, operator: &[u8]) -> Result<(), PdfError> {
        let found = self.next_word()?;
        let is_known = OPERATORS.contains(&operator) || operator == self.end;
        require(is_known && found == Some(operator))
    }

    /// Whether nothing is left.
    pub(crate) fn is_at_end(&mut self) -> Result<bool, PdfError> {
        Ok(self.next_word()?.is_none())
    }

    /// Goes to the end of an inline image, after its `BI`. All viewers must find the same
    /// end: some read as much as the image needs, and others look for the `EI`. What is
    /// decompressed for that counts towards what is `left`.
    pub(crate) fn skip_image(
        &mut self,
        image: &syntax::Stream<'_>,
        left: &mut usize,
    ) -> Result<(), PdfError> {
        require(self.next_word()? == Some(b"ID"))?;
        let filter = Filter::of(image.dict())?;
        // One white space, and then the data. Only the text filters skip a second one, so
        // for others `\r\n` could be the end of the line or have a byte of the data.
        let has_two = self.content[self.at..].starts_with(b"\r\n");
        require(!has_two || matches!(filter, Filter::Text(_)))?;
        let start = self.at + if has_two { 2 } else { 1 };
        let data = image.raw_data();
        let end = start + data.len();
        require(self.content.get(end..end + 2) == Some(b"EI"))?;
        self.at = end + 2;
        require(self.peek().is_none_or(is_white_space))?;
        require(filter.ends_with(image.dict(), &data, left)?)
    }

    fn peek(&self) -> Option<u8> {
        self.content.get(self.at).copied()
    }

    /// The next word that isn't an operand.
    fn next_word(&mut self) -> Result<Option<&'a [u8]>, PdfError> {
        let mut open: Vec<u8> = Vec::new();
        while let Some(byte) = self.peek() {
            let start = self.at;
            self.at += 1;
            match byte {
                _ if is_white_space(byte) => {}
                b'%' => self.skip_while(|byte| !matches!(byte, b'\r' | b'\n')),
                b'(' => self.skip_string()?,
                b'/' => self.skip_while(is_regular),
                b'[' => open.push(byte),
                b']' => require(open.pop() == Some(b'['))?,
                b'<' if self.peek() == Some(b'<') => {
                    self.at += 1;
                    open.push(byte);
                }
                b'<' => {
                    self.skip_while(|byte| byte.is_ascii_hexdigit() || is_white_space(byte));
                    require(self.peek() == Some(b'>'))?;
                    self.at += 1;
                }
                b'>' => {
                    require(self.peek() == Some(b'>') && open.pop() == Some(b'<'))?;
                    self.at += 1;
                }
                b')' | b'{' | b'}' => return Err(PdfError::CannotRewrite),
                _ => {
                    self.skip_while(is_regular);
                    let word = &self.content[start..self.at];
                    let is_number = word
                        .iter()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.'));
                    if !is_number && !matches!(word, b"true" | b"false" | b"null") {
                        require(open.is_empty())?;
                        return Ok(Some(word));
                    }
                }
            }
        }
        require(open.is_empty())?;
        Ok(None)
    }

    fn skip_while(&mut self, is_part: impl Fn(u8) -> bool) {
        while self.peek().is_some_and(&is_part) {
            self.at += 1;
        }
    }

    fn skip_string(&mut self) -> Result<(), PdfError> {
        let mut depth = 1;
        while depth > 0 {
            match self.peek() {
                Some(b'\\') => self.at += 1,
                Some(b'(') => depth += 1,
                Some(b')') => depth -= 1,
                Some(_) => {}
                None => return Err(PdfError::CannotRewrite),
            }
            self.at += 1;
        }
        Ok(())
    }
}

fn is_white_space(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

fn is_regular(byte: u8) -> bool {
    let is_delimiter = b"()<>[]{}/%".contains(&byte);
    !is_white_space(byte) && !is_delimiter
}

/// A name, or the first one of a list.
fn first_name(object: syntax::Object<'_>) -> Option<syntax::Name<'_>> {
    match object {
        syntax::Object::Name(name) => Some(name),
        syntax::Object::Array(items) => items.iter().next(),
        _ => None,
    }
}

/// An entry of an inline image, by its short or its long name.
fn entry<'a>(dict: &Dict<'a>, short: &str, long: &str) -> Option<syntax::Object<'a>> {
    dict.get(short).or_else(|| dict.get(long))
}

fn number(dict: &Dict<'_>, short: &str, long: &str) -> Option<u32> {
    match entry(dict, short, long)? {
        syntax::Object::Number(number) => u32::try_from(number.as_i64()).ok(),
        _ => None,
    }
}

/// How the data of an inline image starts to be decoded. That alone says where it ends.
enum Filter {
    None,
    /// Text, which ends with this.
    Text(&'static [u8]),
    Flate,
    RunLength,
    Fax,
}

impl Filter {
    /// The other ones are refused: LZW, and JPEG, which has a great many ways to end.
    fn of(dict: &Dict<'_>) -> Result<Filter, PdfError> {
        let Some(filters) = entry(dict, "F", "Filter") else {
            return Ok(Filter::None);
        };
        match first_name(filters).as_deref() {
            Some(b"AHx" | b"ASCIIHexDecode") => Ok(Filter::Text(b">")),
            Some(b"A85" | b"ASCII85Decode") => Ok(Filter::Text(b"~>")),
            Some(b"Fl" | b"FlateDecode") => Ok(Filter::Flate),
            Some(b"RL" | b"RunLengthDecode") => Ok(Filter::RunLength),
            Some(b"CCF" | b"CCITTFaxDecode") => Ok(Filter::Fax),
            _ => Err(PdfError::CannotRewrite),
        }
    }

    /// Whether the data ends where the image does, for each way to look for that.
    fn ends_with(&self, dict: &Dict<'_>, data: &[u8], left: &mut usize) -> Result<bool, PdfError> {
        let has_end = |data: &[u8]| data.windows(2).any(|two| two == b"EI");
        let looks_ended = |data: &[u8]| {
            let mut threes = data.windows(3);
            threes.any(|three| three.starts_with(b"EI") && is_white_space(three[2]))
        };
        if looks_ended(data) {
            return Ok(false);
        }
        // How much of the data is read, and how much comes out of it.
        let (used, size) = match self {
            Filter::None => {
                let size = size(dict).filter(|size| *size <= data.len());
                return Ok(size.is_some_and(|size| data[size..].iter().all(|b| is_white_space(*b))));
            }
            Filter::Text(end) => {
                let text = data.trim_ascii_end().strip_suffix(*end);
                return Ok(text.is_some_and(|text| !text.contains(&b'>') && !has_end(text)));
            }
            Filter::Flate => match inflate(data, left)? {
                Some(found) => found,
                None => return Ok(false),
            },
            Filter::RunLength => match run_length(data) {
                Some(found) => found,
                None => return Ok(false),
            },
            Filter::Fax => return Ok(fax(dict, data).is_some_and(|used| !has_end(&data[used..]))),
        };
        // A viewer that has all it needs can look for the `EI` from there.
        let is_exact = first_size(dict) == Some(size) && !has_end(&data[used..]);
        Ok(is_exact || !has_end(data))
    }
}

/// How many bytes of the data are compressed, and how many they give. `None` if they don't
/// say where they end.
fn inflate(data: &[u8], left: &mut usize) -> Result<Option<(usize, usize)>, PdfError> {
    let mut reader = flate2::bufread::ZlibDecoder::new(data);
    let mut buffer = [0; 8192];
    let mut size = 0;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                size += count;
                *left = left.checked_sub(count).ok_or(PdfError::TooComplex)?;
            }
            Err(_) => return Ok(None),
        }
    }
    let used = usize::try_from(reader.total_in()).map_err(|_| PdfError::TooComplex)?;
    Ok(Some((used, size)))
}

fn run_length(data: &[u8]) -> Option<(usize, usize)> {
    let (mut at, mut size) = (0, 0);
    loop {
        match usize::from(*data.get(at)?) {
            128 => return Some((at + 1, size)),
            length @ 0..128 => {
                at += length + 2;
                size += length + 1;
            }
            length => {
                at += 2;
                size += 257 - length;
            }
        }
    }
}

/// How many bytes of a fax are read for all rows of the image.
fn fax(dict: &Dict<'_>, data: &[u8]) -> Option<usize> {
    struct Rows(u32);
    impl hayro_ccitt::Decoder for Rows {
        fn push_row(&mut self, _: &[u32]) {
            self.0 += 1;
        }
    }

    let params = match entry(dict, "DP", "DecodeParms") {
        Some(syntax::Object::Dict(params)) => params,
        Some(syntax::Object::Array(items)) => items.iter().next()?,
        _ => Dict::empty(),
    };
    let rows = number(dict, "H", "Height")?;
    let settings = DecodeSettings {
        columns: params.get("Columns").unwrap_or(1728),
        rows,
        end_of_block: params.get("EndOfBlock").unwrap_or(true),
        end_of_line: params.get("EndOfLine").unwrap_or(false),
        rows_are_byte_aligned: params.get("EncodedByteAlign").unwrap_or(false),
        encoding: match params.get::<i32>("K").unwrap_or(0) {
            ..0 => EncodingMode::Group4,
            0 => EncodingMode::Group3_1D,
            1.. => EncodingMode::Group3_2D,
        },
        strict: true,
    };
    let mut found = Rows(0);
    let used = hayro_ccitt::decode(data, &mut found, &mut DecoderContext::new(settings)).ok()?;
    (rows > 0 && found.0 == rows && used <= data.len()).then_some(used)
}

/// How many bytes the only filter of an inline image gives, or `None` if there are more
/// filters, or a predictor that adds to them.
fn first_size(dict: &Dict<'_>) -> Option<usize> {
    let filters = entry(dict, "F", "Filter")?;
    let is_only = match filters {
        syntax::Object::Array(items) => items.iter::<syntax::Name<'_>>().count() == 1,
        _ => true,
    };
    let has_params = dict.contains_key("DP") || dict.contains_key("DecodeParms");
    size(dict).filter(|_| is_only && !has_params)
}

/// How many bytes the data of an inline image has when it is decoded, or `None` if that
/// can't be told from the image alone.
fn size(dict: &Dict<'_>) -> Option<usize> {
    let number = |short: &str, long: &str| usize::try_from(number(dict, short, long)?).ok();
    let is_mask = entry(dict, "IM", "ImageMask");
    let bits = if matches!(is_mask, Some(syntax::Object::Boolean(true))) {
        1
    } else {
        let parts = match &*first_name(entry(dict, "CS", "ColorSpace")?)? {
            b"G" | b"DeviceGray" | b"CalGray" | b"I" | b"Indexed" => 1,
            b"RGB" | b"DeviceRGB" | b"CalRGB" => 3,
            b"CMYK" | b"DeviceCMYK" => 4,
            _ => return None,
        };
        number("BPC", "BitsPerComponent")?.checked_mul(parts)?
    };
    let row = number("W", "Width")?.checked_mul(bits)?.div_ceil(8);
    row.checked_mul(number("H", "Height")?)
}
