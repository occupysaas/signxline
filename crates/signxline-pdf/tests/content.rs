//! Which content `flatten` and `draw` accept, on pages and in what pages draw. Viewers must
//! read all of it alike, so that everybody sees what the page images show.

mod common;

use std::sync::LazyLock;

use common::{Page, add_form, add_resource, add_widget, nest, page_mut};
use lopdf::{Dictionary, Object, ObjectId, Stream, dictionary};
use signxline_fonts::Fonts;
use signxline_pdf::{Document, Meta, PdfError};

static FONTS: LazyLock<Fonts> = LazyLock::new(|| Fonts::load(None).expect("the fonts"));

const UPRIGHT: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
const REFUSED: Result<(), PdfError> = Err(PdfError::CannotRewrite);
const TOO_MUCH: Result<(), PdfError> = Err(PdfError::TooComplex);

fn one_page() -> lopdf::Document {
    common::document(&[Page::default()])
}

/// Flattens a field into the first page and, in the file as it is, draws the stamp.
#[track_caller]
fn assert_both(doc: &lopdf::Document, expected: &Result<(), PdfError>, case: &str) {
    let open = |doc| Document::open(common::save_classic(doc)).expect("the file must open");
    let meta = Meta {
        envelope_id: "1".into(),
        audit_hash: None,
        stamp: true,
    };
    let drawn = open(doc.clone()).draw(&[], &FONTS, &meta).map(|_| ());
    assert_eq!(&drawn, expected, "draw: {case}");
    let mut doc = doc.clone();
    let look = add_form(&mut doc, UPRIGHT, "0 0 99 99 re f");
    add_widget(&mut doc, 1, [100.0, 100.0, 300.0, 200.0], look);
    let flat = open(doc).flatten().map(|_| ());
    assert_eq!(&flat, expected, "flatten: {case}");
}

fn set_content(doc: &mut lopdf::Document, page: u32, content: Stream) -> ObjectId {
    let content = doc.add_object(content);
    page_mut(doc, page).set("Contents", content);
    content
}

fn plain(content: impl Into<Vec<u8>>) -> Stream {
    Stream::new(Dictionary::new(), content.into())
}

/// The content on a page, and in a form that the page doesn't even use.
#[track_caller]
fn assert_content(content: &[u8], expected: &Result<(), PdfError>) {
    let case: String = String::from_utf8_lossy(content).chars().take(150).collect();
    let mut doc = one_page();
    set_content(&mut doc, 1, plain(content));
    assert_both(&doc, expected, &format!("page: {case}"));
    let mut doc = one_page();
    let form = add_form(&mut doc, UPRIGHT, "");
    let stream = doc.get_object_mut(form).and_then(Object::as_stream_mut);
    stream.expect("the form").set_content(content.into());
    add_resource(&mut doc, 1, "XObject", "X", form);
    assert_both(&doc, expected, &format!("form: {case}"));
}

/// Each operator of the standard with its operands.
const OPERATORS: [(&str, &str); 68] = [
    ("b", ""),
    ("B", ""),
    ("b*", ""),
    ("B*", ""),
    ("BDC", "/A <</B 1>>"),
    ("BMC", "/A"),
    ("BT", ""),
    ("BX", ""),
    ("c", "1 2 3 4 5 6"),
    ("cm", "1 0 0 1 0 0"),
    ("CS", "/DeviceRGB"),
    ("cs", "/DeviceRGB"),
    ("d", "[1] 0"),
    ("d0", "1 0"),
    ("d1", "1 0 0 0 1 1"),
    ("Do", "/A"),
    ("DP", "/A /B"),
    ("ET", ""),
    ("EX", ""),
    ("f", ""),
    ("F", ""),
    ("f*", ""),
    ("G", "1"),
    ("g", "1"),
    ("gs", "/A"),
    ("h", ""),
    ("i", "1"),
    ("j", "1"),
    ("J", "1"),
    ("K", "0 0 0 1"),
    ("k", "0 0 0 1"),
    ("l", "1 2"),
    ("m", "1 2"),
    ("M", "1"),
    ("MP", "/A"),
    ("n", ""),
    ("re", "1 2 3 4"),
    ("RG", "1 0 0"),
    ("rg", "1 0 0"),
    ("ri", "/Perceptual"),
    ("s", ""),
    ("S", ""),
    ("SC", "1"),
    ("sc", "1"),
    ("SCN", "1"),
    ("scn", "1"),
    ("sh", "/A"),
    ("T*", ""),
    ("Tc", "1"),
    ("Td", "1 2"),
    ("TD", "1 2"),
    ("Tf", "/F1 9"),
    ("Tj", "(a)"),
    ("TJ", "[(a) 1]"),
    ("TL", "1"),
    ("Tm", "1 0 0 1 0 0"),
    ("Tr", "1"),
    ("Ts", "1"),
    ("Tw", "1"),
    ("Tz", "1"),
    ("v", "1 2 3 4"),
    ("w", "1"),
    ("W", ""),
    ("W*", ""),
    ("y", "1 2 3 4"),
    ("'", "(a)"),
    ("\"", "1 2 (a)"),
    ("q", ""),
];

/// Poppler stops reading at an operator with too few operands, and hayro at a path with
/// wrong ones. Then only some show what comes later, such as a flattened field.
#[test]
fn operators_need_their_operands() {
    for (operator, right) in OPERATORS {
        let end = match operator {
            "BDC" | "BMC" => "EMC",
            "BT" => "ET",
            _ => "n",
        };
        let content = |operands: &str| format!("{operands} {operator} {end}").into_bytes();
        assert_content(&content(right), &Ok(()));
        // A colour has as many as its colour space has parts.
        let is_color = matches!(operator, "SC" | "sc" | "SCN" | "scn");
        let expected = if is_color { REFUSED } else { Ok(()) };
        assert_content(&content(&format!("5 {right}")), &expected);
        // None of them has a space inside.
        let operands: Vec<&str> = right.split_whitespace().collect();
        for at in 0..operands.len().min(6) {
            if !right.contains("(a) 1") && !right.contains("<<") {
                assert_content(&content(&operands[at + 1..].join(" ")), &REFUSED);
                let mut wrong = operands.clone();
                wrong[at] = if wrong[at] == "<61>" { "1" } else { "<61>" };
                if !matches!(wrong[at], "1") && operands[at] != "(a)" {
                    assert_content(&content(&wrong.join(" ")), &REFUSED);
                }
            }
        }
        if !operands.is_empty() {
            assert_content(&content(""), &REFUSED);
        }
    }
    for (content, expected) in [
        ("/Pattern cs 1 0 0 /A scn", REFUSED),
        ("1 2 3 4 5 scn", REFUSED),
        ("1 /A 1 scn", REFUSED),
        ("/A /B scn", REFUSED),
        ("[1] scn", REFUSED),
        ("/A sc", REFUSED),
        ("/OC BDC EMC", REFUSED),
        ("/OC 5 BDC EMC", REFUSED),
        ("[(a) 1] Tj", REFUSED),
        ("(a) TJ", REFUSED),
    ] {
        assert_content(content.as_bytes(), &expected);
    }
}

/// Only some viewers count marked content that a form ends and that the page began.
#[test]
fn marked_content_ends_where_it_began() {
    let mut doc = one_page();
    set_content(&mut doc, 1, plain("EMC /A BMC EMC EMC"));
    assert_both(&doc, &Ok(()), "page");
    for way in common::WAYS {
        for (content, expected) in [
            ("EMC", REFUSED),
            ("EMC /A BMC", REFUSED),
            ("/A BMC EMC EMC", REFUSED),
            ("/A BMC EMC", Ok(())),
        ] {
            let mut doc = one_page();
            nest(&mut doc, way, content);
            assert_both(&doc, &expected, &format!("{content}, {way}"));
        }
    }
}

/// Ghostscript takes the data of an inline image for operators if the content around it hides
/// the image. In a form that can begin a layer, which then hides what is drawn later.
#[test]
fn nested_content_with_an_image_has_no_marks() {
    let image = |data: &str| format!("BI /W 4 /H 4 /BPC 8 /CS /G ID {data:16} EI");
    for (content, expected) in [
        (image(" (/A Do Q W n"), Ok(())),
        (image("/OC /H BDC"), REFUSED),
        (image("/A BMC"), REFUSED),
        (image("EMC"), REFUSED),
        (image("(") + "[() /OC /H BDC ()] TJ", REFUSED),
        (image("(") + "() Tj [(BDC)] TJ", REFUSED),
        ("/A BMC EMC ".to_owned() + &image("a"), REFUSED),
    ] {
        for way in common::WAYS {
            let mut doc = one_page();
            nest(&mut doc, way, &content);
            assert_both(&doc, &expected, &format!("{content}, {way}"));
        }
    }
}

fn inline(entries: &str, data: &[u8]) -> Vec<u8> {
    [b"BI ", entries.as_bytes(), b" ID ", data, b" EI"].concat()
}

const GRAY: &str = "/W 1 /H 1 /BPC 8 /CS /G";

/// Viewers take the first or the last, and the short or the long name.
#[test]
fn entries_of_inline_images_are_there_once() {
    let mask = "/W 8 /H 1 /IM true";
    for (entries, expected) in [
        (GRAY.to_owned(), Ok(())),
        (format!("{GRAY} /I false /D [0 1]"), Ok(())),
        (format!("{GRAY} /Width 1"), REFUSED),
        (format!("{GRAY} /W 1"), REFUSED),
        (format!("{GRAY} /#57 1"), REFUSED),
        (format!("{GRAY} /Wi#64th 1"), REFUSED),
        (format!("{GRAY} /Height 1"), REFUSED),
        (format!("{GRAY} /BitsPerComponent 8"), REFUSED),
        (format!("{GRAY} /ColorSpace /G"), REFUSED),
        (format!("{GRAY} /D [0 1] /Decode [0 1]"), REFUSED),
        (format!("{GRAY} /I true /Interpolate true"), REFUSED),
        (format!("{mask} /ImageMask true"), REFUSED),
        (mask.to_owned(), Ok(())),
    ] {
        assert_content(&inline(&entries, b"a"), &expected);
    }
    for (entries, expected) in [
        ("/F /AHx", Ok(())),
        ("/F [/AHx] /DP [null]", Ok(())),
        ("/F [/AHx] /DP <<>>", REFUSED),
        ("/F /AHx /Filter /AHx", REFUSED),
        ("/F /AHx /DP null /DecodeParms null", REFUSED),
        ("/F /AHx /DP <</Predictor 1 /Predictor 1>>", REFUSED),
    ] {
        assert_content(&inline(&format!("{GRAY} {entries}"), b"61>"), &expected);
    }
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut stream = plain(data);
    // Never left as it is, as with little data.
    stream.compress().expect("the data");
    if stream.dict.has(b"Filter") {
        return stream.content;
    }
    let length = u16::try_from(data.len()).expect("a short text");
    let (mut low, mut high) = (1_u32, 0_u32);
    for byte in data {
        low = (low + u32::from(*byte)) % 65521;
        high = (high + low) % 65521;
    }
    let (size, complement) = (length.to_le_bytes(), (!length).to_le_bytes());
    let sum = ((high << 16) | low).to_be_bytes();
    [&[0x78, 0x01, 1], &size[..], &complement, data, &sum].concat()
}

/// The first of many images whose data has `EI` where `is_there` says.
fn with_mark(
    encode: impl Fn(&[u8]) -> Vec<u8>,
    is_there: impl Fn(usize, usize) -> bool,
) -> Vec<u8> {
    let mut seed = 1_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as u8
    };
    for _ in 0..1_000_000 {
        let rows = (0..16).flat_map(|_| [2, next(), next(), next(), next()]);
        let data = encode(&rows.collect::<Vec<u8>>());
        let mut marks = data.windows(3).enumerate();
        let is_mark = |three: &[u8]| three.starts_with(b"EI") && three[2] > b' ';
        if let Some((at, _)) = marks.find(|(_, three)| is_mark(three))
            && is_there(at, data.len())
            && !data
                .windows(3)
                .skip(at + 1)
                .any(|three| three.starts_with(b"EI"))
            && !data.ends_with(b"EI")
        {
            return data;
        }
    }
    panic!("no such data");
}

/// Ghostscript writes small images like this. `EI` in the data does no harm if a viewer has
/// the whole image when it starts to look for it.
#[test]
fn inline_images_with_a_predictor() {
    let png = "/F /Fl /DP <</Predictor 15 /Columns 4>>";
    let image = "/W 4 /H 16 /BPC 8 /CS /G";
    let inside = with_mark(zlib, |at, length| at > 4 && at + 12 < length);
    let in_the_sum = with_mark(zlib, |at, length| at + 5 > length);
    for (entries, data, expected) in [
        (format!("{image} {png}"), &inside, Ok(())),
        (format!("{image} {png}"), &in_the_sum, REFUSED),
        // More or fewer than the image needs.
        (
            "/W 4 /H 15 /BPC 8 /CS /G ".to_owned() + png,
            &inside,
            REFUSED,
        ),
        (
            "/W 4 /H 3 /BPC 8 /CS /G ".to_owned() + png,
            &inside,
            REFUSED,
        ),
        (
            "/W 4 /H 17 /BPC 8 /CS /G ".to_owned() + png,
            &inside,
            REFUSED,
        ),
        // Each row of 5 bytes is one of the image, or they are none.
        (
            "/W 5 /H 16 /BPC 8 /CS /G /F /Fl /DP <</Predictor 2 /Columns 5>>".into(),
            &inside,
            Ok(()),
        ),
        ("/W 5 /H 16 /BPC 8 /CS /G /F /Fl".into(), &inside, Ok(())),
        ("/W 5 /H 17 /BPC 8 /CS /G /F /Fl".into(), &inside, REFUSED),
        // The size isn't known.
        (
            format!("/W 4 /H 16 /BPC 8 /CS /Own {png}"),
            &inside,
            REFUSED,
        ),
        (format!("/W 4 /H 16 /BPC 3 /CS /G {png}"), &inside, REFUSED),
    ] {
        assert_content(&inline(&entries, data), &expected);
    }
}

/// Codes of 9 bits. The table is emptied before they would get longer.
fn lzw(data: &[u8]) -> Vec<u8> {
    let mut codes = Vec::new();
    for part in data.chunks(200) {
        codes.push(256);
        codes.extend(part.iter().map(|byte| u32::from(*byte)));
    }
    codes.push(257);
    let bits = codes
        .iter()
        .flat_map(|code| (0..9).rev().map(move |bit| code >> bit & 1));
    let bits: Vec<u32> = bits.collect();
    let byte = |bits: &[u32]| (0..8).fold(0, |byte, at| byte << 1 | bits.get(at).unwrap_or(&0));
    bits.chunks(8).map(|bits| byte(bits) as u8).collect()
}

fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut text = Vec::new();
    for part in data.chunks(4) {
        let mut four = [0; 4];
        four[..part.len()].copy_from_slice(part);
        let value = u32::from_be_bytes(four);
        let digits = (0..5)
            .rev()
            .map(|at| b'!' + (value / 85_u32.pow(at) % 85) as u8);
        text.extend(digits.take(part.len() + 1));
    }
    text.extend_from_slice(b"~>");
    text
}

fn hex(data: &[u8]) -> Vec<u8> {
    let digits: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{digits}>").into_bytes()
}

/// Each part on its own, as it is.
fn run_length(data: &[u8]) -> Vec<u8> {
    let parts = data.chunks(128);
    let mut runs: Vec<u8> = parts
        .flat_map(|part| [&[part.len() as u8 - 1], part].concat())
        .collect();
    runs.push(128);
    runs
}

type Encode = fn(&[u8]) -> Vec<u8>;

const FILTERS: [(&str, &str, Encode); 5] = [
    ("ASCIIHexDecode", "AHx", hex),
    ("ASCII85Decode", "A85", ascii85),
    ("LZWDecode", "LZW", lzw),
    ("FlateDecode", "Fl", zlib),
    ("RunLengthDecode", "RL", run_length),
];

#[test]
fn inline_images_of_each_filter() {
    // With `>` in the text, which only ends other text.
    let pixels = b"\x5a\x80\x4d\xf1 of 16 pixel";
    assert!(ascii85(pixels)[..18].contains(&b'>'));
    for (_, filter, encode) in FILTERS {
        let entries = format!("/W 16 /H 1 /BPC 8 /CS /G /F /{filter}");
        let data = encode(pixels);
        assert_content(&inline(&entries, &data), &Ok(()));
        for end in 0..data.len() {
            assert_content(&inline(&entries, &data[..end]), &REFUSED);
        }
        for (rest, expected) in [("\n", Ok(())), ("a", REFUSED), (" EMC", REFUSED)] {
            let data = [&data[..], rest.as_bytes()].concat();
            assert_content(&inline(&entries, &data), &expected);
        }
        // Compressed, and then written as text.
        let entries = format!("/W 16 /H 1 /BPC 8 /CS /G /F [/A85 /{filter}]");
        assert_content(&inline(&entries, &ascii85(&data)), &Ok(()));
        let cut = ascii85(&data[..data.len() - 6]);
        assert_content(&inline(&entries, &cut), &REFUSED);
    }
    for entry in ["/EarlyChange 0", "/EarlyChange 1", ""] {
        let entries = format!("/W 16 /H 1 /BPC 8 /CS /G /F /LZW /DP <<{entry}>>");
        assert_content(&inline(&entries, &lzw(pixels)), &Ok(()));
    }

    // Ghostscript takes the rest of a damaged one for operators.
    let jpeg = b"\xff\xd8 Q EMC \xff\xd9";
    assert_content(&inline("/W 8 /H 8 /BPC 8 /CS /G /F /DCT", jpeg), &REFUSED);
}

/// Without the mark at its end, poppler reads on after the image.
#[test]
fn inline_faxes_have_a_mark_at_the_end() {
    let image = |params: &str, data: &[u8], expected: &Result<(), PdfError>| {
        let entries = format!("/W 8 /H 2 /IM true /F /CCF /DP <<{params} /Columns 8>>");
        assert_content(&inline(&entries, data), expected);
    };
    // Two white rows.
    let whole = [0xc0, 0x04, 0x00, 0x40];
    image("/K -1", &whole, &Ok(()));
    image("/K -1", &[&whole[..], b"\n"].concat(), &Ok(()));
    image("/K -1", &[&whole[..], b"a"].concat(), &REFUSED);
    image("/K -1", &whole[..3], &REFUSED);
    image("/K -1", &whole[..1], &REFUSED);
    image("/K 0", &[0b1001_1100, 0b1100_0000], &REFUSED);
}

/// A form or a page whose encoded content is cut off at any byte.
#[test]
fn encoded_content_has_an_end() {
    let content = b"0 0 9 9 re f % and more bytes, so that all have something to do. /A BMC EMC ";
    let both = |filter: &str, data: Vec<u8>, expected: &Result<(), PdfError>, case: &str| {
        let mut stream = plain(data);
        stream.dict.set("Filter", filter);
        let mut doc = one_page();
        set_content(&mut doc, 1, stream.clone());
        assert_both(&doc, expected, &format!("page, {filter}, {case}"));
        let mut doc = one_page();
        let form = add_form(&mut doc, UPRIGHT, "");
        let object = doc.get_object_mut(form).and_then(Object::as_stream_mut);
        let object = object.expect("the form");
        object.set_content(stream.content);
        object.dict.set("Filter", filter);
        add_resource(&mut doc, 1, "XObject", "X", form);
        assert_both(&doc, expected, &format!("form, {filter}, {case}"));
    };
    for (filter, _, encode) in FILTERS {
        let data = encode(content);
        both(filter, data.clone(), &Ok(()), "whole");
        both(filter, [&data[..], b"\n"].concat(), &Ok(()), "line break");
        // Without the checksum it is whole for all viewers.
        let sum = if filter == "FlateDecode" { 4 } else { 0 };
        // Without any data it is empty.
        for end in 1..data.len() - sum {
            both(filter, data[..end].into(), &REFUSED, &format!("{end}"));
        }
        for end in data.len() - sum..data.len() {
            both(filter, data[..end].into(), &Ok(()), &format!("{end}"));
        }
    }
    let mut data = zlib(content);
    *data.last_mut().expect("the checksum") ^= 1;
    both("FlateDecode", data, &Ok(()), "wrong checksum");
}

/// hayro would make room for one such row before it reads any data.
#[test]
fn row_that_only_the_parameters_have_is_refused() {
    let params = dictionary! {
        "Predictor" => 15, "Columns" => 1_i64 << 31, "Colors" => 5,
    };
    let mut content = plain(zlib(b""));
    content.dict.set("Filter", "FlateDecode");
    content.dict.set("DecodeParms", params);
    let mut doc = one_page();
    set_content(&mut doc, 1, content);
    assert_both(&doc, &TOO_MUCH, "row");
}

/// `flatten` removes these colour spaces. Content that uses one by its name has another
/// colour then, not the same one in all viewers.
#[test]
fn default_colour_spaces_have_no_users() {
    for name in ["DefaultGray", "DefaultRGB", "DefaultCMYK", "Default#52GB"] {
        for content in [
            format!("/{name} cs"),
            format!("/{name} CS 1 SCN"),
            format!("BI /W 1 /H 1 /BPC 8 /CS /{name} /F /AHx ID 61> EI"),
            format!("BI /W 1 /H 1 /BPC 8 /CS [/I /{name} 0 (abcd)] /F /AHx ID 00> EI"),
        ] {
            assert_content(content.as_bytes(), &REFUSED);
        }
    }
    assert_content(b"/DefaultGray gs /Default cs", &Ok(()));
    // A page without fields, from which `flatten` takes the colour space.
    let mut doc = one_page();
    common::add_white_defaults(&mut doc);
    for (content, expected) in [("1 0 0 rg", Ok(())), ("/DefaultRGB cs 1 0 0 sc", REFUSED)] {
        set_content(&mut doc, 1, plain(content));
        let open = Document::open(common::save_classic(doc.clone())).expect("the file must open");
        assert_eq!(open.flatten().map(|_| ()), expected, "{content}");
    }
    let indexed = vec![
        "Indexed".into(),
        "DefaultRGB".into(),
        0.into(),
        "abc".into(),
    ];
    for space in [Object::from("DefaultGray"), Object::Array(indexed)] {
        let mut doc = one_page();
        common::add_white_defaults(&mut doc);
        let image = common::add_image(&mut doc, 1, 1, vec![0; 3]);
        add_resource(&mut doc, 1, "XObject", "Image", image);
        assert_both(&doc, &Ok(()), "without users");
        let mut alias = doc.clone();
        add_resource(&mut alias, 1, "ColorSpace", "Own", space.clone());
        assert_both(&alias, &REFUSED, "another name");
        let stream = doc.get_object_mut(image).and_then(Object::as_stream_mut);
        stream.expect("the image").dict.set("ColorSpace", space);
        assert_both(&doc, &REFUSED, "image");
    }
}

/// The dictionary of a stream can be a list of names to a viewer, and content can have any.
#[test]
fn names_of_content_that_streams_have_too() {
    let names = [
        "Metadata",
        "PieceInfo",
        "OC",
        "F",
        "DecodeParms",
        "Group",
        "PS",
        "Resources",
    ];
    for name in names {
        for kind in ["XObject", "Pattern", "Font", "CharProcs"] {
            let mut doc = one_page();
            let mut bad = add_form(&mut doc, UPRIGHT, "Q Q");
            if kind == "Font" {
                let mut font = common::type3_font(&mut doc);
                font.set("CharProcs", dictionary! { "a" => bad });
                bad = doc.add_object(font);
            }
            let list = doc.add_object(Stream::new(dictionary! { name => bad }, Vec::new()));
            if kind == "CharProcs" {
                let mut font = common::type3_font(&mut doc);
                font.set("CharProcs", list);
                add_resource(&mut doc, 1, "Font", "A", font);
            } else {
                page_mut(&mut doc, 1).set("Resources", dictionary! { kind => list });
            }
            assert_both(&doc, &REFUSED, &format!("{name}, {kind}"));
        }
    }
    // What a form or an image has under these names is no content.
    let mut doc = one_page();
    let data = doc.add_object(plain("Q Q ("));
    let form = add_form(&mut doc, UPRIGHT, "q");
    let image = common::add_image(&mut doc, 1, 1, vec![0; 3]);
    for id in [form, image] {
        let stream = doc.get_object_mut(id).and_then(Object::as_stream_mut);
        stream.expect("a stream").dict.set("Metadata", data);
        add_resource(&mut doc, 1, "XObject", &format!("X{}", id.0), id);
    }
    // Images of a form made with Adobe LiveCycle.
    let list = dictionary! { "Names" => vec!["a".into(), data.into()] };
    let catalog = doc.catalog_mut().expect("the catalog");
    catalog.set("Names", dictionary! { "XFAImages" => list });
    assert_both(&doc, &Ok(()), "no content");
}

/// Fonts, metadata and colours that a form has aren't content either, wherever it is named.
#[test]
fn what_forms_have_is_no_content() {
    let mut doc = one_page();
    let data = doc.add_object(plain("Q Q ("));
    let descriptor = doc.add_object(dictionary! { "FontFile" => data });
    let font = doc.add_object(dictionary! { "Type" => "Font", "FontDescriptor" => descriptor });
    let space: Object = vec!["ICCBased".into(), data.into()].into();
    let form = add_form(&mut doc, UPRIGHT, "0 0 9 9 re f");
    let stream = doc.get_object_mut(form).and_then(Object::as_stream_mut);
    stream.expect("the form").dict.extend(&dictionary! {
        "Resources" => dictionary! { "Font" => dictionary! { "F" => font } },
        "Group" => dictionary! { "S" => "Transparency", "CS" => space },
    });
    let widget = add_widget(&mut doc, 1, [9.0, 9.0, 99.0, 99.0], form);
    let icon = dictionary! { "I" => form };
    let widget = doc.get_dictionary_mut(widget).expect("the widget");
    widget.set("MK", icon);
    let open = Document::open(common::save_classic(doc)).expect("the file must open");
    assert_eq!(open.flatten().map(|_| ()), Ok(()));
}

/// The later filters of an image don't stand in the content, so their data may end as that of
/// any stream. The digits themselves are data like others: Ghostscript has no room for very
/// many of them if it takes them for operands.
#[test]
fn inline_images_in_hexadecimal_have_an_end() {
    let fax = "BI /W 8 /H 2 /IM true /F [/AHx /CCF] /DP [null <</K -1 /Columns 8>>] ID c0> EI";
    assert_content(fax.as_bytes(), &Ok(()));
    let gray = "/W 1 /H 1 /BPC 8 /CS /G /F /AHx";
    assert_content(&inline(gray, b"0 0>"), &Ok(()));
    for data in ["00", "00>>", "0(>", "00>0>", "0 EI 0>", "0 0 0>"] {
        assert_content(&inline(gray, data.as_bytes()), &REFUSED);
    }
    let hidden = "/OC /A BDC BI /W 1 /H 1 /BPC 8 /CS /G /F /AHx ID 00> EI EMC";
    assert_content(hidden.as_bytes(), &REFUSED);
    for entries in [
        "/W 1 /H 1 /BPC 8 /CS /Own /F /AHx",
        "/W 1 /H 1 /BPC 8 /CS /G /F [/AHx /DCT]",
    ] {
        assert_content(&inline(entries, b"00>"), &REFUSED);
    }
}

/// Ghostscript passes over an image with an entry of the wrong type, or with one that it
/// knows from other images, and takes its data for operators.
#[test]
fn entries_of_inline_images_have_their_types() {
    let fax = "/W 8 /H 2 /IM true /F /CCF /DP <</K -1 /Columns 8";
    let row = [0xc0, 0x04, 0x00, 0x40];
    for (entries, data, expected) in [
        (
            format!("{GRAY} /Intent /Perceptual /L 1"),
            &b"a"[..],
            Ok(()),
        ),
        (format!("{GRAY} /Interpolate true"), b"a", Ok(())),
        (format!("{GRAY} /I 1"), b"a", REFUSED),
        (format!("{GRAY} /Interpolate null"), b"a", REFUSED),
        (format!("{GRAY} /Intent true"), b"a", REFUSED),
        (format!("{GRAY} /Intent (a)"), b"a", REFUSED),
        (format!("{GRAY} /L 1.5"), b"a", REFUSED),
        (format!("{GRAY} /L /A"), b"a", REFUSED),
        (format!("{GRAY} /D null"), b"a", REFUSED),
        (format!("{GRAY} /D 1"), b"a", REFUSED),
        (format!("{GRAY} /F null"), b"a", REFUSED),
        (format!("{GRAY} /F 1"), b"a", REFUSED),
        (format!("{GRAY} /DP 1"), b"a", REFUSED),
        (format!("{GRAY} /IM null"), b"a", REFUSED),
        (format!("{GRAY} /IM 0"), b"a", REFUSED),
        ("/W 1.5 /H 1 /BPC 8 /CS /G".to_owned(), b"a", REFUSED),
        ("/W 1 /H 1.5 /BPC 8 /CS /G".to_owned(), b"a", REFUSED),
        ("/W 1 /H 1 /BPC 8.4 /CS /G".to_owned(), b"a", REFUSED),
        ("/W 1 /H 1 /BPC 8 /CS (G)".to_owned(), b"a", REFUSED),
        ("/W 1 /H 1 /BPC 8 /CS null".to_owned(), b"a", REFUSED),
        ("/W 8 /H 1 /IM true /BPC 1.5".to_owned(), b"a", REFUSED),
        // Not entries of an inline image.
        (format!("{GRAY} /OC /A"), b"a", REFUSED),
        (format!("{GRAY} /SMaskInData 0"), b"a", REFUSED),
        (format!("{GRAY} /StructParent 0"), b"a", REFUSED),
        (format!("{GRAY} /Unknown 0"), b"a", REFUSED),
        (format!("{fax} /BlackIs1 true>>"), &row, Ok(())),
        (format!("{fax} /BlackIs1 1>>"), &row, REFUSED),
        (format!("{fax} /EndOfLine null>>"), &row, REFUSED),
        (format!("{fax} /EndOfBlock 0>>"), &row, REFUSED),
        (format!("{fax} /EncodedByteAlign 0>>"), &row, REFUSED),
        (fax.replace("-1", "-1.5") + ">>", &row, REFUSED),
        (fax.replace("-1", "null") + ">>", &row, REFUSED),
        (
            fax.replace("/Columns 8", "/Columns 8.5") + ">>",
            &row,
            REFUSED,
        ),
    ] {
        assert_content(&inline(&entries, data), &expected);
    }
    for (params, expected) in [
        ("/Predictor 1", Ok(())),
        ("/Predictor null", REFUSED),
        ("/Predictor 1.5", REFUSED),
        ("/EarlyChange null", REFUSED),
        ("/Colors 1.5", REFUSED),
        ("/BitsPerComponent null", REFUSED),
        ("/Columns null", REFUSED),
    ] {
        let entries = format!("{GRAY} /F /Fl /DP <<{params}>>");
        assert_content(&inline(&entries, &zlib(b"a")), &expected);
    }
}

/// Some viewers look for an `EI` that stands alone.
#[test]
fn inline_images_have_white_space_before_the_end() {
    let filters: [(&str, Vec<u8>); 6] = [
        ("", b"a".into()),
        ("", b" ".into()),
        ("/F /Fl", zlib(b"a")),
        ("/F /RL", run_length(b"a")),
        ("/F /AHx", b"61>".into()),
        ("/F /LZW", lzw(b"a")),
    ];
    for (filter, data) in filters {
        for (space, expected) in [("", REFUSED), (" ", Ok(())), ("\n", Ok(()))] {
            let entries = format!("BI {GRAY} {filter} ID ");
            let end = format!("{space}EI 0 0 9 9 re f");
            let content = [entries.as_bytes(), &data, end.as_bytes()].concat();
            assert_content(&content, &expected);
        }
    }
}

/// `/Rows` of the parameters, and the height of the image. Without either, a fax could be
/// any number of rows.
#[test]
fn rows_of_a_fax_are_known() {
    let data = [0xc0, 0x04, 0x00, 0x40];
    for (columns, rows, expected) in [
        ("8", "", Ok(())),
        ("8", "/Rows 0", REFUSED),
        ("8", "/Rows 2", Ok(())),
        ("8", "/Rows 3", REFUSED),
        ("8", "/Rows null", REFUSED),
        ("8", "/Rows -1", REFUSED),
        ("0", "", REFUSED),
    ] {
        let params = format!("/K -1 /Columns {columns} {rows}");
        let entries = format!("/W 8 /H 2 /IM true /F /CCF /DP <<{params}>>");
        assert_content(&inline(&entries, &data), &expected);
    }
}

/// Some viewers join streams with a space, and others with a line break, which ends a
/// comment.
#[test]
fn comments_end_with_their_stream() {
    for (streams, expected) in [
        (&["% a", "0 0 9 9 re f"][..], REFUSED),
        (&["% a", "\n0 0 9 9 re f"], Ok(())),
        (&["% a\n", "0 0 9 9 re f"], Ok(())),
        (&["% a", "", " ", "0 0 9 9 re f"], REFUSED),
        (&["% a", "% b", "\n0 0 9 9 re f"], Ok(())),
        (&["% a", "% b", "0 0 9 9 re f"], REFUSED),
        (&["0 0 9 9 re f", "% a"], Ok(())),
        (&["(% a) Tj", "0 0 9 9 re f"], Ok(())),
    ] {
        let mut doc = one_page();
        let ids = streams
            .iter()
            .map(|content| doc.add_object(plain(*content)));
        let ids: Vec<Object> = ids.map(Object::from).collect();
        page_mut(&mut doc, 1).set("Contents", ids);
        assert_both(&doc, &expected, &format!("{streams:?}"));
    }
}

/// A profile with nothing but its header.
fn profile(space: &[u8; 4]) -> Vec<u8> {
    let mut data = vec![0; 132];
    data[3] = 132;
    data[8] = 2;
    data[12..16].copy_from_slice(b"mntr");
    data[16..20].copy_from_slice(space);
    data[20..24].copy_from_slice(b"XYZ ");
    data[36..40].copy_from_slice(b"acsp");
    data
}

/// Ghostscript writes small images so. Their size follows from the colour space.
#[test]
fn inline_images_with_a_colour_space_of_the_page() {
    fn check(space: impl FnOnce(&mut lopdf::Document) -> Object, parts: usize, expected: bool) {
        let mut doc = one_page();
        let space = space(&mut doc);
        let case = format!("{space:?}, {parts}");
        let space = doc.add_object(space);
        add_resource(&mut doc, 1, "ColorSpace", "R8", space);
        let entries = "/W 1 /H 1 /BPC 8 /CS /R8";
        set_content(&mut doc, 1, plain(inline(entries, &b"abcd"[..parts])));
        let expected = if expected { Ok(()) } else { REFUSED };
        assert_both(&doc, &expected, &case);
        // Not in a form, which can have other resources.
        let form = add_form(&mut doc, UPRIGHT, "");
        let object = doc.get_object_mut(form).and_then(Object::as_stream_mut);
        let object = object.expect("the form");
        object.set_content(inline(entries, &b"abcd"[..parts]));
        add_resource(&mut doc, 1, "XObject", "X", form);
        assert_both(&doc, &REFUSED, &format!("form: {case}"));
    }
    let icc = |entries: Dictionary, data: Vec<u8>| {
        move |doc: &mut lopdf::Document| -> Object {
            let stream = doc.add_object(Stream::new(entries, data));
            vec!["ICCBased".into(), stream.into()].into()
        }
    };
    let list = |items: Vec<Object>| move |_: &mut lopdf::Document| Object::from(items);
    let white = || dictionary! { "WhitePoint" => vec![0.95.into(), 1.into(), 1.08.into()] };

    for (name, parts) in [("DeviceGray", 1), ("DeviceRGB", 3), ("DeviceCMYK", 4)] {
        check(|_| name.into(), parts, true);
        check(list(vec![name.into()]), parts, true);
        check(|_| name.into(), 2, false);
    }
    for (space, parts) in [(b"GRAY", 1), (b"RGB ", 3), (b"CMYK", 4)] {
        let entries = || dictionary! { "N" => parts as i64 };
        check(icc(entries(), profile(space)), parts, true);
        check(icc(entries(), profile(space)), 2, false);
        check(icc(entries(), profile(b"Lab ")), parts, false);
        check(icc(entries(), b"no profile".into()), parts, false);
        let mut short = profile(space)[..40].to_vec();
        short[3] = 40;
        check(icc(entries(), short), parts, false);
        let mut missing_tag = profile(space);
        missing_tag[131] = 1;
        check(icc(entries(), missing_tag), parts, false);
        check(icc(entries(), profile(space)[..131].into()), parts, false);
        check(icc(dictionary! {}, profile(space)), parts, false);
        let other = dictionary! { "N" => parts as i64, "Alternate" => "DeviceN" };
        check(icc(other, profile(space)), parts, false);
    }
    let same = dictionary! { "N" => 3, "Alternate" => "DeviceRGB" };
    check(icc(same, profile(b"RGB ")), 3, true);
    let other = dictionary! { "N" => 3, "Alternate" => "DeviceGray" };
    check(icc(other, profile(b"RGB ")), 3, false);
    check(icc(dictionary! { "N" => 2 }, profile(b"RGB ")), 2, false);

    check(list(vec!["CalGray".into(), white().into()]), 1, true);
    check(list(vec!["CalRGB".into(), white().into()]), 3, true);
    check(
        list(vec!["CalGray".into(), dictionary! {}.into()]),
        1,
        false,
    );
    // Ghostscript can't use these.
    let negative = Object::from(vec![(-1).into(), 0.into(), 0.into()]);
    for (key, value) in [("Gamma", "A".into()), ("BlackPoint", negative)] {
        let mut wrong = white();
        wrong.set(key, value);
        check(list(vec!["CalRGB".into(), wrong.into()]), 3, false);
    }
    let range = dictionary! { "N" => 3, "Range" => Object::Null };
    check(icc(range, profile(b"RGB ")), 3, false);

    let colors = |count: usize| Object::string_literal(vec![b'a'; count]);
    let indexed = |base: Object, highest: Object, colors: Object| {
        list(vec!["Indexed".into(), base, highest, colors])
    };
    check(indexed("DeviceRGB".into(), 1.into(), colors(6)), 1, true);
    check(indexed("DeviceRGB".into(), 1.into(), colors(5)), 1, false);
    check(
        indexed("DeviceRGB".into(), 256.into(), colors(999)),
        1,
        false,
    );
    check(indexed("Pattern".into(), 1.into(), colors(6)), 1, false);
    let from_stream = |doc: &mut lopdf::Document| -> Object {
        let base = icc(dictionary! { "N" => 1 }, profile(b"GRAY"))(doc);
        let colors = doc.add_object(compressed(vec![b'a'; 99]));
        vec!["Indexed".into(), base, 98.into(), colors.into()].into()
    };
    check(from_stream, 1, true);

    check(|_| "Pattern".into(), 1, false);
    check(|_| Object::Null, 1, false);
    check(
        list(vec!["Separation".into(), "A".into(), "DeviceGray".into()]),
        1,
        false,
    );
}

/// The page or a form has another colour space under the name of one of the device. Poppler
/// reads as much data as that one needs, and so it loses what comes after the image.
#[test]
fn names_of_the_device_are_its_colour_spaces() {
    for name in ["G", "DeviceGray"] {
        let mut doc = one_page();
        let space = doc.add_object(Object::from("DeviceRGB"));
        add_resource(&mut doc, 1, "ColorSpace", name, space);
        let entries = format!("/W 1 /H 1 /BPC 8 /CS /{name}");
        set_content(&mut doc, 1, plain(inline(&entries, b"a")));
        assert_both(&doc, &REFUSED, name);
        for (content, expected) in [
            (inline(&entries, b"a"), REFUSED),
            (b"0 0 9 9 re f".to_vec(), Ok(())),
        ] {
            let mut doc = one_page();
            let spaces = doc.add_object(dictionary! { name => "DeviceRGB" });
            let form = add_form(&mut doc, UPRIGHT, "");
            let object = doc.get_object_mut(form).and_then(Object::as_stream_mut);
            let object = object.expect("the form");
            object.set_content(content);
            let resources = dictionary! { "ColorSpace" => spaces };
            object.dict.set("Resources", resources);
            add_resource(&mut doc, 1, "XObject", "X", form);
            assert_both(&doc, &expected, &format!("form, {name}"));
        }
    }
}

/// Viewers show different colours if there are more or fewer parts.
#[test]
fn colours_have_the_parts_of_their_space() {
    for (content, expected) in [
        ("/DeviceRGB cs 1 0 0 sc 1 0 0 scn", Ok(())),
        ("/DeviceRGB cs 1 0 sc", REFUSED),
        ("/DeviceRGB cs 1 0 0 0 sc", REFUSED),
        ("/DeviceRGB cs /P scn", REFUSED),
        ("/DeviceRGB CS 1 SC", REFUSED),
        ("/DeviceCMYK CS 0 0 0 1 SCN", Ok(())),
        // One for lines, and one for areas.
        ("/DeviceRGB CS 1 sc", Ok(())),
        ("1 g 1 0 sc", REFUSED),
        ("0 0 0 rg q 1 g 1 sc Q 1 0 0 sc", Ok(())),
        ("0 0 0 rg q 1 g Q 1 sc", REFUSED),
        // Content starts with black, as gray.
        ("1 sc 1 SCN", Ok(())),
        ("1 0 0 sc", REFUSED),
        ("1 0 0 SCN", REFUSED),
        ("/P scn", REFUSED),
        // Nobody knows this one.
        ("/Own cs 1 sc", REFUSED),
        ("/Own cs /Own CS 1 g 1 sc", Ok(())),
        ("/Pattern cs /P scn", Ok(())),
        ("/Pattern cs 1 0 /P scn", REFUSED),
        ("/Pattern cs 1 scn", REFUSED),
    ] {
        assert_content(content.as_bytes(), &expected);
    }
}

/// The page images leave out what is drawn in a colour with too few parts, and other viewers
/// show it. So a signer wouldn't see what others see in the signed file.
#[test]
fn colours_have_the_parts_of_named_spaces() {
    let spaces = |doc: &mut lopdf::Document| {
        let icc = |parts: i64| Stream::new(dictionary! { "N" => parts }, b"damaged".into());
        let (gray, rgb, cmyk) = (icc(1), icc(3), icc(4));
        let ids = [gray, rgb, cmyk, icc(2)].map(|profile| doc.add_object(profile));
        let icc = |at: usize| Object::from(vec!["ICCBased".into(), ids[at].into()]);
        let list = |items: Vec<Object>| Object::from(items);
        let function = dictionary! {
            "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()], "N" => 1,
        };
        let ink = doc.add_object(Object::from("B"));
        let bad = doc.add_object(Object::Integer(2));
        let rgb = doc.add_object(Object::Integer(3));
        let mut profile = |n: Object| {
            let id = doc.add_object(Stream::new(dictionary! { "N" => n }, vec![]));
            list(vec!["ICCBased".into(), id.into()])
        };
        let spots = |inks: Vec<Object>| {
            list(vec![
                "DeviceN".into(),
                list(inks),
                "DeviceRGB".into(),
                function.clone().into(),
            ])
        };
        dictionary! {
            "Same" => "DeviceRGB",
            "Listed" => list(vec!["DeviceCMYK".into()]),
            "Gray" => icc(0),
            "Rgb" => icc(1),
            "Cmyk" => icc(2),
            "Two" => icc(3),
            "CalGray" => list(vec!["CalGray".into(), dictionary! {}.into()]),
            "CalRgb" => list(vec!["CalRGB".into(), dictionary! {}.into()]),
            "Lab" => list(vec!["Lab".into(), dictionary! {}.into()]),
            "Indexed" => list(vec![
                "Indexed".into(), "DeviceRGB".into(), 0.into(), Object::string_literal("abc"),
            ]),
            "Spot" => list(vec![
                "Separation".into(), "A".into(), "DeviceGray".into(), function.clone().into(),
            ]),
            "Spots" => spots(vec!["A".into(), ink.into()]),
            "NullInk" => spots(vec!["A".into(), Object::Null]),
            "BadInk" => spots(vec!["A".into(), bad.into()]),
            "Empty" => list(vec!["Pattern".into(), spots(vec![])]),
            "Indirect" => profile(rgb.into()),
            "Wrong" => profile("Three".into()),
            "Fraction" => profile(1.5.into()),
            "BadCount" => profile(bad.into()),
            "Pattern1" => list(vec!["Pattern".into()]),
            "Pattern3" => list(vec!["Pattern".into(), "DeviceRGB".into()]),
            "Odd" => list(vec!["Other".into(), 1.into()]),
        }
    };
    let check = |content: &str, expected: &Result<(), PdfError>| {
        let mut doc = one_page();
        for (name, space) in &spaces(&mut doc) {
            let space = doc.add_object(space.clone());
            let name = std::str::from_utf8(name).expect("a name");
            add_resource(&mut doc, 1, "ColorSpace", name, space);
        }
        set_content(&mut doc, 1, plain(content));
        assert_both(&doc, expected, &format!("page: {content}"));
        let mut doc = one_page();
        let own = spaces(&mut doc);
        let form = add_form(&mut doc, UPRIGHT, content);
        let object = doc.get_object_mut(form).and_then(Object::as_stream_mut);
        let object = object.expect("the form");
        let resources = dictionary! { "ColorSpace" => own };
        object.dict.set("Resources", resources);
        add_resource(&mut doc, 1, "XObject", "X", form);
        assert_both(&doc, expected, &format!("form: {content}"));
    };
    for (name, parts) in [
        ("Same", 3),
        ("Listed", 4),
        ("Gray", 1),
        ("Rgb", 3),
        ("Cmyk", 4),
        ("CalGray", 1),
        ("CalRgb", 3),
        ("Lab", 3),
        ("Indexed", 1),
        ("Spot", 1),
        ("Spots", 2),
        ("Indirect", 3),
    ] {
        for count in 1..=5 {
            let expected = if count == parts { Ok(()) } else { REFUSED };
            check(&format!("/{name} cs {}sc", "0 ".repeat(count)), &expected);
        }
        let numbers = "0 ".repeat(parts);
        check(&format!("/{name} CS {numbers}SCN"), &Ok(()));
        check(&format!("/{name} cs {numbers}/P scn"), &REFUSED);
    }
    for (content, expected) in [
        ("/Wrong cs 0 0 0 sc", REFUSED),
        ("/Fraction cs 0 sc", REFUSED),
        ("/BadCount cs 0 0 sc", REFUSED),
        ("/NullInk cs 1 0 scn", REFUSED),
        ("/NullInk cs 1 scn", REFUSED),
        ("/BadInk cs 1 0 scn", REFUSED),
        ("/Empty cs /P scn", REFUSED),
        ("/Two cs 0 0 sc", REFUSED),
        ("/Odd cs 0 sc", REFUSED),
        ("/Odd cs", Ok(())),
        ("/Pattern1 cs /P scn", Ok(())),
        ("/Pattern3 cs 0 0 0 /P scn", Ok(())),
        ("/Pattern3 cs 0 /P scn", REFUSED),
        ("/Pattern3 cs /P scn", REFUSED),
        ("/Pattern3 cs 0 0 0 scn", REFUSED),
    ] {
        check(content, &expected);
    }
}

#[test]
fn colours_respect_the_renderers_device_n_limit() {
    for (count, expected) in [(32, Ok(())), (33, REFUSED)] {
        let mut doc = one_page();
        let inks = (0..count)
            .map(|i| Object::Name(format!("Ink{i}").into_bytes()))
            .collect();
        let space = Object::Array(vec![
            "DeviceN".into(),
            Object::Array(inks),
            "DeviceGray".into(),
            dictionary! {}.into(),
        ]);
        add_resource(&mut doc, 1, "ColorSpace", "D", space);
        set_content(
            &mut doc,
            1,
            plain(format!("/D cs {}scn", "0 ".repeat(count))),
        );
        assert_both(&doc, &expected, &format!("{count} inks"));
    }
}

#[test]
fn colours_charge_each_device_n_space_once() {
    // The same indirect list costs over 128 MiB if read for every selection.
    for shared in [true, false] {
        let mut doc = one_page();
        let inks = doc.add_object(Object::Array(vec![Object::Name(vec![b'A'; 140_000])]));
        let function =
            dictionary! { "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()], "N" => 1 };
        let space = Object::Array(vec![
            "DeviceN".into(),
            inks.into(),
            "DeviceGray".into(),
            function.into(),
        ]);
        let space = if shared {
            doc.add_object(space).into()
        } else {
            space
        };
        let mut content = String::new();
        for i in 0..1024 {
            let name = format!("C{i}");
            add_resource(&mut doc, 1, "ColorSpace", &name, space.clone());
            content.push_str(&format!("/{name} cs "));
        }
        set_content(&mut doc, 1, plain(content));
        let expected = if shared { Ok(()) } else { TOO_MUCH };
        assert_both(&doc, &expected, "DeviceN selections");
    }
}

/// `flatten` draws nothing on this page, but signers look at it too.
#[test]
fn pages_without_fields_are_checked() {
    let mut doc = common::document(&vec![Page::default(); 2]);
    for (content, expected) in [("0 sc", Ok(())), ("0 0 0 sc", REFUSED)] {
        set_content(&mut doc, 2, plain(content));
        assert_both(&doc, &expected, content);
    }
}

/// Ways to write that nothing has to be done for the only filter, and to write nothing.
#[test]
fn harmless_parameters_and_empty_streams() {
    let one = |value: Object| Object::from(vec![value]);
    let predictor = || dictionary! { "Predictor" => 12, "Columns" => 1 };
    let whole = || zlib(b"0 0 9 9 re f");
    for (filter, params, data, expected) in [
        ("FlateDecode".into(), one(Object::Null), whole(), Ok(())),
        (
            "FlateDecode".into(),
            one(dictionary! {}.into()),
            whole(),
            Ok(()),
        ),
        (
            one("FlateDecode".into()),
            dictionary! {}.into(),
            whole(),
            Ok(()),
        ),
        (
            one("FlateDecode".into()),
            predictor().into(),
            whole(),
            REFUSED,
        ),
        (
            "FlateDecode".into(),
            one(predictor().into()),
            whole(),
            REFUSED,
        ),
        ("FlateDecode".into(), Object::Null, Vec::new(), Ok(())),
        (
            one("ASCII85Decode".into()),
            Object::Null,
            Vec::new(),
            Ok(()),
        ),
    ] {
        let mut content = Stream::new(Dictionary::new(), data);
        content.dict.set("Filter", filter);
        content.dict.set("DecodeParms", params);
        let case = format!("{content:?}");
        let mut doc = one_page();
        let mut form = content.clone();
        set_content(&mut doc, 1, content);
        assert_both(&doc, &expected, &format!("page: {case}"));
        let mut doc = one_page();
        let empty = add_form(&mut doc, UPRIGHT, "");
        let object = doc.get_object_mut(empty).and_then(Object::as_stream_mut);
        let object = object.expect("the form");
        let length = form.content.len() as i64;
        form.dict.extend(&object.dict);
        form.dict.set("Length", length);
        *object = form;
        add_resource(&mut doc, 1, "XObject", "X", empty);
        assert_both(&doc, &expected, &format!("form: {case}"));
    }
}

/// The icon of a button is an image, or a form with what forms have.
#[test]
fn icons_of_buttons_are_no_content() {
    let mut doc = one_page();
    let data = doc.add_object(plain("Q Q ("));
    let image = dictionary! {
        "Subtype" => "Image", "Width" => 1, "Height" => 1, "BitsPerComponent" => 8,
        "ColorSpace" => "DeviceGray",
    };
    let image = doc.add_object(Stream::new(image, b"(".into()));
    let form = add_form(&mut doc, UPRIGHT, "0 0 9 9 re f");
    let stream = doc.get_object_mut(form).and_then(Object::as_stream_mut);
    stream.expect("the form").dict.set("Metadata", data);
    let look = add_form(&mut doc, UPRIGHT, "");
    let widget = add_widget(&mut doc, 1, [9.0, 9.0, 99.0, 99.0], look);
    let icons = dictionary! { "I" => image, "RI" => form, "BG" => vec![1.into()] };
    let widget = doc.get_dictionary_mut(widget).expect("the widget");
    widget.set("MK", icons);
    let open = Document::open(common::save_classic(doc)).expect("the file must open");
    assert_eq!(open.flatten().map(|_| ()), Ok(()));
}

fn many_pages(count: usize) -> lopdf::Document {
    let empty = Page {
        content: Vec::new(),
        ..Default::default()
    };
    common::document(&vec![empty; count])
}

fn compressed(content: Vec<u8>) -> Stream {
    let mut stream = plain(content);
    stream.compress().expect("the content");
    stream
}

/// Each page is read again when the file is written, so the limit is for all of them.
#[test]
fn shared_content_counts_for_each_page() {
    const COUNT: u32 = 200;
    let mut doc = many_pages(COUNT as usize);
    let shared = set_content(&mut doc, 1, compressed(b" ".repeat(1_000_000)));
    for page in 1..=COUNT {
        page_mut(&mut doc, page).set("Contents", shared);
    }
    let open = Document::open(common::save_classic(doc)).expect("the file must open");
    assert_eq!(open.stamp_all_pages("Ada").map(|_| ()), TOO_MUCH);
}

/// A row of a fax can be a few bits and very wide.
#[test]
fn rows_of_a_fax_are_limited() {
    // Each bit is a white row.
    for (columns, rows, expected) in [
        (8, 8_000, Ok(())),
        (60_000, 8_000, Ok(())),
        (60_000, 80_000, TOO_MUCH),
        (1_000_000_000, 8_000, TOO_MUCH),
        (4_000_000_000_u32, 4_000_000_000_u32, TOO_MUCH),
    ] {
        let entries =
            format!("/W {columns} /H {rows} /IM true /F /CCF /DP <</K -1 /Columns {columns}>>");
        let mut data = vec![0xff; (rows as usize / 8).min(10_000)];
        data.extend_from_slice(&[0x00, 0x10, 0x01]);
        assert_content(&inline(&entries, &data), &expected);
    }
}

fn calling(page: &str, body: &str, depth: usize) -> lopdf::Document {
    let mut doc = one_page();
    set_content(&mut doc, 1, plain(page));
    let mut child = add_form(&mut doc, UPRIGHT, body);
    for _ in 1..depth {
        let parent = add_form(&mut doc, UPRIGHT, "/X Do");
        let stream = doc.get_object_mut(parent).unwrap().as_stream_mut().unwrap();
        stream.dict.set(
            "Resources",
            dictionary! {"XObject" => dictionary! {"X" => child}},
        );
        child = parent;
    }
    add_resource(&mut doc, 1, "XObject", "X", child);
    doc
}

#[test]
fn inherited_rgb() {
    for depth in [1, 3] {
        let doc = calling("0 0 0 rg q 0 g Q /X Do", "1 0 0 scn 0 SC", depth);
        assert_both(&doc, &Ok(()), "restored RGB");
    }
}

#[test]
fn inherited_mismatch() {
    for page in [
        "/X Do q 0 0 0 rg /X Do Q",
        "/Pattern cs /X Do",
        "0 0 0 1 k /X Do",
    ] {
        assert_both(&calling(page, "0 sc", 2), &REFUSED, page);
    }
}

#[test]
fn inherited_depth() {
    assert_both(&calling("/X Do", "0 sc", 258), &TOO_MUCH, "deep calls");
}

#[test]
fn inherited_stroke_and_mask() {
    for (body, expected) in [("1 0 0 SCN 0 sc", Ok(())), ("0 SC", REFUSED)] {
        let mut doc = calling("/DeviceRGB CS /S gs /X Do", body, 1);
        let mask = add_form(&mut doc, UPRIGHT, "0 1 0 SC");
        let state =
            doc.add_object(dictionary! {"SMask" => dictionary! {"S" => "Alpha", "G" => mask}});
        add_resource(&mut doc, 1, "ExtGState", "S", state);
        assert_both(&doc, &expected, body);
    }
    let mut doc = calling("0 0 0 rg /S gs", "", 1);
    let mask = add_form(&mut doc, UPRIGHT, "0 sc");
    let state = doc.add_object(dictionary! {"SMask" => dictionary! {"S" => "Alpha", "G" => mask}});
    add_resource(&mut doc, 1, "ExtGState", "S", state);
    assert_both(&doc, &REFUSED, "mask");
}

#[test]
fn inherited_resources() {
    let mut doc = calling("/X Do", "/C cs 1 0 0 sc", 1);
    let space = doc.add_object(Object::Name(b"DeviceRGB".to_vec()));
    add_resource(&mut doc, 1, "ColorSpace", "C", space);
    for object in doc.objects.values_mut() {
        if let Ok(stream) = object.as_stream_mut() {
            stream.dict.remove(b"Resources");
        }
    }
    assert_both(&doc, &Ok(()), "page resources");
}

#[test]
fn inherited_special_streams() {
    for (way, body, expected) in [
        ("pattern", "0 sc", Ok(())),
        ("glyph", "0 sc", REFUSED),
        ("glyph", "0 0 0 rg 1 0 0 sc", Ok(())),
    ] {
        let mut doc = one_page();
        let page = nest(&mut doc, way, body);
        set_content(&mut doc, 1, plain(format!("0 0 0 rg {page}")));
        assert_both(&doc, &expected, way);
    }
    // One viewer shows nothing for the light ones, the others the pattern.
    for (body, expected) in [
        ("0 g 0 G", Ok(())),
        ("0 g 1 g", REFUSED),
        ("1 0 0 rg", REFUSED),
        ("0 sc", REFUSED),
    ] {
        let mut doc = one_page();
        let pattern = doc.add_object(Stream::new(
            dictionary! {"PatternType" => 1, "PaintType" => 2},
            body.as_bytes().to_vec(),
        ));
        add_resource(&mut doc, 1, "Pattern", "P", pattern);
        assert_both(&doc, &expected, body);
    }
}

#[test]
fn inherited_appearance_starts_in_gray() {
    let mut doc = one_page();
    let form = add_form(&mut doc, UPRIGHT, "1 0 0 sc 0 0 9 9 re f");
    add_widget(&mut doc, 1, [10.0, 10.0, 90.0, 90.0], form);
    add_resource(&mut doc, 1, "XObject", "X", form);
    set_content(&mut doc, 1, plain("0 0 0 rg /X Do"));
    assert_both(&doc, &REFUSED, "appearance also used by Do");
}

#[test]
fn inherited_type3_resources() {
    for (body, expected) in [
        ("500 0 d0 0 0 0 rg /X Do", Ok(())),
        ("500 0 d0 0 g /X Do", REFUSED),
        // All viewers pass over the colours of these.
        ("500 0 0 0 500 500 d1 0 g 0 0 0 rg /X Do", Ok(())),
        ("500 0 0 0 500 500 d1 1 g 1 0 0 rg /X Do", Ok(())),
    ] {
        let mut doc = one_page();
        let form = add_form(&mut doc, UPRIGHT, "1 0 0 sc");
        let glyph = doc.add_object(plain(body));
        let mut font = common::type3_font(&mut doc);
        font.set("CharProcs", dictionary! {"a" => glyph});
        font.set(
            "Resources",
            dictionary! {"XObject" => dictionary! {"X" => form}},
        );
        let mut via_state = doc.clone();
        let id = via_state.add_object(font.clone());
        let state = dictionary! {"Font" => vec![id.into(), 12.into()]};
        add_resource(&mut via_state, 1, "ExtGState", "S", state);
        set_content(&mut via_state, 1, plain("BT /S gs (a) Tj ET"));
        assert_both(&via_state, &expected, body);
        add_resource(&mut doc, 1, "Font", "T", font);
        set_content(&mut doc, 1, plain("BT /T 12 Tf (a) Tj ET"));
        assert_both(&doc, &expected, body);
    }
}
