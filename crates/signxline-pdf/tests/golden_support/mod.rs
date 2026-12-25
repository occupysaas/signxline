//! Comparing rendered pages, also with the images in `tests/golden`.
//!
//! `SIGNXLINE_BLESS=1 cargo test -p signxline-pdf` writes those images. Look at each
//! new one before it is committed.
#![allow(dead_code)]

use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::Path;

use signxline_pdf::PageImage;

pub const WHITE: [u8; 4] = [255; 4];

/// The widest golden image, which keeps the files small.
pub const GOLDEN_WIDTH: u32 = 480;

pub fn pixels(image: &PageImage) -> &[[u8; 4]] {
    image.rgba.as_chunks::<4>().0
}

/// The pixel at a position in the displayed page, in points.
pub fn pixel_at(image: &PageImage, scale: f64, x: f64, y: f64) -> [u8; 4] {
    let (column, row) = ((x * scale) as usize, (y * scale) as usize);
    pixels(image)[row * image.width as usize + column]
}

/// Compares two images. A pixel differs when a channel is off by more than 16:
/// anti-aliasing can depend on the processor. At most 5% of the ink may differ,
/// which is every pixel that isn't white in both images. A share of the whole
/// page would let a missing line of text pass.
pub fn compare(actual: &PageImage, expected: &PageImage) -> Result<(), String> {
    if (actual.width, actual.height) != (expected.width, expected.height) {
        return Err(format!("{actual:?} and {expected:?} differ in size"));
    }
    let differs = |(a, b): (&[u8; 4], &[u8; 4])| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 16);
    let pairs = || pixels(actual).iter().zip(pixels(expected));
    let ink = pairs()
        .filter(|(a, b)| **a != WHITE || **b != WHITE)
        .count();
    let different = pairs().filter(|pair| differs(*pair)).count();
    if different * 20 > ink {
        return Err(format!("{different} of {ink} inked pixels differ"));
    }
    Ok(())
}

/// Compares the image with `tests/golden/<name>.png`, or writes that file when
/// `SIGNXLINE_BLESS` is 1.
#[track_caller]
pub fn assert_golden(name: &str, image: &PageImage) {
    assert!(image.width <= GOLDEN_WIDTH);
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let path = directory.join(format!("{name}.png"));
    if std::env::var_os("SIGNXLINE_BLESS").is_some_and(|value| value == "1") {
        fs::create_dir_all(&directory).expect("create the directory");
        write_png(&path, image);
        return;
    }
    assert!(
        path.is_file(),
        "{} is missing, set SIGNXLINE_BLESS=1 to write it",
        path.display()
    );
    if let Err(difference) = compare(image, &read_png(&path)) {
        panic!(
            "{difference} from {}. If that is intended, set SIGNXLINE_BLESS=1 to write it again",
            path.display()
        );
    }
}

fn write_png(path: &Path, image: &PageImage) {
    let file = BufWriter::new(File::create(path).expect("create the file"));
    let mut encoder = png::Encoder::new(file, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header().expect("write the header");
    writer
        .write_image_data(&image.rgba)
        .expect("write the pixels");
    writer.finish().expect("finish the file");
}

fn read_png(path: &Path) -> PageImage {
    let file = BufReader::new(File::open(path).expect("open the file"));
    let mut reader = png::Decoder::new(file).read_info().expect("a PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut rgba).expect("the pixels");
    let format = (info.color_type, info.bit_depth);
    assert_eq!(format, (png::ColorType::Rgba, png::BitDepth::Eight));
    PageImage {
        width: info.width,
        height: info.height,
        rgba,
    }
}
