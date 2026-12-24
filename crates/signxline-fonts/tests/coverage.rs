//! Which fonts there are, and which characters they have.

mod common;

use std::fs;
use std::path::Path;

use common::{direction, fixtures, fonts};
use signxline_core::layout::{Area, FontId, LayoutError, Metrics, lay_out};
use signxline_fonts::{FontError, Fonts};

fn advance(fonts: &Fonts, font: &FontId, run: &str) -> f32 {
    fonts
        .measure(font, 1000.0, run, direction(run))
        .unwrap()
        .advance
        .round()
}

/// The widths of `a`, `b` and `i` in thousandths of the font size, as the
/// standard PDF fonts of the class have them.
fn class(fonts: &Fonts, font: &FontId) -> &'static str {
    let widths = ["a", "b", "i"].map(|c| advance(fonts, font, c));
    match widths {
        [556.0, 556.0, 222.0] => "sans",
        [556.0, 611.0, 278.0] => "sans bold",
        [444.0, 500.0, 278.0] => "serif",
        [500.0, 556.0, 278.0] => "serif bold",
        [600.0, 600.0, 600.0] => "fixed",
        _ => panic!("widths {widths:?}"),
    }
}

/// The font names of the published API description, in any case.
#[test]
fn every_font_name_has_its_class() {
    let fonts = Fonts::load(None).unwrap();
    for (name, expected) in [
        ("Default", "sans"),
        ("Arial", "sans"),
        ("ArialNarrow", "sans"),
        ("Calibri", "sans"),
        ("Helvetica", "sans"),
        ("Tahoma", "sans"),
        ("Trebuchet", "sans"),
        ("Verdana", "sans"),
        ("Garamond", "serif"),
        ("Georgia", "serif"),
        ("TimesNewRoman", "serif"),
        ("timesnewroman", "serif"),
        ("CourierNew", "fixed"),
        ("LucidaConsole", "fixed"),
        ("MSGothic", "fixed"),
        ("MSMincho", "fixed"),
        ("OCR-A", "fixed"),
        ("ocr-a", "fixed"),
    ] {
        let regular = fonts.chain(name, false);
        assert_eq!(class(&fonts, &regular[0]), expected, "{name}");
        let bold = fonts.chain(name, true);
        assert_ne!(regular[0], bold[0], "{name}");
        if expected == "fixed" {
            assert_eq!(class(&fonts, &bold[0]), "fixed", "{name}");
        } else {
            assert_eq!(class(&fonts, &bold[0]), format!("{expected} bold"));
        }
        // The others follow, each font once.
        for chain in [regular, bold] {
            let mut each = chain.clone();
            each.sort();
            each.dedup();
            assert_eq!((chain.len(), each.len()), (3, 3), "{name}");
        }
    }
    for bold in [false, true] {
        for unknown in ["", "Comic", "李"] {
            assert_eq!(fonts.chain(unknown, bold), fonts.chain("Default", bold));
        }
    }
}

#[test]
fn bundled_fonts_cover_european_scripts() {
    let fonts = Fonts::load(None).unwrap();
    // Basic Latin, Latin-1, Latin Extended-A, Greek and Cyrillic, without the
    // code points of the Greek block that aren't assigned.
    let letters = ('\u{20}'..='\u{7e}')
        .chain('\u{a0}'..='\u{17f}')
        .chain('\u{384}'..='\u{3ce}')
        .chain('\u{400}'..='\u{45f}')
        .filter(|c| !['\u{38b}', '\u{38d}', '\u{3a2}'].contains(c));
    let letters: Vec<String> = letters.map(String::from).collect();
    for bold in [false, true] {
        for font in fonts.chain("Default", bold) {
            for letter in &letters {
                let extent = fonts.measure(&font, 10.0, letter, direction(letter));
                assert!(extent.is_some(), "{letter:?} in {font:?}");
            }
            // Vietnamese names, also with their accents apart.
            for run in ["Nguyễn Thị Ánh", "Nguye\u{302}\u{303}n"] {
                assert!(
                    fonts.measure(&font, 10.0, run, direction(run)).is_some(),
                    "{run:?}"
                );
            }
        }
    }
}

/// `fonts/README.md` says where each bundled file is from, with its hash.
#[test]
fn bundled_fonts_are_recorded() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");
    let readme = fs::read_to_string(folder.join("README.md")).unwrap();
    let fonts = Fonts::load(None).unwrap();
    let mut chain = fonts.chain("Default", false);
    chain.extend(fonts.chain("Default", true));
    assert_eq!(chain.len(), 6);
    for font in chain {
        let hash: String = font.sha256.iter().map(|b| format!("{b:02x}")).collect();
        let row = readme.lines().find(|line| line.contains(&hash));
        let name = row.and_then(|r| r.split('`').nth(1)).expect(&hash);
        assert_eq!(fonts.bytes(&font), fs::read(folder.join(name)).unwrap());
    }
}

#[test]
fn a_folder_adds_characters() {
    let area = Area {
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 40.0,
        one_line: false,
    };
    let bundled = Fonts::load(None).unwrap();
    let chain = bundled.chain("Arial", false);
    assert_eq!(
        lay_out("Bruce 李", &chain, 10.0, area, &bundled),
        Err(LayoutError::NoGlyph('李'))
    );

    let more = fonts();
    let chain = more.chain("Arial", false);
    let laid = lay_out("Bruce 李", &chain, 10.0, area, &more).unwrap();
    assert_eq!(laid.fonts.len(), 2);
    assert_eq!(laid.fonts[0], bundled.chain("Arial", false)[0]);
    let han = fs::read(fixtures().join("han.otf")).unwrap();
    assert_eq!(more.bytes(&laid.fonts[1]), han);
}

#[test]
fn a_folder_has_one_order() {
    // Written in another order than that of their names, with a file twice and
    // files that aren't fonts.
    let folder = tempfile::tempdir().unwrap();
    for (from, to) in [
        ("han.otf", "c.OTF"),
        ("arabic-regular.ttf", "b.ttf"),
        ("arabic-bold.ttf", "a.ttf"),
        ("han.otf", "d.otf"),
        ("README.md", "README.md"),
    ] {
        fs::copy(fixtures().join(from), folder.path().join(to)).unwrap();
    }
    fs::create_dir(folder.path().join("more.ttf")).unwrap();
    let names = |bold| -> Vec<&str> {
        let fonts = Fonts::load(Some(folder.path())).unwrap();
        let chain = fonts.chain("Arial", bold);
        chain[3..]
            .iter()
            .map(|font| {
                ["arabic-bold.ttf", "arabic-regular.ttf", "han.otf"]
                    .into_iter()
                    .find(|name| fs::read(fixtures().join(name)).unwrap() == fonts.bytes(font))
                    .unwrap()
            })
            .collect()
    };
    // By file name, but those of the wanted weight first.
    for _ in 0..3 {
        assert_eq!(
            names(false),
            ["arabic-regular.ttf", "han.otf", "arabic-bold.ttf"]
        );
        assert_eq!(
            names(true),
            ["arabic-bold.ttf", "arabic-regular.ttf", "han.otf"]
        );
    }
}

#[test]
fn a_bad_folder_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("none");
    let error = Fonts::load(Some(&missing)).unwrap_err();
    assert!(matches!(&error, FontError::Folder { path, .. } if *path == missing));

    let han = fs::read(fixtures().join("han.otf")).unwrap();
    for bad in [
        &b""[..],
        b"no font",
        &han[..han.len() / 2],
        b"ttcf\0\x01\0\0\0\0\0\0",
    ] {
        fs::write(folder.path().join("broken.otf"), bad).unwrap();
        let error = Fonts::load(Some(folder.path())).unwrap_err();
        assert!(matches!(&error, FontError::Broken(_)), "{error:?}");
        assert!(error.to_string().contains("broken.otf"), "{error}");
    }
}

/// Fonts that were kept with an envelope draw its text, and no new text.
#[test]
fn kept_fonts_only_draw() {
    let han = fs::read(fixtures().join("han.otf")).unwrap();
    let more = fonts();
    let id = *more
        .chain("Arial", false)
        .iter()
        .find(|id| more.bytes(id) == han)
        .unwrap();

    let bundled = Fonts::load(None).unwrap();
    assert_eq!(bundled.measure(&id, 10.0, "李", direction("李")), None);
    assert!(bundled.bytes(&id).is_empty());

    let sans = bundled.chain("Arial", false)[0];
    let kept = vec![han.clone(), bundled.bytes(&sans).to_vec()];
    let kept = bundled.with(kept).unwrap();
    assert_eq!(kept.bytes(&id), han);
    assert_eq!(
        kept.measure(&id, 10.0, "李", direction("李")),
        more.measure(&id, 10.0, "李", direction("李"))
    );
    assert_eq!(kept.bytes(&sans), bundled.bytes(&sans));
    for bold in [false, true] {
        assert_eq!(kept.chain("Arial", bold), bundled.chain("Arial", bold));
    }
    // The fonts it was made from stay as they were.
    assert!(bundled.bytes(&id).is_empty());

    // Text that needs a broken one couldn't be drawn.
    let error = bundled.with(vec![han, b"no font".to_vec()]).unwrap_err();
    assert!(error.to_string().contains("kept font 2"), "{error}");
}
