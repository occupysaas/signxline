use signxline_core::layout::{
    Area, Extent, FontId, Laid, LayoutError, Metrics, TabBox, area, lay_out,
};

const LATIN: FontId = FontId {
    sha256: [1; 32],
    index: 0,
};
const CJK: FontId = FontId {
    sha256: [2; 32],
    index: 3,
};

/// Every letter of `LATIN` is half a font size wide and a line of it one font
/// size high; `CJK` is twice as wide and higher. In `LATIN`, `j` reaches half a
/// font size back over the pen's start, and `f` as far over its end.
struct Fake;

impl Metrics for Fake {
    fn measure(&self, font: &FontId, size: f32, run: &str) -> Option<Extent> {
        let cjk = *font == CJK;
        let has = |c: char| match cjk {
            true => c == '李' || c == ' ',
            // As real fonts do, it draws something for a control character.
            false => c < '\u{2000}',
        };
        if !run.chars().all(has) {
            return None;
        }
        // An accent of its own takes no room.
        let letters = run.chars().filter(|c| *c != '\u{301}').count() as f32;
        let advance = letters * size * if cjk { 1.0 } else { 0.5 };
        let back = if run.starts_with('j') {
            size / 2.0
        } else {
            0.0
        };
        let over = if run.ends_with('f') { size / 2.0 } else { 0.0 };
        let (ascent, descent) = if cjk { (1.0, 0.5) } else { (0.75, 0.25) };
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
    let at = |x, y, width, height| Area {
        x,
        y,
        width,
        height,
    };
    let near = tab(150.0, 205.0, None, None);

    // Both given: exactly those, whatever is beside it.
    let both = tab(100.0, 200.0, Some(80.0), Some(30.0));
    assert_eq!(area(&both, &[near], page), at(100.0, 200.0, 80.0, 30.0));

    // No height: one line of the tab's font size.
    let one_line = tab(100.0, 200.0, Some(80.0), None);
    assert_eq!(area(&one_line, &[], page), at(100.0, 200.0, 80.0, 12.0));
    // Small text has a line that any font fits in at 6 points.
    let small = TabBox {
        font_size: 7.0,
        ..one_line
    };
    assert_eq!(area(&small, &[], page).height, 9.0);

    // No width: to the next tab on that line, else to the page's edge.
    let open = tab(100.0, 200.0, None, None);
    assert_eq!(area(&open, &[], page), at(100.0, 200.0, 512.0, 12.0));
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

    // At every width: no character is lost, and each line stays in the area.
    let text = "The  undersigned agrees to pay 1,250.00 within thirty days";
    for width in 5..300 {
        let area = room(width as f32, 1000.0);
        let laid = latin(text, 10.0, area).unwrap();
        let mut rest = text;
        for (i, line) in texts(&laid).iter().enumerate() {
            assert!(line.chars().count() as f32 * 5.0 <= area.width);
            if i > 0 {
                // A break at a space takes that one, a break in a word none.
                rest = rest.strip_prefix(' ').unwrap_or(rest);
            }
            rest = rest.strip_prefix(line.as_str()).unwrap();
        }
        assert_eq!(rest, "");
    }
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
