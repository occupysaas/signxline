//! Opening files: good, damaged, encrypted and empty ones.

mod common;

use common::Page;
use lopdf::{Object, dictionary};
use signxline_pdf::{Document, PdfError};

fn open_error(bytes: impl Into<Vec<u8>>) -> PdfError {
    Document::open(bytes.into()).expect_err("the file must not open")
}

/// Opens the file and checks its page count.
#[track_caller]
fn assert_opens(bytes: Vec<u8>, pages: usize) {
    let doc = Document::open(bytes).expect("the file must open");
    assert_eq!(doc.pages().len(), pages);
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

#[test]
fn opens_a_minimal_pdf() {
    let bytes = common::save_classic(common::document(&[Page::default()]));
    assert!(find(&bytes, b"\nxref\n").is_some(), "no classic table");
    assert_opens(bytes, 1);
}

#[test]
fn opens_object_stream_pdf() {
    let pages = [Page::default(), Page::default()];
    let bytes = common::save_modern(common::document(&pages));
    assert!(find(&bytes, b"/ObjStm").is_some(), "no object stream");
    assert!(find(&bytes, b"\nxref\n").is_none(), "a classic table");
    assert_opens(bytes, 2);
}

#[test]
fn empty_and_garbage_are_malformed() {
    for bytes in [&b""[..], b"hello", b"%PDF-1.7"] {
        assert_eq!(open_error(bytes), PdfError::Malformed, "{bytes:?}");
    }
}

#[test]
fn opens_with_a_broken_startxref() {
    let mut bytes = common::save_classic(common::document(&[Page::default()]));
    let number = find(&bytes, b"startxref\n").expect("startxref") + b"startxref\n".len();
    bytes.truncate(number);
    bytes.extend_from_slice(b"9999999\n%%EOF");
    assert_opens(bytes, 1);
}

#[test]
fn no_pages_is_an_error() {
    let bytes = common::save_classic(common::document(&[]));
    assert_eq!(open_error(bytes), PdfError::NoPages);
}

#[test]
fn password_required() {
    let mut doc = common::document(&[Page::default()]);
    common::encrypt(&mut doc, "owner", "x");
    let bytes = common::save_classic(doc);
    assert_eq!(open_error(bytes), PdfError::PasswordRequired);
}

#[test]
fn opens_with_empty_user_password() {
    let mut doc = common::document(&[Page::default()]);
    common::encrypt(&mut doc, "owner", "");
    let bytes = common::save_classic(doc);
    assert!(find(&bytes, b"/Encrypt").is_some(), "not encrypted");
    assert_opens(bytes, 1);
}

#[test]
fn unsupported_encryption() {
    let mut doc = common::document(&[Page::default()]);
    let encrypt = doc.add_object(dictionary! {
        "Filter" => "Standard",
        "V" => 9,
        "R" => 9,
        "Length" => 256,
        "O" => Object::string_literal(vec![b'o'; 48]),
        "U" => Object::string_literal(vec![b'u'; 48]),
        "P" => -4,
    });
    doc.trailer.set("Encrypt", encrypt);
    let bytes = common::save_classic(doc);
    assert_eq!(open_error(bytes), PdfError::UnsupportedEncryption);
}

/// Without its trailer, hayro would read the encrypted content as plain.
#[test]
fn encrypted_file_without_a_trailer_is_refused() {
    for user_password in ["x", ""] {
        let mut doc = common::document(&[Page::default()]);
        common::encrypt(&mut doc, "owner", user_password);
        let mut bytes = common::save_classic(doc);
        bytes.truncate(find(&bytes, b"\nxref\n").expect("table"));
        assert!(find(&bytes, b"/Encrypt").is_none(), "the trailer is there");
        assert_eq!(open_error(bytes), PdfError::UnsupportedEncryption);
    }
}

#[test]
fn encrypt_entry_that_leads_nowhere_is_refused() {
    let mut doc = common::document(&[Page::default()]);
    doc.trailer.set("Encrypt", Object::Reference((999, 0)));
    let bytes = common::save_classic(doc);
    assert_eq!(open_error(bytes), PdfError::UnsupportedEncryption);
}

/// Newer public-key encryption keeps its `/Recipients` inside `/CF`.
#[test]
fn public_key_encryption_without_a_trailer_is_refused() {
    let recipients = vec![Object::string_literal("recipient")];
    let nested = dictionary! {
        "Filter" => "Adobe.PubSec", "SubFilter" => "adbe.pkcs7.s5", "V" => 4,
        "StmF" => "DefaultCryptFilter", "StrF" => "DefaultCryptFilter",
        "CF" => dictionary! { "DefaultCryptFilter" => dictionary! {
            "CFM" => "AESV2", "Recipients" => recipients.clone(),
        } },
    };
    let direct = dictionary! {
        "Filter" => "Adobe.PubSec", "SubFilter" => "adbe.pkcs7.s4", "V" => 2,
        "Recipients" => recipients,
    };
    for encrypt in [nested, direct] {
        let mut doc = common::document(&[Page::default()]);
        doc.add_object(encrypt);
        let mut bytes = common::save_classic(doc);
        bytes.truncate(find(&bytes, b"\nxref\n").expect("table"));
        assert_eq!(open_error(bytes), PdfError::UnsupportedEncryption);
    }
}

#[test]
fn aes_encryption_opens_only_with_a_known_filter() {
    let mut doc = common::document(&[Page::default()]);
    common::encrypt_aes(&mut doc);
    assert_opens(common::save_classic(doc.clone()), 1);

    let id = doc.trailer.get(b"Encrypt").and_then(Object::as_reference);
    let id = id.expect("a reference");
    let filter = |doc: &mut lopdf::Document, method: &str| {
        let dict = doc.get_dictionary_mut(id).expect("the dictionary");
        let filters = dict.get_mut(b"CF").and_then(Object::as_dict_mut);
        let filter = filters.expect("CF").get_mut(b"StdCF");
        let filter = filter.and_then(Object::as_dict_mut).expect("StdCF");
        filter.set("CFM", method);
    };
    for method in ["Unknown", "None"] {
        filter(&mut doc, method);
        let bytes = common::save_classic(doc.clone());
        assert_eq!(open_error(bytes), PdfError::UnsupportedEncryption);
    }

    filter(&mut doc, "AESV2");
    let dict = doc.get_dictionary_mut(id).expect("the dictionary");
    dict.set("StmF", "Missing");
    let bytes = common::save_classic(doc);
    assert_eq!(open_error(bytes), PdfError::UnsupportedEncryption);
}

/// Word processors use `/Standard` as a paragraph style.
#[test]
fn plain_file_with_the_name_standard_opens() {
    let mut doc = common::document(&[Page::default()]);
    doc.add_object(dictionary! { "Type" => "StructElem", "S" => "Standard" });
    let mut bytes = common::save_classic(doc);
    assert_opens(bytes.clone(), 1);
    bytes.truncate(find(&bytes, b"\nxref\n").expect("table"));
    assert_opens(bytes, 1);
}

#[test]
fn errors_hold_no_document_text() {
    let files = [
        &b"SECRET"[..],
        b"%PDF-1.7\nSECRET\n1 0 obj\n<< /SECRET (SECRET) >>\nendobj\nstartxref\nSECRET\n%%EOF",
    ];
    for bytes in files {
        let error = open_error(bytes);
        let (display, debug) = (format!("{error}"), format!("{error:?}"));
        assert!(!display.contains("SECRET"), "{display}");
        assert!(!debug.contains("SECRET"), "{debug}");
    }
}

#[test]
fn debug_shows_only_the_page_count() {
    let bytes = common::save_classic(common::document(&[Page::default()]));
    let doc = Document::open(bytes).expect("the file must open");
    assert_eq!(format!("{doc:?}"), "Document { pages: 1, .. }");
}

#[test]
fn no_signxline_dependency() {
    let manifest = include_str!("../Cargo.toml");
    let name = "name = \"signxline-pdf\"\n";
    assert_eq!(manifest.matches(name).count(), 1);
    let rest = manifest.replacen(name, "", 1);
    assert!(!rest.contains("signxline-"), "{rest}");
}
