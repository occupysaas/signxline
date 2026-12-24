use std::cell::Cell;
use std::ops::Range;

use signxline_core::layout::{
    Area, Direction, Extent, FontId, Laid, LayoutError, Line, Metrics, Run, TabBox, area, lay_out,
    needs_no_glyph,
};
use unicode_bidi::ParagraphBidiInfo;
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
    fn measure(&self, font: &FontId, size: f32, run: &str, _: Direction) -> Option<Extent> {
        let latin = *font == LATIN;
        let has = |c: char| match *font {
            CJK => matches!(c, '李' | '𠮷' | ' '),
            EMOJI => matches!(c, '\u{1f300}'..='\u{1faff}' | '\u{200d}'),
            // As real fonts do, it draws something for a control character.
            _ => c < '\u{2000}',
        };
        let kept = |c: &char| *c == '\u{200d}' || !needs_no_glyph(*c);
        let run = &run.chars().filter(kept).collect::<String>();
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
    laid.lines.iter().map(Line::text).collect()
}

fn too_long() -> Result<Laid, LayoutError> {
    Err(LayoutError::TooLong)
}

/// The fonts and texts of a line's runs, from left to right.
fn runs(line: &Line) -> Vec<(FontId, &str)> {
    line.runs.iter().map(|r| (r.font, &r.text[..])).collect()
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

    // No height: one line, which has the page down to its end.
    let one_line = tab(100.0, 200.0, Some(80.0), None);
    assert_eq!(
        area(&one_line, &[], page),
        at(100.0, 200.0, 80.0, 592.0, true)
    );

    // No width: to the next tab on that line, else to the page's edge.
    let open = tab(100.0, 200.0, None, None);
    assert_eq!(area(&open, &[], page), at(100.0, 200.0, 512.0, 592.0, true));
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
        "שלום  (abc 12.5)  עולם, and   גם  李 כן  ",
        "محمد 123  سلام\nabc שלום  \u{200f} (עולם)",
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
                for run in &line.runs {
                    let extent = Fake.measure(&run.font, laid.size, &run.text, run.direction);
                    let extent = extent.unwrap();
                    assert!(pen + extent.ink_left >= 0.0);
                    assert!(pen + extent.ink_right <= area.width);
                    pen += extent.advance;
                }
                rest = rest.strip_prefix(line.text().as_str()).unwrap();
                // No letter is parted from its accents.
                let at = whole.len() - rest.len();
                let whole_letters = whole.grapheme_indices(true).any(|(i, _)| i == at);
                assert!(whole_letters || rest.is_empty(), "{text:?} at {width}");
            }
            assert_eq!(rest, "", "{text:?} at {width}");
        }
    }
}

/// The runs are where the bidirectional algorithm of the `unicode-bidi` crate
/// puts the characters of the line.
#[test]
fn runs_stand_in_visual_order() {
    let texts = [
        "abc שלום עולם 123 def, (ghi) עוד.  ",
        "שלום  abc def  12.5 € (עולם)  [abc]  כן  ",
        "محمد 123 سلام  abc 李  محمد",
        "(שלום) \u{200f}! 1-2 \u{200e}? abc",
        "אב\u{200d} \u{200d} abc \u{200d}",
    ];
    for text in texts {
        let bidi = ParagraphBidiInfo::new(text, None);
        for width in 40..250 {
            let area = room(width as f32, 100_000.0);
            let laid = lay_out(text, &[LATIN, CJK, EMOJI], 10.0, area, &Marks).unwrap();
            let mut from = 0;
            for (i, line) in laid.lines.iter().enumerate() {
                let logical = line.text();
                if i > 0 && text[from..].starts_with(' ') {
                    from += 1;
                }
                let range = from..from + logical.len();
                if range.is_empty() {
                    continue;
                }
                let (levels, expected) = bidi.visual_runs(range.clone());
                let read = |part: &str, rtl: bool| -> String {
                    if rtl {
                        part.chars().rev().collect()
                    } else {
                        part.to_owned()
                    }
                };
                let expected: String = expected
                    .into_iter()
                    .map(|r| read(&text[r.clone()], levels[r.start].is_rtl()))
                    .collect();
                let ours: String = line
                    .runs
                    .iter()
                    .map(|r| read(&r.text, r.direction == Direction::RightToLeft))
                    .collect();
                assert_eq!(ours, expected, "{text:?} at {width}");
                for run in &line.runs {
                    assert!(logical[run.at..].starts_with(&run.text));
                }
                from = range.end;
            }
            assert_eq!(from, text.len());
        }
    }
}

/// `Fake`, in which `LATIN` also has a joiner and a sign.
struct Marks;

impl Metrics for Marks {
    fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
        let mut shown = run.to_owned();
        if *font == LATIN {
            shown.retain(|c| !['\u{200d}', '€'].contains(&c));
        }
        Fake.measure(font, size, &shown, to)
    }
}

#[test]
fn text_that_hides_its_order_is_refused() {
    let hidden = ('\u{202a}'..='\u{202e}').chain('\u{2066}'..='\u{2069}');
    for c in hidden.chain(['\u{2028}', '\u{2029}']) {
        // Although the font has it.
        let laid = lay_out(&format!("a{c}b"), &[LATIN], 10.0, room(50.0, 50.0), &Any);
        assert_eq!(laid, Err(LayoutError::NoGlyph(c)));
    }
}

/// They need no glyph, and don't part a word from its font.
#[test]
fn characters_without_a_glyph_stay() {
    let fonts = [LATIN, CJK];
    for mark in [
        '\u{200e}', '\u{200f}', '\u{61c}', '\u{200c}', '\u{fe0f}', '\u{34f}',
    ] {
        for (text, count) in [("李M 李", 1), ("M李", 2), ("李M", 1), ("aMb", 1)] {
            let text = text.replace('M', &mark.to_string());
            let laid = lay_out(&text, &fonts, 10.0, room(100.0, 50.0), &Fake).unwrap();
            assert_eq!(texts(&laid), [text.as_str()]);
            let mut used: Vec<FontId> = laid.lines[0].runs.iter().map(|r| r.font).collect();
            used.dedup();
            assert_eq!(used.len(), count, "{text:?}");
        }
    }
}

/// They look like nothing, whatever a font draws for them.
#[test]
fn invisible_characters_are_refused() {
    let wide = room(300.0, 50.0);
    for c in ['\u{3164}', '\u{ffa0}', '\u{115f}', '\u{1160}', '\u{2800}'] {
        let laid = lay_out(&format!("a{c}b"), &[LATIN], 10.0, wide, &Any);
        assert_eq!(laid, Err(LayoutError::NoGlyph(c)));
    }
    // A value of nothing else would look empty.
    for c in [
        '\u{200d}', '\u{200e}', '\u{61c}', '\u{fe0f}', '\u{34f}', '\u{ad}',
    ] {
        for text in [format!("{c}"), format!(" {c} {c}"), format!("\n{c}")] {
            let laid = lay_out(&text, &[LATIN], 10.0, wide, &Any);
            assert_eq!(laid, Err(LayoutError::NoGlyph(c)), "{text:?}");
        }
        assert!(lay_out(&format!("a\n{c}"), &[LATIN], 10.0, wide, &Any).is_ok());
    }
    for text in ["", " ", " \u{a0}\n "] {
        assert!(lay_out(text, &[LATIN], 10.0, wide, &Any).is_ok());
    }
}

/// Shaping knows one script for a run.
#[test]
fn a_run_has_one_script() {
    let of = |text: &str| {
        let laid = lay_out(text, &[LATIN], 10.0, room(300.0, 50.0), &Any).unwrap();
        let runs = laid.lines[0].runs.iter();
        runs.map(|r| r.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(of("ab\u{301}, где 12"), ["ab\u{301}, ", "где 12"]);
    // Signs before the first letter are part of its run.
    assert_eq!(of("(1) ab. "), ["(1) ab. "]);
    assert_eq!(of("12 - 3"), ["12 - 3"]);
    // From right to left, so the first run of the text stands last.
    assert_eq!(of("אב محمد"), ["محمد", "אב "]);
}

/// The first font that has a letter with its accents draws both.
#[test]
fn an_accent_stays_with_its_letter() {
    /// `LATIN` has no accent, `CJK` the letter `a` with it, `EMOJI` only accents.
    struct Apart;
    impl Metrics for Apart {
        fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
            let has = |c| match *font {
                LATIN => c != '\u{301}',
                CJK => c == 'a' || c == '\u{301}',
                _ => c == '\u{301}',
            };
            let shown = run.chars().all(has).then_some(run)?;
            Fake.measure(&LATIN, size, shown, to)
        }
    }
    let of = |text, fonts: &[FontId]| {
        let laid = lay_out(text, fonts, 10.0, room(300.0, 50.0), &Apart).unwrap();
        let runs = laid.lines[0].runs.iter();
        runs.map(|r| (r.font, r.text.clone())).collect::<Vec<_>>()
    };
    let run = |font, text: &str| (font, text.to_owned());
    let whole = [run(LATIN, "ba"), run(CJK, "a\u{301}"), run(LATIN, "b")];
    assert_eq!(of("baa\u{301}b", &[LATIN, EMOJI, CJK]), whole);
    // No font has both.
    let apart = [run(LATIN, "a"), run(EMOJI, "\u{301}"), run(LATIN, "b")];
    assert_eq!(of("a\u{301}b", &[LATIN, EMOJI]), apart);
}

/// `LATIN` shows no `x` where `.0` says so for the text around it, and `CJK` always.
struct Shaped<F>(F);

impl<F: Fn(&str) -> bool> Metrics for Shaped<F> {
    fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
        let shown = self.missing(font, run, to).is_empty().then_some(run)?;
        Fake.measure(&LATIN, size, shown, to)
    }

    fn missing(&self, font: &FontId, run: &str, _: Direction) -> Vec<Range<usize>> {
        let at = run.find('x').filter(|_| *font == LATIN && self.0(run));
        at.map(|at| at..at + 1).into_iter().collect()
    }
}

/// Whether a font shows a character is seen in the text as it is drawn.
#[test]
fn a_lost_character_takes_the_next_font() {
    let lay = |m: &dyn Metrics, text: &str, fonts: &[FontId], width| {
        let laid = lay_out(text, fonts, 10.0, room(width, 50.0), m)?;
        let lines = laid.lines.iter();
        Ok(lines
            .map(|line| {
                runs(line)
                    .into_iter()
                    .map(|(f, t)| (f, t.to_owned()))
                    .collect()
            })
            .collect::<Vec<Vec<_>>>())
    };
    let run = |font, text: &str| (font, text.to_owned());
    let both = [LATIN, CJK];

    // In its word, which stays in one font.
    let word = Shaped(|run: &str| run.contains("axb"));
    assert_eq!(
        lay(&word, "x axb cd", &both, 300.0),
        Ok(vec![vec![
            run(LATIN, "x "),
            run(CJK, "axb"),
            run(LATIN, " cd")
        ]])
    );
    // Only beside another word.
    let beside = Shaped(|run: &str| run.contains("a x"));
    assert_eq!(
        lay(&beside, "a xb", &both, 300.0),
        Ok(vec![vec![run(LATIN, "a "), run(CJK, "xb")]])
    );
    // Only where a line breaks.
    let last = Shaped(|run: &str| run.ends_with('x'));
    assert_eq!(
        lay(&last, "aaxbb", &both, 15.0),
        Ok(vec![vec![run(CJK, "aax")], vec![run(CJK, "bb")]])
    );
    for (m, text, width) in [
        (&word as &dyn Metrics, "x axb cd", 300.0),
        (&beside, "a xb", 300.0),
        (&last, "aaxbb", 15.0),
    ] {
        let laid = lay(m, text, &[LATIN], width);
        assert_eq!(laid, Err(LayoutError::NoGlyph('x')), "{text}");
    }
}

/// `measure` may leave a loss unnoticed that `missing` finds.
#[test]
fn the_drawn_runs_are_checked() {
    /// `LATIN` loses an `x` at a run's end.
    struct Unnoticed;
    impl Metrics for Unnoticed {
        fn measure(&self, _: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
            Fake.measure(&LATIN, size, run, to)
        }

        fn missing(&self, font: &FontId, run: &str, _: Direction) -> Vec<Range<usize>> {
            let end = (*font == LATIN && run.ends_with('x')).then(|| run.len() - 1..run.len());
            end.into_iter().collect()
        }
    }
    let of = |fonts: &[FontId]| lay_out("aaxbb", fonts, 10.0, room(15.0, 50.0), &Unnoticed);
    let laid = of(&[LATIN, CJK]).unwrap();
    assert_eq!(runs(&laid.lines[0]), [(CJK, "aax")]);
    assert_eq!(runs(&laid.lines[1]), [(CJK, "bb")]);
    assert_eq!(of(&[LATIN]), Err(LayoutError::NoGlyph('x')));
}

/// Text is refused only if no font shows a character, however often the fonts have to be
/// chosen anew.
#[test]
fn each_loss_takes_the_next_font() {
    /// `LATIN` loses the last `x` of a run, and the first `y`.
    struct Edges;
    impl Metrics for Edges {
        fn measure(&self, _: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
            Fake.measure(&LATIN, size, run, to)
        }

        fn missing(&self, font: &FontId, run: &str, _: Direction) -> Vec<Range<usize>> {
            let first = run.starts_with('y').then_some(0..1);
            let last = run.ends_with('x').then(|| run.len() - 1..run.len());
            let lost = first.into_iter().chain(last);
            lost.filter(|_| *font == LATIN).collect()
        }
    }
    // In each line, and in each paragraph.
    let area = room(15.0, 1000.0);
    for text in ["aax".repeat(40), "aaxaa\n".repeat(40)] {
        let laid = lay_out(&text, &[LATIN, CJK], 10.0, area, &Edges).unwrap();
        for run in laid.lines.iter().flat_map(|l| &l.runs) {
            assert!(
                Edges
                    .missing(&run.font, &run.text, run.direction)
                    .is_empty()
            );
        }
        assert_eq!(texts(&laid).concat(), text.replace('\n', ""));
    }
    // One letter after the other.
    let text = "y".repeat(40);
    let laid = lay_out(&text, &[LATIN, CJK], 10.0, room(300.0, 50.0), &Edges).unwrap();
    assert_eq!(runs(&laid.lines[0]), [(CJK, text.as_str())]);
}

/// A font that loses a letter in each choice is left for one that doesn't, before the
/// whole text has been shaped once for each letter.
#[test]
fn choosing_anew_is_bounded() {
    /// `LATIN` and `EMOJI` lose the first letter of a run; `CJK` loses nothing, but has
    /// no `z`. Counts the characters it is asked about.
    struct First(Cell<usize>);
    impl Metrics for First {
        fn measure(&self, _: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
            Fake.measure(&LATIN, size, run, to)
        }

        fn missing(&self, font: &FontId, run: &str, _: Direction) -> Vec<Range<usize>> {
            self.0.set(self.0.get() + run.len());
            if *font == CJK {
                return run.match_indices('z').map(|(at, _)| at..at + 1).collect();
            }
            run.starts_with('a').then_some(0..1).into_iter().collect()
        }
    }
    // Only the others have the `z`.
    for text in ["a".repeat(4000), "a".repeat(2000) + "z" + &"a".repeat(1999)] {
        let m = First(Cell::new(0));
        let area = room(500.0, 100_000.0);
        let laid = lay_out(&text, &[LATIN, EMOJI, CJK], 10.0, area, &m).unwrap();
        assert_eq!(texts(&laid).concat(), text);
        for run in laid.lines.iter().flat_map(|l| &l.runs) {
            assert!(m.missing(&run.font, &run.text, run.direction).is_empty());
        }
        assert!(m.0.get() < 500_000, "{}", m.0.get());
    }
    // Without a font that keeps all of it, the choice ends too.
    let m = First(Cell::new(0));
    let laid = lay_out(
        &"a".repeat(4000),
        &[LATIN, EMOJI],
        10.0,
        room(500.0, 100_000.0),
        &m,
    );
    assert_eq!(laid, Err(LayoutError::NoGlyph('a')));
    assert!(m.0.get() < 500_000, "{}", m.0.get());
}

/// A font may not call a joiner missing. If one does, the choice still ends.
#[test]
fn a_choice_that_changes_nothing_ends() {
    struct NoJoiner;
    impl Metrics for NoJoiner {
        fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
            Fake.measure(font, size, run, to)
        }

        fn missing(&self, _: &FontId, run: &str, _: Direction) -> Vec<Range<usize>> {
            let at = run.find('\u{200d}');
            at.map(|at| at..at + 3).into_iter().collect()
        }
    }
    let laid = lay_out("\u{200d}a", &[LATIN], 10.0, room(50.0, 50.0), &NoJoiner);
    assert_eq!(laid, Err(LayoutError::NoGlyph('\u{200d}')));
}

/// Unicode counts some vowel signs as letters of their own. Such a sign stays with its
/// letter where a line breaks.
#[test]
fn a_line_does_not_start_with_a_sign() {
    let text = "မာမာ မား";
    for width in 5..40 {
        let laid = lay_out(text, &[LATIN], 10.0, room(width as f32, 200.0), &Any);
        for line in laid.iter().flat_map(texts) {
            assert!(
                !line.starts_with(['\u{102c}', '\u{1038}']),
                "{width}: {line}"
            );
        }
    }
    let laid = lay_out(text, &[LATIN], 10.0, room(10.0, 200.0), &Any).unwrap();
    assert_eq!(texts(&laid)[..2], ["မာ", "မာ"]);
}

/// A font that has every character.
struct Any;

impl Metrics for Any {
    fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
        Fake.measure(font, size, &"a".repeat(run.chars().count()), to)
    }
}

/// Counts the characters it measures.
struct Counting(Cell<usize>);

impl Metrics for Counting {
    fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
        self.0.set(self.0.get() + run.chars().count());
        Fake.measure(font, size, run, to)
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
            // Not once for each size.
            (one_line, 72.0, 15_000),
        ] {
            let m = Counting(Cell::new(0));
            let _ = lay_out(text, &[LATIN], size, area, &m);
            assert!(m.0.get() < most, "{} for {area:?}", m.0.get());
        }
    }
}

/// Skipping sizes that are clearly too large changes nothing.
#[test]
fn skipped_sizes_would_not_fit() {
    /// Has no measure for an empty run, so that nothing is skipped.
    struct Each;
    impl Metrics for Each {
        fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
            Fake.measure(font, size, (!run.is_empty()).then_some(run)?, to)
        }
    }
    let texts = [
        "a",
        "jf",
        "a b c d e f g",
        "     a     ",
        "李 李李 a",
        "one\ntwo three\n\nfour",
        "jab abf abqc jf jf abq",
        "שלום abc 李 עולם",
        "The undersigned agrees to pay 1,250.00 within thirty days",
    ];
    for text in texts {
        for width in (10..300).step_by(29) {
            for height in (10..300).step_by(17) {
                let area = room(width as f32, height as f32);
                let laid = |m| lay_out(text, &[LATIN, CJK], 72.0, area, m);
                assert_eq!(laid(&Fake), laid(&Each), "{text:?} in {area:?}");
            }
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

    // Only the width makes it smaller. The line takes the height it needs, from
    // the top, and is refused if that passes the end of the page.
    let high = |height| Area { height, ..area };
    let laid = latin("abcdef", 12.0, high(12.0)).unwrap();
    assert_eq!((laid.size, laid.lines[0].baseline), (12.0, 209.0));
    assert_eq!(latin("abcdef", 12.0, high(11.9)), too_long());
    let laid = lay_out("李", &[LATIN, CJK], 12.0, high(18.0), &Fake).unwrap();
    assert_eq!((laid.size, laid.lines[0].baseline), (12.0, 212.0));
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
    // To the right of the page, and below it.
    refused(&tab(700.0, 200.0, None, None), &[], page);
    refused(&tab(100.0, 800.0, None, None), &[], page);
}

/// A sign between two letters of one font takes that font, and an accent that of
/// its letter.
#[test]
fn a_word_keeps_its_font() {
    let wide = room(300.0, 40.0);
    // Both fonts have the space, and the first would draw it.
    let of = |text| lay_out(text, &[LATIN, CJK], 10.0, wide, &Fake).unwrap();
    assert_eq!(runs(&of("李 李").lines[0]), [(CJK, "李 李")]);
    assert_eq!(runs(&of("李  𠮷").lines[0]), [(CJK, "李  𠮷")]);
    assert_eq!(
        runs(&of("a 李 b").lines[0]),
        [(LATIN, "a "), (CJK, "李"), (LATIN, " b")]
    );
    // `CJK` has no comma, but still the space.
    assert_eq!(
        runs(&of("李, 李").lines[0]),
        [(CJK, "李"), (LATIN, ","), (CJK, " 李")]
    );
    let fonts = [LATIN, EMOJI];
    let laid = lay_out("👩\u{301}", &fonts, 10.0, wide, &Accent).unwrap();
    assert_eq!(runs(&laid.lines[0]), [(EMOJI, "👩\u{301}")]);
}

/// `Fake`, in which `EMOJI` has an accent too.
struct Accent;

impl Metrics for Accent {
    fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
        let run = match *font {
            EMOJI => run.replace('\u{301}', "\u{200d}"),
            _ => run.to_owned(),
        };
        Fake.measure(font, size, &run, to)
    }
}

/// Changes what `Fake` says.
struct Changed<F>(F);

impl<F: Fn(&str, Extent) -> Option<Extent>> Metrics for Changed<F> {
    fn measure(&self, font: &FontId, size: f32, run: &str, to: Direction) -> Option<Extent> {
        self.0(run, Fake.measure(font, size, run, to)?)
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
        runs: vec![
            Run {
                font: LATIN,
                direction: Direction::LeftToRight,
                text: "Šecret ".into(),
                at: 0,
            },
            Run {
                font: CJK,
                direction: Direction::LeftToRight,
                text: "李".into(),
                at: 8,
            },
        ],
    };
    let laid = Laid {
        fonts: vec![LATIN, CJK],
        size: 10.0,
        lines: vec![line.clone()],
    };
    for text in [format!("{line:?}"), format!("{laid:?}")] {
        assert!(!text.contains("ecret") && !text.contains('李'), "{text}");
        assert!(text.contains("x: 1.5, baseline: 2.5"), "{text}");
        assert!(text.contains("characters: 7"), "{text}");
        assert!(text.contains("characters: 1"), "{text}");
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
    assert_eq!(runs(&laid.lines[0]), [(LATIN, "Nguyễn "), (CJK, "李")]);
    assert_eq!(laid.fonts, [LATIN, CJK]);
    // The highest run sets the line.
    assert_eq!(laid.lines[0].baseline, 210.0);
    let both = |width| lay_out("Nguyễn 李", &[LATIN, CJK], 10.0, room(width, 15.0), &Fake);
    assert_eq!(both(45.0).unwrap().size, 10.0);
    assert!(both(44.0).unwrap().size < 10.0);

    // The first font that has the character draws it, and only fonts that
    // are used are named.
    let laid = lay_out("李 a", &[CJK, LATIN], 10.0, wide, &Fake).unwrap();
    assert_eq!(runs(&laid.lines[0]), [(CJK, "李 "), (LATIN, "a")]);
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
