//! What the filters of a stream do with its data: how much comes out, and whether the data
//! says where it ends. hayro and lopdf decode data without an end as far as it goes, and
//! other viewers give more or less of its last bytes. hayro has no limit for what it
//! decodes. So it gets nothing before this module has decoded the same within a limit.

use flate2::{Decompress, FlushDecompress, Status};
use hayro_ccitt::{DecodeSettings, DecoderContext, EncodingMode};
use hayro_syntax::object::{self as syntax, Dict};
use lopdf::{DecompressError, Stream, dictionary};
use weezl::{BitOrder, LzwStatus};

use crate::PdfError;
use crate::active::length;
use crate::inline::is_space;

/// Counts work towards a limit.
pub(crate) fn spend(left: &mut usize, amount: usize) -> Result<(), PdfError> {
    *left = left.checked_sub(amount).ok_or(PdfError::TooComplex)?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Hex,
    Ascii85,
    Lzw,
    Flate,
    RunLength,
    Fax,
}

/// The short names are for inline images only. JPEG isn't here: content can't have it, and
/// Ghostscript takes the rest of a damaged one in an inline image for operators. That can't be
/// ruled out without a decoder that does the same.
const KINDS: [(Kind, &str, &str); 6] = [
    (Kind::Hex, "AHx", "ASCIIHexDecode"),
    (Kind::Ascii85, "A85", "ASCII85Decode"),
    (Kind::Lzw, "LZW", "LZWDecode"),
    (Kind::Flate, "Fl", "FlateDecode"),
    (Kind::RunLength, "RL", "RunLengthDecode"),
    (Kind::Fax, "CCF", "CCITTFaxDecode"),
];

/// What a filter finds in data.
struct Measured {
    /// How many bytes it gives.
    size: usize,
    /// Where the data says that it ends.
    end: Option<usize>,
}

impl Measured {
    fn whole(size: usize, end: usize) -> Measured {
        Measured {
            size,
            end: Some(end),
        }
    }
}

/// A filter with its parameters.
pub(crate) struct Filter {
    kind: Kind,
    /// Whether its data is a part of the content, as the first filter of an inline image has
    /// it. Then other content follows at once, which a viewer could take for data.
    is_in_content: bool,
    predictor: usize,
    colors: usize,
    bits: usize,
    columns: usize,
    early_change: usize,
    /// With the height of an inline image.
    fax: DecodeSettings,
}

impl Filter {
    /// The filters of a stream or an inline image, in the order in which they decode it.
    /// `None` if viewers don't agree on them. Reading them counts towards what is `left`,
    /// since many streams can share them.
    pub(crate) fn list(
        dict: &Dict<'_>,
        is_inline: bool,
        left: &mut usize,
    ) -> Result<Option<Vec<Filter>>, PdfError> {
        use syntax::Object::{Array, Dict, Name};
        let short = |key| is_inline.then(|| dict.get(key)).flatten();
        let filters = short("F").or_else(|| dict.get("Filter"));
        let params = short("DP").or_else(|| dict.get("DecodeParms"));
        let rows = short("H").or_else(|| dict.get("Height"));
        let rows = rows.and_then(|rows| whole(&rows)).unwrap_or(0);
        // Parameters are for one filter, or in a list as the filters are.
        let is_matched = !matches!(
            (&filters, &params),
            (Some(Name(_)), Some(Array(_))) | (Some(Array(_)), Some(Dict(_)))
        );
        let (Some(names), Some(params)) = (items(filters, left)?, items(params, left)?) else {
            return Ok(None);
        };
        let mut found = Vec::new();
        for (at, name) in names.iter().enumerate() {
            match Filter::read(name, params.get(at), is_inline, rows) {
                Some(filter) => found.push(Filter {
                    is_in_content: is_inline && at == 0,
                    ..filter
                }),
                None => return Ok(None),
            }
        }
        // Some viewers have no parameters otherwise. That is no matter if they say nothing.
        let is_plain = matches!(&found[..], [only] if !is_inline && only.is_plain());
        Ok((is_matched || is_plain).then_some(found))
    }

    fn read(
        name: &syntax::Object<'_>,
        params: Option<&syntax::Object<'_>>,
        is_inline: bool,
        rows: usize,
    ) -> Option<Filter> {
        let syntax::Object::Name(name) = name else {
            return None;
        };
        let is_kind = |(_, short, long): &&(Kind, &str, &str)| {
            **name == *long.as_bytes() || (is_inline && **name == *short.as_bytes())
        };
        let (kind, ..) = *KINDS.iter().find(is_kind)?;
        let params = match params {
            None | Some(syntax::Object::Null(_)) => Dict::empty(),
            Some(syntax::Object::Dict(params)) => params.clone(),
            Some(_) => return None,
        };
        // Ghostscript shows nothing if one of them has the wrong type.
        let number = |key: &str, default: usize| {
            let value = params.get::<syntax::Object<'_>>(key);
            value.map_or(Some(default), |value| whole(&value))
        };
        let flag = |key: &str, default: bool| match params.get::<syntax::Object<'_>>(key) {
            None => Some(default),
            Some(syntax::Object::Boolean(value)) => Some(value),
            Some(_) => None,
        };
        flag("BlackIs1", false)?;
        // hayro takes the height of the image, and other viewers the parameter.
        let declared = number("Rows", 0)?;
        if kind == Kind::Fax && declared == 0 && params.contains_key("Rows") {
            return None;
        }
        let rows = match (rows, declared) {
            (0, rows) if !is_inline => rows,
            (height, rows) if rows == 0 || rows == height => height,
            _ => return None,
        };
        let fax_columns = number("Columns", 1728)?;
        // Any number of them could come out of the data.
        if kind == Kind::Fax && (rows == 0 || fax_columns == 0) {
            return None;
        }
        let filter = Filter {
            kind,
            is_in_content: false,
            predictor: number("Predictor", 1)?,
            colors: number("Colors", 1)?,
            bits: number("BitsPerComponent", 8)?,
            columns: number("Columns", 1)?,
            early_change: number("EarlyChange", 1)?,
            fax: DecodeSettings {
                columns: u32::try_from(fax_columns).ok()?,
                rows: u32::try_from(rows).ok()?,
                end_of_block: flag("EndOfBlock", true)?,
                end_of_line: flag("EndOfLine", false)?,
                rows_are_byte_aligned: flag("EncodedByteAlign", false)?,
                encoding: match params.get::<syntax::Object<'_>>("K") {
                    None => EncodingMode::Group3_1D,
                    Some(syntax::Object::Number(k)) if is_whole(&k) => match k.as_i64() {
                        ..0 => EncodingMode::Group4,
                        0 => EncodingMode::Group3_1D,
                        1.. => EncodingMode::Group3_2D,
                    },
                    Some(_) => return None,
                },
                strict: true,
            },
        };
        let is_usable = match filter.predictor {
            1 => true,
            // hayro counts the bits of a pixel in one byte.
            2 | 10..=15 => {
                matches!(filter.bits, 1 | 2 | 4 | 8 | 16)
                    && matches!(filter.colors.checked_mul(filter.bits), Some(1..256))
                    && filter.columns > 0
            }
            _ => false,
        };
        (is_usable && filter.early_change < 2).then_some(filter)
    }

    /// Whether it decodes text, in which white space means nothing.
    pub(crate) fn is_text(&self) -> bool {
        matches!(self.kind, Kind::Hex | Kind::Ascii85)
    }

    /// Whether it decodes as it does without parameters.
    fn is_plain(&self) -> bool {
        !self.has_predictor() && self.early_change == 1 && self.kind != Kind::Fax
    }

    fn has_predictor(&self) -> bool {
        matches!(self.kind, Kind::Lzw | Kind::Flate) && self.predictor > 1
    }

    /// The bytes of a row, for the predictor.
    fn row(&self) -> Result<usize, PdfError> {
        let bits = self.columns.checked_mul(self.colors * self.bits);
        Ok(bits.ok_or(PdfError::TooComplex)?.div_ceil(8))
    }

    /// What comes out of the data before a predictor puts it together. It counts towards what
    /// is `left`, also if the data is damaged.
    fn measure(&self, data: &[u8], left: &mut usize) -> Result<Measured, PdfError> {
        let is_text = |end: &[u8], is_part: fn(&u8) -> bool| {
            let text = data.trim_ascii_end().strip_suffix(end);
            text.is_some_and(|text| text.iter().all(is_part))
        };
        let is_ended = match self.kind {
            Kind::Hex => is_text(b">", |b| b.is_ascii_hexdigit() || b.is_ascii_whitespace()),
            Kind::Ascii85 => is_text(b"~>", |b| {
                matches!(b, b'!'..=b'u' | b'z') || b.is_ascii_whitespace()
            }),
            Kind::RunLength => {
                return run_length(data, left);
            }
            Kind::Flate => return inflate(data, left, !self.is_in_content),
            Kind::Lzw => return self.unpack(data, left),
            Kind::Fax => return self.read_fax(data, left),
        };
        let size = self.run(data.to_vec(), *left)?.map(|data| data.len());
        spend(left, size.unwrap_or(0))?;
        Ok(Measured {
            size: size.unwrap_or(0),
            end: (is_ended && size.is_some()).then_some(data.trim_ascii_end().len()),
        })
    }

    /// Decodes with lopdf. `None` if it can't.
    fn run(&self, data: Vec<u8>, most: usize) -> Result<Option<Vec<u8>>, PdfError> {
        let name = KINDS.iter().find(|(kind, ..)| *kind == self.kind);
        let mut dict = dictionary! { "Filter" => name.map_or("", |(.., long)| *long) };
        let mut params = dictionary! { "EarlyChange" => self.early_change as i64 };
        if self.has_predictor() {
            params.set("Predictor", self.predictor as i64);
            params.set("Colors", self.colors as i64);
            params.set("BitsPerComponent", self.bits as i64);
            params.set("Columns", self.columns as i64);
        }
        dict.set("DecodeParms", params);
        match Stream::new(dict, data).decompressed_content_with_limit(most) {
            Ok(data) => Ok(Some(data)),
            Err(lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. })) => {
                Err(PdfError::TooComplex)
            }
            Err(_) => Ok(None),
        }
    }

    /// The decoded data, or `None` if it is damaged or has no end. It counts towards what
    /// is `left`, and more is `TooComplex` before it takes any memory.
    pub(crate) fn decode(
        &self,
        data: Vec<u8>,
        left: &mut usize,
    ) -> Result<Option<Vec<u8>>, PdfError> {
        if self.has_predictor() && self.row()? > *left {
            return Err(PdfError::TooComplex);
        }
        // A predictor makes it no longer.
        let found = self.measure(&data, left)?;
        match found.end {
            Some(_) => self.run(data, found.size),
            None => Ok(None),
        }
    }

    /// Whether the data gives exactly this many bytes, and nothing comes after its end. A
    /// viewer that is done earlier takes the rest for operators.
    pub(crate) fn gives(
        &self,
        data: &[u8],
        bytes: usize,
        left: &mut usize,
    ) -> Result<bool, PdfError> {
        let found = self.measure(data, left)?;
        let rest = found.end.and_then(|end| data.get(end..));
        let is_last =
            rest.is_some_and(|rest| is_space(rest) || (rest.is_empty() && !self.is_in_content));
        Ok(is_last && found.size == self.unpredicted(bytes)?)
    }

    /// How many bytes a predictor makes this many of. Its last row can be a part of one.
    fn unpredicted(&self, bytes: usize) -> Result<usize, PdfError> {
        // Each row of a PNG says first how it is predicted.
        let rows = if self.has_predictor() && self.predictor >= 10 {
            bytes.div_ceil(self.row()?)
        } else {
            0
        };
        Ok(bytes.saturating_add(rows))
    }

    /// How much of the data a viewer has to read to get this many bytes out of it. It gives
    /// that many.
    pub(crate) fn needs(
        &self,
        data: &[u8],
        bytes: usize,
        left: &mut usize,
    ) -> Result<usize, PdfError> {
        let bytes = self.unpredicted(bytes)?;
        let (mut least, mut most) = (0, data.len());
        while least < most {
            let middle = usize::midpoint(least, most);
            spend(left, middle)?;
            if self.measure(&data[..middle], left)?.size >= bytes {
                most = middle;
            } else {
                least = middle + 1;
            }
        }
        Ok(least)
    }

    fn unpack(&self, data: &[u8], left: &mut usize) -> Result<Measured, PdfError> {
        // As lopdf does it.
        let mut decoder = if self.early_change == 1 {
            weezl::decode::Decoder::with_tiff_size_switch(BitOrder::Msb, 8)
        } else {
            weezl::decode::Decoder::new(BitOrder::Msb, 8)
        };
        let mut buffer = [0; 8192];
        let (mut read, mut size) = (0, 0);
        loop {
            // With more than a byte it would read ahead, and not tell where the end is.
            let Some(byte) = data.get(read..=read) else {
                return Ok(Measured { size, end: None });
            };
            let step = decoder.decode_bytes(byte, &mut buffer);
            read += step.consumed_in;
            size += step.consumed_out;
            spend(left, step.consumed_out)?;
            match step.status {
                Ok(LzwStatus::Ok) => {}
                Ok(LzwStatus::Done) => return Ok(Measured::whole(size, read)),
                Ok(LzwStatus::NoProgress) | Err(_) => return Ok(Measured { size, end: None }),
            }
        }
    }

    /// Counts whole rows. A row can be a few bits long and very wide, so the size is counted
    /// before.
    fn read_fax(&self, data: &[u8], left: &mut usize) -> Result<Measured, PdfError> {
        struct Rows(u32);
        impl hayro_ccitt::Decoder for Rows {
            fn push_row(&mut self, _: &[u32]) {
                self.0 += 1;
            }
        }

        let row = self.fax.columns.div_ceil(8) as usize;
        spend(left, row.saturating_mul(self.fax.rows as usize))?;
        let mut found = Rows(0);
        let result = hayro_ccitt::decode(data, &mut found, &mut DecoderContext::new(self.fax));
        let is_whole = self.fax.rows > 0 && found.0 == self.fax.rows;
        // Poppler looks for a mark after the last row. Without one it takes the `EI` of an
        // inline image for a part of the data.
        let is_marked = |end: &usize| !self.is_in_content || ends_with_mark(&data[..*end]);
        let end = result.ok().filter(|end| is_whole && is_marked(end));
        Ok(Measured {
            size: row * found.0 as usize,
            end,
        })
    }
}

/// Whether fax data ends with the mark for the end of a block, eleven zeros and a one, twice.
/// Zeros up to the next byte can come after it.
fn ends_with_mark(data: &[u8]) -> bool {
    let last = data.iter().rev().take(4).rev();
    let last = last.fold(0, |bits, byte| bits << 8 | u32::from(*byte));
    last != 0 && (last >> last.trailing_zeros()) & 0xff_ffff == 0x00_1001
}

/// An object, or the items if it is a list. `None` if hayro leaves some out, because it can't
/// read them. Each counts towards what is `left` before it is kept: many can be the same large
/// object.
fn items<'a>(
    object: Option<syntax::Object<'a>>,
    left: &mut usize,
) -> Result<Option<Vec<syntax::Object<'a>>>, PdfError> {
    let list = match object {
        None | Some(syntax::Object::Null(_)) => return Ok(Some(Vec::new())),
        Some(syntax::Object::Array(list)) => list,
        Some(object) => {
            spend(left, length(&object))?;
            return Ok(Some(vec![object]));
        }
    };
    let mut items = Vec::new();
    for item in list.iter::<syntax::Object<'_>>() {
        spend(left, length(&item))?;
        items.push(item);
    }
    Ok((items.len() == list.raw_iter().count()).then_some(items))
}

/// A number that isn't negative and has no fraction.
pub(crate) fn whole(object: &syntax::Object<'_>) -> Option<usize> {
    match object {
        syntax::Object::Number(number) if is_whole(number) => usize::try_from(number.as_i64()).ok(),
        _ => None,
    }
}

pub(crate) fn is_whole(number: &syntax::Number) -> bool {
    number.as_f64().fract() == 0.0
}

/// How much Flate data gives, and whether its decoder comes to its end. At the end of the
/// input, a reader of flate2 returns as if it had. Viewers don't mind a wrong checksum, or none,
/// but in an inline image they could take what follows for it.
fn inflate(data: &[u8], left: &mut usize, may_lack_sum: bool) -> Result<Measured, PdfError> {
    let mut run = |data: &[u8], has_header: bool| {
        let mut decoder = Decompress::new(has_header);
        let mut buffer = [0; 8192];
        loop {
            let read = decoder.total_in();
            let size = decoder.total_out();
            let rest = &data[usize::try_from(read).map_err(|_| PdfError::TooComplex)?..];
            let status = decoder.decompress(rest, &mut buffer, FlushDecompress::None);
            let more = usize::try_from(decoder.total_out() - size);
            let is_stuck = decoder.total_in() == read && more == Ok(0);
            spend(left, more.map_err(|_| PdfError::TooComplex)?)?;
            let size = usize::try_from(decoder.total_out()).map_err(|_| PdfError::TooComplex)?;
            match status {
                Ok(Status::StreamEnd) => {
                    let read = usize::try_from(decoder.total_in());
                    let read = read.map_err(|_| PdfError::TooComplex)?;
                    return Ok(Measured::whole(size, read));
                }
                Ok(_) if !is_stuck => {}
                Ok(_) | Err(_) => return Ok(Measured { size, end: None }),
            }
        }
    };
    let Some((header, body)) = data.split_first_chunk() else {
        return Ok(Measured { size: 0, end: None });
    };
    // The method, and no dictionary.
    if header[0] & 15 != 8 || header[1] & 32 != 0 || !u16::from_be_bytes(*header).is_multiple_of(31)
    {
        return Ok(Measured { size: 0, end: None });
    }
    let found = run(data, true)?;
    if found.end.is_some() || !may_lack_sum {
        return Ok(found);
    }
    // hayro takes the header for a part of the data first.
    run(data, false)?;
    run(body, false)
}

/// How much run-length data gives, and where it ends. It counts towards what is `left`.
fn run_length(data: &[u8], left: &mut usize) -> Result<Measured, PdfError> {
    let (mut at, mut size) = (0, 0);
    while let Some(length) = data.get(at).map(|byte| usize::from(*byte)) {
        let (read, more) = match length {
            128 => return Ok(Measured::whole(size, at + 1)),
            0..128 => (length + 2, (length + 1).min(data.len() - at - 1)),
            _ => (2, 257 - length),
        };
        spend(left, more)?;
        size += more;
        at += read;
    }
    Ok(Measured { size, end: None })
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::write::ZlibEncoder;
    use hayro_syntax::object::FromBytes;

    use super::*;

    fn filter(entries: &str) -> Filter {
        let dict = format!("<<{entries}>>");
        let dict = Dict::from_bytes(dict.as_bytes()).expect("the dictionary");
        let found = Filter::list(&dict, true, &mut 10_000).expect("no limit");
        found.expect("the filters").pop().expect("a filter")
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Default::default());
        encoder.write_all(data).expect("the data");
        encoder.finish().expect("the data")
    }

    fn size(filter: &Filter, data: &[u8], left: usize) -> Result<(bool, usize), PdfError> {
        let mut rest = left;
        let found = filter.measure(data, &mut rest)?;
        Ok((found.end.is_some(), left - rest))
    }

    /// What is decoded counts, whether the data is damaged or not.
    #[test]
    fn decoding_stops_at_the_limit() {
        let flate = filter("/F /Fl");
        let bomb = zlib(&[b' '; 100_000]);
        assert_eq!(size(&flate, &bomb, 100_000), Ok((true, 100_000)));
        assert_eq!(size(&flate, &bomb, 99_999), Err(PdfError::TooComplex));
        let cut = &bomb[..bomb.len() - 10];
        let (is_whole, spent) = size(&flate, cut, 1_000_000).expect("no limit");
        assert!(!is_whole && spent > 50_000);
        assert_eq!(size(&flate, cut, 50_000), Err(PdfError::TooComplex));
        let run = [&[129, b' '].repeat(100)[..], &[128]].concat();
        let run_length = filter("/F /RL");
        assert_eq!(size(&run_length, &run, 12_800), Ok((true, 12_800)));
        assert_eq!(size(&run_length, &run, 12_799), Err(PdfError::TooComplex));
    }

    /// If the checksum is wrong, hayro takes the header for a part of the data. The one here
    /// starts a block without compression, and a bomb comes after that. Behind the header is
    /// a longer block, which has the bomb in it.
    #[test]
    fn other_way_to_decode_counts() {
        const LENGTH: usize = 0xfe63;
        let mut data = vec![0x78, 0x9c, 0x01, 0x63, 0xfe, 0x9c, 0x01];
        data.resize(5 + 0x019c, 0);
        data.extend_from_slice(&zlib(&[b' '; 100_000])[2..]);
        data.resize(7 + LENGTH, 0);
        let flate = Filter {
            is_in_content: false,
            ..filter("/F /Fl")
        };
        let spent = 2 * LENGTH + 0x019c + 100_000;
        assert_eq!(size(&flate, &data, 1_000_000), Ok((true, spent)));
        assert_eq!(size(&flate, &data, spent - 1), Err(PdfError::TooComplex));
        let decoded = flate.decode(data, &mut 1_000_000).expect("no limit");
        assert_eq!(decoded.map(|data| data.len()), Some(LENGTH));
    }

    #[test]
    fn fax_streams_need_a_row_limit() {
        for (entries, expected) in [
            ("", None),
            ("/Height 0", None),
            ("/DecodeParms << /Rows 0 >>", None),
            ("/DecodeParms << /Rows 8 >>", Some(8)),
            ("/Height 9 /DecodeParms << /Rows 8 >>", None),
        ] {
            let data = format!("<< /Filter /CCITTFaxDecode {entries} >>");
            let dict = Dict::from_bytes(data.as_bytes()).expect("dictionary");
            let filters = Filter::list(&dict, false, &mut 10_000).expect("budget");
            assert_eq!(filters.map(|list| list[0].fax.rows), expected, "{entries}");
        }
    }

    #[test]
    fn rows_count_before_they_are_read() {
        let fax = |columns: u32, rows: u32| {
            let params = format!("<</K -1 /Columns {columns} /EndOfBlock false>>");
            filter(&format!("/F /CCF /H {rows} /DP {params}"))
        };
        // Each bit is a white row.
        let rows = [0xff; 10];
        let without_mark = size(&fax(8000, 80), &rows, 80_000);
        assert_eq!(without_mark, Ok((false, 80_000)));
        assert_eq!(
            size(&fax(8000, 80), &rows, 79_999),
            Err(PdfError::TooComplex)
        );
        assert_eq!(size(&fax(8, 81), &rows, 80_000), Ok((false, 81)));
        let most = fax(u32::MAX, u32::MAX);
        assert_eq!(size(&most, &[], 1 << 40), Err(PdfError::TooComplex));
        let png = filter("/F /Fl /DP <</Predictor 15 /Columns 80000>>");
        let result = png.decode(zlib(b""), &mut 79_999);
        assert_eq!(result, Err(PdfError::TooComplex));
    }

    /// Many streams can share them.
    #[test]
    fn parameters_count() {
        let dict = format!("<</F [/Fl] /DP [{}]>>", "null ".repeat(1000));
        let dict = Dict::from_bytes(dict.as_bytes()).expect("the dictionary");
        let enough = 1002 * length(&syntax::Object::Null(syntax::Null));
        for (mut left, is_enough) in [(enough, true), (enough / 2, false)] {
            let result = Filter::list(&dict, true, &mut left);
            assert_eq!(result.is_ok_and(|found| found.is_some()), is_enough);
        }
    }

    /// The limit stops the count, before it can be too large for its type.
    #[test]
    fn run_length_data_counts_as_it_is_read() {
        let data = [129, 0].repeat(1000);
        let mut left = 128 * 10 + 1;
        assert!(matches!(
            run_length(&data, &mut left),
            Err(PdfError::TooComplex)
        ));
        assert_eq!(left, 1);
    }

    /// A viewer that has the image looks for its end from there.
    #[test]
    fn data_is_measured_with_a_predictor() {
        let data = [&zlib(b"0123456789abcdef")[..], b"\n"].concat();
        let needs = |params: &str, bytes: usize| {
            let filter = filter(&format!("/F /Fl /DP <<{params}>>"));
            filter.needs(&data, bytes, &mut 100_000).expect("no limit")
        };
        let whole = needs("", 16);
        assert!(whole <= data.len() - 4 && needs("", 1) < whole);
        // Four rows of three bytes, each with one more before it.
        assert_eq!(needs("/Predictor 12 /Columns 3", 12), whole);
        assert!(needs("/Predictor 12 /Columns 3", 9) < whole);
        assert_eq!(needs("/Predictor 2 /Columns 4", 16), whole);

        let gives = |params: &str, bytes: usize| {
            let filter = filter(&format!("/F /Fl /DP <<{params}>>"));
            filter.gives(&data, bytes, &mut 100_000).expect("no limit")
        };
        assert!(gives("", 16) && !gives("", 15) && !gives("", 17));
        assert!(gives("/Predictor 12 /Columns 3", 12));
        assert!(!gives("/Predictor 12 /Columns 3", 13));
        // Ghostscript's rows aren't those of a bitmap, and the last one can be a part.
        assert!(gives("/Predictor 12 /Columns 9", 14));
    }
}
