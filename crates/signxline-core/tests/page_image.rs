//! The size of a page image (Plan 1.4b Task 7; spec §8.1, §8.2, reading
//! 13, D-0148).

use signxline_core::geometry::PageBox;
use signxline_core::page_image::{ImagePlan, ImageRule, PlanSize, plan};

fn page(width: f64, height: f64) -> PageBox {
    PageBox {
        number: 1,
        width,
        height,
        rotation: 0,
    }
}

fn letter() -> PageBox {
    page(612.0, 792.0)
}

fn rule(dpi: Option<u32>, max_width: Option<u32>, max_height: Option<u32>) -> ImageRule {
    ImageRule {
        dpi,
        max_width,
        max_height,
        list_caps: false,
    }
}

fn size(plan: &ImagePlan) -> (u32, u32) {
    (plan.width, plan.height)
}

fn is_scale(plan: &ImagePlan) -> bool {
    matches!(plan.size, PlanSize::Scale(_))
}

#[test]
fn default_is_94_dpi() {
    let p = plan(&letter(), &ImageRule::default());
    assert_eq!(size(&p), (799, 1034));
    assert_eq!(p.dpi, 94);
    assert!(is_scale(&p), "{p:?}");
}

#[test]
fn dpi_1_rounds_half_up() {
    // 612 / 72 = 8.5 rounds to 9.
    let p = plan(&letter(), &rule(Some(1), None, None));
    assert_eq!(size(&p), (9, 11));
    assert_eq!(p.dpi, 1);
}

#[test]
fn dpi_310() {
    let p = plan(&letter(), &rule(Some(310), None, None));
    assert_eq!(size(&p), (2635, 3410));
    assert_eq!(p.dpi, 310);
}

#[test]
fn the_three_widths_render_by_width() {
    for (width, height) in [(480, 621), (960, 1242), (1600, 2071)] {
        let p = plan(&letter(), &rule(None, Some(width), None));
        assert_eq!(p.size, PlanSize::Width(width), "{width}");
        assert_eq!(size(&p), (width, height), "{width}");
    }
}

#[test]
fn other_max_width_is_a_scale() {
    let p = plan(&letter(), &rule(None, Some(500), None));
    assert_eq!(size(&p), (500, 647));
    assert!(is_scale(&p), "{p:?}");
}

#[test]
fn max_height_lowers_the_dpi() {
    let p = plan(&letter(), &rule(None, None, Some(500)));
    assert_eq!(size(&p), (386, 500));
    assert_eq!(p.dpi, 45);
    assert!(is_scale(&p), "{p:?}");
}

#[test]
fn list_caps_lower_dpi_310() {
    let rule = ImageRule {
        dpi: Some(310),
        list_caps: true,
        ..ImageRule::default()
    };
    let p = plan(&letter(), &rule);
    assert_eq!(size(&p), (1600, 2071));
    assert_eq!(p.dpi, 188);
}

#[test]
fn giant_page_is_lowered_past_rounding() {
    // A scale of 0.392837 gives 5657 a side, 32,001,649 pixels: lowered
    // once more.
    let p = plan(&page(14400.0, 14400.0), &ImageRule::default());
    assert_eq!(size(&p), (5656, 5656));
    assert!(is_scale(&p), "{p:?}");
    assert!(u64::from(p.width) * u64::from(p.height) <= 32_000_000);
}

#[test]
fn width_with_dpi_is_a_scale() {
    let p = plan(&letter(), &rule(Some(94), Some(480), None));
    assert!(is_scale(&p), "{p:?}");
    assert_eq!(size(&p), (480, 621));
}

#[test]
fn width_past_the_library_limits_is_a_scale() {
    // Width 480 would make it 78,431 high.
    let p = plan(&page(612.0, 100_000.0), &rule(None, Some(480), None));
    assert!(is_scale(&p), "{p:?}");
    assert_eq!(size(&p), (50, 8192));
}
