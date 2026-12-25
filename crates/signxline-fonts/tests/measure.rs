//! Text is measured as `krilla` draws it.

mod common;

use std::path::PathBuf;
use std::slice::from_ref;

use common::{PAGE, PEN, direction, draw, fixtures, fonts};
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object};
use signxline_core::layout::{Area, Direction, FontId, LayoutError, Metrics, lay_out};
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
    for (font, run) in [(sans, "李"), (sans, "ab李c"), (han, "李a")] {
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

/// The font has a glyph for "小", with nothing in it.
#[test]
fn a_blank_glyph_is_a_missing_one() {
    let blank = Fonts::load(Some(&fixtures().join("blank"))).unwrap();
    let font = blank.chain("Arial", false)[3];
    let missing = |run: &'static str| -> Vec<&str> {
        let parts = blank.missing(&font, run, direction(run)).into_iter();
        parts.map(|part| &run[part]).collect()
    };
    assert!(missing("李龙").is_empty());
    assert_eq!(missing("小"), ["小"]);
    assert_eq!(missing("李小龙"), ["小"]);
    assert!(
        blank
            .shape(&font, "李小龙", Direction::LeftToRight)
            .is_none()
    );
    let area = Area {
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 40.0,
        one_line: false,
    };
    let laid = |fonts: &Fonts| lay_out("李小龙", &fonts.chain("Arial", false), 10.0, area, fonts);
    assert_eq!(laid(&blank), Err(LayoutError::NoGlyph('小')));

    // The next font that has it draws it.
    let folder = tempfile::tempdir().unwrap();
    for (from, to) in [("blank/han-blank.otf", "a.otf"), ("han.otf", "b.otf")] {
        std::fs::copy(fixtures().join(from), folder.path().join(to)).unwrap();
    }
    let both = Fonts::load(Some(folder.path())).unwrap();
    let chain = both.chain("Arial", false);
    let laid = laid(&both).unwrap();
    let runs = laid.lines[0].runs.iter();
    let runs: Vec<_> = runs.map(|r| (r.font, r.text.as_str())).collect();
    // With the letters beside it.
    assert_eq!(runs, [(chain[4], "李小龙")]);
}

/// The runs of a one-line text in the font of a folder, and in Naskh after it if
/// `extra`: see [`runs_in`].
fn runs(folder: &str, text: &str, extra: bool) -> Result<Vec<(usize, String)>, LayoutError> {
    let mut files = std::fs::read_dir(fixtures().join(folder)).unwrap();
    let font = files.next().unwrap().unwrap().path();
    let fonts = [font, fixtures().join("arabic-regular.ttf")];
    runs_in(&fonts[..1 + usize::from(extra)], text)
}

/// The runs of a one-line text in these fonts, by their places in the list.
fn runs_in(files: &[PathBuf], text: &str) -> Result<Vec<(usize, String)>, LayoutError> {
    let dir = tempfile::tempdir().unwrap();
    for (i, file) in files.iter().enumerate() {
        std::fs::copy(file, dir.path().join(format!("{i}.ttf"))).unwrap();
    }
    let fonts = Fonts::load(Some(dir.path())).unwrap();
    let chain = &fonts.chain("Arial", false)[3..];
    let area = Area {
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 100.0,
        one_line: true,
    };
    let laid = lay_out(text, chain, 20.0, area, &fonts)?;
    let of = |font| chain.iter().position(|f| *f == font).unwrap();
    let runs = laid.lines[0].runs.iter();
    Ok(runs.map(|r| (of(r.font), r.text.clone())).collect())
}

/// Its letters are blank in the character map, and are drawn by shaping.
#[test]
fn a_font_that_builds_its_letters_is_used() {
    for name in ["محمد", "پاکستان", "محمد پاکستان"] {
        for extra in [false, true] {
            let whole = vec![(0, name.to_owned())];
            assert_eq!(runs("nastaliq", name, extra), Ok(whole), "{name}");
        }
    }
}

/// Blank only after shaping: the long stroke in one font, and in the other a letter
/// that is typed as two characters.
#[test]
fn a_letter_that_shaping_loses_is_missing() {
    for (folder, text, lost) in [
        ("composed", "قرا\u{653}ن", '\u{627}'),
        ("composed", "ا\u{653}", '\u{627}'),
        ("composed", "آ", 'آ'),
        ("nastaliq", "محـمد", 'ـ'),
    ] {
        let next = vec![(1, text.to_owned())];
        assert_eq!(runs(folder, text, true), Ok(next), "{text}");
        let refused = Err(LayoutError::NoGlyph(lost));
        assert_eq!(runs(folder, text, false), refused, "{text}");
    }
    assert_eq!(
        runs("composed", "قران", true),
        Ok(vec![(0, "قران".to_owned())])
    );
}

/// Another character's ink isn't its own: that of a mark in the same cluster, or that
/// of the letter beside one that the font's rules delete.
#[test]
fn every_character_leaves_a_trace() {
    for (folder, text, lost) in [
        ("deleting", "محمد", 'ح'),
        ("deleting", "رحمد", 'ح'),
        ("deleting", "محمد رس محمد", 'ح'),
        ("composed", "آ\u{64f}", 'آ'),
        ("composed", "آ\u{651}", 'آ'),
        ("composed", "آ\u{64f}ن", 'آ'),
        // Neither the letter nor its sign is there, only the third.
        ("composed", "ا\u{653}\u{64f}", 'ا'),
    ] {
        let refused = Err(LayoutError::NoGlyph(lost));
        assert_eq!(runs(folder, text, false), refused, "{text}");
        let drawn = runs(folder, text, true).unwrap();
        for (font, part) in drawn {
            assert!(font == 1 || !part.contains(lost), "{part}");
        }
    }
    // Repeated, joined, taken apart or put together, all of it is there.
    let whole = |text: &str| Ok(vec![(0, text.to_owned())]);
    for text in ["ممد", "رسد"] {
        assert_eq!(runs("deleting", text, true), whole(text), "{text}");
    }
    assert_eq!(
        runs("composed", "قرا\u{64f}\u{651}ن", true),
        whole("قرا\u{64f}\u{651}ن")
    );
    let fonts = fonts();
    for text in [
        "aa",
        "office",
        "e\u{301}e\u{301}",
        "\u{1ed7}",
        "o\u{302}\u{303}",
        "لالا",
        "ش\u{651}\u{64f}",
    ] {
        let font = font_for(&fonts, "Arial", false, text);
        let missing = fonts.missing(&font, text, direction(text));
        assert!(missing.is_empty(), "{text}: {missing:?}");
    }
}

/// The font draws a vowel sign and the dot after it as one glyph, and leaves a blank
/// one for the dot. Of two equal letters after a joined one, either seems to stay as it
/// was when the other is left out.
#[test]
fn a_blank_placeholder_or_a_doubled_letter_is_no_loss() {
    let [sans, serif] = devanagari();
    let whole = |text: &str| Ok(vec![(0, text.to_owned())]);
    for text in ["सिंह", "अङ्कको", "सिंह अङ्कको"] {
        assert_eq!(runs_in(from_ref(&sans), text), whole(text), "{text}");
        let both = [sans.clone(), serif.clone()];
        assert_eq!(runs_in(&both, text), whole(text), "{text}");
    }
    let both = [serif, sans];
    assert_eq!(runs_in(&both, "सिंह"), whole("सिंह"));
    // The same dot twice in a letter.
    let fonts = fonts();
    let hebrew = "ב\u{5bc}\u{5bc}";
    for font in &fonts.chain("Arial", false)[..3] {
        let missing = fonts.missing(font, hebrew, Direction::RightToLeft);
        assert_eq!(missing, []);
    }
}

/// The vowel sign has another form beside it than alone, but its ink isn't the letter's.
#[test]
fn a_blank_letter_is_missing_beside_a_sign() {
    let [_, serif] = devanagari();
    let blank = fixtures().join("blank-letter/a-blank-letter.ttf");
    for text in ["सि", "सिंह", "हिस"] {
        let refused = Err(LayoutError::NoGlyph('स'));
        assert_eq!(runs_in(from_ref(&blank), text), refused, "{text}");
        let next = Ok(vec![(1, text.to_owned())]);
        assert_eq!(
            runs_in(&[blank.clone(), serif.clone()], text),
            next,
            "{text}"
        );
    }
    assert_eq!(runs_in(&[blank], "हिं"), Ok(vec![(0, "हिं".to_owned())]));
}

/// Some fonts have blank glyphs for signs that only join letters, or that always become
/// a part of one: the virama of two Gondi scripts, and the dots of "が" typed apart.
#[test]
fn a_sign_that_joins_letters_without_ink_is_used() {
    let whole = |text: &str| Ok(vec![(0, text.to_owned())]);
    for (file, text) in [
        ("gondi/a-masaram.ttf", "\u{11d0c}\u{11d45}\u{11d0d}"),
        ("gondi/b-gunjala.ttf", "\u{11d6c}\u{11d97}\u{11d6d}"),
        ("mark/a-kana.otf", "か\u{3099}"),
        ("mark/a-kana.otf", "かか\u{3099}が"),
    ] {
        let font = fixtures().join(file);
        assert_eq!(runs_in(&[font], text), whole(text), "{file} {text}");
    }
}

/// Where such a sign changes nothing that is seen, it is lost.
#[test]
fn a_blank_sign_without_effect_is_missing() {
    for (file, text, lost) in [
        ("gondi/a-masaram.ttf", "\u{11d45}", '\u{11d45}'),
        ("mark/a-kana.otf", "\u{3099}", '\u{3099}'),
        ("mark/b-damma.ttf", "\u{64f}", '\u{64f}'),
        ("mark/b-damma.ttf", "م\u{64f}", '\u{64f}'),
        ("mark/b-damma.ttf", "م\u{64f}حمد", '\u{64f}'),
    ] {
        let font = fixtures().join(file);
        let refused = Err(LayoutError::NoGlyph(lost));
        assert_eq!(runs_in(&[font], text), refused, "{file} {text}");
    }
}

/// Shapers would put a dotted circle under a sign without its letter, and between "अ"
/// and "ॅ", which many people type for "ॲ". Nobody typed it, so there is none, in what is
/// measured and in what is drawn.
#[test]
fn no_circle_is_drawn_that_nobody_typed() {
    let [sans, _] = devanagari();
    let folder = tempfile::tempdir().unwrap();
    std::fs::copy(sans, folder.path().join("a.ttf")).unwrap();
    let fonts = Fonts::load(Some(folder.path())).unwrap();
    let font = fonts.chain("Arial", false)[3];
    let glyphs = |run: &str| -> Vec<u32> {
        let glyphs = fonts.shape(&font, run, direction(run)).unwrap();
        glyphs.iter().map(|g| g.glyph_id.to_u32()).collect()
    };
    let circle = glyphs("\u{25cc}")[0];
    for (text, typed) in [
        ("अॅड.", 0),
        ("अॅड. सिंह", 0),
        ("\u{902}", 0),
        ("\u{945}", 0),
        ("\u{94d}", 0),
        ("\u{93f}स", 0),
        ("स \u{902}", 0),
        ("\u{25cc}", 1),
        ("\u{902}स\u{25cc}", 1),
        ("\u{25cc}\u{902}\u{25cc}\u{902}", 2),
    ] {
        let drawn = glyphs(text);
        let circles = drawn.iter().filter(|id| **id == circle).count();
        assert_eq!(circles, typed, "{text}");
        assert_eq!(fonts.missing(&font, text, direction(text)), []);
        stays_inside(&fonts, font, text);
    }
    // A line that starts with a sign, after a break that was typed or at a space.
    for (text, last) in [("स\n\u{902}स", "\u{902}स"), ("सस \u{93f}स", " \u{93f}स")] {
        assert_eq!(stays_inside(&fonts, font, text), last);
    }
}

/// Draws a text in areas of several sizes and looks at the pixels: signs can reach back
/// over the pen's start. Gives the last line in the narrowest one.
fn stays_inside(fonts: &Fonts, font: FontId, text: &str) -> String {
    let mut last = String::new();
    for (size, width) in [(40.0, 400.0), (40.0, 60.0), (24.0, 30.0)] {
        let area = Area {
            x: PEN.0,
            y: 10.0,
            width,
            height: 180.0,
            one_line: false,
        };
        let laid = lay_out(text, &[font], size, area, fonts).unwrap();
        let pdf = common::page(|surface| {
            for line in &laid.lines {
                let mut pen = line.x;
                for run in &line.runs {
                    common::draw_run(surface, fonts, run, (pen, line.baseline), laid.size);
                    let extent = fonts.measure(&run.font, laid.size, &run.text, run.direction);
                    pen += extent.unwrap().advance;
                }
            }
        });
        let [left, top, right, bottom] = visible(pdf).unwrap();
        let seen = format!("{text} {area:?}: {left} {top} {right} {bottom}");
        assert!(left >= -0.2 && right <= width + 0.2, "{seen}");
        assert!(PEN.1 + top >= area.y - 0.2, "{seen}");
        assert!(PEN.1 + bottom <= area.y + area.height + 0.2, "{seen}");
        last = laid.lines.last().unwrap().text();
    }
    last
}

fn devanagari() -> [PathBuf; 2] {
    ["a-sans.ttf", "b-serif.ttf"].map(|name| fixtures().join("devanagari").join(name))
}

/// White space and invisible characters that no glyph is needed for.
#[test]
fn blank_characters_need_no_glyph() {
    let fonts = fonts();
    let han = font_for(&fonts, "Arial", false, "李");
    let width = |run: &str| {
        fonts
            .measure(&han, 10.0, run, direction(run))
            .unwrap()
            .advance
    };
    let allowed = [
        '\u{200d}',
        '\u{200c}',
        '\u{fe00}',
        '\u{fe0f}',
        '\u{e0100}',
        '\u{34f}',
        '\u{200e}',
        '\u{200f}',
        '\u{61c}',
    ];
    for c in allowed {
        assert_eq!(width(&format!("李{c}龙")), width("李龙"), "{c:?}");
    }
    // Also where the font has a glyph for them, such as the hyphen of U+00AD.
    let sans = fonts.chain("Arial", false)[0];
    for font in [han, sans] {
        for c in [
            '\u{ad}',
            '\u{200b}',
            '\u{2060}',
            '\u{feff}',
            '\u{1bca0}',
            '\u{e0041}',
        ] {
            let measure = |run: &str| fonts.measure(&font, 10.0, run, Direction::LeftToRight);
            assert!(measure(" ").is_some());
            assert_eq!(measure(&format!(" {c} ")), measure("  "), "{c:?}");
        }
    }
    for space in ['\u{a0}', '\u{2003}', '\u{202f}', '\u{3000}'] {
        assert!(
            width(&format!("李{space}龙")) > width("李龙") + 1.0,
            "{space:?}"
        );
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

/// Of a variable font, the default is measured and drawn.
#[test]
fn a_variable_font_draws_as_measured() {
    let fonts = Fonts::load(Some(&fixtures().join("variable"))).unwrap();
    let font = fonts.chain("Arial", false)[3];
    let run = "محمد سلام";
    let extent = fonts.measure(&font, 40.0, run, direction(run)).unwrap();
    let ink = visible(draw(&fonts, &font, 40.0, run)).unwrap();
    assert!(near(extent.ink_left, ink[0], 0.5), "{extent:?} {ink:?}");
    assert!(near(extent.ink_right, ink[2], 0.5), "{extent:?} {ink:?}");
    assert!(near(
        PEN.0 + extent.advance,
        pen_after(&draw(&fonts, &font, 40.0, run)),
        0.5
    ));
}

/// All runs of a line, one after the other, with several fonts, scripts and
/// both directions.
#[test]
fn a_line_draws_as_measured() {
    let fonts = fonts();
    let text = "jab где (محمد سلام) 李 שלום ſ";
    let area = Area {
        x: PEN.0,
        y: 60.0,
        width: 400.0,
        height: 100.0,
        one_line: true,
    };
    let laid = lay_out(
        text,
        &fonts.chain("TimesNewRoman", false),
        24.0,
        area,
        &fonts,
    )
    .unwrap();
    let line = &laid.lines[0];
    assert!(laid.size == 24.0 && laid.fonts.len() == 3 && line.runs.len() > 6);

    let (mut pen, mut ink) = (line.x, [f32::MAX, f32::MIN]);
    let pdf = common::page(|surface| {
        for run in &line.runs {
            let extent = fonts
                .measure(&run.font, laid.size, &run.text, run.direction)
                .unwrap();
            common::draw_run(surface, &fonts, run, (pen, line.baseline), laid.size);
            if extent.ink_right > extent.ink_left {
                ink = [
                    ink[0].min(pen + extent.ink_left),
                    ink[1].max(pen + extent.ink_right),
                ];
            }
            pen += extent.advance;
        }
    });
    let [left, top, right, bottom] = visible(pdf).unwrap();
    assert!(near(ink[0], PEN.0 + left, 0.5) && near(ink[1], PEN.0 + right, 0.5));
    assert!(PEN.0 + left >= area.x - 0.2 && PEN.0 + right <= area.x + area.width);
    assert!(PEN.1 + top >= area.y - 0.2 && PEN.1 + bottom <= area.y + area.height);
}
