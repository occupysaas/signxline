//! Draws small templates, filled with a word for each blank and as a draft.
//! Every error is fine; a panic, a crash or a spot off its page fails.
#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use signxline_fonts::Fonts;
use signxline_templates::{Filled, PageSize, Values, parse, render, render_draft};
use time::OffsetDateTime;

/// Larger inputs are skipped, so that time goes to many small ones.
const MAX_INPUT: usize = 1 << 14;
const DATE: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;

static FONTS: LazyLock<Fonts> = LazyLock::new(|| Fonts::load(None).expect("the bundled fonts"));

fn check(filled: &Filled) {
    let Ok(done) = render(filled, &FONTS, DATE) else {
        return;
    };
    assert!((1..=500).contains(&done.pages));
    let (width, height) = match filled.page.size {
        PageSize::Letter => (612, 792),
        PageSize::A4 => (595, 842),
    };
    let margin = filled.page.margin.ceil() as u32;
    for spot in &done.spots {
        assert!(spot.x >= margin && spot.y >= margin);
        assert!((1..=done.pages).contains(&spot.page));
        assert!(spot.x + spot.width <= width - margin && spot.y + spot.height <= height - margin);
    }
    let _ = done.tabs_json("1");
}

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT {
        return;
    }
    // A stored document, which `parse` never saw.
    if let Ok(filled) = serde_json::from_slice::<Filled>(data) {
        check(&filled);
    }
    let Ok(template) = parse(data) else {
        return;
    };
    let values: Values = template
        .variables()
        .iter()
        .map(|v| {
            let value = v.options.first().map_or("2026-01-31", String::as_str);
            (v.id.clone(), value.to_owned())
        })
        .collect();
    if let Ok(filled) = template.fill(&values) {
        check(&filled);
        let stored = serde_json::to_vec(&filled).expect("a filled document can be stored");
        assert_eq!(serde_json::from_slice::<Filled>(&stored).ok(), Some(filled));
    }
    if let Ok(draft) = template.preview(&Values::new()) {
        let _ = render_draft(&draft, &FONTS, DATE);
    }
});
