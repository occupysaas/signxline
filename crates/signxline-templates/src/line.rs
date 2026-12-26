use crate::*;
use signxline_core::{
    layout::{Direction, FontId, Metrics},
    tabs::{TabType, default_size},
};
use signxline_fonts::Fonts;
use unicode_bidi::{BidiInfo, Level, ParagraphBidiInfo};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("Spot {0} is too wide.")]
    SpotTooWide(String),
    #[error("Missing {0} at paragraph byte {1}.")]
    Missing(char, usize),
    #[error("Invalid document or content does not fit.")]
    Invalid,
    #[error("More than 500 pages.")]
    Pages,
    #[error("PDF creation failed: {0}")]
    Pdf(String),
}
use RenderError::Invalid;
#[cfg(test)]
thread_local! {static CALLS:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}

#[derive(Clone, Copy)]
pub(crate) struct Style {
    pub size: f32,
    pub family: &'static str,
    pub bold: bool,
    pub align: Option<Align>,
}
pub(crate) struct Line {
    pub height: f32,
    pub baseline: f32,
    pub pieces: Vec<Piece>,
}
pub(crate) struct Piece {
    pub x: f32,
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub text: String,
    pub dir: Direction,
    pub font: Option<FontId>,
    pub underline: bool,
    pub size: f32,
    pub spot: Option<Spot>,
    level: Level,
    pub left: f32,
}
impl SpotKind {
    pub(crate) fn tab(self) -> TabType {
        match self {
            Self::Sign => TabType::SignHere,
            Self::Initial => TabType::InitialHere,
            Self::Date => TabType::DateSigned,
            Self::Name => TabType::FullName,
            Self::Email => TabType::EmailAddress,
            Self::Text => TabType::Text,
            Self::Checkbox => TabType::Checkbox,
            Self::Company => TabType::Company,
            Self::Title => TabType::Title,
        }
    }
}
fn measure(fonts: &Fonts, p: &mut Piece, text: &str) -> bool {
    #[cfg(test)]
    CALLS.set(CALLS.get() + 1);
    let Some(id) = p.font else { return false };
    let Some(e) = fonts.measure(&id, p.size, text, p.dir) else {
        return false;
    };
    if !fonts.missing(&id, text, p.dir).is_empty() {
        return false;
    }
    p.left = (-e.ink_left).max(0.);
    p.width = e.advance.max(e.ink_right) + p.left;
    p.ascent = e.ascent;
    p.descent = e.descent.max(if p.underline { 2.5 } else { 0. });
    true
}

pub(crate) fn lines(
    input: &[FilledInline],
    width: f32,
    s: &Style,
    fonts: &Fonts,
) -> Result<Vec<Line>, RenderError> {
    let mut text = String::new();
    let mut spans: Vec<(usize, &FilledInline)> = vec![];
    for inline in input {
        match inline {
            FilledInline::Text { text: t, marks } => {
                if marks.len() > 3 || !parse::safe(t, false) {
                    return Err(Invalid);
                }
                text.push_str(t);
                if let Some((end, FilledInline::Text { marks: old, .. })) = spans.last_mut()
                    && old == marks
                {
                    *end = text.len();
                    continue;
                }
            }
            FilledInline::HardBreak => text.push('\u{2028}'),
            FilledInline::Spot { .. } => text.push('\u{fffc}'),
        }
        spans.push((text.len(), inline));
    }
    let bidi = ParagraphBidiInfo::new(&text, None);
    let seg = icu_segmenter::LineSegmenter::new_auto(Default::default());
    let mut breaks = seg.segment_str(&text).peekable();
    let mut span = 0;
    let mut result = vec![];
    let mut pending = vec![];
    let mut used = 0.;
    let mut last = 0;
    let mut spots = 0usize;
    let mut hard = false;
    let mut at = 0;
    let mut cache = std::collections::HashMap::new();
    for end in icu_segmenter::GraphemeClusterSegmenter::new()
        .segment_str(&text)
        .skip(1)
    {
        let i = at;
        let g = &text[i..end];
        at = end;
        while spans[span].0 <= i {
            span += 1
        }
        // Missing-glyph checks try subsets of the marks in one cluster.
        // Never pass an unbounded combining sequence to that search.
        if g.chars().count() > 64 {
            return Err(Invalid);
        }

        while breaks.peek().is_some_and(|b| *b < end) {
            breaks.next();
        }
        let allowed = breaks.peek() == Some(&end);
        hard = g == "\u{2028}";
        if result.len() > 50000 {
            return Err(RenderError::Pages);
        }
        if hard {
            result.push(finish(
                std::mem::take(&mut pending),
                width,
                s,
                bidi.paragraph_level,
                fonts,
            )?);
            last = 0;
            spots = 0;
            used = 0.;
            continue;
        }
        let level = bidi.levels[i];
        let dir = if level.is_rtl() {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        };
        let mut p = Piece {
            x: 0.,
            width: 0.,
            ascent: 0.,
            descent: 0.,
            text: String::new(),
            dir,
            font: None,
            underline: false,
            size: s.size,
            spot: None,
            level,
            left: 0.,
        };
        match spans[span].1 {
            FilledInline::Spot { attrs: a } => {
                if spans[span].0 != end
                    || a.width.is_some_and(|w| {
                        !(24..=400).contains(&w)
                            || matches!(a.kind, SpotKind::Sign | SpotKind::Checkbox)
                    })
                {
                    return Err(Invalid);
                }
                let (w, h) = default_size(a.kind.tab(), None, None, (a.width.map(u32::from), None))
                    .ok_or(Invalid)?;
                p.width = w as f32;
                p.ascent = h as f32;
                p.descent = 2.5;
                p.spot = Some(a.clone());
                if p.width > width {
                    return Err(RenderError::SpotTooWide(a.id.clone()));
                }
            }
            FilledInline::Text { marks, .. } => {
                if spans[span].0 < end {
                    return Err(Invalid);
                }
                p.underline = marks.contains(&Mark::Underline);
                let bold = s.bold || marks.contains(&Mark::Bold);
                let italic = marks.contains(&Mark::Italic);
                let key = (g, bold, italic, p.underline, level.is_rtl());
                if let Some(&metrics) = cache.get(&key) {
                    (p.font, p.left, p.width, p.ascent, p.descent) = metrics;
                } else {
                    let id = fonts.styled(s.family, bold, italic).into_iter().find(|id| {
                        p.font = Some(*id);
                        measure(fonts, &mut p, g)
                    });
                    if id.is_none() {
                        return Err(RenderError::Missing(g.chars().next().ok_or(Invalid)?, i));
                    }
                    if cache.len() < 512 {
                        cache.insert(key, (p.font, p.left, p.width, p.ascent, p.descent));
                    }
                }
                p.text = g.into();
            }
            _ => return Err(Invalid),
        }
        if p.width > width {
            return Err(Invalid);
        }
        // Visual order can put a fractional pen position before each spot.
        // Adjacent spots on a line with no text already have integer edges.
        while !pending.is_empty() && {
            let count = spots + usize::from(p.spot.is_some());
            let reserve = if count == pending.len() + 1 {
                0.
            } else {
                count as f32
            };
            used + p.width + reserve > width
        } {
            let tail = if last > 0 {
                pending.split_off(last)
            } else {
                vec![]
            };
            result.push(finish(
                std::mem::replace(&mut pending, tail),
                width,
                s,
                bidi.paragraph_level,
                fonts,
            )?);
            spots = pending.iter().filter(|p| p.spot.is_some()).count();
            used = pending.iter().map(|p| p.width).sum();
            last = 0;
        }
        spots += usize::from(p.spot.is_some());
        used += p.width;
        pending.push(p);
        if allowed {
            last = pending.len()
        }
    }
    if hard || !pending.is_empty() || result.is_empty() {
        result.push(finish(pending, width, s, bidi.paragraph_level, fonts)?)
    }
    Ok(result)
}

// Shape adjacent letters together after choosing line ends. Keep logical order
// for tagging and assign positions in visual order, without copying the
// paragraph's bidi levels for each line.
fn finish(
    mut parts: Vec<Piece>,
    width: f32,
    s: &Style,
    base: Level,
    fonts: &Fonts,
) -> Result<Line, RenderError> {
    for p in parts
        .iter_mut()
        .rev()
        .take_while(|p| p.spot.is_none() && p.text.trim().is_empty())
    {
        p.level = base
    }
    let mut pieces = Vec::new();
    let mut it = parts.into_iter().peekable();
    while let Some(mut p) = it.next() {
        if p.font.is_some() {
            let mut text = std::mem::take(&mut p.text);
            while let Some(q) = it.next_if(|q| {
                text.len() + q.text.len() <= 1024
                    && q.font == p.font
                    && q.level == p.level
                    && q.underline == p.underline
            }) {
                text.push_str(&q.text)
            }
            if !measure(fonts, &mut p, &text) {
                return Err(Invalid);
            }
            p.text = text;
        }
        pieces.push(p)
    }
    let levels: Vec<_> = pieces.iter().map(|p| p.level).collect();
    let order = BidiInfo::reorder_visual(&levels);
    let mut x = 0f32;
    let mut baseline = s.size;
    let mut below = 0.35 * s.size;
    let mut snap = false;
    for i in order {
        let p = &mut pieces[i];
        if p.spot.is_some() {
            x = x.ceil();
            snap = true
        }
        p.x = x + p.left;
        x += p.width;
        baseline = baseline.max(p.ascent);
        below = below.max(p.descent);
    }
    if x > width + 0.001 {
        return Err(Invalid);
    }
    let mut shift = match s.align.unwrap_or(if base.is_rtl() {
        Align::Right
    } else {
        Align::Left
    }) {
        Align::Left => 0.,
        Align::Center => (width - x) / 2.,
        Align::Right => width - x,
    };
    if snap {
        shift = shift.max(0.).floor();
        baseline = baseline.ceil()
    }
    for p in &mut pieces {
        p.x += shift
    }
    Ok(Line {
        height: baseline + below,
        baseline,
        pieces,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapping() {
        let fonts = Fonts::load(Some(std::path::Path::new(
            "../signxline-fonts/tests/fixtures",
        )))
        .unwrap();
        let style = Style {
            size: 11.,
            family: "serif",
            bold: false,
            align: None,
        };
        let wrap = |s: &str, w| {
            lines(
                &[FilledInline::Text {
                    text: s.into(),
                    marks: vec![],
                }],
                w,
                &style,
                &fonts,
            )
        };
        for (s, w, first) in [
            ("one two", 23., "one "),
            ("one-two", 23., "one-"),
            ("a two.", 24., "a "),
            ("李小龙", 23., "李小"),
            ("ééé", 7., "é"),
        ] {
            let l = wrap(s, w).unwrap();
            assert_eq!(l[0].pieces[0].text, first);
        }
        for s in ["O’Neil علي André", "علي André علي"] {
            let l = wrap(s, 200.).unwrap();
            assert!(l[0].pieces.iter().any(|p| p.dir == Direction::RightToLeft));
            assert_eq!(l[0].pieces[0].x > 80., s.starts_with('ع'));
        }
        assert!(matches!(
            wrap("🦀", 40.),
            Err(RenderError::Missing('🦀', 0))
        ));
        let spot = FilledInline::Spot {
            attrs: Spot {
                id: "ink".into(),
                role: "a".into(),
                kind: SpotKind::Sign,
                label: None,
                width: None,
                required: None,
            },
        };
        assert!(
            matches!(lines(std::slice::from_ref(&spot),139.,&style,&fonts),Err(RenderError::SpotTooWide(id)) if id=="ink")
        );
        assert_eq!(
            lines(&[spot], 140., &style, &fonts).unwrap()[0].baseline,
            40.
        );
        let marked = lines(
            &[
                FilledInline::Text {
                    text: "pre".into(),
                    marks: vec![],
                },
                FilledInline::Text {
                    text: "fix".into(),
                    marks: vec![Mark::Italic, Mark::Underline],
                },
            ],
            120.,
            &style,
            &fonts,
        )
        .unwrap();
        assert_eq!(marked[0].pieces.len(), 2);
        assert!(marked[0].pieces[1].underline);
        assert_ne!(marked[0].pieces[0].font, marked[0].pieces[1].font);
        let count = |n| {
            CALLS.set(0);
            let l = wrap(&"abc ".repeat(n), 65.).unwrap();
            for line in l {
                for p in line.pieces {
                    assert!(p.x + p.width <= 65.001)
                }
            }
            CALLS.get()
        };
        assert!(count(200) <= 2 * count(100) + 4);
    }
}
