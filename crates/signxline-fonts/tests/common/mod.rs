#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use krilla::Document;
use krilla::geom::Point;
use krilla::page::PageSettings;
use krilla::surface::Surface;
use krilla::text::Font;
use signxline_core::layout::{Direction, FontId, Run};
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
    let run = Run {
        font: *font,
        direction: direction(run),
        text: run.to_owned(),
        at: 0,
    };
    page(|surface| draw_run(surface, fonts, &run, PEN, size))
}

/// Draws a run as the values of a document will be.
pub fn draw_run(surface: &mut Surface, fonts: &Fonts, run: &Run, pen: (f32, f32), size: f32) {
    let glyphs = fonts.shape(&run.font, &run.text, run.direction).unwrap();
    let bytes = Arc::new(fonts.bytes(&run.font).to_vec());
    let font = Font::new(bytes.into(), run.font.index).unwrap();
    let pen = Point::from_xy(pen.0, pen.1);
    surface.draw_glyphs(pen, &glyphs, font, &run.text, size, false);
}

/// A document with one page.
pub fn page(content: impl FnOnce(&mut Surface)) -> Vec<u8> {
    let mut document = Document::new();
    let mut page = document.start_page_with(PageSettings::from_wh(PAGE.0, PAGE.1).unwrap());
    let mut surface = page.surface();
    content(&mut surface);
    surface.finish();
    page.finish();
    document.finish().unwrap()
}

/// The place of a table in a file with one font.
pub fn table(font: &[u8], tag: &[u8; 4]) -> std::ops::Range<usize> {
    let number = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap()) as usize;
    let record = record(font, tag);
    let start = number(record + 8);
    start..start + number(record + 12)
}

fn record(font: &[u8], tag: &[u8; 4]) -> usize {
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let mut records = (0..count).map(|i| 12 + 16 * i);
    records.find(|at| font[*at..at + 4] == *tag).unwrap()
}

/// Gives a table the checksum that fits its bytes.
pub fn fix_checksum(font: &mut [u8], tag: &[u8; 4]) {
    let sum = font[table(font, tag)].chunks(4).fold(0_u32, |sum, part| {
        let mut word = [0; 4];
        word[..part.len()].copy_from_slice(part);
        sum.wrapping_add(u32::from_be_bytes(word))
    });
    let at = record(font, tag) + 4;
    font[at..at + 4].copy_from_slice(&sum.to_be_bytes());
}

/// One file with these fonts.
pub fn collection(fonts: &[Vec<u8>]) -> Vec<u8> {
    let mut all = b"ttcf\0\x01\0\0".to_vec();
    all.extend((fonts.len() as u32).to_be_bytes());
    let mut start = all.len() + 4 * fonts.len();
    for font in fonts {
        all.extend((start as u32).to_be_bytes());
        start += font.len().next_multiple_of(4);
    }
    for font in fonts {
        let start = all.len();
        let mut font = font.clone();
        for i in 0..usize::from(u16::from_be_bytes([font[4], font[5]])) {
            // A table's place counts from the start of the file.
            let at = 12 + 16 * i + 8;
            let place = u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
            font[at..at + 4].copy_from_slice(&(place + start as u32).to_be_bytes());
        }
        all.extend(font);
        all.resize(all.len().next_multiple_of(4), 0);
    }
    all
}
