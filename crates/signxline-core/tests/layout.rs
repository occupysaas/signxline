use std::cell::Cell;

use signxline_core::layout::{
    Area, Extent, FontId, Laid, LayoutError, Line, Metrics, TabBox, area, lay_out,
};
use unicode_segmentation::UnicodeSegmentation;

const LATIN: FontId = FontId {
    sha256: [1; 32],
    index: 0,
};
const CJK: FontId = FontId {
    sha256: [2; 32],
    index: 3,
};
const EMOJI: FontId = FontId {
    sha256: [3; 32],
    index: 0,
};

/// Every letter of `LATIN` is half a font size wide and a line of it one font
/// size high; `CJK` and `EMOJI` are twice as wide and higher. In `LATIN`, `j` reaches half a
/// font size back over the pen's start, and `f` as far over its end. `q` reaches three
/// times as far if it is the last letter, as a letter does that joins the next.
struct Fake;

impl Metrics for Fake {
    fn measure(&self, font: &FontId, size: f32, run: &str) -> Option<Extent> {
        let latin = *font == LATIN;
        let has = |c: char| match *font {
            CJK => matches!(c, '李' | '𠮷' | ' '),
            EMOJI => matches!(c, '\u{1f300}'..='\u{1faff}' | '\u{200d}'),
            // As real fonts do, it draws something for a control character.
            _ => c < '\u{2000}',
        };
        if !run.chars().all(has) {
            return None;
        }
        // An accent or a joiner takes no room of its own.
        let letters = run.chars().filter(|c| !['\u{301}', '\u{200d}'].contains(c));
        let letters = letters.count() as f32;
        let advance = letters * size * if latin { 0.5 } else { 1.0 };
        let back = if run.starts_with('j') {
            size / 2.0
        } else {
            0.0
        };
        let over = match run.chars().last() {
            Some('f') => size / 2.0,
            Some('q') => size * 1.5,
            _ => 0.0,
        };
        let (ascent, descent) = if latin { (0.75, 0.25) } else { (1.0, 0.5) };
        Some(Extent {
            advance,
            ink_left: -back,
            ink_right: advance + over,
            ascent: ascent * size,
            descent: descent * size,
        })
    }
}

/// An area at (100, 200).
fn room(width: f32, height: f32) -> Area {
    Area {
        x: 100.0,
        y: 200.0,
        width,
        height,
        one_line: false,
    }
}

fn latin(text: &str, size: f32, area: Area) -> Result<Laid, LayoutError> {
    lay_out(text, &[LATIN], size, area, &Fake)
}

fn texts(laid: &Laid) -> Vec<String> {
    laid.lines
        .iter()
        .map(|l| l.runs.iter().map(|(_, s)| s.as_str()).collect())
        .collect()
}

fn tab(x: f32, y: f32, width: Option<f32>, height: Option<f32>) -> TabBox {
    TabBox {
        x,
        y,
        width,
        height,
        font_size: 10.0,
    }
}

#[test]
fn area_from_the_tab() {
    let page = (612.0, 792.0);
    let at = |x, y, width, height, one_line| Area {
        x,
        y,
        width,
        height,
        one_line,
    };
    let near = tab(150.0, 205.0, None, None);

    // Both given: exactly those, whatever is beside it.
    let both = tab(100.0, 200.0, Some(80.0), Some(30.0));
    assert_eq!(
        area(&both, &[near], page),
        at(100.0, 200.0, 80.0, 30.0, false)
    );

    // No height: one line of the tab's font size.
    let one_line = tab(100.0, 200.0, Some(80.0), None);
    assert_eq!(
        area(&one_line, &[], page),
        at(100.0, 200.0, 80.0, 12.0, true)
    );
    // Small text has a line that any font fits in at 6 points.
    let small = TabBox {
        font_size: 7.0,
        ..one_line
    };
    assert_eq!(area(&small, &[], page).height, 9.0);

    // No width: to the next tab on that line, else to the page's edge.
    let open = tab(100.0, 200.0, None, None);
    assert_eq!(area(&open, &[], page), at(100.0, 200.0, 512.0, 12.0, true));
    let others = [
        open,
        tab(300.0, 200.0, None, None),
        near,
        tab(40.0, 200.0, None, None),
        tab(120.0, 212.0, None, None),
        tab(120.0, 188.0, None, None),
    ];
    assert_eq!(area(&open, &others, page).width, 50.0);
    assert_eq!(area(&open, &others[3..], page).width, 512.0);
    // A high tab reaches several lines, and so does its neighbour.
    let high = tab(100.0, 200.0, None, Some(40.0));
    assert_eq!(area(&high, &others[3..], page).width, 20.0);
    let beside = tab(130.0, 150.0, None, Some(60.0));
    assert_eq!(area(&open, &[beside], page).width, 30.0);
}

#[test]
fn wraps_at_spaces_then_letters() {
    // Ten letters of size 10 to a line.
    let laid = latin("one two three", 10.0, room(50.0, 30.0)).unwrap();
    assert_eq!(laid.size, 10.0);
    assert_eq!(texts(&laid), ["one two", "three"]);
    assert_eq!(laid.lines[0].x, 100.0);
    assert_eq!(laid.lines[0].baseline, 207.5);
    assert_eq!(laid.lines[1].baseline, 217.5);

    let laid = latin("a wochenendhaus b", 10.0, room(50.0, 40.0)).unwrap();
    assert_eq!(texts(&laid), ["a", "wochenendh", "aus b"]);

    // Only the space at the break goes; others are the signer's.
    let laid = latin("one   two  three ", 10.0, room(25.0, 90.0)).unwrap();
    assert_eq!(texts(&laid), ["one  ", "two ", "three", ""]);

    // An accent stays with its letter.
    let laid = latin("aaae\u{301}e\u{301}", 10.0, room(20.0, 20.0)).unwrap();
    assert_eq!(texts(&laid), ["aaae\u{301}", "e\u{301}"]);
}

#[test]
fn no_character_is_lost() {
    let texts = [
        "The  undersigned agrees to pay 1,250.00 within thirty days",
        "of  half    a   jar      jjj fff",
        "   leading and trailing   ",
        "    ",
        "one\ntwo three\r\nfour\n\n\r\nfive\n",
        "\n one \n",
        "e\u{301}te\u{301} re\u{301}sume\u{301}e\u{301} \u{301} a \u{301}b",
        "Nguyễn 李李李 and 李 a李b",
        "𠮷𠮷 𠮷a𠮷 𠮷𠮷𠮷𠮷",
        "👩\u{200d}👩\u{200d}👧👩\u{200d}👩\u{200d}👧 and 👩\u{200d}👧",
        "10\u{a0}000\u{a0}EUR a\u{a0}b c",
    ];
    let fonts = [LATIN, CJK, EMOJI];
    for text in texts {
        let whole = text.replace("\r\n", "\n");
        for width in 30..300 {
            let area = room(width as f32, 100_000.0);
            let laid = lay_out(text, &fonts, 10.0, area, &Fake).unwrap();
            let mut rest = whole.as_str();
            for (i, line) in laid.lines.iter().enumerate() {
                if i > 0 {
                    // A break stands for a line break, or for a space of its
                    // own; a break in a word for nothing.
                    let (at, first) = rest.grapheme_indices(true).next().unwrap();
                    assert_eq!(at, 0);
                    if first == " " || first == "\n" {
                        rest = &rest[1..];
                    }
                }
                let mut pen = line.x - area.x;
                for (font, run) in &line.runs {
                    let extent = Fake.measure(font, laid.size, run).unwrap();
                    assert!(pen + extent.ink_left >= 0.0);
                    assert!(pen + extent.ink_right <= area.width);
                    pen += extent.advance;
                    rest = rest.strip_prefix(run.as_str()).unwrap();
                }
                // No letter is parted from its accents.
                let at = whole.len() - rest.len();
                let whole_letters = whole.grapheme_indices(true).any(|(i, _)| i == at);
                assert!(whole_letters || rest.is_empty(), "{text:?} at {width}");
            }
            assert_eq!(rest, "", "{text:?} at {width}");
        }
    }
}

/// Counts the characters it measures.
struct Counting(Cell<usize>);

impl Metrics for Counting {
    fn measure(&self, font: &FontId, size: f32, run: &str) -> Option<Extent> {
        self.0.set(self.0.get() + run.chars().count());
        Fake.measure(font, size, run)
    }
}

#[test]
fn long_text_is_measured_in_parts() {
    let letters = "a".repeat(4000);
    let words = "word ".repeat(800);
    let one_line = Area {
        one_line: true,
        ..room(200.0, 90.0)
    };
    for text in [&letters, &words] {
        for (area, size, most) in [
            (room(200.0, 100.0), 72.0, 150_000),
            (room(200.0, 100_000.0), 12.0, 60_000),
            (room(30.0, 100_000.0), 12.0, 60_000),
            // Once for each size.
            (one_line, 72.0, 550_000),
        ] {
            let m = Counting(Cell::new(0));
            let _ = lay_out(text, &[LATIN], size, area, &m);
            assert!(m.0.get() < most, "{} for {area:?}", m.0.get());
        }
    }
}

#[test]
fn a_tab_without_a_height_has_one_line() {
    let area = Area {
        one_line: true,
        ..room(60.0, 14.4)
    };
    // In 6 points it would fit as two lines, but not as one.
    let text = "abcdefghij klmnopqrst";
    let two = latin(text, 12.0, room(60.0, 14.4)).unwrap();
    assert_eq!(two.lines.len(), 2);
    assert_eq!(latin(text, 12.0, area), Err(LayoutError::TooLong));

    let laid = latin("abcdef ghijkl", 12.0, area).unwrap();
    assert_eq!((laid.size, laid.lines.len()), (9.0, 1));

    for text in ["a\nb", "a\r\nb", "a\n"] {
        assert_eq!(latin(text, 12.0, area), Err(LayoutError::LineBreak));
    }
}

#[test]
fn odd_numbers_are_refused() {
    let odd = Err(LayoutError::BadNumber);
    let good = room(50.0, 20.0);
    for n in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0] {
        assert_eq!(latin("a", n, good), odd);
        assert_eq!(latin("a", 10.0, Area { x: n, ..good }), odd);
        assert_eq!(latin("a", 10.0, Area { y: n, ..good }), odd);
        assert_eq!(latin("a", 10.0, room(n, 20.0)), odd);
        assert_eq!(latin("a", 10.0, room(50.0, n)), odd);
        assert_eq!(latin("", 10.0, room(50.0, n)), odd);
    }
    assert!(latin("a", 72.0, room(100.0, 100.0)).is_ok());
    for size in [0.0, 5.9, 72.5, f32::MAX] {
        assert_eq!(latin("a", size, room(100.0, 100.0)), odd);
    }
    // Finite, but its edge isn't.
    let far = Area {
        x: f32::MAX,
        ..room(f32::MAX, 20.0)
    };
    assert_eq!(latin("a", 10.0, far), odd);
}

#[test]
fn an_area_of_odd_numbers_is_refused() {
    let page = (612.0, 792.0);
    let refused = |tab: &TabBox, others: &[TabBox], page| {
        let laid = latin("a", 10.0, area(tab, others, page));
        assert_eq!(laid, Err(LayoutError::BadNumber), "{tab:?} {page:?}");
    };
    let good = tab(100.0, 200.0, None, None);
    assert!(latin("a", 10.0, area(&good, &[good], page)).is_ok());
    for n in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0] {
        let bad = [
            TabBox { x: n, ..good },
            TabBox { y: n, ..good },
            tab(100.0, 200.0, Some(n), None),
            tab(100.0, 200.0, None, Some(n)),
            TabBox {
                font_size: n,
                ..good
            },
        ];
        for tab in bad {
            refused(&tab, &[], page);
            // A tab in an unknown place may be in the way.
            refused(&good, &[tab], page);
        }
        refused(&good, &[], (n, 792.0));
        refused(&good, &[], (612.0, n));
    }
    // To the right of the page.
    refused(&tab(700.0, 200.0, None, None), &[], page);
}

/// Changes what `Fake` says.
struct Changed<F>(F);

impl<F: Fn(&str, Extent) -> Option<Extent>> Metrics for Changed<F> {
    fn measure(&self, font: &FontId, size: f32, run: &str) -> Option<Extent> {
        self.0(run, Fake.measure(font, size, run)?)
    }
}

#[test]
fn odd_measures_are_refused() {
    let set: [fn(&mut Extent, f32); 5] = [
        |e, n| e.advance = n,
        |e, n| e.ink_left = n,
        |e, n| e.ink_right = n,
        |e, n| e.ascent = n,
        |e, n| e.descent = n,
    ];
    for set in set {
        for n in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            // For a letter, for a whole run only, and for an empty line.
            for (text, odd) in [("ab", "a"), ("ab", "ab"), ("a\n", " ")] {
                let m = Changed(|run: &str, mut extent: Extent| {
                    if run == odd {
                        set(&mut extent, n);
                    }
                    Some(extent)
                });
                let laid = lay_out(text, &[LATIN], 10.0, room(50.0, 50.0), &m);
                assert_eq!(laid, Err(LayoutError::BadNumber), "{text:?} {odd:?}");
            }
        }
    }
}

#[test]
fn a_refused_run_names_no_character() {
    let m = Changed(|run: &str, extent| (run != "ab").then_some(extent));
    let laid = lay_out("ab", &[LATIN], 10.0, room(50.0, 50.0), &m);
    assert_eq!(laid, Err(LayoutError::NotDrawable));
}

#[test]
fn debug_and_errors_hide_the_value() {
    let line = Line {
        x: 1.5,
        baseline: 2.5,
        runs: vec![(LATIN, "Šecret ".into()), (CJK, "李".into())],
    };
    let laid = Laid {
        fonts: vec![LATIN, CJK],
        size: 10.0,
        lines: vec![line.clone()],
    };
    for text in [format!("{line:?}"), format!("{laid:?}")] {
        assert!(!text.contains("ecret") && !text.contains('李'), "{text}");
        assert!(text.contains("x: 1.5, baseline: 2.5"), "{text}");
        assert!(text.contains("characters: 8"), "{text}");
        assert!(text.contains("index: 3"), "{text}");
    }

    let error = LayoutError::NoGlyph('李');
    for text in [
        format!("{error:?}"),
        format!("{error:#?}"),
        error.to_string(),
    ] {
        let lower = text.to_lowercase();
        assert!(!lower.contains('李') && !lower.contains("674e"), "{text}");
    }
    assert_eq!(format!("{error:?}"), "NoGlyph(..)");
    assert_eq!(format!("{:?}", LayoutError::TooLong), "TooLong");
}

#[test]
fn shrinks_to_six_points() {
    // One line, as wide as four letters of size 7.
    let laid = latin("abcd", 12.0, room(14.0, 7.0)).unwrap();
    assert_eq!(laid.size, 7.0);
    assert_eq!(texts(&laid), ["abcd"]);

    assert_eq!(latin("abcd", 12.0, room(12.0, 6.0)).unwrap().size, 6.0);
    // Fits only at 5.9: by its width, then by its height.
    let too_long = Err(LayoutError::TooLong);
    assert_eq!(latin("abcd", 12.0, room(11.8, 7.0)), too_long);
    assert_eq!(latin("abcd", 12.0, room(50.0, 5.9)), too_long);

    // 6 points are tried also when the steps don't meet them.
    assert_eq!(latin("abcd", 7.2, room(12.0, 6.0)).unwrap().size, 6.0);
}

#[test]
fn ink_stays_in_the_area() {
    // `j` reaches 5 points back, so the pen starts 5 points further in.
    let laid = latin("jab", 10.0, room(20.0, 10.0)).unwrap();
    assert_eq!((laid.size, laid.lines[0].x), (10.0, 105.0));
    assert!(latin("jab", 10.0, room(19.0, 10.0)).unwrap().size < 10.0);

    // `f` reaches 5 points over its end.
    assert_eq!(latin("abf", 10.0, room(20.0, 10.0)).unwrap().size, 10.0);
    assert!(latin("abf", 10.0, room(19.0, 10.0)).unwrap().size < 10.0);
}

/// The start of a word can be wider than the word.
#[test]
fn a_word_that_fits_is_not_split() {
    let lines = |text, width| texts(&latin(text, 10.0, room(width, 200.0)).unwrap());
    // `abq` needs 30 points, and `abqc` 20.
    assert_eq!(lines("abqc", 20.0), ["abqc"]);
    assert_eq!(lines("qc", 10.0), ["qc"]);
    assert_eq!(lines("abqcd", 25.0), ["abqcd"]);
    assert_eq!(lines("abqc abqc", 20.0), ["abqc", "abqc"]);
    assert_eq!(lines("ab qc de", 25.0), ["ab qc", "de"]);
    // One that doesn't fit is still split.
    assert_eq!(lines("abqcd", 20.0), ["ab", "qcd"]);
}

#[test]
fn falls_back_per_character() {
    let wide = room(200.0, 40.0);
    let laid = lay_out("Nguyễn 李", &[LATIN, CJK], 10.0, wide, &Fake).unwrap();
    assert_eq!(
        laid.lines[0].runs,
        [(LATIN, "Nguyễn ".to_owned()), (CJK, "李".to_owned())]
    );
    assert_eq!(laid.fonts, [LATIN, CJK]);
    // The highest run sets the line.
    assert_eq!(laid.lines[0].baseline, 210.0);
    let both = |width| lay_out("Nguyễn 李", &[LATIN, CJK], 10.0, room(width, 15.0), &Fake);
    assert_eq!(both(45.0).unwrap().size, 10.0);
    assert!(both(44.0).unwrap().size < 10.0);

    // The first font that has the character draws it, and only fonts that
    // are used are named.
    let laid = lay_out("李 a", &[CJK, LATIN], 10.0, wide, &Fake).unwrap();
    assert_eq!(
        laid.lines[0].runs,
        [(CJK, "李 ".to_owned()), (LATIN, "a".to_owned())]
    );
    let laid = lay_out("abc", &[CJK, LATIN], 10.0, wide, &Fake).unwrap();
    assert_eq!(laid.fonts, [LATIN]);

    assert_eq!(
        latin("Nguyễn 李", 10.0, wide),
        Err(LayoutError::NoGlyph('李'))
    );
    // Also if the text is too long anyway.
    assert_eq!(
        latin("Nguyễn 李", 10.0, room(1.0, 1.0)),
        Err(LayoutError::NoGlyph('李'))
    );
}

#[test]
fn line_breaks_in_the_text() {
    let laid = latin("a\r\nb\n\nc", 10.0, room(50.0, 40.0)).unwrap();
    assert_eq!(texts(&laid), ["a", "b", "", "c"]);
    // The empty line takes its place.
    assert_eq!(laid.lines[3].baseline, 237.5);
    assert!(latin("a\r\nb\n\nc", 10.0, room(50.0, 39.0)).unwrap().size < 10.0);

    for c in ['\r', '\t', '\0', '\u{b}', '\u{7f}', '\u{85}'] {
        let text = format!("a{c}b");
        let wide = room(50.0, 40.0);
        assert_eq!(latin(&text, 10.0, wide), Err(LayoutError::NoGlyph(c)));
    }
}

#[test]
fn no_text_needs_no_room() {
    let laid = latin("", 10.0, room(0.0, 0.0)).unwrap();
    assert_eq!((laid.fonts, laid.lines), (vec![], vec![]));
}
