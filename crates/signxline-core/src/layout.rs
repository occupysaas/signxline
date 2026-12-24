//! Where a value stands on its page: its area, and its lines of text
//! (Plan 1.6 spec §5.2, D-0161).
//!
//! Lengths are in points. Positions are in the displayed page (D-0002): the
//! origin is at the top left, and y grows downwards.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use unicode_segmentation::UnicodeSegmentation;

/// Text gets no smaller than this to fit its area.
pub const MIN_SIZE: f32 = 6.0;

/// How much smaller each try is than the one before.
const SIZE_STEP: f32 = 0.5;

/// The height of one line, in font sizes, for a tab without a height.
const LINE_HEIGHT: f32 = 1.2;

/// The least height of such a line. Fonts for scripts with tall letters need
/// about 1.5 font sizes, so any of them fits at `MIN_SIZE`.
const MIN_LINE_HEIGHT: f32 = 1.5 * MIN_SIZE;

/// A font: the SHA-256 of its file's bytes, and its place in a collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId {
    pub sha256: [u8; 32],
    pub index: u32,
}

/// The size of one shaped run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    /// How far the run moves the pen.
    pub advance: f32,
    /// Where the visible part starts and ends, from the pen's start. Negative
    /// on the left if a letter reaches back over it.
    pub ink_left: f32,
    pub ink_right: f32,
    /// The height above and the depth below the baseline; a depth is positive.
    /// Nothing visible is outside them.
    pub ascent: f32,
    pub descent: f32,
}

/// Measures text as it will be drawn.
pub trait Metrics {
    /// One shaped run. `None`: a character has no glyph in this font.
    fn measure(&self, font: &FontId, size: f32, run: &str) -> Option<Extent>;
}

/// A tab as the sender placed it: its upper-left corner, and its size if set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabBox {
    pub x: f32,
    pub y: f32,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub font_size: f32,
}

/// The place on the page that a value may use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A value's text, ready to be drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    /// The fonts used, each once, in the order of their first use.
    pub fonts: Vec<FontId>,
    pub size: f32,
    pub lines: Vec<Line>,
}

/// One line: where the pen starts on the page, and the runs from there on.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub x: f32,
    pub baseline: f32,
    pub runs: Vec<(FontId, String)>,
}

/// Why a text can't be drawn in its area.
#[derive(thiserror::Error, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    #[error("no font has the character U+{:04X}", u32::from(*.0))]
    NoGlyph(char),
    #[error("the text is too long for its area")]
    TooLong,
}

/// The area of a tab's value. `others` are the tabs on the same page, and may
/// include `tab` itself; `page` is the visible width and height.
///
/// Without a height it is one line. Without a width it reaches to the next tab
/// that shares any of its height, or to the page's edge.
pub fn area(tab: &TabBox, others: &[TabBox], page: (f32, f32)) -> Area {
    let height = height(tab);
    let width = tab.width.unwrap_or_else(|| {
        let end = others
            .iter()
            .filter(|o| o.x > tab.x && o.y < tab.y + height && tab.y < o.y + self::height(o))
            .map(|o| o.x)
            .fold(page.0, f32::min);
        (end - tab.x).max(0.0)
    });
    Area {
        x: tab.x,
        y: tab.y,
        width,
        height,
    }
}

fn height(tab: &TabBox) -> f32 {
    tab.height
        .unwrap_or((LINE_HEIGHT * tab.font_size).max(MIN_LINE_HEIGHT))
}

/// Breaks `text` into lines that stay in `area`, in the largest size from
/// `size` (a tab's font size) down to `MIN_SIZE` in which they do.
///
/// Lines break at `\r\n` and `\n`, at a space, and within a word that is wider
/// than the area. Only the one space at a break is left out. The first of
/// `fonts` that has a character draws it.
pub fn lay_out(
    text: &str,
    fonts: &[FontId],
    size: f32,
    area: Area,
    m: &dyn Metrics,
) -> Result<Laid, LayoutError> {
    if text.is_empty() {
        return Ok(Laid {
            fonts: Vec::new(),
            size,
            lines: Vec::new(),
        });
    }
    let text = text.replace("\r\n", "\n");
    let paragraphs: Vec<Paragraph> = text.split('\n').map(Paragraph::new).collect();
    let mut chosen = BTreeMap::new();
    for c in paragraphs.iter().flat_map(|p| p.text.chars()) {
        if let Entry::Vacant(entry) = chosen.entry(c) {
            entry.insert(font_for(c, fonts, size, m).ok_or(LayoutError::NoGlyph(c))?);
        }
    }
    let mut setter = Setter {
        fonts,
        chosen,
        size,
        area,
        m,
    };
    loop {
        if let Some(lines) = setter.lines(&paragraphs)? {
            let mut used = Vec::new();
            for (font, _) in lines.iter().flat_map(|l| &l.runs) {
                if !used.contains(font) {
                    used.push(*font);
                }
            }
            return Ok(Laid {
                fonts: used,
                size: setter.size,
                lines,
            });
        }
        if setter.size <= MIN_SIZE {
            return Err(LayoutError::TooLong);
        }
        setter.size = (setter.size - SIZE_STEP).max(MIN_SIZE);
    }
}

/// A control character has no glyph, whatever a font says.
fn font_for(c: char, fonts: &[FontId], size: f32, m: &dyn Metrics) -> Option<FontId> {
    if c.is_control() {
        return None;
    }
    let run = c.to_string();
    fonts
        .iter()
        .find(|f| m.measure(f, size, &run).is_some())
        .copied()
}

/// Text without line breaks, and the offsets at which a line of it may end.
struct Paragraph<'a> {
    text: &'a str,
    /// Before each space, and at the end.
    words: Vec<usize>,
    /// After each letter with its accents.
    letters: Vec<usize>,
}

impl<'a> Paragraph<'a> {
    fn new(text: &'a str) -> Self {
        let mut words = Vec::new();
        let mut letters = Vec::new();
        for (at, letter) in text.grapheme_indices(true) {
            if letter == " " {
                words.push(at);
            }
            letters.push(at + letter.len());
        }
        words.push(text.len());
        Self {
            text,
            words,
            letters,
        }
    }
}

/// A line that is as wide as the area at most.
struct Set {
    /// From the area's left edge to the pen's start.
    indent: f32,
    ascent: f32,
    descent: f32,
    runs: Vec<(FontId, String)>,
}

/// Sets lines in one size.
struct Setter<'a> {
    fonts: &'a [FontId],
    /// The font of each character of the text.
    chosen: BTreeMap<char, FontId>,
    size: f32,
    area: Area,
    m: &'a dyn Metrics,
}

impl Setter<'_> {
    /// All lines, or `None` if they don't fit.
    fn lines(&self, paragraphs: &[Paragraph]) -> Result<Option<Vec<Line>>, LayoutError> {
        let mut lines = Vec::new();
        let mut used = 0.0;
        for p in paragraphs {
            let mut start = 0;
            loop {
                let Some((end, set)) = self.next_line(p, start)? else {
                    return Ok(None);
                };
                let baseline = self.area.y + used + set.ascent;
                used += set.ascent + set.descent;
                if used > self.area.height {
                    return Ok(None);
                }
                lines.push(Line {
                    x: self.area.x + set.indent,
                    baseline,
                    runs: set.runs,
                });
                if end == p.text.len() {
                    break;
                }
                // A space here is the one that the break replaces.
                let at_space = p.words.binary_search(&end).is_ok();
                start = if at_space { end + 1 } else { end };
            }
        }
        Ok(Some(lines))
    }

    /// The line from `start`, and where it ends: at the last space or the end
    /// that fits, or else within the first word.
    fn next_line(&self, p: &Paragraph, start: usize) -> Result<Option<(usize, Set)>, LayoutError> {
        let words = &p.words[p.words.partition_point(|end| *end < start)..];
        if let Some(found) = self.longest(p.text, start, words)? {
            return Ok(Some(found));
        }
        let letters = &p.letters[p.letters.partition_point(|end| *end <= start)..];
        self.longest(p.text, start, letters)
    }

    /// The last of `ends` up to which a line from `start` fits. Doubles the
    /// distance until one doesn't fit and then halves it, so that a long text
    /// isn't measured once per letter.
    fn longest(
        &self,
        text: &str,
        start: usize,
        ends: &[usize],
    ) -> Result<Option<(usize, Set)>, LayoutError> {
        let mut found = None;
        // Those before `low` fit; `high` is the first known not to.
        let (mut low, mut high) = (0, ends.len());
        let mut step = 1;
        while low < high {
            let at = (low + step - 1).min(low + (high - low) / 2);
            match self.set(&text[start..ends[at]])? {
                Some(set) => {
                    found = Some((ends[at], set));
                    low = at + 1;
                    step *= 2;
                }
                None => high = at,
            }
        }
        Ok(found)
    }

    /// `text` as one line, or `None` if it is wider than the area.
    fn set(&self, text: &str) -> Result<Option<Set>, LayoutError> {
        let mut runs: Vec<(FontId, String)> = Vec::new();
        for c in text.chars() {
            let font = self.chosen[&c];
            match runs.last_mut() {
                Some((last, run)) if *last == font => run.push(c),
                _ => runs.push((font, c.to_string())),
            }
        }
        let (mut pen, mut left, mut right) = (0.0_f32, 0.0_f32, 0.0_f32);
        let (mut ascent, mut descent) = (0.0_f32, 0.0_f32);
        for (font, run) in &runs {
            let first = run.chars().next().unwrap_or_default();
            let extent = self
                .m
                .measure(font, self.size, run)
                .ok_or(LayoutError::NoGlyph(first))?;
            left = left.min(pen + extent.ink_left);
            right = right.max(pen + extent.ink_right);
            pen += extent.advance;
            ascent = ascent.max(extent.ascent);
            descent = descent.max(extent.descent);
        }
        if runs.is_empty() {
            // An empty line is as high as one of the first font.
            let blank = self
                .fonts
                .iter()
                .find_map(|f| self.m.measure(f, self.size, " "));
            (ascent, descent) = blank.map_or((self.size, 0.0), |b| (b.ascent, b.descent));
        }
        if pen > self.area.width || right - left > self.area.width {
            return Ok(None);
        }
        Ok(Some(Set {
            indent: -left,
            ascent,
            descent,
            runs,
        }))
    }
}
