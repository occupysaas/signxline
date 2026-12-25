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

/// `r` with its top-left corner moved onto the page, its size kept, when a
/// part of it lies there; else `r` as it is. A corner that rounds off the
/// page moves too, so that the rounded one is [`on_page`].
pub fn onto_page(r: Rect, page: &PageBox) -> Rect {
    let overlaps =
        r.x < page.width && r.x + r.width > 0.0 && r.y < page.height && r.y + r.height > 0.0;
    if !overlaps {
        return r;
    }
    let side = |v: f64, length: f64| {
        let last = (length.ceil() - 1.0).max(0.0);
        if v.round() > last { last } else { v.max(0.0) }
    };
    Rect {
        x: side(r.x, page.width),
        y: side(r.y, page.height),
        ..r
    }
}
