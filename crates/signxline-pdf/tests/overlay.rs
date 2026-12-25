//! Drawing the values of an envelope over the pages of a document.

mod common;
mod golden_support;

use std::path::Path;
use std::sync::LazyLock;

use common::{Page, add_annotation, add_form};
use golden_support::{GOLDEN_WIDTH, WHITE, assert_golden, pixel_at, pixels};
use lopdf::{Dictionary, Object, Stream, dictionary};
use signxline_core::layout::{Area, Laid, lay_out};
use signxline_fonts::Fonts;
use signxline_pdf::{Document, Drawn, Meta, PageImage, PdfError, RenderSize};

/// The bundled fonts, and a few letters of others from the fixtures of signxline-fonts.
static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../signxline-fonts/tests/fixtures");
    let folder = |name: &str| Fonts::load(Some(&fixtures.join(name))).expect("the fonts");
    folder("")
});

const ID: &str = "00000000-0000-4000-8000-000000000001";
const UPRIGHT: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn meta() -> Meta {
    Meta {
        envelope_id: ID.into(),
        audit_hash: None,
        stamp: false,
    }
}

fn area(x: f32, y: f32, width: f32, height: f32) -> Area {
    Area {
        x,
        y,
        width,
        height,
        one_line: false,
    }
}

#[track_caller]
fn laid(value: &str, bold: bool, size: f32, area: Area) -> Laid {
    let chain = FONTS.chain("Arial", bold);
    lay_out(value, &chain, size, area, &*FONTS).expect("the text must fit")
}

#[track_caller]
fn text(page: u32, value: &str, area: Area) -> Drawn {
    let laid = laid(value, false, 12.0, area);
    Drawn::Text { page, area, laid }
}

/// A PNG with one colour for each pixel.
fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the header");
    let rows = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let data: Vec<u8> = rows.flat_map(|(x, y)| pixel(x, y)).collect();
    writer.write_image_data(&data).expect("the pixels");
    writer.finish().expect("the end");
    bytes
}

fn page(content: &str) -> Page {
    Page {
        content: content.into(),
        ..Default::default()
    }
}

fn blank() -> Vec<u8> {
    common::save_classic(common::document(&[page("")]))
}

#[track_caller]
fn open(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("the file must open")
}

fn try_draw(bytes: Vec<u8>, items: &[Drawn], meta: &Meta) -> Result<Vec<u8>, PdfError> {
    open(bytes).draw(items, &FONTS, meta)
}

#[track_caller]
fn draw(bytes: Vec<u8>, items: &[Drawn]) -> Vec<u8> {
    try_draw(bytes, items, &meta()).expect("the written file")
}

#[track_caller]
fn render(bytes: Vec<u8>, page: u32, scale: f64) -> PageImage {
    let image = open(bytes).render(page, RenderSize::Scale(scale));
    image.expect("an image")
}

/// Where the page isn't white: left, top, right and bottom in points.
fn ink(image: &PageImage, scale: f64) -> Option<[f64; 4]> {
    let width = image.width as usize;
    let inked = pixels(image).iter().enumerate();
    let inked = inked.filter(|(_, pixel)| **pixel != WHITE);
    let ink = inked.fold(None, |ink: Option<[usize; 4]>, (at, _)| {
        let (x, y) = (at % width, at / width);
        let [left, top, right, bottom] = ink.unwrap_or([x, y, x, y]);
        Some([left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1)])
    });
    ink.map(|sides| sides.map(|side| side as f64 / scale))
}

#[track_caller]
fn assert_ink_in(image: &PageImage, scale: f64, area: Area, case: &str) {
    let [left, top, right, bottom] = ink(image, scale).unwrap_or_else(|| panic!("{case}: blank"));
    let area = [area.x, area.y, area.x + area.width, area.y + area.height].map(f64::from);
    // A pixel at the edge can be covered in part.
    let slack = 1.01 / scale;
    let is_inside = left >= area[0] - slack
        && top >= area[1] - slack
        && right <= area[2] + slack
        && bottom <= area[3] + slack;
    assert!(is_inside, "{case}: ink in {left} {top} {right} {bottom}");
}

/// Four colours, so that a turned or mirrored image is noticed.
fn quarters() -> Vec<u8> {
    png(40, 20, |x, y| match (x < 20, y < 10) {
        (true, true) => [255, 0, 0, 255],
        (false, true) => [0, 255, 0, 255],
        (true, false) => [0, 0, 255, 255],
        (false, false) => [0, 0, 0, 255],
    })
}

#[test]
fn values_at_their_place() {
    let place = area(60.0, 40.0, 80.0, 40.0);
    let values = |page: u32| {
        [
            ("text", text(page, "Ada Lovelace", place)),
            (
                "image",
                Drawn::Image {
                    page,
                    area: place,
                    png: quarters(),
                },
            ),
            (
                "check",
                Drawn::Check {
                    page,
                    area: place,
                    on: true,
                },
            ),
            (
                "empty box",
                Drawn::Check {
                    page,
                    area: place,
                    on: false,
                },
            ),
            (
                "radio",
                Drawn::Radio {
                    page,
                    area: place,
                    on: true,
                },
            ),
            (
                "empty circle",
                Drawn::Radio {
                    page,
                    area: place,
                    on: false,
                },
            ),
        ]
    };
    for rotate in [0, 90, 180, 270] {
        // The second page has the value.
        let second = Page {
            crop_box: Some([30.0, 50.0, 330.0, 250.0]),
            rotate: Some(rotate),
            ..page("")
        };
        let doc = common::save_classic(common::document(&[page(""), second]));
        let mut upright = None;
        for (kind, value) in values(2) {
            let case = format!("{kind}, rotated by {rotate}");
            let bytes = draw(doc.clone(), &[value]);
            assert_eq!(ink(&render(bytes.clone(), 1, 1.0), 1.0), None, "{case}");
            let image = render(bytes, 2, 2.0);
            assert_ink_in(&image, 2.0, place, &case);
            if kind == "image" {
                let at = |x: f64, y: f64| pixel_at(&image, 2.0, x, y);
                let corners = [
                    at(65.0, 45.0),
                    at(135.0, 45.0),
                    at(65.0, 75.0),
                    at(135.0, 75.0),
                ];
                upright = Some(corners);
            }
            if kind == "text" {
                let [left, top, right, bottom] = ink(&image, 2.0).expect("ink");
                assert!(right - left > 3.0 * (bottom - top), "{case}: not upright");
            }
        }
        let expected = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [0, 0, 0, 255],
        ];
        assert_eq!(upright, Some(expected), "rotated by {rotate}");
    }
}

#[test]
fn image_keeps_its_shape() {
    let png = png(1600, 600, |_, _| [0, 0, 255, 255]);
    let place = area(50.0, 60.0, 100.0, 50.0);
    let bytes = draw(
        blank(),
        &[Drawn::Image {
            page: 1,
            area: place,
            png,
        }],
    );
    let [left, top, right, bottom] = ink(&render(bytes, 1, 4.0), 4.0).expect("ink");
    // As wide as the area, 37.5 high, and at its bottom.
    for (side, expected) in [(left, 50.0), (top, 72.5), (right, 150.0), (bottom, 110.0)] {
        assert!(
            (side - expected).abs() <= 0.25,
            "{left} {top} {right} {bottom}"
        );
    }
}

/// The transparent parts of an image show the page.
#[test]
fn images_can_be_transparent() {
    let png = png(2, 1, |x, _| {
        if x == 0 {
            [0, 0, 0, 0]
        } else {
            [255, 0, 0, 255]
        }
    });
    let doc = common::document(&[page("0 1 0 rg 0 0 612 792 re f")]);
    let place = area(100.0, 100.0, 80.0, 40.0);
    let image = Drawn::Image {
        page: 1,
        area: place,
        png,
    };
    let image = render(draw(common::save_classic(doc), &[image]), 1, 1.0);
    assert_eq!(pixel_at(&image, 1.0, 110.0, 120.0), [0, 255, 0, 255]);
    assert_eq!(pixel_at(&image, 1.0, 170.0, 120.0), [255, 0, 0, 255]);
}

#[test]
fn an_annotation_never_covers_a_value() {
    let red = png(20, 10, |_, _| [255, 0, 0, 255]);
    let place = area(100.0, 100.0, 80.0, 40.0);
    let signature = Drawn::Image {
        page: 1,
        area: place,
        png: red,
    };
    for subtype in ["Stamp", "Link", "Widget"] {
        let mut doc = common::document(&[page("")]);
        let look = add_form(&mut doc, UPRIGHT, "0 0 1 rg 0 0 612 792 re f");
        let rect: Vec<Object> = [80, 600, 300, 750].map(Object::from).to_vec();
        let cover = dictionary! {
            "Type" => "Annot", "Subtype" => subtype, "Rect" => rect, "F" => 4,
            "AP" => dictionary! { "N" => look },
        };
        add_annotation(&mut doc, 1, cover);
        let doc = common::save_classic(doc);
        // It would be drawn over the signature.
        let result = try_draw(doc.clone(), std::slice::from_ref(&signature), &meta());
        assert_eq!(result, Err(PdfError::CannotRewrite), "{subtype}");

        let flat = open(doc).flatten().expect("a flattened file");
        let image = render(draw(flat.bytes, std::slice::from_ref(&signature)), 1, 1.0);
        assert_eq!(
            pixel_at(&image, 1.0, 140.0, 120.0),
            [255, 0, 0, 255],
            "{subtype}"
        );
        assert_eq!(
            pixel_at(&image, 1.0, 90.0, 120.0),
            [0, 0, 255, 255],
            "{subtype}"
        );
    }
}

/// A viewer draws the border over the values, and the default is one of 1 point.
#[test]
fn only_links_without_a_border_can_stay() {
    let border = |width: i64| vec![Object::from(0), 0.into(), width.into()];
    let table = [
        ("none", dictionary! { "Border" => border(0) }, true),
        ("border", dictionary! { "Border" => border(9) }, false),
        ("default", dictionary! {}, false),
        (
            "style",
            dictionary! { "Border" => border(0), "BS" => dictionary! { "W" => 9 } },
            false,
        ),
    ];
    for (case, entries, is_fine) in table {
        let mut doc = common::document(&[page("")]);
        let rect: Vec<Object> = [80, 600, 300, 750].map(Object::from).to_vec();
        let mut link = dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => rect };
        link.extend(&entries);
        add_annotation(&mut doc, 1, link);
        let result = try_draw(common::save_classic(doc), &[], &meta()).map(|_| ());
        let expected = if is_fine {
            Ok(())
        } else {
            Err(PdfError::CannotRewrite)
        };
        assert_eq!(result, expected, "{case}");
    }
}

/// A drawn page can be drawn on again, and it can use any tag for its content.
#[test]
fn tags_of_the_page_mean_nothing() {
    let place = area(50.0, 50.0, 100.0, 40.0);
    let content = "/SignxlineValues BMC 0 0 9 9 re f /SignxlineValues BMC EMC";
    let doc = common::save_classic(common::document(&[page(content)]));
    let first = draw(doc, &[text(1, "Ada", place)]);
    let second = draw(first, &[text(1, "Bob", area(50.0, 150.0, 100.0, 40.0))]);
    let pages = open(second).text().expect("the text");
    let read: String = pages[0].glyphs.iter().map(|glyph| &*glyph.text).collect();
    assert_eq!(read, "AdaBob");
}

/// Whatever state the content of a page leaves behind.
#[test]
fn the_page_never_hides_a_value() {
    let red = png(20, 10, |_, _| [255, 0, 0, 255]);
    let place = area(100.0, 100.0, 80.0, 40.0);
    let contents = [
        "q 0 0 9 9 re W n",
        "0 0 9 9 re W n",
        "Q Q 0 0 9 9 re W n",
        "9 0 0 9 5000 5000 cm",
        "q q q BT /F1 9 Tf 7 Tr",
        "BT 3 Tr",
        "/Clear gs",
        "/Masked gs",
        "/Darken gs 0 g 0 0 612 792 re f",
        "/OC /Hidden BDC",
        "/OC /Hidden BDC BT q /P BMC",
        "/Fm Do",
        "0 0 1 rg 0 0 612 792 re f",
        "0 0 1 rg 0 0 612 792 re",
        "0 0 9 9 re W",
        "0 0 9 9 re W* q",
        "% a comment",
    ];
    for content in contents {
        let mut doc = common::document(&[page(content)]);
        let layer = common::add_layer(&mut doc, false);
        common::add_resource(&mut doc, 1, "Properties", "Hidden", layer);
        let clear = dictionary! { "ca" => 0.0, "CA" => 0.0 };
        common::add_resource(&mut doc, 1, "ExtGState", "Clear", clear);
        common::add_resource(
            &mut doc,
            1,
            "ExtGState",
            "Darken",
            dictionary! { "BM" => "Darken" },
        );
        let nothing = add_form(&mut doc, UPRIGHT, "");
        let group = dictionary! { "S" => "Transparency", "CS" => "DeviceGray" };
        let form = doc.get_object_mut(nothing).and_then(Object::as_stream_mut);
        form.expect("a form").dict.set("Group", group);
        let mask = dictionary! { "S" => "Luminosity", "G" => nothing };
        common::add_resource(
            &mut doc,
            1,
            "ExtGState",
            "Masked",
            dictionary! { "SMask" => mask },
        );
        let form = add_form(&mut doc, UPRIGHT, "0 0 9 9 re W n q q");
        common::add_resource(&mut doc, 1, "XObject", "Fm", form);

        let values = [
            Drawn::Image {
                page: 1,
                area: place,
                png: red.clone(),
            },
            Drawn::Check {
                page: 1,
                area: area(100.0, 200.0, 40.0, 40.0),
                on: true,
            },
        ];
        let doc = common::save_classic(doc);
        let image = render(draw(doc, &values), 1, 1.0);
        assert_eq!(
            pixel_at(&image, 1.0, 140.0, 120.0),
            [255, 0, 0, 255],
            "{content}"
        );
        assert_ne!(pixel_at(&image, 1.0, 101.0, 220.0), WHITE, "{content}");
    }

    // A form that leaves a hidden layer open hides everything after it in some
    // viewers, and nothing on the page can end that.
    let mut doc = common::document(&[page("/Fm Do")]);
    let layer = common::add_layer(&mut doc, false);
    let form = add_form(&mut doc, UPRIGHT, "/OC /Hidden BDC");
    let dict = doc.get_object_mut(form).and_then(Object::as_stream_mut);
    let resources = dict.expect("a form").dict.get_mut(b"Resources");
    let resources = resources.and_then(Object::as_dict_mut).expect("resources");
    resources.set("Properties", dictionary! { "Hidden" => layer });
    common::add_resource(&mut doc, 1, "XObject", "Fm", form);
    let value = Drawn::Image {
        page: 1,
        area: place,
        png: red,
    };
    let result = try_draw(common::save_classic(doc), &[value], &meta());
    assert_eq!(result, Err(PdfError::CannotRewrite));
}

/// Content that the page draws can't hide a value or the stamp either.
#[test]
fn nested_content_that_leaves_something() {
    let refused = Err(PdfError::CannotRewrite);
    let place = area(100.0, 100.0, 80.0, 40.0);
    let stamp = Meta {
        stamp: true,
        ..meta()
    };
    let nothing = Meta {
        stamp: false,
        ..meta()
    };
    for (contents, expected) in [
        (common::LEAVING.as_slice(), refused),
        (common::BALANCED.as_slice(), Ok(())),
    ] {
        for content in contents {
            for way in common::WAYS {
                for is_used in [true, false] {
                    let mut doc = common::document(&[page("")]);
                    let operators = common::nest(&mut doc, way, content);
                    if is_used {
                        let stream = Stream::new(Dictionary::new(), operators.into());
                        let stream = doc.add_object(stream);
                        common::page_mut(&mut doc, 1).set("Contents", stream);
                    }
                    let bytes = common::save_classic(doc);
                    let case = format!("{content}, {way}, used: {is_used}");
                    let value = [text(1, "Ada", place)];
                    let drawn = try_draw(bytes.clone(), &value, &nothing);
                    if let Ok(drawn) = &drawn {
                        let image = render(drawn.clone(), 1, 1.0);
                        let has_ink = (100..140).any(|y| {
                            (100..180)
                                .any(|x| pixel_at(&image, 1.0, f64::from(x), f64::from(y))[0] < 99)
                        });
                        assert!(has_ink, "{case}");
                    }
                    assert_eq!(drawn.map(|_| ()), expected, "{case}");
                    let stamped = try_draw(bytes.clone(), &[], &stamp).map(|_| ());
                    assert_eq!(stamped, expected, "stamp, {case}");
                    let same = try_draw(bytes, &[], &nothing).map(|_| ());
                    assert_eq!(same, expected, "nothing, {case}");
                }
            }
        }
    }
}

/// A page can replace the colours of the device, also where only other viewers do it.
#[test]
fn colors_of_the_page_are_not_used() {
    let place = area(100.0, 100.0, 80.0, 40.0);
    let stamped = Meta {
        stamp: true,
        ..meta()
    };
    for (has_defaults, count) in [(false, 0), (true, 2)] {
        let mut doc = common::document(&[page("")]);
        if has_defaults {
            common::add_white_defaults(&mut doc);
        }
        let bytes = common::save_classic(doc);
        let image = Drawn::Image {
            page: 1,
            area: area(200.0, 100.0, 80.0, 40.0),
            png: quarters(),
        };
        let values = [text(1, "Ada", place), image];
        let drawn = try_draw(bytes, &values, &stamped).expect("a file");
        let drawn = lopdf::Document::load_mem(&drawn).expect("the file");
        let page = drawn.get_pages()[&1];
        let content = drawn.get_page_content(page);
        let sets_color = content.windows(4).any(|part| part == b"0 g\n");
        assert_eq!(sets_color, !has_defaults);
        let uses_device = drawn.objects.values().any(|object| {
            let space = object
                .as_stream()
                .and_then(|image| image.dict.get(b"ColorSpace"));
            space
                .and_then(Object::as_name)
                .is_ok_and(|name| name == b"DeviceRGB")
        });
        assert_eq!(uses_device, !has_defaults);
        // The values and the stamp.
        assert_eq!(common::plain_defaults(&drawn), count);
    }
}

/// What only some viewers find is refused, whatever leads to it.
#[test]
fn hidden_ways_to_content() {
    let place = area(100.0, 100.0, 80.0, 40.0);
    for (way, doc) in common::hidden_ways() {
        let bytes = common::save_classic(doc);
        let result = try_draw(bytes.clone(), &[text(1, "Ada", place)], &meta());
        assert_eq!(result.map(|_| ()), Err(PdfError::CannotRewrite), "{way}");
        let result = open(bytes).stamp_all_pages("Ada").map(|_| ());
        assert_eq!(result, Err(PdfError::CannotRewrite), "{way}");
    }
    let bytes = common::save_classic(common::other_streams());
    assert!(try_draw(bytes, &[text(1, "Ada", place)], &meta()).is_ok());
}

/// Glyphs that draw glyphs, also in a circle, are looked at without running out of stack.
#[test]
fn glyphs_in_glyphs() {
    for count in [1, 2, 5000] {
        let mut doc = common::document(&[page("BT /T 9 Tf (a) Tj ET")]);
        let fonts: Vec<_> = (0..count).map(|_| doc.new_object_id()).collect();
        for (at, id) in fonts.iter().enumerate() {
            let next = fonts[(at + 1) % count];
            let glyph = b"9 0 d0 BT /T 9 Tf (a) Tj ET".to_vec();
            let glyph = doc.add_object(Stream::new(Dictionary::new(), glyph));
            let mut font = common::type3_font(&mut doc);
            font.set("CharProcs", dictionary! { "a" => glyph });
            let names = dictionary! { "Font" => dictionary! { "T" => next } };
            font.set("Resources", names);
            doc.objects.insert(*id, font.into());
        }
        common::add_resource(&mut doc, 1, "Font", "T", fonts[0]);
        let place = area(100.0, 100.0, 80.0, 40.0);
        let result = try_draw(common::save_classic(doc), &[text(1, "Ada", place)], &meta());
        assert!(result.is_ok(), "{count}");
    }
}

/// A page can't draw a value a second time, by guessing its name.
#[test]
fn names_of_values_cannot_be_guessed() {
    let guesses: String = (0..9)
        .map(|at| format!("q 1 0 0 1 200 -300 cm /Signxline{at} Do Q "))
        .collect();
    let place = area(100.0, 100.0, 80.0, 40.0);
    let bytes = common::save_classic(common::document(&[page(&guesses)]));
    let image = render(draw(bytes, &[text(1, "Ada", place)]), 1, 1.0);
    assert_ink_in(&image, 1.0, place, "guessed");
}

/// Values are drawn in the order in which they are given.
#[test]
fn later_values_are_on_top() {
    let place = area(100.0, 100.0, 80.0, 40.0);
    let image = |color: [u8; 4]| Drawn::Image {
        page: 1,
        area: place,
        png: png(2, 1, |_, _| color),
    };
    let values = [image([255, 0, 0, 255]), image([0, 0, 255, 255])];
    let image = render(draw(blank(), &values), 1, 1.0);
    assert_eq!(pixel_at(&image, 1.0, 140.0, 120.0), [0, 0, 255, 255]);
}

/// A page of 240 by 60 points, whose light box is the area of the value.
#[test]
fn golden_per_tab_type() {
    let place = area(20.0, 10.0, 200.0, 40.0);
    let write = |value: &str, bold: bool| Drawn::Text {
        page: 1,
        area: place,
        laid: laid(value, bold, 14.0, place),
    };
    let image = |png: Vec<u8>| Drawn::Image {
        page: 1,
        area: place,
        png,
    };
    // A wave, as if somebody had signed.
    let signature = png(400, 100, |x, y| {
        let wave = 50.0 + 40.0 * (f64::from(x) / 25.0).sin() * (1.0 - f64::from(x) / 500.0);
        let is_ink = (f64::from(y) - wave).abs() < 6.0;
        [0, 0, 120, if is_ink { 255 } else { 0 }]
    });
    let initials = png(100, 100, |x, y| {
        let is_ink = x.abs_diff(y) < 8 || (x + y).abs_diff(100) < 8;
        [0, 0, 0, if is_ink { 255 } else { 0 }]
    });
    let small = area(20.0, 20.0, 16.0, 16.0);
    let tabs = [
        ("sign_here", vec![image(signature)]),
        ("initials", vec![image(initials)]),
        ("date_signed", vec![write("12/24/2026", false)]),
        ("full_name", vec![write("Ada Lovelace", true)]),
        ("email", vec![write("ada@example.com", false)]),
        ("company", vec![write("Analytical Engines & Söhne", true)]),
        ("title", vec![write("Αναλύτρια, Аналитик", false)]),
        // Letters that only a fallback font has, and a script from right to left.
        ("text", vec![write("李 signed محمد", false)]),
        ("number", vec![write("42", false)]),
        ("numerical", vec![write("$1,234,567.89", false)]),
        ("date", vec![write("2026-12-24", false)]),
        ("list", vec![write("Express delivery (2 days)", false)]),
        (
            "checkbox",
            vec![
                Drawn::Check {
                    page: 1,
                    area: small,
                    on: true,
                },
                Drawn::Check {
                    page: 1,
                    area: area(60.0, 20.0, 16.0, 16.0),
                    on: false,
                },
            ],
        ),
        (
            "radio",
            vec![
                Drawn::Radio {
                    page: 1,
                    area: small,
                    on: true,
                },
                Drawn::Radio {
                    page: 1,
                    area: area(60.0, 20.0, 16.0, 16.0),
                    on: false,
                },
            ],
        ),
        (
            "note",
            vec![write(
                "Please read page 2 before you sign, and keep a copy.",
                false,
            )],
        ),
    ];
    let page = Page {
        media_box: [0.0, 0.0, 240.0, 60.0],
        ..page("0.8 G 20 10 200 40 re S")
    };
    let doc = common::save_classic(common::document(&[page]));
    for (name, values) in tabs {
        let doc = open(draw(doc.clone(), &values));
        let image = doc.render(1, RenderSize::Width(GOLDEN_WIDTH));
        assert_golden(&format!("tab_{name}"), &image.expect("an image"));
    }
}

#[test]
fn text_is_searchable() {
    let place = area(50.0, 50.0, 400.0, 200.0);
    let doc = common::save_classic(common::document(&[Page::default()]));
    for value in [
        "Ada Lovelace",
        "Straße 12, Łódź",
        "office affine",
        "李 signed",
    ] {
        let doc = open(draw(doc.clone(), &[text(1, value, place)]));
        let pages = doc.text().expect("the text");
        let found: String = pages[0]
            .glyphs
            .iter()
            .map(|glyph| glyph.text.as_str())
            .collect();
        assert_eq!(found, format!("Hello{value}"));
    }
    // Glyphs from right to left are drawn from the left, and each has its own letters.
    let value = "محمد";
    let doc = open(draw(doc, &[text(1, value, place)]));
    let pages = doc.text().expect("the text");
    let found: String = pages[0].glyphs[5..]
        .iter()
        .rev()
        .map(|glyph| glyph.text.as_str())
        .collect();
    assert_eq!(found, value);
}

#[test]
fn stamp_and_values() {
    let doc = common::save_classic(common::document(&[Page::default(), Page::default()]));
    let stamped = Meta {
        stamp: true,
        ..meta()
    };
    let place = area(50.0, 50.0, 200.0, 40.0);
    let bytes = try_draw(doc.clone(), &[text(2, "Ada", place)], &stamped).expect("a file");
    let pages = open(bytes).text().expect("the text");
    let read = |page: usize| -> String {
        let glyphs = pages[page].glyphs.iter();
        glyphs.map(|glyph| glyph.text.as_str()).collect()
    };
    assert_eq!(read(0), format!("HelloEnvelope ID: {ID}"));
    assert_eq!(read(1), format!("HelloAdaEnvelope ID: {ID}"));
    // As the server stamps an original.
    let alone = try_draw(doc.clone(), &[], &stamped).expect("a file");
    let expected = open(doc)
        .stamp_all_pages(&format!("Envelope ID: {ID}"))
        .expect("a file");
    assert_eq!(render(alone, 1, 1.0), render(expected, 1, 1.0));
}

fn load(bytes: &[u8]) -> lopdf::Document {
    lopdf::Document::load_mem(bytes).expect("a readable file")
}

fn metadata(bytes: &[u8]) -> String {
    let doc = load(bytes);
    let stream = doc
        .catalog()
        .and_then(|catalog| catalog.get_deref(b"Metadata", &doc));
    let stream = stream.and_then(Object::as_stream).expect("the metadata");
    let content = stream.get_plain_content().expect("the metadata");
    String::from_utf8(content).expect("UTF-8")
}

#[test]
fn metadata_names_the_envelope() {
    let hash = "ab".repeat(32);
    let with_hash = Meta {
        audit_hash: Some([0xAB; 32]),
        ..meta()
    };
    let first = try_draw(blank(), &[], &meta()).expect("a file");
    assert!(metadata(&first).contains(ID));
    assert!(!metadata(&first).contains("auditHash"));
    // Drawn again: the entries are replaced.
    let second = try_draw(first, &[], &with_hash).expect("a file");
    let second = metadata(&second);
    assert_eq!(second.matches(ID).count(), 1, "{second}");
    assert_eq!(second.matches(&hash).count(), 1, "{second}");

    let title = "<dc:title>A title</dc:title>";
    let old = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description xmlns:dc=\"http://purl.org/dc/elements/1.1/\">{title}\
         </rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    for (old, keeps_title) in [(old.as_str(), true), ("<broken", false)] {
        let mut doc = common::document(&[page("")]);
        let stream = lopdf::Stream::new(dictionary! { "Type" => "Metadata" }, old.into());
        let stream = doc.add_object(stream);
        doc.catalog_mut()
            .expect("the catalog")
            .set("Metadata", stream);
        let bytes = try_draw(common::save_classic(doc), &[], &with_hash).expect("a file");
        let written = metadata(&bytes);
        assert!(written.contains(ID) && written.contains(&hash), "{written}");
        assert_eq!(written.contains(title), keeps_title, "{written}");
    }
}

#[test]
fn envelope_ids_that_cannot_be_written() {
    for id in ["", " ", "é", "a\nb"] {
        let meta = Meta {
            envelope_id: id.into(),
            ..meta()
        };
        assert_eq!(
            try_draw(blank(), &[], &meta),
            Err(PdfError::UnsupportedText),
            "{id:?}"
        );
    }
    let meta = Meta {
        envelope_id: "<a>&\"'".into(),
        ..meta()
    };
    let bytes = try_draw(blank(), &[], &meta).expect("a file");
    assert!(metadata(&bytes).contains("&lt;a&gt;&amp;"));
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let place = area(50.0, 50.0, 200.0, 60.0);
    let values = [
        text(1, "Ada Lovelace 李 محمد", place),
        Drawn::Image {
            page: 2,
            area: place,
            png: quarters(),
        },
        Drawn::Check {
            page: 1,
            area: place,
            on: true,
        },
    ];
    let doc = common::save_classic(common::document(&[Page::default(), Page::default()]));
    let stamped = Meta {
        stamp: true,
        audit_hash: Some([7; 32]),
        ..meta()
    };
    let write = || try_draw(doc.clone(), &values, &stamped).expect("a file");
    assert!(write() == write());
    let flatten = || open(doc.clone()).flatten().expect("a file");
    assert!(flatten() == flatten());
}

#[test]
fn only_the_pages_with_values_change() {
    let mut doc = common::document(&[Page::default(), Page::default(), Page::default()]);
    // The first two share their resources.
    let resources = common::page_mut(&mut doc, 1)
        .get(b"Resources")
        .expect("resources")
        .clone();
    let resources = doc.add_object(resources);
    for number in [1, 2] {
        common::page_mut(&mut doc, number).set("Resources", resources);
    }
    doc.prune_objects();
    let bytes = draw(
        common::save_classic(doc.clone()),
        &[text(2, "Ada", area(9.0, 9.0, 90.0, 30.0))],
    );
    let written = load(&bytes);
    let pages = doc.get_pages();
    let root = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .expect("the root");
    for (id, object) in &doc.objects {
        let after = written.get_object(*id).expect("an object");
        if ![pages[&2], root].contains(id) {
            match (object, after) {
                (Object::Stream(before), Object::Stream(after)) => {
                    assert_eq!(before.content, after.content);
                    assert_eq!(before.dict, after.dict);
                }
                _ => assert_eq!(object, after, "{id:?}"),
            }
            continue;
        }
        let without = |object: &Object| -> Dictionary {
            let mut dict = object.as_dict().expect("a dictionary").clone();
            for key in ["Contents", "Resources", "Metadata"] {
                dict.remove(key.as_bytes());
            }
            dict
        };
        assert_eq!(without(object), without(after), "{id:?}");
    }
}

#[test]
fn fonts_are_embedded_in_part() {
    let bytes = draw(
        blank(),
        &[text(1, "Ada Lovelace", area(50.0, 50.0, 200.0, 60.0))],
    );
    let doc = load(&bytes);
    let files = doc.objects.values().filter_map(|object| {
        let dict = object.as_dict().ok()?;
        ["FontFile2", "FontFile3"]
            .iter()
            .find_map(|key| dict.get_deref(key.as_bytes(), &doc).ok())
    });
    let sizes: Vec<usize> = files
        .map(|file| file.as_stream().expect("a font").content.len())
        .collect();
    assert_eq!(sizes.len(), 1);
    assert!(sizes[0] < 20_000, "{sizes:?}");
    let has_map = doc
        .objects
        .values()
        .any(|object| object.as_dict().is_ok_and(|dict| dict.has(b"ToUnicode")));
    assert!(has_map);
}

#[test]
fn values_that_cannot_be_drawn() {
    let place = area(50.0, 50.0, 100.0, 40.0);
    let good = quarters();
    let image = |area: Area, png: &[u8]| Drawn::Image {
        page: 1,
        area,
        png: png.to_vec(),
    };
    let check = |area: Area| Drawn::Check {
        page: 1,
        area,
        on: true,
    };
    let mut unknown = laid("Ada", false, 12.0, place);
    unknown.lines[0].runs[0].font.sha256 = [0; 32];
    let mut without_glyph = laid("Ada", false, 12.0, place);
    without_glyph.lines[0].runs[0].text = "\u{10FFFF}".into();
    let mut moved = laid("Ada", false, 12.0, place);
    moved.lines[0].x = 600.0;
    let mut nowhere = laid("Ada", false, 12.0, place);
    nowhere.lines[0].baseline = f32::NAN;
    let mut huge = laid("Ada", false, 12.0, place);
    huge.size = f32::INFINITY;
    let mut header = good.clone();
    // Its header says that it is 2^31 - 1 pixels wide.
    header[16..20].copy_from_slice(&[0x7F, 0xFF, 0xFF, 0xFF]);
    // On the page, but not in the area of its tab.
    let beside = |x: f32, y: f32| {
        let mut laid = laid("Ada", false, 12.0, place);
        laid.lines[0].x += x;
        laid.lines[0].baseline += y;
        Drawn::Text {
            page: 1,
            area: place,
            laid,
        }
    };
    let bad = [
        ("text left of its area", beside(-3.0, 0.0)),
        ("text right of its area", beside(90.0, 0.0)),
        ("text above its area", beside(0.0, -9.0)),
        ("text below its area", beside(0.0, 38.0)),
        ("no PNG", image(place, b"GIF89a")),
        ("cut PNG", image(place, &good[..good.len() / 2])),
        ("huge PNG", image(place, &header)),
        ("no width", image(area(9.0, 9.0, 0.0, 9.0), &good)),
        ("no height", check(area(9.0, 9.0, 9.0, 0.0))),
        ("negative", check(area(9.0, 9.0, -9.0, 9.0))),
        ("not a number", check(area(f32::NAN, 9.0, 9.0, 9.0))),
        ("infinite", check(area(9.0, 9.0, f32::INFINITY, 9.0))),
        ("beside the page", check(area(700.0, 9.0, 9.0, 9.0))),
        ("over the edge", image(area(600.0, 9.0, 40.0, 40.0), &good)),
        (
            "unknown font",
            Drawn::Text {
                page: 1,
                area: place,
                laid: unknown,
            },
        ),
        (
            "no glyph",
            Drawn::Text {
                page: 1,
                area: place,
                laid: without_glyph,
            },
        ),
        (
            "text over the edge",
            Drawn::Text {
                page: 1,
                area: place,
                laid: moved,
            },
        ),
        (
            "text without a place",
            Drawn::Text {
                page: 1,
                area: place,
                laid: nowhere,
            },
        ),
        (
            "infinite text",
            Drawn::Text {
                page: 1,
                area: place,
                laid: huge,
            },
        ),
    ];
    for (case, value) in bad {
        let result = try_draw(blank(), &[value], &meta()).map(|bytes| bytes.len());
        assert_eq!(result, Err(PdfError::UnusableValue), "{case}");
    }
    for page in [0, 2] {
        let value = Drawn::Radio {
            page,
            area: place,
            on: true,
        };
        let error = PdfError::PageOutOfRange { page, pages: 1 };
        assert_eq!(try_draw(blank(), &[value], &meta()), Err(error));
    }
    // Up to the edges is fine.
    assert!(try_draw(blank(), &[beside(1.0, 1.0)], &meta()).is_ok());
    let whole = check(area(0.0, 0.0, 612.0, 792.0));
    assert!(try_draw(blank(), &[whole], &meta()).is_ok());
}

#[test]
fn signed_input() {
    let mut doc = common::document(&[page("")]);
    let range: Vec<Object> = [0, 1, 2, 3].map(Object::from).to_vec();
    let signature = dictionary! { "Type" => "Sig", "ByteRange" => range };
    let signature = doc.add_object(signature);
    doc.catalog_mut()
        .expect("the catalog")
        .set("Perms", dictionary! { "DocMDP" => signature });
    let result = try_draw(common::save_classic(doc), &[], &meta());
    assert_eq!(result, Err(PdfError::Signed));
}

/// What someone signed can't end up in a log.
#[test]
fn debug_output_hides_the_value() {
    let place = area(50.0, 50.0, 100.0, 40.0);
    let shown = format!("{:?}", text(1, "Lovelace", place));
    assert!(
        !shown.contains("Lovelace") && shown.contains("Text"),
        "{shown}"
    );
    let image = Drawn::Image {
        page: 1,
        area: place,
        png: vec![123; 1000],
    };
    assert!(format!("{image:?}").len() < 100);
}

/// `/Rotate` and the size of a page are those that `pages` tells.
#[test]
fn many_values_on_many_pages() {
    let pages: Vec<Page> = (0..40)
        .map(|at| Page {
            rotate: Some(90 * (at % 4)),
            media_box: [0.0, 0.0, 300.0 + 10.0 * at as f64, 400.0],
            ..page("0.9 g 0 0 5 5 re f")
        })
        .collect();
    let doc = common::save_classic(common::document(&pages));
    let place = area(100.0, 100.0, 100.0, 30.0);
    let values: Vec<Drawn> = (1..=40)
        .rev()
        .map(|at| text(at, &format!("Page {at}"), place))
        .collect();
    let bytes = draw(doc, &values);
    let pages = open(bytes).text().expect("the text");
    for page in pages {
        let read: String = page
            .glyphs
            .iter()
            .map(|glyph| glyph.text.as_str())
            .collect();
        assert_eq!(read, format!("Page {}", page.page));
    }
}
