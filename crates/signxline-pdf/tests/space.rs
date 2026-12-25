mod common;
use signxline_pdf::Document;
use time::OffsetDateTime;

fn make() -> (Vec<u8>, signxline_pdf::Space) {
    let mut bytes = vec![];
    common::document(&[common::Page::default()])
        .save_to(&mut bytes)
        .unwrap();
    Document::open(bytes)
        .unwrap()
        .with_space(256, OffsetDateTime::UNIX_EPOCH)
        .unwrap()
}
#[test]
fn effective_signature() {
    let (bytes, s) = make();
    assert_eq!(
        Document::open(bytes.clone()).unwrap().find_space().unwrap(),
        s
    );
    assert_eq!(
        &bytes[s.contents],
        format!("<{}>", "0".repeat(512)).as_bytes()
    );
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let form = pdf
        .catalog()
        .unwrap()
        .get(b"AcroForm")
        .unwrap()
        .as_dict()
        .unwrap();
    assert_eq!(form.get(b"SigFlags").unwrap().as_i64().unwrap(), 3);
    let field = pdf
        .get_dictionary(
            form.get(b"Fields").unwrap().as_array().unwrap()[0]
                .as_reference()
                .unwrap(),
        )
        .unwrap();
    assert_eq!(field.get(b"F").unwrap().as_i64().unwrap(), 132);
    assert_eq!(
        field.get(b"P").unwrap().as_reference().unwrap(),
        pdf.get_pages()[&1]
    );
    assert!(
        field
            .get(b"Rect")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n.as_i64().unwrap() == 0)
    );
    let sig = pdf
        .get_dictionary(field.get(b"V").unwrap().as_reference().unwrap())
        .unwrap();
    assert_eq!(
        sig.get(b"Filter").unwrap().as_name().unwrap(),
        b"Adobe.PPKLite"
    );
    assert_eq!(
        sig.get(b"SubFilter").unwrap().as_name().unwrap(),
        b"ETSI.CAdES.detached"
    );
    assert_eq!(
        sig.get(b"M").unwrap().as_str().unwrap(),
        b"D:19700101000000Z"
    );
}
#[test]
fn refuses_gap_indirection_and_extra_field() {
    let (mut bytes, s) = make();
    bytes[s.byte_range.start + 1] = b'1';
    assert!(Document::open(bytes).unwrap().find_space().is_err());
    for extra in [false, true] {
        let mut pdf = lopdf::Document::load_mem(&make().0).unwrap();
        let form = pdf
            .catalog_mut()
            .unwrap()
            .get_mut(b"AcroForm")
            .unwrap()
            .as_dict_mut()
            .unwrap();
        let fields = form.get_mut(b"Fields").unwrap().as_array_mut().unwrap();
        if extra {
            fields.push(fields[0].clone());
        } else {
            let id = fields[0].as_reference().unwrap();
            let sig = pdf
                .get_dictionary(id)
                .unwrap()
                .get(b"V")
                .unwrap()
                .as_reference()
                .unwrap();
            let contents = pdf.add_object(lopdf::Object::string_literal("00"));
            pdf.get_dictionary_mut(sig)
                .unwrap()
                .set("Contents", contents);
        }
        let mut out = vec![];
        pdf.save_to(&mut out).unwrap();
        assert!(Document::open(out).unwrap().find_space().is_err());
    }
}
#[test]
fn refuses_unlocked_field() {
    let (mut bytes, _) = make();
    let i = bytes
        .windows(6)
        .position(|s| s == b"/F 132".as_slice())
        .unwrap();
    bytes[i + 3] = b'0';
    assert!(Document::open(bytes).unwrap().find_space().is_err());
}

#[test]
fn refuses_active_content_before_adding_the_field() {
    use lopdf::{Object, dictionary};
    let mut file = common::document(&[common::Page::default()]);
    file.catalog_mut().unwrap().set(
        "OpenAction",
        dictionary! {
            "S"=>"JavaScript","JS"=>Object::string_literal("void(0)")
        },
    );
    let mut bytes = vec![];
    file.save_to(&mut bytes).unwrap();
    assert!(
        Document::open(bytes)
            .unwrap()
            .with_space(256, OffsetDateTime::UNIX_EPOCH)
            .is_err()
    );
}
