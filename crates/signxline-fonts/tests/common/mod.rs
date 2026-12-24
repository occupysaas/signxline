#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use krilla::Document;
use krilla::geom::Point;
use krilla::page::PageSettings;
use krilla::text::Font;
use signxline_core::layout::{Direction, FontId};
use signxline_fonts::Fonts;

/// Small parts of real fonts: tests/fixtures/README.md.
pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// The bundled fonts and those of tests/fixtures.
pub fn fonts() -> Fonts {
    Fonts::load(Some(&fixtures())).unwrap()
}

/// The direction of a run that has letters of one direction only.
pub fn direction(run: &str) -> Direction {
    if run.chars().any(|c| ('\u{590}'..'\u{700}').contains(&c)) {
        Direction::RightToLeft
    } else {
        Direction::LeftToRight
    }
}

/// The page that [`draw`] makes, in points.
pub const PAGE: (f32, f32) = (600.0, 200.0);

/// Where its text starts.
pub const PEN: (f32, f32) = (100.0, 120.0);

/// A page with one run on it.
pub fn draw(fonts: &Fonts, font: &FontId, size: f32, run: &str) -> Vec<u8> {
    let glyphs = fonts.shape(font, run, direction(run)).unwrap();
    let bytes = Arc::new(fonts.bytes(font).to_vec());
    let font = Font::new(bytes.into(), font.index).unwrap();
    let mut document = Document::new();
    let mut page = document.start_page_with(PageSettings::from_wh(PAGE.0, PAGE.1).unwrap());
    let mut surface = page.surface();
    let pen = Point::from_xy(PEN.0, PEN.1);
    surface.draw_glyphs(pen, &glyphs, font, run, size, false);
    surface.finish();
    page.finish();
    document.finish().unwrap()
}
