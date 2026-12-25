//! Where a value stands on its page: its area, and its lines of text
//! (Plan 1.6 spec §5.2, D-0161).
//!
//! Lengths are in points. Positions are in the displayed page (D-0002): the
//! origin is at the top left, and y grows downwards.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;

use icu_properties::props::{
    DefaultIgnorableCodePoint, GeneralCategory, GeneralCategoryGroup, Script,
};
use icu_properties::{CodePointMapData, CodePointSetData};
use unicode_bidi::{BidiClass, Level, ParagraphBidiInfo};
use unicode_segmentation::UnicodeSegmentation;

/// Text gets no smaller than this to fit its area.
pub const MIN_SIZE: f32 = 6.0;

/// The largest font size of a tab.
pub const MAX_SIZE: f32 = 72.0;

/// How much smaller each try is than the one before.
const SIZE_STEP: f32 = 0.5;

/// How high a tab without a height counts, in font sizes, when the tabs beside
/// another one are looked for.
const LINE_HEIGHT: f32 = 1.2;

/// How many letters past the last one that fits a word is still tried. In a
/// script that joins its letters, the start of a word can be wider than the
/// word: a letter is often widest at an end. In random words of an Arabic font
/// this went on for two letters at most.
const LETTERS_BEYOND: usize = 3;

/// A font: the SHA-256 of its file's bytes, and its place in a collection.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct FontId {
    pub sha256: [u8; 32],
    pub index: u32,
}

/// The way a run is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Direction {
    LeftToRight,
    RightToLeft,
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
    /// One run, shaped in this direction. `None`: the font wouldn't show one of
    /// its characters, as far as that is plain ([`missing`](Self::missing)). An extent grows in proportion
    /// to the size.
    fn measure(&self, font: &FontId, size: f32, run: &str, direction: Direction) -> Option<Extent>;

    /// The parts of a run that the font wouldn't show, by their place in bytes.
    /// `measure` runs for every size, so it may leave out what takes long to find;
    /// [`lay_out`] asks here about each run that it gives. White space and what
    /// [`needs_no_glyph`] names is never missed for being blank. A character can be
    /// missing in one run and not in another, since the letters around it change
    /// its glyph. This default suits fonts in which they don't.
    fn missing(&self, font: &FontId, run: &str, direction: Direction) -> Vec<Range<usize>> {
        let shows = |run: &str| self.measure(font, MIN_SIZE, run, direction).is_some();
        if shows(run) {
            return Vec::new();
        }
        run.char_indices()
            .map(|(at, c)| at..at + c.len_utf8())
            .filter(|part| !shows(&run[part.clone()]))
            .collect()
    }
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
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// The tab has no height of its own, so its value has a single line. The
    /// area then reaches down to the page's end, and the line takes what its
    /// fonts need of it, from the top.
    pub one_line: bool,
}

/// A value's text, ready to be drawn.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Laid {
    /// The fonts used, each once, in the order of their first use.
    pub fonts: Vec<FontId>,
    pub size: f32,
    pub lines: Vec<Line>,
}

/// One line: where the pen starts on the page, and the runs from there on, from
/// left to right. That isn't always the order of the text, which `text` gives.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Line {
    pub x: f32,
    pub baseline: f32,
    pub runs: Vec<Run>,
}

impl Line {
    /// The line's text in the order in which it was entered.
    pub fn text(&self) -> String {
        let mut runs: Vec<&Run> = self.runs.iter().collect();
        runs.sort_by_key(|run| run.at);
        runs.into_iter().map(|run| run.text.as_str()).collect()
    }
}

/// Text in one font, one direction and one script. Signs and accents, which
/// have no script of their own, belong to that of the letters beside them.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Run {
    pub font: FontId,
    pub direction: Direction,
    /// In the order in which it was entered, whatever the direction.
    pub text: String,
    /// Where it starts in the line's text, in bytes.
    pub at: usize,
}

/// Leaves out the text, so that what someone signed can't end up in a log.
impl fmt::Debug for Run {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Run")
            .field("font", &self.font)
            .field("direction", &self.direction)
            .field("at", &self.at)
            .field("characters", &self.text.chars().count())
            .finish()
    }
}

/// Why a text can't be drawn in its area.
#[derive(thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    /// The character is part of what someone typed: it is for them to see, and
    /// neither message names it.
    #[error("no font has one of the text's characters")]
    NoGlyph(char),
    /// Each character has a glyph, but not all of them together.
    #[error("the fonts can't draw the text")]
    NotDrawable,
    #[error("the text has more than one line, and its area has one")]
    LineBreak,
    #[error("the text is too long for its area")]
    TooLong,
    /// The fault of whoever gave the size, the area or the measures, not of
    /// the text.
    #[error("a size, a place or a measure is out of range")]
    BadNumber,
}

/// Leaves out the character, as the message does.
impl fmt::Debug for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoGlyph(_) => "NoGlyph(..)",
            Self::NotDrawable => "NotDrawable",
            Self::LineBreak => "LineBreak",
            Self::TooLong => "TooLong",
            Self::BadNumber => "BadNumber",
        })
    }
}

/// The area of a tab's value. `others` are the tabs on the same page, and may
/// include `tab` itself; `page` is the visible width and height.
///
/// Without a height it is one line, and reaches down to the page's end. Without a
/// width it reaches to the next tab that shares any of its height, or to the
/// page's edge; a tab without a height counts as 1.2 font sizes high there.
///
/// If a number of a tab or the page is negative or not finite, a tab without a
/// width is to the right of the page, or one without a height below it,
/// `lay_out` refuses the area with `BadNumber`.
pub fn area(tab: &TabBox, others: &[TabBox], page: (f32, f32)) -> Area {
    let numbers = |t: &TabBox| {
        let (width, height) = (t.width.unwrap_or(0.0), t.height.unwrap_or(0.0));
        [t.x, t.y, t.font_size, width, height]
    };
    let mut all = others
        .iter()
        .chain([tab])
        .flat_map(numbers)
        .chain([page.0, page.1]);
    if !all.all(is_length) {
        return Area {
            x: tab.x,
            y: tab.y,
            width: f32::NAN,
            height: f32::NAN,
            one_line: tab.height.is_none(),
        };
    }
    let row = height(tab);
    let width = tab.width.unwrap_or_else(|| {
        let end = others
            .iter()
            .filter(|o| o.x > tab.x && o.y < tab.y + row && tab.y < o.y + height(o))
            .map(|o| o.x)
            .fold(page.0, f32::min);
        end - tab.x
    });
    Area {
        x: tab.x,
        y: tab.y,
        width,
        height: tab.height.unwrap_or(page.1 - tab.y),
        one_line: tab.height.is_none(),
    }
}

/// Finite and not negative.
fn is_length(n: f32) -> bool {
    n.is_finite() && n >= 0.0
}

fn height(tab: &TabBox) -> f32 {
    tab.height.unwrap_or(LINE_HEIGHT * tab.font_size)
}

/// Breaks `text` into lines that stay in `area`, in the largest size from
/// `size` (a tab's font size) down to `MIN_SIZE` in which they do.
///
/// Lines break at `\r\n` and `\n`, at a space, and within a word that is wider
/// than the area. Only the one space at a break is left out. An area of one line
/// takes no line break and isn't wrapped: its text gets smaller only if it is too
/// wide, and is refused if the line then passes the end of the area.
///
/// The first of `fonts` that shows a word draws it. If none shows all of it, the
/// first that shows a letter with its accents, as they look in that word, draws
/// these, and if none does, the first that shows each character. A space or a sign
/// between two letters or digits of one font takes that font if it can. The runs
/// that this gives are checked again, since they can look different: what a font
/// loses there goes to the next one, or is refused if there is none. A font to which
/// that happens several times comes after the others.
///
/// Runs stand in the order of the Unicode Bidirectional Algorithm (UAX #9). The
/// first letter with a direction sets that of its paragraph. Lines start at the
/// area's left edge, also those that are read from right to left.
///
/// Some characters are refused like control characters, since text could then look
/// other than it was entered: those that force a direction (U+202A to U+202E,
/// U+2066 to U+2069), line breaks that nobody sees (U+2028, U+2029), and letters
/// that are blank (U+115F, U+1160, U+2800, U+3164, U+FFA0). Those that
/// [`needs_no_glyph`] names may stay, and nothing is drawn for them; but a text of
/// nothing else than invisible characters and spaces is refused.
pub fn lay_out(
    text: &str,
    fonts: &[FontId],
    size: f32,
    area: Area,
    m: &dyn Metrics,
) -> Result<Laid, LayoutError> {
    let numbers = [
        area.x,
        area.y,
        area.width,
        area.height,
        area.x + area.width,
        area.y + area.height,
    ];
    if !(MIN_SIZE..=MAX_SIZE).contains(&size) || !numbers.into_iter().all(is_length) {
        return Err(LayoutError::BadNumber);
    }
    if text.is_empty() {
        return Ok(Laid {
            fonts: Vec::new(),
            size,
            lines: Vec::new(),
        });
    }
    let text = text.replace("\r\n", "\n");
    if text.chars().all(is_blank)
        && let Some(c) = text.chars().find(|c| !c.is_whitespace())
    {
        return Err(LayoutError::NoGlyph(c));
    }
    if area.one_line && text.contains('\n') {
        return Err(LayoutError::LineBreak);
    }
    let mut chooser = Chooser {
        fonts,
        m,
        seen: BTreeMap::new(),
    };
    let mut paragraphs = text
        .split('\n')
        .enumerate()
        .map(|(at, text)| Paragraph::new(at, text, &mut chooser))
        .collect::<Result<Vec<Paragraph>, LayoutError>>()?;
    // Ends, since a font may lose something only so often (`Paragraph::blame`).
    let (size, lines) = loop {
        // A letter can look different where a line breaks.
        let lost = match set(&paragraphs, fonts, size, area, m) {
            Ok((size, set)) => {
                let lost = lost_in(&set, &paragraphs, &mut chooser);
                if lost.is_empty() {
                    break (size, set.into_iter().map(|l| l.line).collect::<Vec<_>>());
                }
                lost
            }
            Err(Stop::Error(e)) => return Err(e),
            Err(Stop::Lost(lost)) => vec![lost],
        };
        for lost in &lost {
            paragraphs[lost.paragraph].lose(lost.part.clone(), lost.font)?;
        }
        let blamed: BTreeSet<usize> = lost.iter().map(|lost| lost.font).collect();
        // A font can lose a letter in each paragraph, one after the other.
        for p in &mut paragraphs {
            p.blame(&blamed)?;
            p.choose(&mut chooser)?;
        }
    };
    let mut used = Vec::new();
    for run in lines.iter().flat_map(|l| &l.runs) {
        if !used.contains(&run.font) {
            used.push(run.font);
        }
    }
    Ok(Laid {
        fonts: used,
        size,
        lines,
    })
}

/// After losing something in this many choices, a font comes after the others, and after
/// twice as many the text is refused. A letter that is lost only at the end of a run
/// would else make its neighbour the next one to be lost, through all of the text.
const MAX_LOSSES: usize = 4;

/// Why lines can't be set.
enum Stop {
    Error(LayoutError),
    Lost(Lost),
}

/// A font, by its place in the list, doesn't show this part of a paragraph.
struct Lost {
    paragraph: usize,
    part: Range<usize>,
    font: usize,
}

/// A line, and the place of its text.
struct Placed {
    paragraph: usize,
    start: usize,
    line: Line,
}

/// The parts of the lines that their fonts don't show.
fn lost_in<'a>(
    lines: &[Placed],
    paragraphs: &[Paragraph<'a>],
    chooser: &mut Chooser<'a>,
) -> Vec<Lost> {
    let mut lost = Vec::new();
    for placed in lines {
        let p = &paragraphs[placed.paragraph];
        let text = p.text;
        for run in &placed.line.runs {
            let at = placed.start + run.at;
            let (font, run_text) = (p.fonts[at], &text[at..at + run.text.len()]);
            let missing = chooser.missing(font, run_text, run.direction).iter();
            lost.extend(missing.map(|part| Lost {
                paragraph: placed.paragraph,
                part: at + part.start..at + part.end,
                font,
            }));
        }
    }
    lost
}

impl From<LayoutError> for Stop {
    fn from(e: LayoutError) -> Self {
        Self::Error(e)
    }
}

/// The lines, and the size in which they fit.
fn set(
    paragraphs: &[Paragraph],
    fonts: &[FontId],
    size: f32,
    area: Area,
    m: &dyn Metrics,
) -> Result<(f32, Vec<Placed>), Stop> {
    let mut setter = Setter {
        fonts,
        size,
        area,
        m,
    };
    if area.one_line {
        let line = setter.one_line(&paragraphs[0])?;
        let placed = Placed {
            paragraph: 0,
            start: 0,
            line,
        };
        return Ok((setter.size, vec![placed]));
    }
    let least = setter.least_area(paragraphs);
    loop {
        // Without setting the sizes that are clearly too large.
        let share = setter.size / size;
        if least * share * share <= area.width * area.height
            && let Some(lines) = setter.lines(paragraphs)?
        {
            return Ok((setter.size, lines));
        }
        setter.size = smaller(setter.size).ok_or(LayoutError::TooLong)?;
    }
}

/// The size to try next, or `None` after the smallest.
fn smaller(size: f32) -> Option<f32> {
    (size > MIN_SIZE).then(|| (size - SIZE_STEP).max(MIN_SIZE))
}

/// Characters that are refused whatever a font says: `lay_out` says why.
fn is_refused(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{2028}'..='\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        || matches!(
            c,
            '\u{115f}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}'
        )
}

/// Characters that Unicode has renderers ignore (`Default_Ignorable_Code_Point`),
/// such as joiners, marks for a direction, variation selectors and the soft hyphen.
/// Text may have them although its font doesn't, and nothing is drawn for them.
pub fn needs_no_glyph(c: char) -> bool {
    CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c)
}

/// White space, and what [`needs_no_glyph`]: a blank glyph is right for them.
pub fn is_blank(c: char) -> bool {
    c.is_whitespace() || needs_no_glyph(c)
}

/// An accent, a vowel sign or the like, which belongs to the letter before it.
pub fn is_sign(c: char) -> bool {
    let of = CodePointMapData::<GeneralCategory>::new();
    GeneralCategoryGroup::Mark.contains(of.get(c))
}

/// Asks which parts of a text a font shows. A font is given by its place in `fonts`.
struct Chooser<'a> {
    fonts: &'a [FontId],
    m: &'a dyn Metrics,
    /// What was asked before: the font, whether the text runs from right to left,
    /// and the text.
    seen: BTreeMap<(usize, bool, &'a str), Vec<Range<usize>>>,
}

impl<'a> Chooser<'a> {
    fn missing(&mut self, font: usize, text: &'a str, to: Direction) -> &[Range<usize>] {
        let of = |font: &FontId| self.m.missing(font, text, to);
        self.seen
            .entry((font, to == Direction::RightToLeft, text))
            .or_insert_with(|| of(&self.fonts[font]))
    }
}

fn direction(level: Level) -> Direction {
    if level.is_rtl() {
        Direction::RightToLeft
    } else {
        Direction::LeftToRight
    }
}

/// What a letter with its accents is to the choice of fonts.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A letter or a digit.
    Letter,
    /// A space or a sign.
    Sign,
    Invisible,
}

/// The script at each byte; `None` for signs, accents and others that belong to
/// none of their own.
fn scripts(text: &str) -> Vec<Option<Script>> {
    let of = CodePointMapData::<Script>::new();
    let mut scripts = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        let script = match of.get(c) {
            Script::Common | Script::Inherited | Script::Unknown => None,
            own => Some(own),
        };
        scripts.resize(at + c.len_utf8(), script);
    }
    scripts
}

/// Measures a run, and refuses numbers that nothing can be compared with.
fn measure(
    m: &dyn Metrics,
    font: &FontId,
    size: f32,
    run: &str,
    direction: Direction,
) -> Result<Option<Extent>, LayoutError> {
    let extent = m.measure(font, size, run, direction);
    let finite = extent.is_none_or(|e| {
        [e.advance, e.ink_left, e.ink_right, e.ascent, e.descent]
            .into_iter()
            .all(f32::is_finite)
    });
    if finite {
        Ok(extent)
    } else {
        Err(LayoutError::BadNumber)
    }
}

/// Text without line breaks, and the offsets at which a line of it may end.
struct Paragraph<'a> {
    /// Its place among the paragraphs.
    at: usize,
    text: &'a str,
    /// Before each space, and at the end.
    words: Vec<usize>,
    /// After each letter with its accents.
    letters: Vec<usize>,
    bidi: ParagraphBidiInfo<'a>,
    /// The level at each byte, if all is on one line.
    levels: Vec<Level>,
    scripts: Vec<Option<Script>>,
    /// The font at each byte, by its place in the list of fonts.
    fonts: Vec<usize>,
    /// Where a character starts, and a font that doesn't show it there.
    lost: BTreeSet<(usize, usize)>,
    /// In how many choices each font lost something.
    losses: Vec<usize>,
    /// The fonts in the order in which they are tried.
    order: Vec<usize>,
}

impl<'a> Paragraph<'a> {
    fn new(at: usize, text: &'a str, chooser: &mut Chooser<'a>) -> Result<Self, LayoutError> {
        if let Some(c) = text.chars().find(|c| is_refused(*c)) {
            return Err(LayoutError::NoGlyph(c));
        }
        let mut words = Vec::new();
        let mut letters = Vec::new();
        for (at, letter) in text.grapheme_indices(true) {
            if letter == " " {
                words.push(at);
            }
            // Unicode counts some vowel signs, as those of Burmese, as letters of their
            // own.
            if letter.starts_with(is_sign) && !text[..at].ends_with(char::is_whitespace) {
                letters.pop();
            }
            letters.push(at + letter.len());
        }
        words.push(text.len());
        let bidi = ParagraphBidiInfo::new(text, None);
        let mut paragraph = Self {
            at,
            text,
            words,
            letters,
            levels: bidi.reordered_levels(0..text.len()),
            bidi,
            scripts: scripts(text),
            fonts: vec![0; text.len()],
            lost: BTreeSet::new(),
            losses: vec![0; chooser.fonts.len()],
            order: (0..chooser.fonts.len()).collect(),
        };
        paragraph.choose(chooser)?;
        Ok(paragraph)
    }

    /// Notes that a font doesn't show a part. An error if that was known, since the
    /// choice would then stay the same for ever.
    fn lose(&mut self, part: Range<usize>, font: usize) -> Result<(), LayoutError> {
        let known = self.lost.len();
        let starts = self.text[part.clone()].char_indices();
        self.lost
            .extend(starts.map(|(i, _)| (part.start + i, font)));
        if self.lost.len() > known {
            Ok(())
        } else {
            Err(LayoutError::NoGlyph(self.char(part.start)))
        }
    }

    /// Counts a choice in which these fonts lost something. One that does so again and
    /// again is then used only for what no other font shows; a font that loses nothing
    /// keeps its place, so what it can draw isn't refused.
    fn blame(&mut self, fonts: &BTreeSet<usize>) -> Result<(), LayoutError> {
        for font in fonts {
            self.losses[*font] += 1;
            if self.losses[*font] >= 2 * MAX_LOSSES {
                let first = self.lost.iter().find(|(_, f)| f == font);
                let at = first.map_or(0, |(at, _)| *at);
                return Err(LayoutError::NoGlyph(self.char(at)));
            }
        }
        let losses = &self.losses;
        self.order
            .sort_by_key(|font| (losses[*font] >= MAX_LOSSES, *font));
        Ok(())
    }

    /// Chooses the fonts, and does so again without those that turn out to lose a
    /// character in its run.
    fn choose(&mut self, chooser: &mut Chooser<'a>) -> Result<(), LayoutError> {
        loop {
            self.choose_once(chooser)?;
            let mut lost = Vec::new();
            for run in self.pieces(0..self.text.len(), &self.levels) {
                let font = self.fonts[run.start];
                let missing = chooser.missing(
                    font,
                    &self.text[run.clone()],
                    direction(self.levels[run.start]),
                );
                let parts = missing.iter();
                lost.extend(parts.map(|m| (run.start + m.start..run.start + m.end, font)));
            }
            if lost.is_empty() {
                return Ok(());
            }
            let blamed = lost.iter().map(|(_, font)| *font).collect();
            for (part, font) in lost {
                self.lose(part, font)?;
            }
            self.blame(&blamed)?;
        }
    }

    fn choose_once(&mut self, chooser: &mut Chooser<'a>) -> Result<(), LayoutError> {
        // The font of the last letter, and where that ends.
        let mut anchor: Option<(usize, usize)> = None;
        let mut next = 0;
        while next < self.letters.len() {
            let (first, letter) = (next, self.letter(next));
            next += 1;
            match self.kind(&letter) {
                Kind::Sign => self.choose_letter(chooser, letter)?,
                Kind::Invisible => {
                    if chooser.fonts.is_empty() {
                        return Err(LayoutError::NoGlyph(self.char(letter.start)));
                    }
                    let before = letter.start.checked_sub(1).map_or(0, |at| self.fonts[at]);
                    self.fonts[letter].fill(before);
                }
                Kind::Letter => {
                    let mut word = letter;
                    let mut script = self.scripts[word.start];
                    while next < self.letters.len() {
                        let letter = self.letter(next);
                        let own = self.scripts[letter.start];
                        if self.kind(&letter) == Kind::Sign
                            || self.levels[letter.start] != self.levels[word.start]
                            || own.is_some() && script.is_some() && own != script
                        {
                            break;
                        }
                        script = script.or(own);
                        word.end = letter.end;
                        next += 1;
                    }
                    self.choose_word(chooser, word.clone(), first..next)?;
                    let font = self.fonts[word.start];
                    if let Some((same, from)) = anchor
                        && same == font
                    {
                        for (i, sign) in self.text[from..word.start].grapheme_indices(true) {
                            let sign = from + i..from + i + sign.len();
                            if self.shows(chooser, font, &sign) {
                                self.fonts[sign].fill(font);
                            }
                        }
                    }
                    anchor = Some((self.fonts[word.end - 1], word.end));
                }
            }
        }
        Ok(())
    }

    /// A word's fonts: the first that shows all of it, or else each letter's.
    /// `letters` are those of the word.
    fn choose_word(
        &mut self,
        chooser: &mut Chooser<'a>,
        word: Range<usize>,
        letters: Range<usize>,
    ) -> Result<(), LayoutError> {
        let mut all = self.order.iter().copied();
        if let Some(font) = all.find(|f| self.shows(chooser, *f, &word)) {
            self.fonts[word].fill(font);
            return Ok(());
        }
        let (text, to) = (&self.text[word.clone()], direction(self.levels[word.start]));
        let of = |font: &usize| (*font, chooser.missing(*font, text, to).to_vec());
        let missing: Vec<(usize, Vec<Range<usize>>)> = self.order.iter().map(of).collect();
        for letter in letters {
            let letter = self.letter(letter);
            let within = letter.start - word.start..letter.end - word.start;
            let shows = |(font, missing): &&(usize, Vec<Range<usize>>)| {
                let apart = |m: &Range<usize>| m.end <= within.start || within.end <= m.start;
                !self.has_lost(*font, &letter) && missing.iter().all(apart)
            };
            match missing.iter().find(shows) {
                Some((font, _)) => self.fonts[letter].fill(*font),
                None => self.choose_letter(chooser, letter)?,
            }
        }
        Ok(())
    }

    /// The first font that shows a letter with its accents, or else each of its
    /// characters.
    fn choose_letter(
        &mut self,
        chooser: &mut Chooser<'a>,
        letter: Range<usize>,
    ) -> Result<(), LayoutError> {
        let mut all = self.order.iter().copied();
        if let Some(font) = all.find(|f| self.shows(chooser, *f, &letter)) {
            self.fonts[letter].fill(font);
            return Ok(());
        }
        for (i, c) in self.text[letter.clone()].char_indices() {
            let part = letter.start + i..letter.start + i + c.len_utf8();
            let mut all = self.order.iter().copied();
            let font = all.find(|f| self.shows(chooser, *f, &part));
            self.fonts[part].fill(font.ok_or(LayoutError::NoGlyph(c))?);
        }
        Ok(())
    }

    /// Whether a font shows all of a part that is drawn on its own.
    fn shows(&self, chooser: &mut Chooser<'a>, font: usize, part: &Range<usize>) -> bool {
        let (text, to) = (&self.text[part.clone()], direction(self.levels[part.start]));
        !self.has_lost(font, part) && chooser.missing(font, text, to).is_empty()
    }

    fn has_lost(&self, font: usize, part: &Range<usize>) -> bool {
        let mut lost = self.lost.range((part.start, 0)..(part.end, 0));
        lost.any(|(_, f)| *f == font)
    }

    /// Where a letter with its accents stands.
    fn letter(&self, i: usize) -> Range<usize> {
        i.checked_sub(1).map_or(0, |i| self.letters[i])..self.letters[i]
    }

    fn kind(&self, letter: &Range<usize>) -> Kind {
        if self.text[letter.clone()].chars().all(needs_no_glyph) {
            return Kind::Invisible;
        }
        match self.bidi.original_classes[letter.start] {
            BidiClass::L | BidiClass::R | BidiClass::AL | BidiClass::EN | BidiClass::AN => {
                Kind::Letter
            }
            _ => Kind::Sign,
        }
    }

    fn char(&self, at: usize) -> char {
        self.text[at..].chars().next().unwrap_or(' ')
    }

    /// The parts of a line that have one font, level and script, in the order of
    /// the text.
    fn pieces(&self, line: Range<usize>, levels: &[Level]) -> Vec<Range<usize>> {
        let mut pieces: Vec<Range<usize>> = Vec::new();
        // The piece's script, once one of its characters has one.
        let mut script = None;
        for at in line {
            let own = self.scripts[at];
            match pieces.last_mut() {
                Some(last)
                    if self.fonts[last.start] == self.fonts[at]
                        && levels[last.start] == levels[at]
                        && (own.is_none() || script.is_none() || own == script) =>
                {
                    last.end = at + 1;
                    script = script.or(own);
                }
                _ => {
                    pieces.push(at..at + 1);
                    script = own;
                }
            }
        }
        pieces
    }

    /// The runs of a line, from left to right. `fonts` is the list they come from.
    fn runs(&self, line: Range<usize>, fonts: &[FontId]) -> Vec<Run> {
        // The spaces at the line's end get the paragraph's level (rule L1).
        let levels = self.bidi.reordered_levels(line.clone());
        let pieces = self.pieces(line.clone(), &levels);
        let of_pieces: Vec<Level> = pieces.iter().map(|p| levels[p.start]).collect();
        // Rule L2.
        ParagraphBidiInfo::reorder_visual(&of_pieces)
            .into_iter()
            .map(|i| {
                let piece = pieces[i].clone();
                Run {
                    font: fonts[self.fonts[piece.start]],
                    direction: direction(of_pieces[i]),
                    at: piece.start - line.start,
                    text: self.text[piece].to_owned(),
                }
            })
            .collect()
    }
}

/// A line, measured.
struct Set {
    width: f32,
    /// From the area's left edge to the pen's start.
    indent: f32,
    ascent: f32,
    descent: f32,
    runs: Vec<Run>,
}

/// Sets lines in one size.
struct Setter<'a> {
    fonts: &'a [FontId],
    size: f32,
    area: Area,
    m: &'a dyn Metrics,
}

impl Setter<'_> {
    /// The text as one line, in the largest size in which it is no wider than
    /// the area.
    fn one_line(&mut self, p: &Paragraph) -> Result<Line, Stop> {
        let set = loop {
            let set = self.measured(p, 0..p.text.len())?;
            if set.width <= self.area.width {
                break set;
            }
            // Without measuring the sizes that are clearly too large. The margin
            // is for rounding.
            let per_size = set.width / self.size;
            loop {
                self.size = smaller(self.size).ok_or(LayoutError::TooLong)?;
                if self.size <= MIN_SIZE || per_size * self.size <= self.area.width * 1.001 {
                    break;
                }
            }
        };
        if set.ascent + set.descent > self.area.height {
            return Err(LayoutError::TooLong.into());
        }
        Ok(self.line(set, 0.0))
    }

    /// Half of the area that the letters cover, or 0 if that isn't known. The text
    /// can't be set in less: what breaks change in the letters' widths is far
    /// from the other half.
    fn least_area(&self, paragraphs: &[Paragraph]) -> f32 {
        let blank = |font: &FontId, run| {
            let extent = self
                .m
                .measure(font, self.size, run, Direction::LeftToRight)?;
            Some((extent.advance, extent.ascent + extent.descent))
        };
        let least = |p: &Paragraph| {
            let set = self.measured(p, 0..p.text.len()).ok()?;
            let (mut width, mut height) = (set.width, f32::INFINITY);
            for run in &set.runs {
                let spaces = run.text.matches(' ').count();
                if spaces > 0 {
                    width -= spaces as f32 * blank(&run.font, " ")?.0;
                }
                height = height.min(blank(&run.font, "")?.1);
            }
            let area = width.max(0.0) * height / 2.0;
            area.is_finite().then_some(area)
        };
        paragraphs.iter().filter_map(least).sum()
    }

    /// The line, `used` below the top of the area.
    fn line(&self, set: Set, used: f32) -> Line {
        Line {
            x: self.area.x + set.indent,
            baseline: self.area.y + used + set.ascent,
            runs: set.runs,
        }
    }

    /// All lines, or `None` if they don't fit.
    fn lines(&self, paragraphs: &[Paragraph]) -> Result<Option<Vec<Placed>>, Stop> {
        let mut lines = Vec::new();
        let mut used = 0.0;
        for p in paragraphs {
            let mut start = 0;
            loop {
                let Some((end, set)) = self.next_line(p, start)? else {
                    return Ok(None);
                };
                let top = used;
                used += set.ascent + set.descent;
                if used > self.area.height {
                    return Ok(None);
                }
                lines.push(Placed {
                    paragraph: p.at,
                    start,
                    line: self.line(set, top),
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
    ///
    /// The letters come first. They bound the words to try, so that the rest of
    /// a long text isn't measured for every line. A word that ends a few letters
    /// further on is tried too ([`LETTERS_BEYOND`]).
    fn next_line(&self, p: &Paragraph, start: usize) -> Result<Option<(usize, Set)>, Stop> {
        let letters = &p.letters[p.letters.partition_point(|end| *end <= start)..];
        let within = self.longest(p, start, letters)?;
        let limit = within.as_ref().map_or(start, |(end, _)| *end);
        let first = p.words.partition_point(|end| *end < start);
        let next = letters.partition_point(|end| *end <= limit);
        let beyond = letters[next..].iter().take(LETTERS_BEYOND).next_back();
        let reach = *beyond.unwrap_or(&limit);
        let last = p.words.partition_point(|end| *end <= reach);
        for &end in p.words[first..last].iter().rev() {
            // Its last letter may reach further than the one that follows it.
            if let Some(set) = self.set(p, start..end)? {
                return Ok(Some((end, set)));
            }
        }
        Ok(within)
    }

    /// The last of `ends` up to which a line from `start` fits. Doubles the
    /// distance until one doesn't fit and then halves it, so that a long text
    /// isn't measured once per letter.
    fn longest(
        &self,
        p: &Paragraph,
        start: usize,
        ends: &[usize],
    ) -> Result<Option<(usize, Set)>, Stop> {
        let mut found = None;
        // Those before `low` fit; `high` is the first known not to.
        let (mut low, mut high) = (0, ends.len());
        let mut step = 1;
        while low < high {
            let at = (low + step - 1).min(low + (high - low) / 2);
            match self.set(p, start..ends[at])? {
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

    /// A part of the text as one line, or `None` if it is wider than the area.
    fn set(&self, p: &Paragraph, part: Range<usize>) -> Result<Option<Set>, Stop> {
        let set = self.measured(p, part)?;
        Ok((set.width <= self.area.width).then_some(set))
    }

    /// Why a run of the line from `start` has no measure.
    fn lost(&self, p: &Paragraph, start: usize, run: &Run) -> Stop {
        let missing = self.m.missing(&run.font, &run.text, run.direction);
        let at = start + run.at;
        match missing.first() {
            Some(part) => Stop::Lost(Lost {
                paragraph: p.at,
                part: at + part.start..at + part.end,
                font: p.fonts[at],
            }),
            None => LayoutError::NotDrawable.into(),
        }
    }

    fn measured(&self, p: &Paragraph, part: Range<usize>) -> Result<Set, Stop> {
        let start = part.start;
        let runs = p.runs(part, self.fonts);
        let (mut pen, mut left, mut right) = (0.0_f32, 0.0_f32, 0.0_f32);
        let (mut ascent, mut descent) = (0.0_f32, 0.0_f32);
        for run in &runs {
            let extent = measure(self.m, &run.font, self.size, &run.text, run.direction)?;
            let Some(extent) = extent else {
                return Err(self.lost(p, start, run));
            };
            left = left.min(pen + extent.ink_left);
            right = right.max(pen + extent.ink_right);
            pen += extent.advance;
            ascent = ascent.max(extent.ascent);
            descent = descent.max(extent.descent);
        }
        if runs.is_empty() {
            // An empty line is as high as one of the first font.
            ascent = self.size;
            for font in self.fonts {
                let blank = measure(self.m, font, self.size, " ", Direction::LeftToRight)?;
                if let Some(blank) = blank {
                    (ascent, descent) = (blank.ascent, blank.descent);
                    break;
                }
            }
        }
        Ok(Set {
            width: pen.max(right - left),
            indent: -left,
            ascent,
            descent,
            runs,
        })
    }
}
