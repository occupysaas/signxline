//! Text in both directions, laid out with real fonts.

mod common;

use common::{fixtures, fonts};
use signxline_core::layout::{Area, Direction, FontId, Laid, Line, Metrics, lay_out};
use signxline_fonts::Fonts;

use Direction::{LeftToRight, RightToLeft};

fn laid(fonts: &Fonts, text: &str, width: f32) -> Laid {
    let area = Area {
        x: 100.0,
        y: 100.0,
        width,
        height: 500.0,
        one_line: false,
    };
    lay_out(text, &fonts.chain("Arial", false), 20.0, area, fonts).unwrap()
}

/// The runs, from left to right.
fn runs(line: &Line) -> Vec<(&str, Direction)> {
    let runs = line.runs.iter();
    runs.map(|r| (r.text.as_str(), r.direction)).collect()
}

/// The text of each glyph, from left to right.
fn glyphs(fonts: &Fonts, line: &Line) -> String {
    let mut all = String::new();
    for run in &line.runs {
        for glyph in fonts.shape(&run.font, &run.text, run.direction).unwrap() {
            all.push_str(&run.text[glyph.text_range]);
        }
    }
    all
}

fn backwards(text: &str) -> String {
    text.chars().rev().collect()
}

#[test]
fn an_arabic_name_reads_from_the_right() {
    let fonts = fonts();
    let name = "محمد سلام";
    let laid = laid(&fonts, name, 400.0);
    // In one font: the space doesn't tear it apart.
    assert_eq!(runs(&laid.lines[0]), [(name, RightToLeft)]);
    assert_eq!(glyphs(&fonts, &laid.lines[0]), backwards(name));
    assert_eq!(laid.lines[0].text(), name);
}

#[test]
fn arabic_with_latin_and_digits() {
    let fonts = fonts();
    let of = |text: &str| laid(&fonts, text, 400.0).lines.remove(0);

    let line = of("محمد Smith 123");
    // Digits after a Latin word belong to it.
    assert_eq!(
        runs(&line),
        [
            ("Smith 123", LeftToRight),
            (" ", RightToLeft),
            ("محمد", RightToLeft)
        ]
    );
    assert_eq!(line.text(), "محمد Smith 123");

    let line = of("محمد 123 سلام");
    assert_eq!(
        runs(&line),
        [
            ("سلام", RightToLeft),
            (" ", RightToLeft),
            ("123", LeftToRight),
            (" ", RightToLeft),
            ("محمد", RightToLeft)
        ]
    );
    assert_eq!(line.text(), "محمد 123 سلام");

    // The first letter sets the paragraph's direction.
    let line = of("Smith محمد سلام 123");
    assert_eq!(
        runs(&line),
        [
            ("Smith ", LeftToRight),
            ("123", LeftToRight),
            (" ", RightToLeft),
            ("محمد سلام", RightToLeft)
        ]
    );
}

#[test]
fn hebrew_brackets_are_mirrored() {
    let fonts = fonts();
    let text = "שלום (עולם) [א]";
    let line = laid(&fonts, text, 400.0).lines.remove(0);
    assert_eq!(runs(&line), [(text, RightToLeft)]);
    assert_eq!(glyphs(&fonts, &line), backwards(text));

    let glyph = |font: &FontId, run, direction| {
        let glyphs = fonts.shape(font, run, direction).unwrap();
        assert_eq!(glyphs.len(), 1);
        glyphs[0].glyph_id
    };
    let font = line.runs[0].font;
    for (open, close) in [("(", ")"), ("[", "]")] {
        let mirrored = glyph(&font, open, RightToLeft);
        assert_eq!(mirrored, glyph(&font, close, LeftToRight));
        assert_ne!(mirrored, glyph(&font, open, LeftToRight));
    }
}

#[test]
fn wrapped_arabic_runs_downwards() {
    let fonts = fonts();
    let text = "محمد سلام محمد سلام محمد سلام";
    let laid = laid(&fonts, text, 110.0);
    let lines: Vec<String> = laid.lines.iter().map(Line::text).collect();
    assert_eq!(lines, ["محمد سلام"; 3]);
    for line in &laid.lines {
        assert_eq!(runs(line), [("محمد سلام", RightToLeft)]);
        assert_eq!(glyphs(&fonts, line), backwards("محمد سلام"));
        // At the left edge, but for ink that reaches back.
        assert!((100.0..102.0).contains(&line.x), "{}", line.x);
    }
    assert!(laid.lines.is_sorted_by(|a, b| a.baseline < b.baseline));
}

/// The Arabic font has neither mark.
#[test]
fn marks_are_invisible() {
    let fonts = fonts();
    for (text, direction) in [("سلام", RightToLeft), ("abc", LeftToRight)] {
        let line = laid(&fonts, text, 400.0).lines.remove(0);
        let font = line.runs[0].font;
        let plain = fonts.measure(&font, 20.0, text, direction).unwrap();
        for mark in ['\u{200e}', '\u{200f}'] {
            let marked = format!("{text}{mark}");
            let extent = fonts.measure(&font, 20.0, &marked, direction);
            assert_eq!(extent, Some(plain), "{marked:?}");
            let line = laid(&fonts, &marked, 400.0).lines.remove(0);
            assert_eq!(line.text(), marked);
        }
    }
}

/// One font, two scripts that are read from the right: each is shaped as its own.
#[test]
fn each_script_is_shaped_as_its_own() {
    let fonts = Fonts::load(Some(&fixtures().join("scripts"))).unwrap();
    // Not the bundled ones, which have Hebrew too.
    let font = &fonts.chain("Arial", false)[3..];
    let area = Area {
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 100.0,
        one_line: false,
    };
    let laid = lay_out("אב محمد", font, 20.0, area, &fonts).unwrap();
    let line = &laid.lines[0];
    let shape = |run: &str| {
        let font = &line.runs[0].font;
        let glyphs = fonts.shape(font, run, RightToLeft).unwrap();
        glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>()
    };
    // Shaped as Hebrew, the letters aren't joined.
    assert!(!shape("אב محمد").starts_with(&shape("محمد")));
    let drawn: Vec<_> = line.runs.iter().flat_map(|r| shape(&r.text)).collect();
    assert!(drawn.starts_with(&shape("محمد")));
    assert_eq!(line.text(), "אב محمد");
}
