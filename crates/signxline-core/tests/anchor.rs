//! Anchor placement (Plan 1.4b Task 4; spec §6, D-0141, D-0146).

use signxline_core::TabId;
use signxline_core::geometry::{PageBox, Rect};
use signxline_core::tabs::anchor::{
    AnchorError, AnchorQueryKey, AnchorSource, MatchBoxes, PlacedPosition, Resolved, absent,
    anchor_sources, check_anchor_text, place, points_per_unit, queries, resolve,
};
use signxline_core::tabs::{
    AnchorInput, AnchorSpec, Placement, RadioInput, Tab, TabContext, TabError, TabInput, TabType,
    Units, check_tab,
};

const DOCS: [u32; 2] = [1, 2];

/// The first and last glyph of the match used unless a test says.
const FIRST: Rect = Rect {
    x: 100.0,
    y: 700.4,
    width: 6.0,
    height: 12.0,
};
const LAST: Rect = Rect {
    x: 130.2,
    y: 700.4,
    width: 5.9,
    height: 12.0,
};

fn s(v: &str) -> Option<String> {
    Some(v.to_owned())
}

fn ctx() -> TabContext<'static> {
    TabContext {
        holder: 1,
        documents: &DOCS,
        pages: None,
        index: 0,
    }
}

fn check(t: TabType, input: &TabInput) -> Result<Tab, TabError> {
    check_tab(t, input, &ctx())
}

/// The path of an `Invalid` answer; anything else fails the test.
fn path(r: Result<Tab, TabError>) -> String {
    match r {
        Err(TabError::Invalid { path }) => path,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// The anchor `check_tab` builds from these fields on a `textTabs` item.
fn spec_of(anchor: AnchorInput) -> AnchorSpec {
    let input = TabInput {
        anchor,
        ..TabInput::default()
    };
    match check(TabType::Text, &input).expect("anchor tab").placement {
        Placement::Anchor(spec) => spec,
        other => panic!("expected an anchor, got {other:?}"),
    }
}

fn spec(text: &str) -> AnchorSpec {
    spec_of(AnchorInput {
        text: s(text),
        ..AnchorInput::default()
    })
}

/// An anchor with offsets and, when given, units and alignment.
fn offset(x: &str, y: &str, units: Option<&str>, alignment: Option<&str>) -> AnchorSpec {
    spec_of(AnchorInput {
        text: s("/a/"),
        x_offset: s(x),
        y_offset: s(y),
        units: units.and_then(s),
        horizontal_alignment: alignment.and_then(s),
        ..AnchorInput::default()
    })
}

fn ignoring(text: &str) -> AnchorSpec {
    spec_of(AnchorInput {
        text: s(text),
        ignore_if_not_present: s("true"),
        ..AnchorInput::default()
    })
}

fn hit(page: u32) -> MatchBoxes {
    MatchBoxes {
        page,
        first: FIRST,
        last: LAST,
    }
}

fn page(number: u32, width: f64, height: f64, rotation: u16) -> PageBox {
    PageBox {
        number,
        width,
        height,
        rotation,
    }
}

fn letter(number: u32) -> PageBox {
    page(number, 612.0, 792.0, 0)
}

/// Both documents with two Letter pages.
fn pages() -> Vec<(u32, Vec<PageBox>)> {
    vec![
        (1, vec![letter(1), letter(2)]),
        (2, vec![letter(1), letter(2)]),
    ]
}

/// The corners these matches give on Letter pages.
fn corners(spec: &AnchorSpec, matches: &[MatchBoxes]) -> Vec<(i64, i64)> {
    place(spec, 1, matches, &[letter(1), letter(2)])
        .expect("placed")
        .iter()
        .map(|p| (p.x, p.y))
        .collect()
}

fn source(spec: &AnchorSpec) -> AnchorSource<'_> {
    AnchorSource {
        tab_id: TabId::new(),
        spec,
    }
}

/// `n` matches on page 1.
fn hits(n: usize) -> Vec<MatchBoxes> {
    vec![hit(1); n]
}

/// For each document, the matches of each query.
type PerDocument = Vec<(u32, Vec<Vec<MatchBoxes>>)>;

fn resolve_one(
    spec: &AnchorSpec,
    per_document: &[(u32, Vec<Vec<MatchBoxes>>)],
    others: usize,
) -> Result<Resolved, AnchorError> {
    resolve(&[source(spec)], per_document, &pages(), others)
}

#[test]
fn left_and_right() {
    let left = offset("10", "-5", None, None);
    assert_eq!(corners(&left, &[hit(1)]), vec![(110, 695)]);
    let right = offset("10", "-5", None, Some("right"));
    // 130.2 + 5.9 + 10 = 146.1.
    assert_eq!(corners(&right, &[hit(1)]), vec![(146, 695)]);
}

#[test]
fn units() {
    let x =
        |value: &str, units: &str| corners(&offset(value, "0", Some(units), None), &[hit(1)])[0].0;
    assert_eq!(x("0.5", "inches"), 136);
    // 100 + 28.3465.
    assert_eq!(x("10", "mms"), 128);
    assert_eq!(x("1", "cms"), 128);
    assert_eq!(x("2", "points"), 102);
    assert_eq!(x("2", "pixels"), 102);
    assert_eq!(points_per_unit(Units::Pixels), 1.0);
    assert_eq!(points_per_unit(Units::Points), 1.0);
    assert_eq!(points_per_unit(Units::Inches), 72.0);
    assert_eq!(points_per_unit(Units::Mms), 72.0 / 25.4);
    assert_eq!(points_per_unit(Units::Cms), 720.0 / 25.4);
}

#[test]
fn negative_and_half() {
    let quarter = offset("0.25", "0", None, None);
    let m = MatchBoxes {
        first: Rect { x: 100.25, ..FIRST },
        ..hit(1)
    };
    assert_eq!(corners(&quarter, &[m])[0].0, 101);

    let up = offset("0", "-10.5", None, None);
    let m = MatchBoxes {
        first: Rect { y: 10.0, ..FIRST },
        ..hit(1)
    };
    assert_eq!(
        place(&up, 1, &[m], &[letter(1)]),
        Err(AnchorError::OffPage { document_id: 1 })
    );
}

#[test]
fn four_rotations() {
    let spec = spec("/a/");
    let m = MatchBoxes {
        first: Rect {
            x: 700.0,
            y: 100.0,
            ..FIRST
        },
        ..hit(1)
    };
    for rotation in [90, 270] {
        let p = page(1, 792.0, 612.0, rotation);
        assert!(place(&spec, 1, &[m], &[p]).is_ok(), "{rotation}");
    }
    for rotation in [0, 180] {
        let p = page(1, 612.0, 792.0, rotation);
        assert_eq!(
            place(&spec, 1, &[m], &[p]),
            Err(AnchorError::OffPage { document_id: 1 }),
            "{rotation}"
        );
    }
}

#[test]
fn every_match_places() {
    let spec = spec("/a/");
    let src = source(&spec);
    let per_document: PerDocument = vec![(1, vec![vec![hit(1), hit(1), hit(2)]])];
    let r = resolve(&[src], &per_document, &pages(), 0).expect("resolved");
    let at: Vec<PlacedPosition> = r.placed.iter().map(|p| p.position).collect();
    assert_eq!(
        at.iter()
            .map(|p| (p.document_id, p.page))
            .collect::<Vec<_>>(),
        vec![(1, 1), (1, 1), (1, 2)]
    );
    assert!(r.placed.iter().all(|p| p.source == src.tab_id));
    assert_eq!(r.placed[0].tab_id, src.tab_id);
    assert_ne!(r.placed[1].tab_id, src.tab_id);
    assert_ne!(r.placed[2].tab_id, src.tab_id);
    assert_ne!(r.placed[1].tab_id, r.placed[2].tab_id);
    assert!(r.absent.is_empty());
}

#[test]
fn not_found_and_ignored() {
    let none: PerDocument = vec![(1, vec![vec![]]), (2, vec![vec![]])];
    let (with, without) = (ignoring("/x/"), spec("/x/"));
    assert_eq!(
        resolve_one(&without, &none, 0),
        Err(AnchorError::NotFound { first_document: 1 })
    );
    let mixed = [source(&with), source(&without)];
    assert_eq!(
        resolve(&mixed, &none, &pages(), 0),
        Err(AnchorError::NotFound { first_document: 1 })
    );

    let other = ignoring("/x/");
    let both = [source(&with), source(&other)];
    let r = resolve(&both, &none, &pages(), 0).expect("resolved");
    assert!(r.placed.is_empty());
    assert_eq!(r.absent, vec![both[0].tab_id, both[1].tab_id]);
}

/// `absent` tells the same sources as `resolve`, before anything is placed.
#[test]
fn absent_agrees_with_resolve() {
    let on_first = AnchorSpec {
        only_document: Some(1),
        ..ignoring("/x/")
    };
    let (anywhere, other) = (ignoring("/x/"), ignoring("/y/"));
    let sources = [source(&on_first), source(&anywhere), source(&other)];
    let second_only: PerDocument = vec![(1, vec![vec![], vec![]]), (2, vec![hits(1), vec![]])];
    let r = resolve(&sources, &second_only, &pages(), 0).expect("resolved");
    assert_eq!(r.absent, [sources[0].tab_id, sources[2].tab_id]);
    let early = absent(&sources, &second_only).expect("absent");
    assert_eq!(early, r.absent.into_iter().collect());

    let required = spec("/x/");
    let none: PerDocument = vec![(1, vec![vec![]])];
    assert!(
        absent(&[source(&required)], &none)
            .expect("absent")
            .is_empty()
    );
}

#[test]
fn two_sources_share_a_query() {
    let (a, b) = (spec("/x/"), spec("/x/"));
    assert_eq!(queries(&[&a, &b]).expect("queries").len(), 1);
    let sensitive = spec_of(AnchorInput {
        text: s("/x/"),
        case_sensitive: s("true"),
        ..AnchorInput::default()
    });
    assert_eq!(queries(&[&a, &sensitive]).expect("queries").len(), 2);
    let padded = spec(" /x/ ");
    assert_eq!(padded.text, " /x/ ");
    assert_eq!(queries(&[&padded, &a]).expect("queries").len(), 1);
}

#[test]
fn no_document_searched() {
    let without = spec("/x/");
    assert_eq!(
        resolve_one(&without, &[], 0),
        Err(AnchorError::NotFound { first_document: 0 })
    );
    let with = ignoring("/x/");
    let src = source(&with);
    let r = resolve(&[src], &[], &pages(), 0).expect("resolved");
    assert!(r.placed.is_empty());
    assert_eq!(r.absent, vec![src.tab_id]);
}

#[test]
fn limits_at_their_edge() {
    let full = "é".repeat(200);
    assert_eq!(check_anchor_text(&format!("  {full} ")), Ok(full));
    assert_eq!(check_anchor_text(&"é".repeat(201)), Err(AnchorError::Text));
    assert_eq!(check_anchor_text("   "), Err(AnchorError::Text));

    let specs: Vec<AnchorSpec> = (0..101).map(|i| spec(&format!("q{i}"))).collect();
    let refs: Vec<&AnchorSpec> = specs.iter().collect();
    assert_eq!(queries(&refs[..100]).expect("100").len(), 100);
    assert_eq!(queries(&refs), Err(AnchorError::TooManyQueries));

    let spec = spec("/a/");
    let r = resolve_one(&spec, &[(1, vec![hits(1000)])], 0).expect("1000");
    assert_eq!(r.placed.len(), 1000);
    assert_eq!(
        resolve_one(&spec, &[(1, vec![hits(1001)])], 0),
        Err(AnchorError::TooManyMatches { document_id: 1 })
    );

    assert!(resolve_one(&spec, &[(1, vec![hits(1)])], 9_999).is_ok());
    assert_eq!(
        resolve_one(&spec, &[(1, vec![hits(2)])], 9_999),
        Err(AnchorError::TooManyTabs { document_id: 1 })
    );
}

#[test]
fn radio_source_limited_to_its_document() {
    let spec = AnchorSpec {
        only_document: Some(2),
        ..spec("/r/")
    };
    let both: PerDocument = vec![(1, vec![vec![hit(1)]]), (2, vec![vec![hit(1)]])];
    let r = resolve_one(&spec, &both, 0).expect("resolved");
    assert_eq!(r.placed.len(), 1);
    assert_eq!(r.placed[0].position.document_id, 2);

    let first_only: PerDocument = vec![(1, vec![vec![hit(1)]]), (2, vec![vec![]])];
    assert_eq!(
        resolve_one(&spec, &first_only, 0),
        Err(AnchorError::NotFound { first_document: 2 })
    );
}

#[test]
fn match_limit_spans_documents() {
    let spec = spec("/a/");
    assert_eq!(
        resolve_one(&spec, &[(1, vec![hits(600)]), (2, vec![hits(600)])], 0),
        Err(AnchorError::TooManyMatches { document_id: 2 })
    );
    let r = resolve_one(&spec, &[(1, vec![hits(600)]), (2, vec![hits(400)])], 0);
    assert_eq!(r.expect("1000").placed.len(), 1000);
}

#[test]
fn matches_must_answer_every_query() {
    let (a, b) = (spec("/a/"), spec("/b/"));
    let short: PerDocument = vec![(1, vec![vec![hit(1)]])];
    assert_eq!(
        resolve(&[source(&a), source(&b)], &short, &pages(), 0),
        Err(AnchorError::Mismatch { document_id: 1 })
    );
}

#[test]
fn anchor_query_key_debug_hides_text() {
    let key = AnchorQueryKey {
        text: "MARKER-4".to_owned(),
        case_sensitive: false,
        whole_word: false,
        allow_white_space: true,
    };
    let shown = format!("{key:?}");
    assert!(!shown.contains("MARKER-4"), "{shown}");
    assert!(shown.contains("len(8)"), "{shown}");
}

#[test]
fn anchor_source_debug_hides_text() {
    let spec = spec("MARKER-5");
    let shown = format!("{:?}", source(&spec));
    assert!(!shown.contains("MARKER-5"), "{shown}");
    assert!(shown.contains("len(8)"), "{shown}");
}

#[test]
fn defaults() {
    let spec = spec("A");
    let keys = queries(&[&spec]).expect("queries");
    assert!(!keys[0].case_sensitive);
    assert!(!keys[0].whole_word);
    assert!(keys[0].allow_white_space);
}

// ------------------------------------------- `check_tab` and the sources

fn anchored_radio(text: &str) -> RadioInput {
    RadioInput {
        anchor: AnchorInput {
            text: s(text),
            ..AnchorInput::default()
        },
        ..RadioInput::default()
    }
}

fn anchored_group(radios: Vec<RadioInput>) -> TabInput {
    TabInput {
        document_id: s("2"),
        group_name: s("G"),
        radios,
        ..TabInput::default()
    }
}

#[test]
fn anchor_string_checked_in_check_tab() {
    let text = |t: String| TabInput {
        anchor: AnchorInput {
            text: Some(t),
            ..AnchorInput::default()
        },
        ..TabInput::default()
    };
    assert!(check(TabType::Text, &text("é".repeat(200))).is_ok());
    assert_eq!(
        path(check(TabType::Text, &text("é".repeat(201)))),
        "textTabs[0].anchorString"
    );

    let ok = anchored_group(vec![anchored_radio("A"), anchored_radio(&"é".repeat(200))]);
    assert!(check(TabType::RadioGroup, &ok).is_ok());
    let long = anchored_group(vec![anchored_radio("A"), anchored_radio(&"é".repeat(201))]);
    assert_eq!(
        path(check(TabType::RadioGroup, &long)),
        "radioGroupTabs[0].radios[1].anchorString"
    );
}

#[test]
fn blank_anchor_is_no_anchor() {
    let blank = AnchorInput {
        text: s("   "),
        ..AnchorInput::default()
    };
    let placed = TabInput {
        anchor: blank.clone(),
        document_id: s("1"),
        page_number: s("1"),
        x_position: s("10"),
        y_position: s("20"),
        ..TabInput::default()
    };
    let tab = check(TabType::Text, &placed).expect("fixed");
    assert_eq!(
        tab.placement,
        Placement::Fixed {
            document_id: 1,
            page: 1,
            x: 10,
            y: 20,
        }
    );

    let neither = path(check(TabType::Text, &TabInput::default()));
    let unplaced = TabInput {
        anchor: blank.clone(),
        ..TabInput::default()
    };
    assert_eq!(path(check(TabType::Text, &unplaced)), neither);

    let radio = RadioInput {
        anchor: blank,
        page_number: s("1"),
        x_position: s("10"),
        y_position: s("20"),
        ..RadioInput::default()
    };
    let g = check(TabType::RadioGroup, &anchored_group(vec![radio])).expect("group");
    assert!(matches!(
        g.props.radios[0].placement,
        Placement::Fixed { document_id: 2, .. }
    ));
}

#[test]
fn radio_group_sources_from_radios_only() {
    let g = check(
        TabType::RadioGroup,
        &anchored_group(vec![anchored_radio("/a/"), anchored_radio("/b/")]),
    )
    .expect("group");
    let tabs = [g];
    let sources = anchor_sources(&tabs);
    assert_eq!(sources.len(), 2);
    let ids: Vec<TabId> = sources.iter().map(|s| s.tab_id).collect();
    let radio_ids: Vec<TabId> = tabs[0].props.radios.iter().map(|r| r.tab_id).collect();
    assert_eq!(ids, radio_ids);
    assert!(!ids.contains(&tabs[0].tab_id));
    let specs: Vec<&AnchorSpec> = sources.iter().map(|s| s.spec).collect();
    assert_eq!(queries(&specs).expect("queries").len(), 2);
}
