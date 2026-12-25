//! Which font files are taken, and which stop the start.

mod common;

use std::fs;
use std::fs::File;

use common::{collection, direction, fix_checksum, fixtures, fonts, table};
use signxline_core::layout::Metrics;
use signxline_fonts::Fonts;
use tempfile::TempDir;

fn folder(files: &[(&str, &[u8])]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        fs::write(folder.path().join(name), bytes).unwrap();
    }
    folder
}

/// Refused, with the file's name.
fn is_refused(bytes: &[u8], what: &str) {
    let folder = folder(&[("a-good.otf", &fixture("han.otf")), ("b-bad.ttf", bytes)]);
    let error = Fonts::load(Some(folder.path()))
        .expect_err(what)
        .to_string();
    assert!(error.contains("b-bad.ttf"), "{what}: {error}");
}

fn fixture(name: &str) -> Vec<u8> {
    fs::read(fixtures().join(name)).unwrap()
}

#[test]
fn a_damaged_table_is_found() {
    let regular = fixture("arabic-regular.ttf");
    for tag in [b"glyf", b"loca", b"post", b"hhea", b"head", b"GSUB"] {
        let mut font = regular.clone();
        let table = table(&font, tag);
        font[table].fill(0);
        is_refused(&font, &String::from_utf8_lossy(tag));
    }
    let mut font = regular.clone();
    let end = font.len();
    font[end - end / 10..].fill(0);
    is_refused(&font, "the last tenth");

    // A single bit, also in the second font of a collection.
    let mut font = regular.clone();
    let glyphs = table(&font, b"glyf");
    font[glyphs.start + 40] ^= 1;
    is_refused(&font, "one bit");
    is_refused(&collection(&[regular, font]), "one bit in a collection");
}

/// Its tables are as they were made, but nothing could be drawn with it.
#[test]
fn a_font_that_draws_nothing_is_refused() {
    for tag in [b"glyf", b"loca"] {
        let mut font = fixture("arabic-regular.ttf");
        let table = table(&font, tag);
        font[table].fill(0);
        fix_checksum(&mut font, tag);
        is_refused(&font, &String::from_utf8_lossy(tag));
    }
}

#[test]
fn each_font_of_a_collection_draws() {
    let both = collection(&[fixture("arabic-regular.ttf"), fixture("arabic-bold.ttf")]);
    let folder = folder(&[("both.ttc", &both)]);
    let (fonts, apart) = (Fonts::load(Some(folder.path())).unwrap(), fonts());
    for bold in [false, true] {
        let chain = fonts.chain("Arial", bold);
        assert_eq!(chain.len(), 5);
        let measure = |fonts: &Fonts, font| {
            let run = "محمد";
            let extent = fonts.measure(font, 40.0, run, direction(run)).unwrap();
            assert!(extent.ink_right > 30.0);
            assert!(!common::draw(fonts, font, 40.0, run).is_empty());
            extent
        };
        // The one as bold as asked comes first.
        assert_eq!(
            (chain[3].index, chain[4].index),
            (u32::from(bold), u32::from(!bold))
        );
        let first = apart.chain("Arial", bold)[3];
        let single = measure(&apart, &first);
        assert_eq!(measure(&fonts, &chain[3]), single);
    }
}

#[cfg(unix)]
#[test]
fn links_are_followed() {
    use std::os::unix::fs::symlink;
    let folder = folder(&[]);
    symlink(fixtures().join("han.otf"), folder.path().join("a.otf")).unwrap();
    // Of a folder, whatever its name, nothing is taken.
    symlink(fixtures(), folder.path().join("b.ttf")).unwrap();
    let fonts = Fonts::load(Some(folder.path())).unwrap();
    assert_eq!(fonts.chain("Arial", false).len(), 4);

    symlink("nowhere", folder.path().join("c.ttf")).unwrap();
    let error = Fonts::load(Some(folder.path())).unwrap_err().to_string();
    assert!(error.contains("c.ttf"), "{error}");
}

/// Reading a device could go on for ever.
#[cfg(unix)]
#[test]
fn only_files_are_read() {
    let folder = folder(&[]);
    std::os::unix::fs::symlink("/dev/null", folder.path().join("null.ttf")).unwrap();
    let error = Fonts::load(Some(folder.path())).unwrap_err().to_string();
    assert!(error.contains("null.ttf is not a regular file"), "{error}");
}

/// The files here have a length but no content, so they take no room.
#[test]
fn large_files_are_refused() {
    const MIB: u64 = 1 << 20;
    let folder = folder(&[]);
    let file = |name: &str, length| {
        let file = File::create(folder.path().join(name)).unwrap();
        file.set_len(length).unwrap();
    };
    let error = || Fonts::load(Some(folder.path())).unwrap_err().to_string();
    file("a.ttf", 128 * MIB + 1);
    assert!(
        error().contains("a.ttf is larger than 128 MiB"),
        "{}",
        error()
    );
    for name in ["a.ttf", "b.ttf", "c.ttf", "d.ttf"] {
        file(name, 128 * MIB);
    }
    file("e.ttf", 1);
    let error = error();
    assert!(
        error.contains("e.ttf") && error.contains("512 MiB"),
        "{error}"
    );
}
