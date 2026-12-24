//! Text is measured as `krilla` draws it.

mod common;

use common::{PAGE, PEN, direction, draw, fixtures, fonts};
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object};
use signxline_core::layout::{Area, FontId, Metrics, lay_out};
use signxline_fonts::Fonts;
use signxline_pdf::RenderSize;

/// The font of the chain that has all of `run`.
fn font_for(fonts: &Fonts, name: &str, bold: bool, run: &str) -> FontId {
    let chain = fonts.chain(name, bold);
    *chain
        .iter()
        .find(|font| fonts.measure(font, 10.0, run, direction(run)).is_some())
        .unwrap()
}

/// Runs whose last glyph stands on the pen: `pen_after` can't see an accent's
/// offset.
const RUNS: [(&str, &str, &str); 9] = [
    ("plain", "Arial", "Hamburg 123"),
    ("kerned", "Arial", "AVAToYou, LTa"),
    ("kerned serif", "TimesNewRoman", "AVAToYou, LTa"),
    ("fixed", "CourierNew", "Wide i"),
    ("combining", "Arial", "x\u{323}\u{301}E\u{302}\u{301}n"),
    ("overhanging", "TimesNewRoman", "jaſ"),
    ("Hebrew", "Arial", "שלום עולם"),
    ("Arabic", "Arial", "لام"),
    ("trailing space", "Arial", "abc  "),
];

/// Where `krilla` leaves the pen, from the widths and the adjustments it
/// writes.
fn pen_after(pdf: &[u8]) -> f32 {
    let doc = Document::load_mem(pdf).unwrap();
    let page = doc.page_iter().next().unwrap();
    let fonts = doc.get_page_fonts(page).unwrap();
    let content = Content::decode(&doc.get_page_content(page)).unwrap();
    let mut widths = Vec::new();
    let (mut size, mut pen) = (0.0, f32::NAN);
    for op in content.operations {
        let args = &op.operands;
        match op.operator.as_str() {
            "Tf" => {
                widths = glyph_widths(&doc, fonts[args[0].as_name().unwrap()]);
                size = args[1].as_float().unwrap();
            }
            "Tm" => pen = args[4].as_float().unwrap(),
            "Tj" => pen += shown(&args[0], &widths) * size,
            "TJ" => {
                for part in args[0].as_array().unwrap() {
                    pen += shown(part, &widths) * size;
                }
            }
            _ => {}
        }
    }
    pen
}

/// How far a part of a text operator moves the pen, in font sizes.
fn shown(part: &Object, widths: &[f32]) -> f32 {
    match part {
        Object::String(codes, _) => codes
            .chunks(2)
            .map(|code| widths[usize::from(u16::from_be_bytes([code[0], code[1]]))] / 1000.0)
            .sum(),
        adjustment => -adjustment.as_float().unwrap() / 1000.0,
    }
}

/// The widths of a composite font's glyphs, by CID.
fn glyph_widths(doc: &Document, font: &Dictionary) -> Vec<f32> {
    let array = |object| doc.dereference(object).unwrap().1.as_array().unwrap();
    let descendants = array(font.get(b"DescendantFonts").unwrap());
    let cid_font = doc
        .dereference(&descendants[0])
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    let mut widths = vec![f32::NAN; 200];
    let mut entries = array(cid_font.get(b"W").unwrap()).iter();
    while let Some(first) = entries.next() {
        let first = first.as_i64().unwrap() as usize;
        match entries.next().unwrap() {
            Object::Array(each) => {
                for (i, width) in each.iter().enumerate() {
                    widths[first + i] = width.as_float().unwrap();
                }
            }
            last => {
                let last = last.as_i64().unwrap() as usize;
                let width = entries.next().unwrap().as_float().unwrap();
                widths[first..=last].fill(width);
            }
        }
    }
    widths
}

/// Left, top, right and bottom of what is visible, from the pen's start and
/// with y growing downwards; `None` if nothing is.
fn visible(pdf: Vec<u8>) -> Option<[f32; 4]> {
    const SCALE: f32 = 8.0;
    let doc = signxline_pdf::Document::open(pdf).unwrap();
    let image = doc.render(1, RenderSize::Scale(SCALE.into())).unwrap();
    assert_eq!(image.width as f32, PAGE.0 * SCALE);
    let mut bounds: Option<[f32; 4]> = None;
    for (i, pixel) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
        if pixel[0] > 250 {
            continue;
        }
        let (x, y) = (i as u32 % image.width, i as u32 / image.width);
        let (x, y) = (x as f32 / SCALE - PEN.0, y as f32 / SCALE - PEN.1);
        let far = (x + 1.0 / SCALE, y + 1.0 / SCALE);
        let b = bounds.get_or_insert([x, y, far.0, far.1]);
        *b = [b[0].min(x), b[1].min(y), b[2].max(far.0), b[3].max(far.1)];
    }
    bounds
}

fn near(a: f32, b: f32, by: f32) -> bool {
    (a - b).abs() <= by
}

#[test]
fn advance_is_that_of_the_drawn_run() {
    let fonts = fonts();
    for bold in [false, true] {
        for (what, name, run) in RUNS {
            let font = font_for(&fonts, name, bold, run);
            for size in [6.0, 10.5, 40.0] {
                let measured = fonts
                    .measure(&font, size, run, direction(run))
                    .unwrap()
                    .advance;
                let drawn = pen_after(&draw(&fonts, &font, size, run)) - PEN.0;
                assert!(
                    near(measured, drawn, 0.01),
                    "{what} {size}: {measured}, {drawn}"
                );
            }
        }
    }
}

/// Without this, the runs above could pass with a sum of the letters' widths.
#[test]
fn runs_are_shaped() {
    let fonts = fonts();
    for (run, shaped) in [("AVAToYou, LTa", true), ("لام", true), ("Hamburg", false)] {
        let font = font_for(&fonts, "Arial", false, run);
        let width = |s: &str| fonts.measure(&font, 40.0, s, direction(s)).unwrap().advance;
        let letters: f32 = run.chars().map(|c| width(&c.to_string())).sum();
        assert_eq!(!near(width(run), letters, 1.0), shaped, "{run}");
    }
}

#[test]
fn ink_is_that_of_the_pixels() {
    let fonts = fonts();
    // Higher and deeper than the font says its lines are.
    let high = ("high", "Arial", "\u{47c}");
    let deep = ("deep", "Arial", "\u{2502}");
    let han = ("CFF outlines", "Arial", "李小龙");
    for bold in [false, true] {
        for (what, name, run) in RUNS.into_iter().chain([high, deep, han]) {
            let font = font_for(&fonts, name, bold, run);
            let extent = fonts.measure(&font, 40.0, run, direction(run)).unwrap();
            let [left, top, right, bottom] = visible(draw(&fonts, &font, 40.0, run)).unwrap();
            let seen = format!("{what}: {extent:?}, pixels {left} {top} {right} {bottom}");
            assert!(near(extent.ink_left, left, 0.5), "{seen}");
            assert!(near(extent.ink_right, right, 0.5), "{seen}");

            // The font's own height, unless something visible is outside it.
            let line = fonts.measure(&font, 40.0, " ", direction(" ")).unwrap();
            assert!(near(extent.ascent, line.ascent.max(-top), 0.5), "{seen}");
            assert!(
                near(extent.descent, line.descent.max(bottom), 0.5),
                "{seen}"
            );
            assert!(
                what != "high" || extent.ascent > line.ascent + 1.0,
                "{seen}"
            );
            assert!(
                what != "deep" || extent.descent > line.descent + 1.0,
                "{seen}"
            );
        }
    }
    // An overhang on each side, or the test above shows nothing.
    let font = font_for(&fonts, "TimesNewRoman", false, "jaſ");
    let extent = fonts.measure(&font, 40.0, "jaſ", direction("jaſ")).unwrap();
    assert!(extent.ink_left < -0.5 && extent.ink_right > extent.advance + 0.5);
}

#[test]
fn nothing_visible_has_no_ink() {
    let fonts = fonts();
    let font = fonts.chain("Arial", false)[0];
    for run in ["", "  "] {
        let extent = fonts.measure(&font, 40.0, run, direction(run)).unwrap();
        assert_eq!((extent.ink_left, extent.ink_right), (0.0, 0.0));
        assert!(extent.ascent > 30.0 && extent.descent > 5.0, "{extent:?}");
    }
    assert_eq!(
        fonts
            .measure(&font, 40.0, "", direction(""))
            .unwrap()
            .advance,
        0.0
    );
}

#[test]
fn what_cannot_be_drawn_has_no_measure() {
    let fonts = fonts();
    let sans = fonts.chain("Arial", false)[0];
    let han = font_for(&fonts, "Arial", false, "李");
    for (font, run) in [
        (sans, "李"),
        (sans, "ab李c"),
        (han, "李a"),
        // Shaping makes these invisible, but the font has none of them.
        (han, "李\u{200d}"),
        (sans, "a\u{fe0f}"),
        (sans, "a\u{e0041}"),
    ] {
        assert_eq!(
            fonts.measure(&font, 10.0, run, direction(run)),
            None,
            "{run:?}"
        );
    }
    let unknown = FontId {
        sha256: [0; 32],
        index: 0,
    };
    let no_index = FontId { index: 1, ..sans };
    for font in [unknown, no_index] {
        assert_eq!(fonts.measure(&font, 10.0, "a", direction("a")), None);
    }
    // No number that isn't finite.
    for size in [f32::NAN, f32::INFINITY, f32::MAX] {
        assert_eq!(fonts.measure(&sans, size, "ab", direction("ab")), None);
    }
}

/// A picture or a coloured glyph would be drawn, but has no outline to measure.
#[test]
fn coloured_glyphs_have_no_measure() {
    let fonts = Fonts::load(Some(&fixtures().join("colour"))).unwrap();
    let font = fonts.chain("Arial", false)[3];
    assert!(fonts.measure(&font, 10.0, "李", direction("李")).is_some());
    assert_eq!(fonts.measure(&font, 10.0, "龙", direction("龙")), None);
    assert_eq!(fonts.measure(&font, 10.0, "李龙", direction("李龙")), None);
}

/// Alone, lam is wider than when alef joins it.
#[test]
fn a_joined_word_is_not_split() {
    let fonts = fonts();
    let font = font_for(&fonts, "Arial", false, "لا");
    let width = |run| {
        let extent = fonts.measure(&font, 40.0, run, direction(run)).unwrap();
        extent
            .advance
            .max(extent.ink_right - extent.ink_left.min(0.0))
    };
    assert!(width("ل") > width("لا") + 1.0);
    let area = Area {
        x: 0.0,
        y: 0.0,
        width: width("لا"),
        height: 200.0,
        one_line: false,
    };
    let laid = lay_out("لا لا", &[font], 40.0, area, &fonts).unwrap();
    let lines: Vec<String> = laid.lines.iter().map(|line| line.text()).collect();
    assert_eq!((laid.size, lines), (40.0, vec!["لا".to_owned(); 2]));
}

/// So that the text can be searched for and copied.
#[test]
fn glyphs_name_their_text() {
    let fonts = fonts();
    for (run, expected) in [
        ("abc", vec!["a", "b", "c"]),
        // One glyph for two characters, and two for as many.
        ("ae\u{301}b", vec!["a", "e\u{301}", "b"]),
        ("ax\u{323}b", vec!["a", "x\u{323}", "x\u{323}", "b"]),
        // From left to right, so the last letter comes first.
        ("אבג", vec!["ג", "ב", "א"]),
    ] {
        let font = font_for(&fonts, "Arial", false, run);
        let glyphs = fonts.shape(&font, run, direction(run)).unwrap();
        let texts: Vec<&str> = glyphs.iter().map(|g| &run[g.text_range.clone()]).collect();
        assert_eq!(texts, expected);
    }
}

/// The two fixtures with the same letters differ, so the bold one is used.
#[test]
fn bold_takes_a_bold_extra_font() {
    let fonts = fonts();
    let font = font_for(&fonts, "Arial", true, "لام");
    let bold = std::fs::read(fixtures().join("arabic-bold.ttf")).unwrap();
    assert_eq!(fonts.bytes(&font), bold);
}
