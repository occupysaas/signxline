//! Anchor placement (Plan 1.4b spec §6): the queries an envelope's anchor
//! sources ask, the checks of §6.5, and the positions their matches give.
//!
//! Pure functions of their arguments. No anchor string leaves its place:
//! the types that hold one show its length only, and an error names a
//! document, never a text.

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use super::{Alignment, AnchorSpec, Len, MAX_TABS_PER_ENVELOPE, Placement, Tab, TabType, Units};
use crate::geometry::{PageBox, Rect, on_page, round_px};
use crate::ids::TabId;

/// The longest `anchorString`, in characters after trimming (spec §6.5).
pub const MAX_ANCHOR_CHARS: usize = 200;

/// The most distinct queries of one envelope (spec §6.5).
pub const MAX_QUERIES: usize = 100;

/// The most tabs one anchor source places, across all documents (spec
/// §6.5).
pub const MAX_MATCHES_PER_SOURCE: usize = 1000;

/// Why an anchor was refused or could not be placed. Names a document,
/// never a text.
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum AnchorError {
    /// The `anchorString` is empty after trimming, or too long.
    #[error("the anchor string is empty or longer than 200 characters")]
    Text,
    /// More than [`MAX_QUERIES`] distinct queries.
    #[error("more than 100 distinct anchor queries")]
    TooManyQueries,
    /// A placed tab's top-left corner is off its page.
    #[error("an anchor tab falls off a page of document {document_id}")]
    OffPage { document_id: u32 },
    /// One source would place more than [`MAX_MATCHES_PER_SOURCE`] tabs.
    #[error("an anchor matches too often in document {document_id}")]
    TooManyMatches { document_id: u32 },
    /// A query has no match, and its source does not ignore that.
    /// `first_document` is 0 when no document was searched.
    #[error("an anchor string was not found, first document {first_document}")]
    NotFound { first_document: u32 },
    /// The envelope would hold more than [`MAX_TABS_PER_ENVELOPE`] tabs.
    #[error("too many tabs with the anchors of document {document_id}")]
    TooManyTabs { document_id: u32 },
    /// The matches given for a document do not answer the queries one by
    /// one: a fault of the caller, not of the request.
    #[error("the anchor matches of document {document_id} do not fit the queries")]
    Mismatch { document_id: u32 },
}

/// The points in one unit of an anchor offset (spec §6.3).
pub fn points_per_unit(u: Units) -> f64 {
    match u {
        Units::Pixels | Units::Points => 1.0,
        Units::Inches => 72.0,
        Units::Mms => 72.0 / 25.4,
        Units::Cms => 720.0 / 25.4,
    }
}

/// The check of spec §6.5 on an `anchorString`: trimmed, not empty and at
/// most [`MAX_ANCHOR_CHARS`] characters. Gives the trimmed text.
pub fn check_anchor_text(s: &str) -> Result<String, AnchorError> {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > MAX_ANCHOR_CHARS {
        return Err(AnchorError::Text);
    }
    Ok(t.to_owned())
}

/// A query: the anchor string with its three matching flags (spec §6.2).
/// Sources with the same query share its matches.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct AnchorQueryKey {
    /// The trimmed anchor string, compared exactly, without case folding.
    pub text: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub allow_white_space: bool,
}

impl AnchorQueryKey {
    /// The query of an anchor: its text trimmed (spec §6.5), its flags.
    pub fn of(spec: &AnchorSpec) -> Self {
        Self {
            text: spec.text.trim().to_owned(),
            case_sensitive: spec.case_sensitive,
            whole_word: spec.whole_word,
            allow_white_space: spec.allow_white_space,
        }
    }
}

impl fmt::Debug for AnchorQueryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnchorQueryKey")
            .field("text", &Len(&self.text))
            .field("case_sensitive", &self.case_sensitive)
            .field("whole_word", &self.whole_word)
            .field("allow_white_space", &self.allow_white_space)
            .finish()
    }
}

/// The distinct queries of these anchors, in first-seen order; more than
/// [`MAX_QUERIES`] is refused.
pub fn queries(sources: &[&AnchorSpec]) -> Result<Vec<AnchorQueryKey>, AnchorError> {
    query_index(sources).map(|(keys, _)| keys)
}

/// The distinct queries, and for each anchor the index of its query.
fn query_index(sources: &[&AnchorSpec]) -> Result<(Vec<AnchorQueryKey>, Vec<usize>), AnchorError> {
    let mut seen: HashMap<AnchorQueryKey, usize> = HashMap::new();
    let mut keys = Vec::new();
    let mut of = Vec::with_capacity(sources.len());
    for spec in sources {
        let key = AnchorQueryKey::of(spec);
        let i = match seen.get(&key) {
            Some(i) => *i,
            None => {
                if keys.len() == MAX_QUERIES {
                    return Err(AnchorError::TooManyQueries);
                }
                seen.insert(key.clone(), keys.len());
                keys.push(key);
                keys.len() - 1
            }
        };
        of.push(i);
    }
    Ok((keys, of))
}

/// An anchor source: the `tabId` its first match keeps, and its anchor
/// (spec §6.6).
#[derive(Clone, Copy)]
pub struct AnchorSource<'a> {
    pub tab_id: TabId,
    pub spec: &'a AnchorSpec,
}

impl fmt::Debug for AnchorSource<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnchorSource")
            .field("tab_id", &self.tab_id)
            .field("spec", self.spec)
            .finish()
    }
}

/// The anchor sources of these tabs, in order. A radio group's own
/// placement is a copy of its first radio's and is never placed: its
/// sources are its anchored radios, each with the radio's `tabId`.
pub fn anchor_sources(tabs: &[Tab]) -> Vec<AnchorSource<'_>> {
    let mut out = Vec::new();
    for tab in tabs {
        if tab.tab_type == TabType::RadioGroup {
            for radio in &tab.props.radios {
                if let Placement::Anchor(spec) = &radio.placement {
                    out.push(AnchorSource {
                        tab_id: radio.tab_id,
                        spec,
                    });
                }
            }
        } else if let Placement::Anchor(spec) = &tab.placement {
            out.push(AnchorSource {
                tab_id: tab.tab_id,
                spec,
            });
        }
    }
    out
}

/// One match of a query: its page and the boxes of its first and last
/// glyph, in points of the displayed frame (1.4 design §6.4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchBoxes {
    pub page: u32,
    pub first: Rect,
    pub last: Rect,
}

/// Where a match places a tab, in whole pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedPosition {
    pub document_id: u32,
    pub page: u32,
    pub x: i64,
    pub y: i64,
}

/// The positions these matches of one document give (spec §6.3): x from
/// the anchor's left edge, or its right edge for `right`, y from its top,
/// each plus its offset in points, rounded once. A corner off its page, or
/// a page not in `pages`, is refused.
pub fn place(
    spec: &AnchorSpec,
    document_id: u32,
    matches: &[MatchBoxes],
    pages: &[PageBox],
) -> Result<Vec<PlacedPosition>, AnchorError> {
    let per_unit = points_per_unit(spec.units);
    let mut out = Vec::with_capacity(matches.len());
    for m in matches {
        let page = pages
            .iter()
            .find(|p| p.number == m.page)
            .ok_or(AnchorError::OffPage { document_id })?;
        let left = match spec.alignment {
            Alignment::Left => m.first.x,
            Alignment::Right => m.last.x + m.last.width,
        };
        let x = round_px(left + spec.x_offset * per_unit);
        let y = round_px(m.first.y + spec.y_offset * per_unit);
        if !on_page(x, y, page) {
            return Err(AnchorError::OffPage { document_id });
        }
        out.push(PlacedPosition {
            document_id,
            page: m.page,
            x,
            y,
        });
    }
    Ok(out)
}

/// One tab placed from a source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedAnchor {
    /// The source's `tabId`.
    pub source: TabId,
    /// The source's `tabId` for its first match, a new one for each other.
    pub tab_id: TabId,
    pub position: PlacedPosition,
}

/// What a preparation's anchors give: the placed tabs, in document order
/// and then in source order, and the sources not found that ignore it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    pub placed: Vec<PlacedAnchor>,
    pub absent: Vec<TabId>,
}

/// The sources that ignore a missing anchor and match in none of the
/// documents they search: those [`resolve`] gives as `absent`. The shapes
/// are those of [`resolve`].
pub fn absent(
    sources: &[AnchorSource<'_>],
    per_document: &[(u32, Vec<Vec<MatchBoxes>>)],
) -> Result<BTreeSet<TabId>, AnchorError> {
    let specs: Vec<&AnchorSpec> = sources.iter().map(|s| s.spec).collect();
    let (_, query_of) = query_index(&specs)?;
    let found = |source: &AnchorSource<'_>, q: usize| {
        per_document.iter().any(|(document_id, per_query)| {
            source.spec.only_document.is_none_or(|d| d == *document_id)
                && per_query.get(q).is_some_and(|m| !m.is_empty())
        })
    };
    Ok(sources
        .iter()
        .zip(query_of)
        .filter(|(s, q)| s.spec.ignore_if_not_present && !found(s, *q))
        .map(|(s, _)| s.tab_id)
        .collect())
}

/// Places every source (spec §6.2 to §6.5). `per_document` holds, for each
/// document in order, one list of matches for every query of [`queries`]
/// over the sources' anchors, in that order, also for a query that a
/// source's `only_document` excludes there; any other shape is
/// `Mismatch`. A source with `only_document` uses that document's matches
/// only: `resolve` drops the others itself. `pages` holds the documents'
/// page boxes. `others` is the count of the envelope's tabs other than
/// these sources (a pending source's own stored row is not counted). The
/// first error stops it.
pub fn resolve(
    sources: &[AnchorSource<'_>],
    per_document: &[(u32, Vec<Vec<MatchBoxes>>)],
    pages: &[(u32, Vec<PageBox>)],
    others: usize,
) -> Result<Resolved, AnchorError> {
    let specs: Vec<&AnchorSpec> = sources.iter().map(|s| s.spec).collect();
    let (keys, query_of) = query_index(&specs)?;
    if let Some((document_id, _)) = per_document.iter().find(|(_, m)| m.len() != keys.len()) {
        return Err(AnchorError::Mismatch {
            document_id: *document_id,
        });
    }

    let mut counts = vec![0usize; sources.len()];
    let mut placed: Vec<PlacedAnchor> = Vec::new();
    for (document_id, per_query) in per_document {
        let document_id = *document_id;
        let doc_pages = pages
            .iter()
            .find(|(d, _)| *d == document_id)
            .map_or(&[][..], |(_, p)| p.as_slice());
        for ((source, q), count) in sources.iter().zip(&query_of).zip(counts.iter_mut()) {
            if source.spec.only_document.is_some_and(|d| d != document_id) {
                continue;
            }
            let Some(matches) = per_query.get(*q).filter(|m| !m.is_empty()) else {
                continue;
            };
            if *count + matches.len() > MAX_MATCHES_PER_SOURCE {
                return Err(AnchorError::TooManyMatches { document_id });
            }
            if others + placed.len() + matches.len() > MAX_TABS_PER_ENVELOPE {
                return Err(AnchorError::TooManyTabs { document_id });
            }
            for position in place(source.spec, document_id, matches, doc_pages)? {
                let tab_id = if *count == 0 {
                    source.tab_id
                } else {
                    TabId::new()
                };
                *count += 1;
                placed.push(PlacedAnchor {
                    source: source.tab_id,
                    tab_id,
                    position,
                });
            }
        }
    }

    let mut absent = Vec::new();
    for (source, count) in sources.iter().zip(&counts) {
        if *count > 0 {
            continue;
        }
        if !source.spec.ignore_if_not_present {
            let first_document = source
                .spec
                .only_document
                .or_else(|| per_document.first().map(|(d, _)| *d))
                .unwrap_or(0);
            return Err(AnchorError::NotFound { first_document });
        }
        absent.push(source.tab_id);
    }
    Ok(Resolved { placed, absent })
}
