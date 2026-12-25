//! Page geometry: boxes in points of the displayed page frame, with the
//! origin at the top left (Plan 1.4b spec §5.4, D-0002, D-0140).

/// A box in points of the displayed frame, top-left origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One page of a document: its number from 1, its displayed size in
/// points, and its rotation in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageBox {
    pub number: u32,
    pub width: f64,
    pub height: f64,
    pub rotation: u16,
}

/// Rounds a computed position or size to whole pixels, half away from zero.
pub fn round_px(v: f64) -> i64 {
    // `as` saturates at the bounds of `i64`; NaN becomes 0.
    v.round() as i64
}

/// Whether a tab's top-left corner lies on the page: `0 ≤ x < width` and
/// `0 ≤ y < height`.
pub fn on_page(x: i64, y: i64, page: &PageBox) -> bool {
    x >= 0 && y >= 0 && (x as f64) < page.width && (y as f64) < page.height
}
