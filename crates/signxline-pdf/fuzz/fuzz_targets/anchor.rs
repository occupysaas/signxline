//! Runs the anchor search on a generated list of glyphs and a generated query,
//! and checks each match:
//! - its first and last glyph are valid indices, in order, and a match never
//!   starts in a glyph before the last glyph of the match before it;
//! - the anchor is found in the text of its glyphs, after both are lower-cased
//!   (unless the query is case-sensitive), their ligatures are expanded and
//!   their whitespace is removed. *Found in*, not *equal to*, because a match
//!   can start or end inside a ligature, and a one-character match can cover
//!   several glyphs.
//!
//! A blank anchor, and one with U+FFFD, matches nothing. A panic fails, too.
#![no_main]

use libfuzzer_sys::arbitrary::{Result, Unstructured};
use libfuzzer_sys::fuzz_target;
use signxline_pdf::{fuzz_anchor_search, AnchorQuery};

/// Most characters come from here, so that matches are likely and the
/// characters that the search treats in a special way are frequent: spaces,
/// ligatures, letters whose lower case is longer or depends on the context,
/// combining marks and U+FFFD.
const CHARACTERS: [char; 26] = [
    'a', 'b', 'A', 'B', 's', 't', 'f', 'i', '/', '1', '_', ' ', '\t', '\u{A0}', '\u{FB00}',
    '\u{FB01}', '\u{FB02}', '\u{FB03}', '\u{FB04}', '\u{FB05}', '\u{FB06}', '\u{130}', '\u{307}',
    '\u{301}', '\u{3A3}', '\u{FFFD}',
];

/// Where each glyph starts, before a reset.
const START: (f64, f64) = (100.0, 100.0);

type RawGlyph = (String, [f64; 11]);

fuzz_target!(|data: &[u8]| {
    let mut input = Unstructured::new(data);
    let Ok(glyphs) = glyphs(&mut input) else {
        return;
    };
    let Ok(query) = query(&mut input, &glyphs) else {
        return;
    };
    let found = fuzz_anchor_search(&glyphs, &query);
    check(&glyphs, &query, &found);
});

/// Mostly one of the usual values, sometimes any number.
fn number(input: &mut Unstructured, usual: &[f64]) -> Result<f64> {
    if input.ratio(1, 16)? {
        input.arbitrary()
    } else {
        input.choose(usual).copied()
    }
}

fn text(input: &mut Unstructured, longest: usize) -> Result<String> {
    let length = input.int_in_range(0..=longest)?;
    let mut text = String::new();
    for _ in 0..length {
        let character = if input.ratio(1, 16)? {
            input.arbitrary()?
        } else {
            *input.choose(&CHARACTERS)?
        };
        text.push(character);
    }
    Ok(text)
}

/// Glyphs along a line, with gaps, steps across, changes of direction and
/// size, glyphs without a position, and text drawn over earlier text.
fn glyphs(input: &mut Unstructured) -> Result<Vec<RawGlyph>> {
    let count = input.int_in_range(0..=48)?;
    let mut glyphs = Vec::with_capacity(count);
    let mut end = START;
    for _ in 0..count {
        let text = text(input, 3)?;
        let em = number(
            input,
            &[10.0, 10.0, 10.0, 12.0, 0.0, -10.0, f64::NAN, f64::INFINITY],
        )?;
        let directions = [
            (1.0, 0.0),
            (1.0, 0.0),
            (1.0, 0.0),
            (0.0, 1.0),
            (-1.0, 0.0),
            (0.0, -1.0),
            (0.0, 0.0),
            (f64::NAN, f64::NAN),
        ];
        let (x, y) = *input.choose(&directions)?;
        // Along and across the direction, from the end of the glyph before.
        let along = number(
            input,
            &[0.0, 0.0, 0.0, 1.0, 2.1, 3.0, 29.0, 31.0, -4.9, -5.1],
        )?;
        let across = number(input, &[0.0, 0.0, 0.0, 4.9, 5.1, -12.0])?;
        let advance = number(input, &[6.0, 6.0, 6.0, 0.0, 3.0, -6.0])?;
        if input.ratio(1, 16)? {
            end = START;
        }
        let origin = if input.ratio(1, 32)? {
            (f64::NAN, f64::NAN)
        } else {
            (
                end.0 + along * x + across * y,
                end.1 + along * y - across * x,
            )
        };
        let pen_end = (origin.0 + advance * x, origin.1 + advance * y);
        // Sometimes beside the place where it would be, so that text drawn
        // twice is near, but not at, the same place.
        let shift = number(input, &[0.0, 0.0, 0.0, 0.5, 1.0, 1.25, -1.0])?;
        // The box, the origin, the end of the advance, the direction, the em.
        let values = [
            origin.0 + shift,
            origin.1 - 8.0,
            advance,
            em,
            origin.0,
            origin.1,
            pen_end.0,
            pen_end.1,
            x,
            y,
            em,
        ];
        glyphs.push((text, values));
        let is_finite = pen_end.0.is_finite() && pen_end.1.is_finite();
        end = if is_finite { pen_end } else { START };
    }
    Ok(glyphs)
}

/// Half of the time the text of some glyphs, so that it matches.
fn query(input: &mut Unstructured, glyphs: &[RawGlyph]) -> Result<AnchorQuery> {
    let text = if !glyphs.is_empty() && input.arbitrary()? {
        let start = input.choose_index(glyphs.len())?;
        let length = input.int_in_range(1..=4)?;
        let end = (start + length).min(glyphs.len());
        glyphs[start..end]
            .iter()
            .map(|(text, _)| text.as_str())
            .collect()
    } else {
        text(input, 6)?
    };
    Ok(AnchorQuery {
        text,
        case_sensitive: input.arbitrary()?,
        whole_word: input.arbitrary()?,
        allow_extra_whitespace: input.arbitrary()?,
    })
}

fn ligature(character: char) -> Option<&'static str> {
    Some(match character {
        '\u{FB00}' => "ff",
        '\u{FB01}' => "fi",
        '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi",
        '\u{FB04}' => "ffl",
        '\u{FB05}' | '\u{FB06}' => "st",
        _ => return None,
    })
}

/// Expands the ligatures, removes the whitespace and, if `lower` is set,
/// lower-cases each character on its own, as the search does.
fn normalise(text: &str, lower: bool) -> String {
    let mut normal = String::new();
    for character in text.chars().filter(|character| !character.is_whitespace()) {
        let mut buffer = [0; 4];
        let letters: &str = match ligature(character) {
            Some(letters) => letters,
            None => character.encode_utf8(&mut buffer),
        };
        for letter in letters.chars() {
            if lower {
                normal.extend(letter.to_lowercase());
            } else {
                normal.push(letter);
            }
        }
    }
    normal
}

fn check(glyphs: &[RawGlyph], query: &AnchorQuery, found: &[(usize, usize)]) {
    let lower = !query.case_sensitive;
    let anchor = normalise(&query.text, lower);
    if anchor.is_empty() || query.text.contains('\u{FFFD}') {
        assert!(found.is_empty(), "{query:?} matches {found:?}");
        return;
    }
    let mut last_before: Option<usize> = None;
    for &(first, last) in found {
        assert!(
            first <= last && last < glyphs.len(),
            "match {first}..={last} in {} glyphs",
            glyphs.len()
        );
        if let Some(before) = last_before {
            assert!(
                before <= first,
                "match {first}..={last} starts before {before}"
            );
        }
        last_before = Some(last);
        let matched: String = glyphs[first..=last]
            .iter()
            .map(|(text, _)| text.as_str())
            .collect();
        let matched = normalise(&matched, lower);
        assert!(
            matched.contains(&anchor),
            "{query:?} isn't in {matched:?}, glyphs {first}..={last}"
        );
    }
}
