//! Opens, flattens, draws on and merges the input. Every error is fine, but
//! a file that is written must open again with as many pages as the input, and a
//! flattened one must have no form fields. It must stay as it is when it is
//! flattened again. A panic fails, too.
#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use signxline_core::layout::{lay_out, Area};
use signxline_fonts::Fonts;
use signxline_pdf::{merge, Document, Drawn, Meta};

/// Larger inputs are skipped, so that time goes to many small files.
const MAX_INPUT: usize = 1 << 20;

static FONTS: LazyLock<Fonts> = LazyLock::new(|| Fonts::load(None).expect("the bundled fonts"));

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT {
        return;
    }
    let Ok(doc) = Document::open(data.to_vec()) else {
        return;
    };
    let pages = doc.pages().len();
    draw(&doc, pages);
    if let Ok(flat) = doc.flatten() {
        let written = reopen(flat.bytes, pages, "flattened");
        let fields = written.form_fields().map(|fields| fields.len());
        assert!(
            fields == Ok(0),
            "the flattened file gives {fields:?} fields"
        );
        if let Ok(again) = written.flatten() {
            assert!(
                again.attachments_removed == 0 && !again.claim_removed,
                "something was left in the flattened file"
            );
        }
        draw(&written, pages);
        if let Ok(bytes) = merge(&[written]) {
            let first = reopen(bytes, pages, "merged");
            if let Ok(bytes) = merge(&[first, doc]) {
                reopen(bytes, pages * 2, "merged pair");
            }
            return;
        }
    }
    // One that isn't flattened can be refused, but nothing else may go wrong.
    if let Ok(bytes) = merge(&[doc]) {
        reopen(bytes, pages, "merged");
    }
});

/// Draws a text and a mark on the first page.
fn draw(doc: &Document, pages: usize) {
    let area = Area {
        x: 10.0,
        y: 10.0,
        width: 80.0,
        height: 30.0,
        one_line: false,
    };
    let chain = FONTS.chain("Arial", false);
    let laid = lay_out("Ada Lovelace", &chain, 9.0, area, &*FONTS).expect("the text fits");
    let (page, on) = (1, true);
    let values = [Drawn::Text { page, area, laid }, Drawn::Check { page, area, on }];
    let meta = Meta {
        envelope_id: "00000000-0000-4000-8000-000000000001".into(),
        audit_hash: Some([7; 32]),
        stamp: true,
    };
    if let Ok(drawn) = doc.draw(&values, &FONTS, &meta) {
        reopen(drawn, pages, "drawn");
    }
}

/// Opens a written file, which must have as many pages as the input.
fn reopen(bytes: Vec<u8>, pages: usize, what: &str) -> Document {
    let doc = match Document::open(bytes) {
        Ok(doc) => doc,
        Err(error) => panic!("the {what} file doesn't open: {error:?}"),
    };
    assert_eq!(
        doc.pages().len(),
        pages,
        "the {what} file has another page count"
    );
    doc
}
