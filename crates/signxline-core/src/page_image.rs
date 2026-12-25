//! The size of a page image (Plan 1.4b spec §8.1, §8.2, reading 13,
//! D-0148): the scale a request asks for, lowered by its own maxima, by the
//! PDF library's limits and, for `GET …/pages`, by the list's caps.
//!
//! Pure arithmetic on a page's displayed size. The width and height are
//! computed with the same expressions, in the same order, as the library's
//! `image_size` (`signxline-pdf`, `render.rs`), so a plan is the size the
//! library renders.

use crate::geometry::PageBox;

/// The `dpi` of a request without one (spec §8.1).
pub const DEFAULT_DPI: u32 = 94;

/// The widths the signing app asks for (SP1 design §7). A `max_width` of
/// exactly one of them, with no `dpi` or `max_height`, renders at that
/// width.
pub const APP_WIDTHS: [u32; 3] = [480, 960, 1600];

/// The library's longest side, in pixels.
pub const LIBRARY_MAX_SIDE: u64 = 8192;

/// The library's largest image, in pixels.
pub const LIBRARY_MAX_PIXELS: u64 = 32_000_000;

/// The widest image of `GET …/pages` (spec §8.2).
pub const LIST_MAX_WIDTH: u64 = 1600;

/// The largest image of `GET …/pages`, in pixels (spec §8.2).
pub const LIST_MAX_PIXELS: u64 = 4_000_000;

/// What a request asks of an image. `dpi` defaults to [`DEFAULT_DPI`];
/// `list_caps` adds the caps of `GET …/pages`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageRule {
    pub dpi: Option<u32>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub list_caps: bool,
}

/// How the library is asked to render: by width, or by pixels per point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlanSize {
    Width(u32),
    Scale(f64),
}

/// The size a page is rendered at, and the image it gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImagePlan {
    pub size: PlanSize,
    pub width: u32,
    pub height: u32,
    /// The effective dots per inch, rounded down, at least 1.
    pub dpi: u32,
}

/// The limits an image must keep.
#[derive(Clone, Copy)]
struct Limits {
    max_width: u64,
    max_height: u64,
    max_pixels: u64,
}

impl Limits {
    fn of(rule: &ImageRule) -> Self {
        let mut limits = Limits {
            max_width: LIBRARY_MAX_SIDE,
            max_height: LIBRARY_MAX_SIDE,
            max_pixels: LIBRARY_MAX_PIXELS,
        };
        if let Some(w) = rule.max_width {
            limits.max_width = limits.max_width.min(u64::from(w.max(1)));
        }
        if let Some(h) = rule.max_height {
            limits.max_height = limits.max_height.min(u64::from(h.max(1)));
        }
        if rule.list_caps {
            limits.max_width = limits.max_width.min(LIST_MAX_WIDTH);
            limits.max_pixels = limits.max_pixels.min(LIST_MAX_PIXELS);
        }
        limits
    }

    fn fit(&self, (width, height): (u64, u64)) -> bool {
        width <= self.max_width
            && height <= self.max_height
            && width.saturating_mul(height) <= self.max_pixels
    }
}

/// A length in pixels as the library rounds it: half away from zero, at
/// least 1. Converting an `f64` to an integer saturates, NaN gives 0.
fn pixels(length: f64) -> u64 {
    (length.round() as u64).max(1)
}

/// The library's size for `Width(width)`.
fn width_size(page: &PageBox, width: u32) -> (u64, u64) {
    (
        u64::from(width),
        pixels(page.height * f64::from(width) / page.width),
    )
}

/// The library's size for `Scale(scale)`.
fn scale_size(page: &PageBox, scale: f64) -> (u64, u64) {
    (pixels(page.width * scale), pixels(page.height * scale))
}

/// Dots per inch of a scale, rounded down, at least 1.
fn dpi_of(scale: f64) -> u32 {
    let dpi = (scale * 72.0).floor();
    if dpi.is_finite() && dpi >= 1.0 {
        // Saturates above `u32::MAX`.
        dpi as u32
    } else {
        1
    }
}

/// The plan of one page image (spec §8.1, reading 13).
///
/// The scale is `dpi / 72`, lowered by `max_width`, `max_height`, the
/// library's 8192 pixels a side and 32 million pixels, and with
/// `list_caps` by 1600 pixels wide and 4 million pixels. If rounding still
/// passes a limit, the scale is lowered again so that the larger side drops
/// by one pixel, until the image fits. A `max_width` of one of
/// [`APP_WIDTHS`], with no `dpi` or `max_height`, renders at that width when
/// the image it gives keeps every limit.
pub fn plan(page: &PageBox, rule: &ImageRule) -> ImagePlan {
    let limits = Limits::of(rule);

    if let (Some(width), None, None) = (rule.max_width, rule.dpi, rule.max_height)
        && APP_WIDTHS.contains(&width)
    {
        let size = width_size(page, width);
        if limits.fit(size) {
            return ImagePlan {
                size: PlanSize::Width(width),
                width: size.0 as u32,
                height: size.1 as u32,
                dpi: dpi_of(f64::from(width) / page.width),
            };
        }
    }

    let dpi = rule.dpi.unwrap_or(DEFAULT_DPI).max(1);
    let wanted = f64::from(dpi) / 72.0;
    let area = page.width * page.height;
    let bounds = [
        limits.max_width as f64 / page.width,
        limits.max_height as f64 / page.height,
        (limits.max_pixels as f64 / area).sqrt(),
    ];
    let mut scale = wanted;
    for bound in bounds {
        // A bound that is not a number (a page without area) lowers nothing.
        if bound < scale {
            scale = bound;
        }
    }
    let mut lowered = scale < wanted;

    let mut size = scale_size(page, scale);
    while !limits.fit(size) {
        let (larger, side) = if size.0 >= size.1 {
            (size.0, page.width)
        } else {
            (size.1, page.height)
        };
        if larger <= 1 {
            // 1 × 1 fits every limit; this is not reached.
            break;
        }
        let next = (larger - 1) as f64 / side;
        if next.is_nan() || next >= scale {
            break;
        }
        scale = next;
        lowered = true;
        size = scale_size(page, scale);
    }

    ImagePlan {
        size: PlanSize::Scale(scale),
        width: size.0.min(u64::from(u32::MAX)) as u32,
        height: size.1.min(u64::from(u32::MAX)) as u32,
        // The scale asked for gives the `dpi` asked for, exactly.
        dpi: if lowered { dpi_of(scale) } else { dpi },
    }
}
