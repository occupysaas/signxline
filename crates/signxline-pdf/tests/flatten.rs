//! Taking form fields, annotations and active content out of a document.

mod common;
mod golden_support;

use std::collections::BTreeSet;

use common::{Page, add_annotation, add_field, add_filled_field, add_form, set_form};
use golden_support::{WHITE, compare, pixel_at};
use lopdf::{Dictionary, Object, ObjectId, Stream, dictionary};
use signxline_pdf::{Document, Flattened, PageImage, PdfError, RenderSize};

/// In every script, address and file that a test hides in a document. Written files
/// aren't compressed, so it must not be in their bytes.
const HIDDEN: &str = "HIDDEN";

fn text(value: &str) -> Object {
    Object::string_literal(value)
}

fn page(content: &str) -> Page {
    Page {
        content: content.into(),
        ..Default::default()
    }
}

fn one_page() -> lopdf::Document {
    common::document(&[Page::default()])
}

#[track_caller]
fn open(doc: &lopdf::Document) -> Document {
    Document::open(common::save_classic(doc.clone())).expect("the file must open")
}

#[track_caller]
fn flatten(doc: &lopdf::Document) -> Flattened {
    open(doc).flatten().expect("a flattened file")
}

/// The flattened file, read with lopdf.
#[track_caller]
fn flat(doc: &lopdf::Document) -> lopdf::Document {
    lopdf::Document::load_mem(&flatten(doc).bytes).expect("a readable file")
}

#[track_caller]
fn render(bytes: Vec<u8>, page: u32) -> PageImage {
    let doc = Document::open(bytes).expect("the file must open");
    let image = doc.render(page, RenderSize::Scale(1.0));
    image.expect("an image")
}

/// Whether the pages look the same before and after, with fields and annotations.
#[track_caller]
fn assert_same_look(doc: &lopdf::Document, case: &str) {
    let flattened = flatten(doc).bytes;
    for page in 1..=doc.get_pages().len() as u32 {
        let before = render(common::save_classic(doc.clone()), page);
        let after = render(flattened.clone(), page);
        if let Err(difference) = compare(&after, &before) {
            panic!("{case}, page {page}: {difference}");
        }
    }
}

fn javascript() -> Dictionary {
    dictionary! { "S" => "JavaScript", "JS" => text(HIDDEN) }
}

/// A file specification with the file in it.
fn embedded(doc: &mut lopdf::Document) -> ObjectId {
    let file = dictionary! { "Type" => "EmbeddedFile" };
    let file = doc.add_object(Stream::new(file, HIDDEN.into()));
    doc.add_object(dictionary! {
        "Type" => "Filespec",
        "F" => text("a.txt"),
        "EF" => dictionary! { "F" => file },
    })
}

fn catalog(doc: &mut lopdf::Document) -> &mut Dictionary {
    doc.catalog_mut().expect("the catalog")
}

/// An annotation with an appearance that fills it with one colour.
fn annotation(doc: &mut lopdf::Document, subtype: &str, more: Dictionary) -> ObjectId {
    let look = add_form(
        doc,
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        "0 0 1 rg 0 0 612 792 re f",
    );
    let mut dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => subtype,
        "Rect" => rect(300, 300, 350, 350),
        "AP" => dictionary! { "N" => look },
    };
    dict.extend(&more);
    let id = doc.add_object(dict);
    add_annotation(doc, 1, id);
    id
}

fn rect(left: i64, bottom: i64, right: i64, top: i64) -> Vec<Object> {
    [left, bottom, right, top].map(Object::from).to_vec()
}

fn link(more: Dictionary) -> Dictionary {
    let mut dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Link",
        "Rect" => rect(72, 700, 172, 730),
    };
    dict.extend(&more);
    dict
}

fn object(doc: &lopdf::Document, id: ObjectId) -> &Object {
    doc.get_object(id).expect("an object")
}

fn uri(address: &str) -> Dictionary {
    dictionary! { "Type" => "Action", "S" => "URI", "URI" => text(address) }
}

/// An outline with these items.
fn set_outline(doc: &mut lopdf::Document, items: Vec<Dictionary>) -> Vec<ObjectId> {
    let root = doc.new_object_id();
    let ids: Vec<ObjectId> = items.iter().map(|_| doc.new_object_id()).collect();
    for (at, mut item) in items.into_iter().enumerate() {
        item.set("Title", text("Chapter"));
        item.set("Parent", root);
        if at > 0 {
            item.set("Prev", ids[at - 1]);
        }
        if let Some(next) = ids.get(at + 1) {
            item.set("Next", *next);
        }
        doc.set_object(ids[at], item);
    }
    let outline = dictionary! {
        "Type" => "Outlines",
        "First" => ids[0],
        "Last" => ids[ids.len() - 1],
        "Count" => ids.len() as i64,
    };
    doc.set_object(root, outline);
    catalog(doc).set("Outlines", root);
    ids
}

/// A script with entries as an element of the structure has them.
fn like_an_element() -> Dictionary {
    let mut action = javascript();
    action.set("P", 1);
    action.set("K", 1);
    action
}

type Hide = fn(&mut lopdf::Document);

/// Each puts something active into a document, with `HIDDEN` in it, and a number of
/// embedded files.
const ACTIVE: &[(&str, u32, Hide)] = &[
    ("script on opening", 0, |doc| {
        let action = doc.add_object(javascript());
        catalog(doc).set("OpenAction", action);
    }),
    ("script as a stream", 0, |doc| {
        let script = doc.add_object(Stream::new(Dictionary::new(), HIDDEN.into()));
        let action = dictionary! { "S" => "JavaScript", "JS" => script };
        catalog(doc).set("OpenAction", action);
    }),
    ("action of the document", 0, |doc| {
        catalog(doc).set("AA", dictionary! { "WC" => javascript() });
    }),
    ("named script, nested", 0, |doc| {
        let action = doc.add_object(javascript());
        let leaf = dictionary! { "Names" => vec![text("a"), action.into()] };
        let leaf = doc.add_object(leaf);
        let node = doc.add_object(dictionary! { "Kids" => vec![leaf.into()] });
        let tree = dictionary! { "Kids" => vec![node.into()] };
        catalog(doc).set("Names", dictionary! { "JavaScript" => tree });
    }),
    ("named file, nested", 1, |doc| {
        let file = embedded(doc);
        let leaf = dictionary! { "Names" => vec![text("a"), file.into()] };
        let leaf = doc.add_object(leaf);
        let tree = doc.add_object(dictionary! { "Kids" => vec![leaf.into()] });
        let names = doc.add_object(dictionary! { "EmbeddedFiles" => tree });
        catalog(doc).set("Names", names);
    }),
    ("named rendition", 1, |doc| {
        let file = embedded(doc);
        let clip = dictionary! { "Type" => "MediaClip", "S" => "MCD", "D" => file };
        let rendition = dictionary! { "Type" => "Rendition", "S" => "MR", "C" => clip };
        let tree = dictionary! { "Names" => vec![text("a"), rendition.into()] };
        catalog(doc).set("Names", dictionary! { "Renditions" => tree });
    }),
    ("XFA", 0, |doc| {
        let xfa = doc.add_object(Stream::new(Dictionary::new(), HIDDEN.into()));
        let form = dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => xfa };
        catalog(doc).set("AcroForm", form);
    }),
    ("action of a page", 0, |doc| {
        let action = doc.add_object(javascript());
        common::page_mut(doc, 1).set("AA", dictionary! { "O" => action });
    }),
    ("steps of a page", 0, |doc| {
        let steps = dictionary! { "Type" => "NavNode", "NA" => javascript() };
        common::page_mut(doc, 1).set("PresSteps", steps);
    }),
    ("action of a node of the page tree", 0, |doc| {
        let tree = common::page_tree(doc);
        let tree = doc.get_dictionary_mut(tree).expect("the tree");
        tree.set("AA", dictionary! { "O" => javascript() });
    }),
    ("actions of a field", 0, |doc| {
        add_filled_field(doc, 1, [100.0, 100.0, 200.0, 130.0], "Ada");
        let parent = doc.new_object_id();
        let list = common::page_mut(doc, 1).get(b"Annots").expect("a list");
        let field = list.as_array().expect("a list")[0].as_reference();
        let field = field.expect("a reference");
        let widget = doc.get_dictionary_mut(field).expect("the field");
        widget.set("AA", dictionary! { "K" => javascript() });
        widget.set("A", javascript());
        widget.set("Parent", parent);
        doc.set_object(
            parent,
            dictionary! {
                "FT" => "Tx",
                "T" => text("parent"),
                "AA" => dictionary! { "V" => javascript() },
                "Kids" => vec![field.into()],
            },
        );
        set_form(doc, &[parent]);
    }),
    ("link that starts a program", 0, |doc| {
        let action = dictionary! { "S" => "Launch", "F" => text(HIDDEN) };
        add_annotation(doc, 1, link(dictionary! { "A" => action }));
    }),
    ("link that sends the form", 0, |doc| {
        let action = dictionary! { "S" => "SubmitForm", "F" => text(HIDDEN) };
        let action = doc.add_object(action);
        add_annotation(doc, 1, link(dictionary! { "A" => action }));
    }),
    ("link that imports data", 0, |doc| {
        let action = dictionary! { "S" => "ImportData", "F" => text(HIDDEN) };
        let link = doc.add_object(link(dictionary! { "A" => action }));
        add_annotation(doc, 1, link);
    }),
    ("link to another file", 0, |doc| {
        let action = dictionary! { "S" => "GoToR", "F" => text(HIDDEN), "D" => text("a") };
        add_annotation(doc, 1, link(dictionary! { "A" => action }));
    }),
    ("link to an embedded file", 1, |doc| {
        let action = dictionary! { "S" => "GoToE", "F" => embedded(doc) };
        add_annotation(doc, 1, link(dictionary! { "A" => action }));
    }),
    ("address that is a script", 0, |doc| {
        for scheme in ["javascript", " JavaScript", "java\nscript", "file", "data"] {
            let address = format!("{scheme}:{HIDDEN}");
            add_annotation(doc, 1, link(dictionary! { "A" => uri(&address) }));
        }
    }),
    ("base address that is a script", 0, |doc| {
        let base = text(&format!("javascript:{HIDDEN}"));
        catalog(doc).set("URI", dictionary! { "Base" => base });
    }),
    ("actions after a link", 0, |doc| {
        let mut second = uri("https://example.com/2");
        second.set("Next", vec![javascript().into()]);
        let second = doc.add_object(second);
        let mut first = uri("https://example.com/1");
        first.set("Next", second);
        let first = doc.add_object(first);
        let mut to_page = dictionary! { "S" => "GoTo", "D" => text("a") };
        to_page.set("Next", dictionary! { "S" => "Launch", "F" => text(HIDDEN) });
        add_annotation(doc, 1, link(dictionary! { "A" => first }));
        add_annotation(doc, 1, link(dictionary! { "A" => to_page }));
    }),
    ("other actions of a link", 0, |doc| {
        let more = dictionary! {
            "A" => uri("https://example.com"),
            "AA" => dictionary! { "E" => javascript() },
            "PA" => uri(&format!("https://example.com/{HIDDEN}")),
        };
        add_annotation(doc, 1, link(more));
    }),
    ("actions behind an outline", 0, |doc| {
        let mut first = dictionary! { "A" => uri("https://example.com") };
        first
            .get_mut(b"A")
            .and_then(Object::as_dict_mut)
            .expect("an action")
            .set("Next", javascript());
        let second = dictionary! { "A" => javascript(), "AA" => javascript() };
        let ids = set_outline(doc, vec![first, second]);
        let below = doc.add_object(dictionary! {
            "Title" => text("Below"),
            "Parent" => ids[0],
            "A" => dictionary! { "S" => "Launch", "F" => text(HIDDEN) },
        });
        let first = doc.get_dictionary_mut(ids[0]).expect("an item");
        first.set("First", below);
        first.set("Last", below);
    }),
    ("sound", 0, |doc| {
        let sound = dictionary! { "Type" => "Sound", "R" => 8000 };
        let sound = doc.add_object(Stream::new(sound, HIDDEN.into()));
        annotation(doc, "Sound", dictionary! { "Sound" => sound });
    }),
    ("film", 0, |doc| {
        let film = dictionary! { "F" => text(HIDDEN) };
        annotation(doc, "Movie", dictionary! { "Movie" => film });
    }),
    ("screen", 1, |doc| {
        let file = embedded(doc);
        let clip = dictionary! { "Type" => "MediaClip", "S" => "MCD", "D" => file };
        let rendition = dictionary! { "Type" => "Rendition", "S" => "MR", "C" => clip };
        let action = dictionary! { "S" => "Rendition", "R" => rendition, "OP" => 0 };
        let actions = dictionary! { "PO" => action.clone() };
        annotation(
            doc,
            "Screen",
            dictionary! { "A" => action, "AA" => actions },
        );
    }),
    ("3D", 0, |doc| {
        let model = dictionary! { "Type" => "3D", "Subtype" => "U3D" };
        let model = doc.add_object(Stream::new(model, HIDDEN.into()));
        annotation(doc, "3D", dictionary! { "3DD" => model });
    }),
    ("rich media", 1, |doc| {
        let file = embedded(doc);
        let assets = dictionary! { "Names" => vec![text("a"), file.into()] };
        let content = dictionary! { "Type" => "RichMediaContent", "Assets" => assets };
        annotation(
            doc,
            "RichMedia",
            dictionary! { "RichMediaContent" => content },
        );
    }),
    ("attached file", 1, |doc| {
        let file = embedded(doc);
        annotation(doc, "FileAttachment", dictionary! { "FS" => file });
    }),
    ("associated files", 3, |doc| {
        let (first, second, third) = (embedded(doc), embedded(doc), embedded(doc));
        catalog(doc).set("AF", vec![first.into()]);
        common::page_mut(doc, 1).set("AF", vec![first.into(), second.into()]);
        let look = add_form(doc, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], "");
        let form = doc.get_object_mut(look).and_then(Object::as_stream_mut);
        form.expect("a form").dict.set("AF", third);
        common::add_resource(doc, 1, "XObject", "X1", look);
        let marked = dictionary! { "MCID" => 0, "AF" => vec![first.into()] };
        common::add_resource(doc, 1, "Properties", "P1", marked);
    }),
    ("associated file of the structure", 1, |doc| {
        let file = embedded(doc);
        let element = doc.add_object(dictionary! {
            "Type" => "StructElem", "S" => "P", "AF" => vec![file.into()],
        });
        let tree = dictionary! { "Type" => "StructTreeRoot", "K" => element };
        catalog(doc).set("StructTreeRoot", tree);
    }),
    ("field that only the structure has", 0, |doc| {
        let field = dictionary! {
            "FT" => "Btn", "T" => text("a"), "A" => javascript(),
        };
        let field = doc.add_object(field);
        let widget = dictionary! { "Subtype" => "Widget", "Rect" => rect(0, 0, 9, 9),
        "AA" => dictionary! { "E" => javascript() } };
        let widget = doc.add_object(widget);
        let kids = [field, widget].map(|id| dictionary! { "Type" => "OBJR", "Obj" => id }.into());
        let element = dictionary! { "Type" => "StructElem", "S" => "Form", "K" => kids.to_vec() };
        let tree = dictionary! { "Type" => "StructTreeRoot", "K" => element };
        catalog(doc).set("StructTreeRoot", tree);
    }),
    ("collection", 1, |doc| {
        let file = embedded(doc);
        let tree = dictionary! { "Names" => vec![text("a"), file.into()] };
        catalog(doc).set("Names", dictionary! { "EmbeddedFiles" => tree });
        catalog(doc).set("Collection", dictionary! { "D" => text(HIDDEN) });
        catalog(doc).set("PageMode", "UseAttachments");
    }),
    ("places where nothing looks", 1, |doc| {
        let file = embedded(doc);
        let action = doc.add_object(javascript());
        let info = dictionary! { "Title" => text("a"), "Custom" => action };
        let info = doc.add_object(info);
        doc.trailer.set("Info", info);
        doc.trailer
            .set("Custom", dictionary! { "A" => javascript() });
        let page = common::page_mut(doc, 1);
        page.set("Custom", vec![dictionary! { "Deep" => action }.into()]);
        page.set(
            "PieceInfo",
            dictionary! { "App" => dictionary! { "Private" => file } },
        );
        let font = common::helvetica();
        let mut font = font.clone();
        font.set("Custom", vec![Object::Array(vec![javascript().into()])]);
        common::add_resource(doc, 1, "Font", "F2", font);
    }),
    ("outline that is written inside the catalog", 0, |doc| {
        let item = dictionary! { "Title" => text("a"), "A" => like_an_element() };
        catalog(doc).set("Outlines", dictionary! { "First" => item });
    }),
    ("item that is written inside an outline", 0, |doc| {
        let ids = set_outline(doc, vec![Dictionary::new()]);
        let item = dictionary! {
            "Title" => text("a"), "A" => like_an_element(), "Custom" => text(HIDDEN),
        };
        let first = doc.get_dictionary_mut(ids[0]).expect("an item");
        first.set("First", item.clone());
        first.set("Next", item);
    }),
    ("script that looks like a part of the structure", 0, |doc| {
        let parent = doc.add_object(dictionary! { "Type" => "StructElem", "S" => "P" });
        let mut action = javascript();
        action.set("Type", "StructElem");
        action.set("P", parent);
        action.set("K", 0);
        let action = doc.add_object(action);
        common::page_mut(doc, 1).set("PieceInfo", dictionary! { "App" => action });
        add_annotation(doc, 1, link(dictionary! { "A" => action }));
    }),
    ("script as the place of a link", 0, |doc| {
        add_annotation(doc, 1, link(dictionary! { "Dest" => like_an_element() }));
        let action = doc.add_object(like_an_element());
        add_annotation(doc, 1, link(dictionary! { "Dest" => action }));
    }),
    ("script as a named place", 0, |doc| {
        let place = dictionary! { "D" => like_an_element() };
        let names = vec![text("a"), like_an_element().into()];
        let tree = dictionary! { "Names" => names };
        catalog(doc).set(
            "Dests",
            dictionary! { "a" => like_an_element(), "b" => place },
        );
        catalog(doc).set("Names", dictionary! { "Dests" => tree });
    }),
    ("files under unknown keys", 2, |doc| {
        let first = doc.add_object(Stream::new(Dictionary::new(), HIDDEN.into()));
        let second = doc.add_object(Stream::new(Dictionary::new(), HIDDEN.into()));
        let named = dictionary! { "UF" => text("a"), "EF" => dictionary! { "Other" => first } };
        let files = doc.add_object(dictionary! { "Other" => second });
        let typed = dictionary! { "Type" => "Filespec", "EF" => files };
        let private = dictionary! { "A" => named, "B" => typed.clone(), "C" => typed };
        common::page_mut(doc, 1).set("PieceInfo", private);
    }),
    ("PostScript", 0, |doc| {
        let script = dictionary! { "Type" => "XObject", "Subtype" => "PS" };
        let script = doc.add_object(Stream::new(script, HIDDEN.into()));
        common::add_resource(doc, 1, "XObject", "P1", script);
        let form = add_form(doc, UPRIGHT, "0 0 9 9 re f");
        let dict = doc.get_object_mut(form).and_then(Object::as_stream_mut);
        let dict = &mut dict.expect("the form").dict;
        dict.set("Subtype2", "PS");
        dict.set("PS", script);
        common::add_resource(doc, 1, "XObject", "P2", form);
    }),
    ("attachment through a stream only", 1, |doc| {
        let file = dictionary! { "Type" => "EmbeddedFile" };
        let file = doc.add_object(Stream::new(file, HIDDEN.into()));
        let private = dictionary! { "App" => dictionary! { "Private" => file } };
        common::page_mut(doc, 1).set("PieceInfo", private);
    }),
];

/// Everything that a written file must not have, wherever it is.
fn active_objects(doc: &lopdf::Document) -> Vec<String> {
    const ACTIONS: [&[u8]; 20] = [
        b"JavaScript",
        b"Launch",
        b"SubmitForm",
        b"ResetForm",
        b"ImportData",
        b"GoToR",
        b"GoToE",
        b"GoToDp",
        b"Thread",
        b"Sound",
        b"Movie",
        b"Hide",
        b"Named",
        b"SetOCGState",
        b"Rendition",
        b"Trans",
        b"GoTo3DView",
        b"RichMediaExecute",
        b"MR",
        b"MCD",
    ];
    const KEYS: [&[u8]; 14] = [
        b"OpenAction",
        b"AA",
        b"PA",
        b"AcroForm",
        b"XFA",
        b"EF",
        b"AF",
        b"JS",
        b"Collection",
        b"PresSteps",
        b"3DD",
        b"RichMediaContent",
        b"FT",
        b"FS",
    ];
    const TYPES: [&[u8]; 4] = [b"EmbeddedFile", b"Sound", b"3D", b"Rendition"];
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![Object::Dictionary(doc.trailer.clone())];
    while let Some(object) = pending.pop() {
        let dict = match object {
            Object::Reference(id) => {
                if seen.insert(id) {
                    pending.extend(doc.objects.get(&id).cloned());
                }
                continue;
            }
            Object::Array(items) => {
                pending.extend(items);
                continue;
            }
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => stream.dict,
            _ => continue,
        };
        let name = |key: &[u8]| dict.get(key).and_then(Object::as_name).unwrap_or_default();
        found.extend(
            KEYS.iter()
                .filter(|key| dict.has(key))
                .map(|key| lossy(key)),
        );
        if ACTIONS.contains(&name(b"S")) {
            found.push(lossy(name(b"S")));
        }
        if TYPES.contains(&name(b"Type")) {
            found.push(lossy(name(b"Type")));
        }
        if [name(b"Subtype"), name(b"Subtype2")].contains(&b"PS".as_slice()) {
            found.push("PS".into());
        }
        if dict.has(b"Rect") && name(b"Subtype") != b"Link" {
            found.push(lossy(name(b"Subtype")));
        }
        for key in [b"URI".as_slice(), b"Base"] {
            let address = dict.get(key).and_then(Object::as_str).unwrap_or_default();
            if address.contains(&b':') && !address.starts_with(b"https:") {
                found.push(lossy(address));
            }
        }
        if dict.has(b"S") && dict.has(b"Next") {
            found.push("Next".into());
        }
        pending.extend(dict.into_iter().map(|(_, value)| value));
    }
    found
}

fn lossy(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

fn has_hidden(bytes: &[u8]) -> bool {
    bytes
        .windows(HIDDEN.len())
        .any(|part| part == HIDDEN.as_bytes())
}

#[test]
fn active_content_is_gone() {
    for (case, files, hide) in ACTIVE {
        let mut doc = one_page();
        hide(&mut doc);
        let original = common::save_classic(doc.clone());
        assert!(has_hidden(&original), "{case}");
        let read = lopdf::Document::load_mem(&original).expect("a readable file");
        assert!(!active_objects(&read).is_empty(), "{case}");

        for original in [original, common::save_modern(doc)] {
            let doc = Document::open(original).expect("the file must open");
            let flat = doc
                .flatten()
                .unwrap_or_else(|error| panic!("{case}: {error}"));
            assert_eq!(flat.attachments_removed, *files, "{case}");
            assert!(!has_hidden(&flat.bytes), "{case}");
            let read = lopdf::Document::load_mem(&flat.bytes).expect("a readable file");
            assert_eq!(active_objects(&read), Vec::<String>::new(), "{case}");
        }
    }
}

/// All kinds in one document.
#[test]
fn all_active_content_is_gone() {
    let mut doc = one_page();
    // Several set the same entry, so the names are merged.
    for (_, _, hide) in ACTIVE {
        hide(&mut doc);
    }
    let flat = flatten(&doc);
    assert!(!has_hidden(&flat.bytes));
    let read = lopdf::Document::load_mem(&flat.bytes).expect("a readable file");
    assert_eq!(active_objects(&read), Vec::<String>::new());
}

/// Resources can have any names, also those of active content.
#[test]
fn names_of_resources_are_not_active() {
    let content = "BT /JS 20 Tf 72 600 Td (Font) Tj ET /AA Do /EF Do /AF Do /XFA Do";
    let mut doc = common::document(&[page(content)]);
    common::add_resource(&mut doc, 1, "Font", "JS", common::helvetica());
    for (at, name) in ["AA", "EF", "AF", "XFA"].into_iter().enumerate() {
        let square = format!("1 0 0 rg {} 500 20 20 re f", 72 + 40 * at);
        let form = add_form(&mut doc, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &square);
        common::add_resource(&mut doc, 1, "XObject", name, form);
    }
    assert_same_look(&doc, "names");
}

#[test]
fn links_work_as_before() {
    let mut doc = common::document(&[page(""), page("")]);
    let second = doc.get_pages()[&2];
    let place = || {
        vec![
            second.into(),
            "XYZ".into(),
            0.into(),
            700.into(),
            Object::Null,
        ]
    };
    let named = vec![text("chapter"), place().into()];
    let leaf = doc.add_object(dictionary! {
        "Limits" => vec![text("chapter"), text("chapter")], "Names" => named,
    });
    let tree = dictionary! { "Kids" => vec![leaf.into()] };
    let script = dictionary! { "Names" => vec![text("a"), javascript().into()] };
    catalog(&mut doc).set(
        "Names",
        dictionary! { "Dests" => tree, "JavaScript" => script },
    );
    catalog(&mut doc).set("Dests", dictionary! { "old" => place() });
    let base = dictionary! { "Base" => text("https://example.com/") };
    catalog(&mut doc).set("URI", base);
    let web = doc.add_object(uri("https://example.com/a?b=c:d"));
    let targets = [
        dictionary! { "A" => web },
        dictionary! { "A" => uri("mailto:ada@example.com") },
        dictionary! { "A" => uri("page.html?a=b:c") },
        dictionary! { "A" => dictionary! { "S" => "GoTo", "D" => place() } },
        dictionary! { "A" => dictionary! { "S" => "GoTo", "D" => text("chapter") } },
        dictionary! { "Dest" => place() },
        dictionary! { "Dest" => "old" },
    ];
    for target in &targets {
        add_annotation(&mut doc, 1, link(target.clone()));
    }
    let items = set_outline(&mut doc, targets.to_vec());

    let flat = flat(&doc);
    let list = flat
        .get_page_annotations(flat.get_pages()[&1])
        .expect("the links");
    assert_eq!(list.len(), targets.len());
    let outline = items
        .iter()
        .map(|id| flat.get_dictionary(*id).expect("an item"));
    for (target, holder) in targets.iter().zip(list).chain(targets.iter().zip(outline)) {
        for (key, value) in target {
            assert_eq!(holder.get(key).expect("an entry"), value);
        }
    }
    assert_eq!(object(&flat, web), object(&doc, web));
    assert_eq!(object(&flat, leaf), object(&doc, leaf));
    let names = flat
        .catalog()
        .and_then(|catalog| flat.get_dict_in_dict(catalog, b"Names"));
    assert_eq!(names.expect("the names").len(), 1);
    assert!(flat.catalog().expect("the catalog").has(b"Dests"));
    assert!(flat.catalog().expect("the catalog").has(b"URI"));
}

/// Without a base on the web, a relative address leads to a file beside the document.
#[test]
fn addresses_of_links() {
    let web = Some("https://example.com/a/");
    // The base, the address, and whether the link stays.
    let table = [
        (None, "http://example.com", true),
        (None, "https://example.com/?a=b:c", true),
        (None, "mailto:ada@example.com", true),
        (None, "page.html", false),
        (None, "../a.exe", false),
        (None, "\\\\server\\share\\a.exe", false),
        (None, "//server/share/a.exe", false),
        (None, "ftp://example.com/a", false),
        (None, "tel:+1", false),
        (None, "file:///a", false),
        (web, "page.html?a=b:c", true),
        (web, "../a.exe", true),
        (web, "\\\\server\\share\\a.exe", false),
        (web, "a\\b", false),
        (web, "file:///a", false),
        (Some("file:///a/"), "page.html", false),
        (Some("a/"), "page.html", false),
        (Some("mailto:a"), "page.html", false),
        (Some("\\\\server\\share"), "page.html", false),
        (Some("file:///a/"), "https://example.com", true),
    ];
    for (base, address, stays) in table {
        let mut doc = one_page();
        if let Some(base) = base {
            catalog(&mut doc).set("URI", dictionary! { "Base" => text(base) });
        }
        add_annotation(&mut doc, 1, link(dictionary! { "A" => uri(address) }));
        let ids = set_outline(&mut doc, vec![dictionary! { "A" => uri(address) }]);
        let flat = flat(&doc);
        let links = flat.get_page_annotations(flat.get_pages()[&1]);
        let item = flat.get_dictionary(ids[0]).expect("the item");
        for holder in links.expect("the link").into_iter().chain([item]) {
            assert_eq!(holder.has(b"A"), stays, "{base:?}, {address}");
        }
        let is_web = base.is_some_and(|base| base.starts_with("https:"));
        assert_eq!(flat.catalog().expect("the catalog").has(b"URI"), is_web);
    }
}

/// Small files in which many objects share a long list, so that looking at it for each of
/// them takes far too long.
#[test]
fn shared_lists_are_not_read_without_end() {
    const COUNT: usize = 5000;
    let small = || Object::from(dictionary! { "X" => 1 });
    type Holder = fn(ObjectId, ObjectId) -> Dictionary;
    let shared: [(&str, Holder); 4] = [
        ("AF", |list, _| dictionary! { "AF" => list }),
        ("AA", |list, _| dictionary! { "AA" => list }),
        (
            "EF",
            |list, _| dictionary! { "F" => text("a"), "EF" => list },
        ),
        ("OCGs", |list, layer| {
            let rule = vec!["Or".into(), layer.into()];
            dictionary! { "Type" => "OCMD", "OCGs" => list, "VE" => rule }
        }),
    ];
    for (case, holder) in shared {
        let mut doc = one_page();
        let layer = common::add_layer(&mut doc, true);
        let list = if matches!(case, "AA" | "EF") {
            let entries = (0..COUNT).map(|at| (format!("K{at}"), small()));
            doc.add_object(entries.collect::<Dictionary>())
        } else {
            let item = if case == "AF" { small() } else { layer.into() };
            doc.add_object(vec![item; COUNT])
        };
        let holders = vec![Object::from(holder(list, layer)); COUNT];
        let holders = doc.add_object(holders);
        common::page_mut(&mut doc, 1).set("PieceInfo", dictionary! { "App" => holders });
        let result = open(&doc).flatten().map(|_| ());
        assert_eq!(result, Err(PdfError::TooComplex), "{case}");
    }
}

/// Forms as appearances, with a line that shows which way is up.
fn look(doc: &mut lopdf::Document, matrix: [f64; 6], color: &str) -> ObjectId {
    let content = format!(
        "{color} rg 0 0 612 792 re f 0 0 0 rg 0 0 300 200 re f \
         BT /F1 200 Tf 50 400 Td (Up) Tj ET"
    );
    add_form(doc, matrix, &content)
}

const UPRIGHT: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

#[test]
fn fields_look_the_same() {
    for rotate in [0, 90, 180, 270] {
        let mut doc = common::document(&[Page {
            crop_box: Some([50.0, 80.0, 500.0, 700.0]),
            rotate: Some(rotate),
            // It ends with another matrix, a clip, text and a colour.
            content: b"BT /F1 12 Tf 72 600 Td (Hello) Tj ET q 2 0 0 2 9 9 cm 0 0 9 9 re W n \
                0 1 0 rg BT /F1 12 Tf"
                .to_vec(),
            ..Default::default()
        }]);
        add_filled_field(&mut doc, 1, [100.0, 100.0, 300.0, 130.0], "Ada Lovelace");
        let (yes, off) = (
            look(&mut doc, UPRIGHT, "1 0 0"),
            look(&mut doc, UPRIGHT, "0 1 0"),
        );
        let states = dictionary! { "Yes" => yes, "Off" => off };
        for (at, state) in ["Yes", "Off"].into_iter().enumerate() {
            let left = 100 + 60 * at as i64;
            let checkbox = dictionary! {
                "FT" => "Btn", "T" => text("box"), "AS" => state,
                "Rect" => rect(left, 200, left + 40, 240),
                "AP" => dictionary! { "N" => states.clone() },
            };
            add_field(&mut doc, 1, checkbox);
        }
        // Without a state that is shown.
        let nothing = dictionary! {
            "FT" => "Btn", "T" => text("nothing"), "AS" => "Off",
            "Rect" => rect(220, 200, 260, 240),
            "AP" => dictionary! { "N" => dictionary! { "Yes" => yes } },
        };
        add_field(&mut doc, 1, nothing);
        let turned = [
            [0.0, 1.0, -1.0, 0.0, 792.0, 0.0],
            [-1.0, 0.0, 0.0, -1.0, 612.0, 792.0],
            [0.5, 0.5, -0.5, 0.5, 7.0, -30.0],
        ];
        for (at, matrix) in turned.into_iter().enumerate() {
            let look = look(&mut doc, matrix, "0 1 1");
            let (left, bottom) = (100 + 80 * at as i64, 300);
            let widget = dictionary! {
                "FT" => "Tx", "T" => text("turned"),
                // Two opposite corners, in any order.
                "Rect" => rect(left + 60, bottom + 50, left, bottom),
                "MK" => dictionary! { "R" => 90 },
                "AP" => dictionary! { "N" => look },
            };
            add_field(&mut doc, 1, widget);
        }
        set_form(&mut doc, &[]);
        assert_same_look(&doc, &format!("rotated by {rotate}"));

        let flat = flat(&doc);
        assert!(!flat.catalog().expect("the catalog").has(b"AcroForm"));
        assert_eq!(active_objects(&flat), Vec::<String>::new());
    }
}

/// Annotations are shown with whatever state the page leaves, and flattened ones aren't.
/// So a page that leaves something is refused.
#[test]
fn fields_look_the_same_whatever_the_page_leaves() {
    let refused = Err(PdfError::CannotRewrite);
    let refused_too = refused.clone();
    // What the page does, and the result.
    let table = [
        ("Q 1 0 0 rg", refused.clone()),
        ("Q 0 0 50 50 re W n", refused.clone()),
        ("Q 0.5 0 0 0.5 0 0 cm", refused.clone()),
        ("Q /Clear gs", refused.clone()),
        ("Q 3 Tr", refused.clone()),
        ("q Q Q 0 0 50 50 re W n q", refused.clone()),
        ("/OC /Hidden BDC", refused.clone()),
        ("/P BMC q", refused.clone()),
        ("/Open Do", refused.clone()),
        ("/Nested Do", refused),
        ("/OC /Hidden BDC EMC", Ok(())),
        ("q 1 0 0 rg /Clear gs 0 0 50 50 re W n", Ok(())),
        ("1 0 0 rg 0 0 50 50 re W", Ok(())),
        ("0 0 50 50 re W*", Ok(())),
        // Viewers don't agree on what these are.
        ("/OC /Hidden BDC E#4dC", refused_too.clone()),
        ("/OC /Hidden BDC -EMC", refused_too.clone()),
        ("/OC /Hidden BDC endstream EMC", refused_too),
    ];
    for (content, expected) in table {
        for has_field in [true, false] {
            let mut doc = common::document(&[page(content)]);
            let layer = common::add_layer(&mut doc, false);
            let hidden = dictionary! { "Properties" => dictionary! { "Hidden" => layer } };
            common::add_resource(&mut doc, 1, "Properties", "Hidden", layer);
            let clear = dictionary! { "ca" => 0, "CA" => 0 };
            common::add_resource(&mut doc, 1, "ExtGState", "Clear", clear);
            if content.contains("Do") {
                let open = add_form(&mut doc, UPRIGHT, "/OC /Hidden BDC");
                let stream = doc.get_object_mut(open).and_then(Object::as_stream_mut);
                stream.expect("the form").dict.set("Resources", hidden);
                let nested = add_form(&mut doc, UPRIGHT, "/Open Do");
                let inner = dictionary! { "XObject" => dictionary! { "Open" => open } };
                let stream = doc.get_object_mut(nested).and_then(Object::as_stream_mut);
                stream.expect("the form").dict.set("Resources", inner);
                common::add_resource(&mut doc, 1, "XObject", "Open", open);
                common::add_resource(&mut doc, 1, "XObject", "Nested", nested);
            }
            // A border isn't on a page image, so the state of the page doesn't matter.
            let style = dictionary! { "BS" => dictionary! { "W" => 2 } };
            add_annotation(&mut doc, 1, link(style));
            if has_field {
                // The first path is small: a clip that waits for one would hide the second.
                let content = "0 1 0 rg 0 0 99 99 re f 0 0 1 rg 300 400 200 200 re f";
                let look = add_form(&mut doc, UPRIGHT, content);
                common::add_widget(&mut doc, 1, [100.0, 100.0, 300.0, 200.0], look);
            }
            let result = open(&doc).flatten().map(|_| ());
            // But the form is there, and could reach even a border.
            let is_unclear = content.contains("E#")
                || content.ends_with("-EMC")
                || content.contains("endstream");
            let is_checked = has_field || content.contains("Do") || is_unclear;
            let expected = if is_checked { expected.clone() } else { Ok(()) };
            assert_eq!(result, expected, "{content}, field: {has_field}");
            if has_field && expected.is_ok() {
                // Without the border, which only the flattened file shows.
                common::page_mut(&mut doc, 1)
                    .get_mut(b"Annots")
                    .and_then(Object::as_array_mut)
                    .expect("the list")
                    .remove(0);
                assert_same_look(&doc, content);
            }
        }
    }
}

/// Nothing that a page draws may reach what is drawn into it, not even a border. Whether
/// something uses it is not for us to say, since viewers differ.
#[test]
fn nested_content_that_leaves_something() {
    let refused = Err(PdfError::CannotRewrite);
    let contents = common::LEAVING
        .iter()
        .map(|content| (content, refused.clone()));
    let contents = contents.chain(common::BALANCED.iter().map(|content| (content, Ok(()))));
    for (content, expected) in contents {
        for way in common::WAYS {
            for drawn in ["field", "border", "nothing"] {
                for is_used in [true, false] {
                    let mut doc = one_page();
                    let operators = common::nest(&mut doc, way, content);
                    if is_used {
                        let stream = Stream::new(Dictionary::new(), operators.into());
                        let stream = doc.add_object(stream);
                        common::page_mut(&mut doc, 1).set("Contents", stream);
                    }
                    let place = [100.0, 100.0, 300.0, 200.0];
                    if drawn == "field" {
                        let look = look(&mut doc, UPRIGHT, "0 1 0");
                        common::add_widget(&mut doc, 1, place, look);
                    }
                    if drawn == "border" {
                        let style = dictionary! { "BS" => dictionary! { "W" => 2 } };
                        add_annotation(&mut doc, 1, link(style));
                    }
                    let result = open(&doc).flatten().map(|_| ());
                    let case = format!("{content}, {way}, {drawn}, used: {is_used}");
                    assert_eq!(result, expected, "{case}");
                    if drawn == "field" && expected.is_ok() {
                        assert_same_look(&doc, &case);
                    }
                }
            }
        }
    }
}

/// One appearance can't reach the next one either.
#[test]
fn appearances_that_leave_something() {
    let refused = Err(PdfError::CannotRewrite);
    for (contents, expected) in [
        (common::LEAVING.as_slice(), refused),
        (common::BALANCED.as_slice(), Ok(())),
    ] {
        for content in contents {
            for way in [None, Some("form"), Some("glyph"), Some("mask")] {
                let mut doc = one_page();
                // Found on the page, since the appearance has no names of its own.
                let inner = common::nest(&mut doc, way.unwrap_or("form"), content);
                let inner = if way.is_some() { inner } else { content };
                let first = add_form(&mut doc, UPRIGHT, &format!("0 0 9 9 re f {inner}"));
                let stream = doc.get_object_mut(first).and_then(Object::as_stream_mut);
                stream.expect("the form").dict.remove(b"Resources");
                common::add_widget(&mut doc, 1, [10.0, 10.0, 90.0, 40.0], first);
                let second = look(&mut doc, UPRIGHT, "0 1 0");
                common::add_widget(&mut doc, 1, [100.0, 100.0, 300.0, 200.0], second);
                let result = open(&doc).flatten().map(|_| ());
                assert_eq!(result, expected, "{content}, {way:?}");
            }
        }
    }
}

/// Some viewers look for a name that a form doesn't have in what draws the form.
#[test]
fn names_that_only_other_viewers_find() {
    for (content, expected) in [("Q Q Q", Err(PdfError::CannotRewrite)), ("q", Ok(()))] {
        for place in ["page", "form", "glyph"] {
            let mut doc = one_page();
            let hidden = add_form(&mut doc, UPRIGHT, content);
            // It has resources, without this name.
            let user = add_form(&mut doc, UPRIGHT, "/X Do");
            let drawn = match place {
                "page" => {
                    common::add_resource(&mut doc, 1, "XObject", "X", hidden);
                    user
                }
                "form" => {
                    let outer = add_form(&mut doc, UPRIGHT, "/User Do");
                    let names = dictionary! { "User" => user, "X" => hidden };
                    let stream = doc.get_object_mut(outer).and_then(Object::as_stream_mut);
                    let dict = &mut stream.expect("the form").dict;
                    dict.set("Resources", dictionary! { "XObject" => names });
                    outer
                }
                _ => {
                    common::add_resource(&mut doc, 1, "XObject", "X", hidden);
                    let glyph = Stream::new(Dictionary::new(), b"9 0 d0 /X Do".to_vec());
                    let glyph = doc.add_object(glyph);
                    let mut font = common::type3_font(&mut doc);
                    font.set("CharProcs", dictionary! { "a" => glyph });
                    font.set("Resources", Dictionary::new());
                    common::add_resource(&mut doc, 1, "Font", "T", font);
                    add_form(&mut doc, UPRIGHT, "")
                }
            };
            common::add_resource(&mut doc, 1, "XObject", "F", drawn);
            let text = Stream::new(Dictionary::new(), b"/F Do BT /T 9 Tf (a) Tj ET".to_vec());
            let text = doc.add_object(text);
            common::page_mut(&mut doc, 1).set("Contents", text);
            let look = look(&mut doc, UPRIGHT, "0 1 0");
            common::add_widget(&mut doc, 1, [100.0, 100.0, 300.0, 200.0], look);
            let result = open(&doc).flatten().map(|_| ());
            assert_eq!(result, expected, "{content}, {place}");
        }
    }
}

/// A page can replace the colours of the device, but not in hayro. All viewers show what
/// the page images show, so also of what the page has itself.
#[test]
fn colors_of_the_device_stay() {
    for has_resources in [true, false] {
        let mut doc = one_page();
        common::add_white_defaults(&mut doc);
        let image = common::add_image(&mut doc, 1, 1, vec![0, 0, 0]);
        common::add_resource(&mut doc, 1, "XObject", "Image", image);
        let content = "q 50 0 0 50 400 100 cm /Image Do Q 0 g 400 200 50 50 re f";
        let content = doc.add_object(Stream::new(Dictionary::new(), content.into()));
        common::page_mut(&mut doc, 1).set("Contents", content);
        // Something that is only called like a colour space stays.
        let form = add_form(&mut doc, UPRIGHT, "0 1 0 rg 0 0 50 50 re f");
        common::add_resource(&mut doc, 1, "XObject", "DefaultRGB", form);
        let look = look(&mut doc, UPRIGHT, "0 1 0");
        let spaces = dictionary! { "DefaultGray" => "DeviceGray", "Other" => "DeviceGray" };
        let stream = doc.get_object_mut(look).and_then(Object::as_stream_mut);
        let dict = &mut stream.expect("the form").dict;
        dict.remove(b"Resources");
        if has_resources {
            dict.set("Resources", dictionary! { "ColorSpace" => spaces });
        }
        common::add_widget(&mut doc, 1, [100.0, 100.0, 300.0, 200.0], look);
        assert_same_look(&doc, "colours");
        let flat = flat(&doc);
        let bytes = flatten(&doc).bytes;
        let count = |name: &[u8]| {
            bytes
                .windows(name.len())
                .filter(|part| *part == name)
                .count()
        };
        assert_eq!(count(b"/DefaultGray"), 0);
        assert_eq!(count(b"/DefaultCMYK"), 0);
        // The form.
        assert_eq!(count(b"/DefaultRGB"), 1);
        assert_eq!(count(b"/Other"), usize::from(has_resources));
        assert!(!flat.objects.is_empty());
    }
}

/// Some viewers take `null` for resources that are empty, and show nothing of the form.
#[test]
fn resources_without_a_value_are_gone() {
    for value in [Object::Null, Object::Reference((9999, 0))] {
        let mut doc = one_page();
        let image = common::add_image(&mut doc, 1, 1, vec![0, 0, 0]);
        common::add_resource(&mut doc, 1, "XObject", "Image", image);
        let look = add_form(&mut doc, UPRIGHT, "200 0 0 100 0 0 cm /Image Do");
        let stream = doc.get_object_mut(look).and_then(Object::as_stream_mut);
        let dict = &mut stream.expect("the form").dict;
        dict.set("Resources", value);
        common::add_widget(&mut doc, 1, [100.0, 100.0, 300.0, 200.0], look);
        assert_same_look(&doc, "null");
        let flat = flat(&doc);
        let form = flat.get_object(look).and_then(Object::as_stream);
        let form = &form.expect("the form").dict;
        assert!(!form.has(b"Resources"), "{form:?}");
    }
}

/// What only some viewers find is refused, whatever leads to it.
#[test]
fn hidden_ways_to_content() {
    for (way, mut doc) in common::hidden_ways() {
        let look = look(&mut doc, UPRIGHT, "0 1 0");
        common::add_widget(&mut doc, 1, [100.0, 100.0, 300.0, 200.0], look);
        for _ in 0..3 {
            let result = open(&doc).flatten().map(|_| ());
            assert_eq!(result, Err(PdfError::CannotRewrite), "{way}");
        }
    }
    let result = open(&common::other_streams()).flatten().map(|_| ());
    assert_eq!(result, Ok(()));
}

/// Many ways to the same content cost no more than one.
#[test]
fn shared_content_is_read_once() {
    let mut doc = one_page();
    let content = "q Q ".repeat(1_000_000);
    let shared = add_form(&mut doc, UPRIGHT, &content);
    for at in 0..2_000 {
        let names = dictionary! { "XObject" => dictionary! { "X" => shared } };
        let form = add_form(&mut doc, UPRIGHT, "/X Do");
        let stream = doc.get_object_mut(form).and_then(Object::as_stream_mut);
        stream.expect("the form").dict.set("Resources", names);
        common::add_resource(&mut doc, 1, "XObject", &format!("F{at}"), form);
    }
    assert_eq!(open(&doc).flatten().map(|_| ()), Ok(()));

    // More than the limit, in a few bytes. The second step leaves nothing of it.
    let mut doc = one_page();
    let mut bomb = Stream::new(Dictionary::new(), vec![b' '; 200_000_000]);
    bomb.compress().expect("the data");
    let filters: Vec<Object> = vec!["FlateDecode".into(), "ASCIIHexDecode".into()];
    bomb.dict.set("Filter", filters);
    let bomb = doc.add_object(bomb);
    common::add_resource(&mut doc, 1, "XObject", "X", bomb);
    let result = open(&doc).flatten().map(|_| ());
    assert_eq!(result, Err(PdfError::TooComplex));
}

/// A page can't draw a flattened field a second time, by guessing its name.
#[test]
fn names_of_forms_cannot_be_guessed() {
    let guesses: String = (0..9)
        .map(|at| format!("q 0.5 0 0 0.5 300 500 cm /Signxline{at} Do Q "))
        .collect();
    let mut doc = common::document(&[page(&guesses)]);
    let look = look(&mut doc, UPRIGHT, "0 1 0");
    common::add_widget(&mut doc, 1, [100.0, 100.0, 300.0, 200.0], look);
    assert_same_look(&doc, "guessed");
}

/// An appearance without fonts of its own uses those of the page, and one that isn't
/// marked as a form is drawn too.
#[test]
fn incomplete_appearances_look_the_same() {
    let mut doc = one_page();
    let content = b"BT /F1 18 Tf 4 9 Td (Ada) Tj ET".to_vec();
    let look = dictionary! { "BBox" => rect(0, 0, 100, 30) };
    let look = doc.add_object(Stream::new(look, content));
    common::add_widget(&mut doc, 1, [100.0, 100.0, 200.0, 130.0], look);
    assert_same_look(&doc, "incomplete");
    let image = render(flatten(&doc).bytes, 1);
    let ink = (100..150).any(|x| pixel_at(&image, 1.0, f64::from(x), 675.0) != WHITE);
    assert!(ink, "the text isn't drawn");
}

#[test]
fn pages_can_share_everything() {
    let mut doc = common::document(&[page(""), page(""), page("")]);
    let resources = common::page_mut(&mut doc, 1)
        .get(b"Resources")
        .expect("resources")
        .clone();
    let resources = doc.add_object(resources);
    let look = look(&mut doc, UPRIGHT, "1 0 0");
    let stamp = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Stamp", "Rect" => rect(100, 100, 200, 200),
        "AP" => dictionary! { "N" => look },
    });
    let web = link(
        dictionary! { "A" => uri("https://example.com"), "C" => vec![1.into(), 0.into(), 0.into()], "Border" => rect(0, 0, 3, 0)[..3].to_vec() },
    );
    let web = doc.add_object(web);
    let list = doc.add_object(vec![Object::from(stamp), Object::from(web), Object::Null]);
    for number in 1..=3 {
        let page = common::page_mut(&mut doc, number);
        page.set("Annots", list);
        page.set("Resources", resources);
    }
    let flat = flat(&doc);
    for (number, id) in flat.get_pages() {
        let links = flat.get_page_annotations(id).expect("the links");
        assert_eq!(links.len(), 1, "page {number}");
        let image = render(common::save_classic(flat.clone()), number);
        assert_eq!(
            pixel_at(&image, 1.0, 190.0, 602.0),
            [255, 0, 0, 255],
            "page {number}"
        );
        assert_eq!(
            pixel_at(&image, 1.0, 73.0, 80.0),
            [255, 0, 0, 255],
            "page {number}"
        );
    }
}

#[test]
fn field_without_appearance() {
    let refused = Err(PdfError::FieldWithoutAppearance);
    let add = |entries: Dictionary| {
        let mut doc = one_page();
        add_field(&mut doc, 1, entries);
        open(&doc).flatten().map(|flat| flat.attachments_removed)
    };
    let stream = |dict: Dictionary, content: &str| {
        let mut doc = one_page();
        let look = doc.add_object(Stream::new(dict, content.into()));
        common::add_widget(&mut doc, 1, [100.0, 100.0, 200.0, 130.0], look);
        open(&doc).flatten().map(|flat| flat.attachments_removed)
    };
    let empty = || dictionary! { "N" => Dictionary::new() };

    assert_eq!(add(dictionary! { "FT" => "Tx" }), refused);
    assert_eq!(
        add(dictionary! { "FT" => "Tx", "AP" => Dictionary::new() }),
        refused
    );
    let missing = dictionary! { "FT" => "Btn", "AS" => "Yes", "AP" => empty() };
    assert_eq!(add(missing), refused);
    // No box, a box without a size, and data that can't be read.
    assert_eq!(stream(Dictionary::new(), "0 0 9 9 re f"), refused);
    let flat = dictionary! { "BBox" => rect(0, 0, 0, 0) };
    assert_eq!(stream(flat.clone(), "0 0 9 9 re f"), refused);
    let broken = dictionary! { "BBox" => rect(0, 0, 9, 9), "Filter" => "DCTDecode" };
    assert_eq!(stream(broken, "0 0 9 9 re f"), refused);

    // There is nothing to see of these.
    assert_eq!(stream(flat, ""), Ok(0));
    // A button that is off, if there is something to see when it is on.
    let table: [(&[(&str, &str)], _); 7] = [
        (&[("Yes", "usable")], Ok(0)),
        // The other one could show something in another viewer.
        (
            &[("Yes", "usable"), ("No", "broken")],
            Err(PdfError::CannotRewrite),
        ),
        (&[("Yes", "usable"), ("Off", "null")], Ok(0)),
        (&[], refused.clone()),
        (&[("Yes", "null")], refused.clone()),
        (&[("Yes", "broken")], refused.clone()),
        (&[("Off", "broken"), ("Yes", "usable")], refused.clone()),
    ];
    for (looks, expected) in table {
        let mut doc = one_page();
        let mut states = Dictionary::new();
        for (state, kind) in looks {
            let mut dict = dictionary! { "BBox" => rect(0, 0, 9, 9) };
            if *kind == "broken" {
                dict.set("Filter", "DCTDecode");
            }
            let look = doc.add_object(Stream::new(dict, b"0 0 9 9 re f".to_vec()));
            let look = if *kind == "null" {
                Object::Null
            } else {
                look.into()
            };
            states.set(*state, look);
        }
        let states = dictionary! { "N" => states };
        let button = dictionary! { "FT" => "Btn", "AS" => "Off", "AP" => states };
        add_field(&mut doc, 1, button);
        let result = open(&doc).flatten().map(|flat| flat.attachments_removed);
        assert_eq!(result, expected, "{looks:?}");
    }
    for flags in [2, 32, 2 + 4] {
        assert_eq!(
            add(dictionary! { "FT" => "Tx", "F" => flags }),
            Ok(0),
            "{flags}"
        );
    }
    assert_eq!(
        add(dictionary! { "FT" => "Sig", "Rect" => rect(0, 0, 0, 0) }),
        Ok(0)
    );

    // A hidden one is deleted and not shown.
    let mut doc = one_page();
    let look = look(&mut doc, UPRIGHT, "1 0 0");
    let hidden = dictionary! { "F" => 2, "AP" => dictionary! { "N" => look } };
    add_field(&mut doc, 1, hidden);
    assert_same_look(&doc, "hidden");
    assert_eq!(active_objects(&self::flat(&doc)), Vec::<String>::new());
}

#[test]
fn annotation_without_appearance() {
    for (subtype, expected) in [
        ("Text", Err(PdfError::AnnotationWithoutAppearance)),
        ("FileAttachment", Err(PdfError::AnnotationWithoutAppearance)),
        // The window of a comment, which no viewer prints.
        ("Popup", Ok(false)),
    ] {
        let mut doc = one_page();
        let note = dictionary! { "Subtype" => subtype, "Rect" => rect(9, 9, 40, 40) };
        add_annotation(&mut doc, 1, note);
        let result = open(&doc).flatten().map(|flat| flat.claim_removed);
        assert_eq!(result, expected, "{subtype}");
    }
}

/// Nobody knows where it is, so it can't be drawn. Only a hidden one is just removed.
#[test]
fn annotations_without_a_place() {
    let field = Err(PdfError::FieldWithoutAppearance);
    let other = Err(PdfError::AnnotationWithoutAppearance);
    let bad: [Option<Object>; 5] = [
        None,
        Some(Object::Null),
        Some(vec![1.into(), 2.into(), 3.into()].into()),
        Some(vec![Object::from("a"), 2.into(), 3.into(), 4.into()].into()),
        Some(text("a")),
    ];
    for (subtype, expected) in [("Widget", field), ("Stamp", other.clone()), ("Link", other)] {
        for place in &bad {
            for hidden in [false, true] {
                let mut doc = one_page();
                let flags = if hidden { 2 } else { 4 };
                let id = annotation(&mut doc, subtype, dictionary! { "F" => flags });
                let dict = doc.get_dictionary_mut(id).expect("the annotation");
                dict.remove(b"Rect");
                if let Some(place) = place {
                    dict.set("Rect", place.clone());
                }
                let expected = if hidden { Ok(()) } else { expected.clone() };
                let result = open(&doc).flatten().map(|_| ());
                assert_eq!(result, expected, "{subtype}, {place:?}, hidden: {hidden}");
            }
        }
    }
}

#[test]
fn annotations_become_part_of_the_page() {
    let mut doc = one_page();
    for subtype in ["Stamp", "Highlight", "Ink", "FreeText", "Watermark"] {
        annotation(&mut doc, subtype, Dictionary::new());
    }
    assert_same_look(&doc, "annotations");
    let flat = flat(&doc);
    let page = flat.get_dictionary(flat.get_pages()[&1]).expect("the page");
    assert!(!page.has(b"Annots"));
}

/// The border of a link is drawn into the page. Page images don't show it.
#[test]
fn borders_of_links_are_drawn() {
    let color = vec![Object::from(1), 0.into(), 0.into()];
    let red = [255, 0, 0, 255];
    let border = |width: i64| rect(0, 0, width, 0)[..3].to_vec();
    let style = |style: &str| dictionary! { "W" => 4, "S" => style };
    // The middle of the left and of the bottom side.
    let table = [
        (
            dictionary! { "Border" => border(4), "C" => color.clone() },
            red,
            red,
        ),
        (
            dictionary! { "BS" => style("S"), "C" => color.clone() },
            red,
            red,
        ),
        (
            dictionary! { "BS" => style("U"), "C" => color.clone() },
            WHITE,
            red,
        ),
        (
            dictionary! { "Border" => border(4) },
            [0, 0, 0, 255],
            [0, 0, 0, 255],
        ),
        // The style comes before the older entry.
        (
            dictionary! { "Border" => border(4), "BS" => dictionary! { "W" => 0 } },
            WHITE,
            WHITE,
        ),
        (dictionary! { "Border" => border(0) }, WHITE, WHITE),
        // No colour is no border, and viewers draw none if nothing asks for it.
        (
            dictionary! { "Border" => border(4), "C" => Vec::<Object>::new() },
            WHITE,
            WHITE,
        ),
        (Dictionary::new(), WHITE, WHITE),
        (
            dictionary! { "Border" => border(4), "F" => 2 },
            WHITE,
            WHITE,
        ),
    ];
    for (entries, left, bottom) in table {
        let mut doc = common::document(&[page("")]);
        add_annotation(&mut doc, 1, link(entries.clone()));
        let flat = flatten(&doc).bytes;
        let image = render(flat.clone(), 1);
        assert_eq!(pixel_at(&image, 1.0, 74.0, 77.0), left, "{entries:?}");
        assert_eq!(pixel_at(&image, 1.0, 122.0, 90.0), bottom, "{entries:?}");

        let flat = lopdf::Document::load_mem(&flat).expect("a readable file");
        for link in flat
            .get_page_annotations(flat.get_pages()[&1])
            .expect("links")
        {
            let border = link.get(b"Border").and_then(Object::as_array);
            assert_eq!(border.expect("a border"), &border_of_nothing());
            assert!(
                ["BS", "C", "AP"]
                    .iter()
                    .all(|key| !link.has(key.as_bytes()))
            );
        }
    }
}

fn border_of_nothing() -> Vec<Object> {
    vec![0.into(), 0.into(), 0.into()]
}

#[test]
fn a_dashed_border_has_gaps() {
    let mut doc = common::document(&[page("")]);
    let style = dictionary! { "W" => 4, "S" => "D", "D" => vec![10.into(), 10.into()] };
    add_annotation(&mut doc, 1, link(dictionary! { "BS" => style }));
    let image = render(flatten(&doc).bytes, 1);
    let bottom = (80..160).map(|x| pixel_at(&image, 1.0, f64::from(x), 90.0));
    let (ink, gaps): (Vec<_>, Vec<_>) = bottom.partition(|pixel| *pixel != WHITE);
    assert!(
        ink.len() > 20 && gaps.len() > 20,
        "{} and {}",
        ink.len(),
        gaps.len()
    );
}

/// Very short dashes would all be written as 0, which is no valid list of dashes.
#[test]
fn dashes_that_are_too_short_are_a_line() {
    for (dash, is_solid) in [(0.0004, true), (0.0006, false), (-0.0, true)] {
        let mut doc = one_page();
        let style = dictionary! { "S" => "D", "D" => vec![Object::Real(dash), 0.into()] };
        add_annotation(&mut doc, 1, link(dictionary! { "BS" => style }));
        let flat = flat(&doc);
        let page = flat.get_pages()[&1];
        let content = flat.get_page_content(page);
        let content = String::from_utf8(content).expect("the content");
        assert_eq!(content.contains("\n[] 0 d"), is_solid, "{content}");
        assert!(!content.contains("[0.000 0.000]"), "{content}");
    }
}

/// Links can share a long list, and a list that was read is read again for each.
#[test]
fn shared_borders_are_not_read_without_end() {
    let cases = [
        "dashes",
        "border",
        "dashes of a border",
        "color",
        "states",
        "annotation",
    ];
    for case in cases {
        let mut doc = one_page();
        let long = doc.add_object(vec![Object::from(1); 200_000]);
        let style = dictionary! { "S" => "D", "D" => long };
        let style = doc.add_object(style);
        let mut annotation = link(Dictionary::new());
        match case {
            "dashes" => annotation.set("BS", style),
            "border" => annotation.set("Border", long),
            "dashes of a border" => {
                let border = vec![0.into(), 0.into(), 1.into(), long.into()];
                annotation.set("Border", border);
            }
            "annotation" => annotation.set("Border", vec![Object::from(1); 200_000]),
            "color" => {
                annotation.set("BS", dictionary! { "W" => 1 });
                annotation.set("C", long);
            }
            _ => {
                let look = add_form(&mut doc, UPRIGHT, "0 0 9 9 re f");
                let states = (0..20_000).map(|at| (format!("S{at}"), Object::from(look)));
                let states = doc.add_object(states.collect::<Dictionary>());
                annotation.set("Subtype", "Widget");
                annotation.set("AS", "Off");
                annotation.set("AP", dictionary! { "N" => states });
            }
        }
        let count = if case == "annotation" { 1 } else { 2_000 };
        let list: Vec<Object> = (0..count)
            .map(|_| doc.add_object(annotation.clone()).into())
            .collect();
        // One link again and again, with a list of its own.
        let list = if case == "annotation" {
            vec![list[0].clone(); 2_000]
        } else {
            list
        };
        common::page_mut(&mut doc, 1).set("Annots", list);
        let result = open(&doc).flatten().map(|_| ());
        assert_eq!(result, Err(PdfError::TooComplex), "{case}");
    }
}

/// Nothing but what is asked for. The comparison in `rewrite.rs` checks every file that
/// is written, and this checks it from outside for one that has a bit of everything.
#[test]
fn only_that_changed() {
    let mut doc = common::document(&[page("q 1 0 0 rg 9 9 9 9 re f Q"), Page::default()]);
    let image = common::add_image(&mut doc, 1, 1, vec![1, 2, 3]);
    common::add_resource(&mut doc, 1, "XObject", "Im1", image);
    add_filled_field(&mut doc, 1, [100.0, 100.0, 200.0, 130.0], "Ada");
    let script = doc.add_object(javascript());
    catalog(&mut doc).set("OpenAction", script);
    catalog(&mut doc).set("Lang", text("en"));
    catalog(&mut doc).set("ViewerPreferences", dictionary! { "HideToolbar" => true });
    common::add_layer(&mut doc, true);
    set_outline(&mut doc, vec![dictionary! { "Dest" => "a" }]);
    let info = doc.add_object(dictionary! { "Title" => text("A title") });
    doc.trailer.set("Info", info);

    let flat = flat(&doc);
    let pages = doc.get_pages();
    let root = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .expect("the root");
    let list = doc
        .get_dictionary(pages[&1])
        .and_then(|page| page.get(b"Annots"));
    let field = list.and_then(Object::as_array).expect("a list")[0]
        .as_reference()
        .ok();
    let look = doc
        .get_dictionary(field.expect("a field"))
        .and_then(|field| field.get(b"AP"));
    let look = look
        .and_then(Object::as_dict)
        .and_then(|look| look.get(b"N"));
    let look = look.and_then(Object::as_reference).expect("an appearance");
    for (id, object) in &doc.objects {
        let after = flat.objects.get(id);
        if *id == script || Some(*id) == field {
            assert_eq!(after, None, "{id:?}");
        } else if *id == pages[&1] || *id == root {
            let (before, after) = (object.as_dict(), after.expect("an object").as_dict());
            let (before, after) = (before.expect("a page"), after.expect("a page"));
            let exempt: &[&[u8]] = if *id == root {
                &[b"OpenAction"]
            } else {
                &[b"Contents", b"Resources", b"Annots"]
            };
            let others = |dict: &Dictionary| {
                let mut dict = dict.clone();
                for key in exempt {
                    dict.remove(key);
                }
                dict
            };
            assert_eq!(others(before), others(after));
        } else {
            let (Some(Object::Stream(after)), Object::Stream(before)) = (after, object) else {
                assert_eq!(after, Some(object), "{id:?}");
                continue;
            };
            assert_eq!(after.content, before.content, "{id:?}");
            assert_eq!(after.dict, before.dict, "{id:?}");
        }
    }
    assert!(flat.objects.contains_key(&look));
    // The second page keeps its content as it is, and the first one gets two streams.
    let contents = |page: u32| flat.get_page_contents(pages[&page]).len();
    assert_eq!((contents(1), contents(2)), (3, 1));
}

#[test]
fn a_document_without_anything_stays_as_it_is() {
    let doc = one_page();
    let flat = flat(&doc);
    assert_eq!(flat.objects, doc.objects);
}

#[test]
fn signed_input() {
    let signature = dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "Contents" => text("a"),
        "ByteRange" => rect(0, 1, 2, 3),
    };
    let mut doc = one_page();
    let signature = doc.add_object(signature);
    add_field(
        &mut doc,
        1,
        dictionary! { "FT" => "Sig", "T" => text("a"), "V" => signature },
    );
    assert_eq!(open(&doc).flatten().map(|_| ()), Err(PdfError::Signed));
}

fn set_metadata(doc: &mut lopdf::Document, xmp: Vec<u8>) -> ObjectId {
    let dict = dictionary! { "Type" => "Metadata", "Subtype" => "XML" };
    let metadata = doc.add_object(Stream::new(dict, xmp));
    catalog(doc).set("Metadata", metadata);
    metadata
}

fn metadata(doc: &lopdf::Document) -> Option<Vec<u8>> {
    let metadata = doc
        .catalog()
        .and_then(|catalog| catalog.get_deref(b"Metadata", doc));
    let metadata = metadata.and_then(Object::as_stream).ok()?;
    Some(metadata.get_plain_content().expect("the metadata"))
}

const DESCRIPTION: &str = "<rdf:Description rdf:about=\"\" \
    xmlns:dc=\"http://purl.org/dc/elements/1.1/\" dc:format=\"application/pdf\"/>";

fn xmp(more: &str) -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         {DESCRIPTION}{more}</rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
    )
}

/// Values have no tags, so a claim of PDF/UA isn't true any more either.
#[test]
fn pdfua_claim_is_gone() {
    let ns = "http://www.aiim.org/pdfua/ns/id/";
    let claim = format!(
        "<rdf:Description rdf:about=\"\" xmlns:pdfuaid=\"{ns}\"><pdfuaid:part>1</pdfuaid:part>\
         </rdf:Description>"
    );
    let both =
        claim.clone() + "<rdf:Description xmlns:p='http://www.aiim.org/pdfa/ns/id/' p:part='3'/>";
    for claim in [claim, both] {
        let mut doc = one_page();
        set_metadata(&mut doc, xmp(&claim).into_bytes());
        let flat = flatten(&doc);
        assert!(flat.claim_removed);
        let flat = lopdf::Document::load_mem(&flat.bytes).expect("a readable file");
        let left = String::from_utf8(metadata(&flat).expect("metadata")).expect("UTF-8");
        assert!(!left.contains("part"), "{left}");
        assert!(left.contains(DESCRIPTION), "{left}");
    }
}

#[test]
fn pdfa_claim_is_gone() {
    let ns = "http://www.aiim.org/pdfa/ns/id/";
    let elements = format!(
        "<rdf:Description rdf:about=\"\" xmlns:pdfaid=\"{ns}\"><pdfaid:part>2</pdfaid:part>\
         <pdfaid:conformance>B</pdfaid:conformance></rdf:Description>"
    );
    let attributes = format!(
        "<rdf:Description xmlns:q='{ns}' q:part='3'\n q:conformance = \"U\" rdf:about=''/>"
    );
    for claim in [&elements, &attributes] {
        let mut doc = one_page();
        set_metadata(&mut doc, xmp(claim).into_bytes());
        let flat = flatten(&doc);
        assert!(flat.claim_removed);
        let flat = lopdf::Document::load_mem(&flat.bytes).expect("a readable file");
        let left = String::from_utf8(metadata(&flat).expect("metadata")).expect("UTF-8");
        for word in ["part", "conformance"] {
            assert!(!left.contains(word), "{left}");
        }
        assert!(left.contains(DESCRIPTION), "{left}");
    }

    // Another encoding, and one that can't be read but looks like a claim.
    let wide: Vec<u8> = xmp(&elements)
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let broken = format!("<a><b {ns}").into_bytes();
    for xmp in [wide, broken] {
        let mut doc = one_page();
        set_metadata(&mut doc, xmp);
        let flat = flatten(&doc);
        assert!(flat.claim_removed);
        let flat = lopdf::Document::load_mem(&flat.bytes).expect("a readable file");
        let left = String::from_utf8(metadata(&flat).unwrap_or_default()).expect("UTF-8");
        assert!(!left.contains("conformance"), "{left}");
    }

    // Without a claim, nothing changes.
    let mut doc = one_page();
    set_metadata(&mut doc, xmp("").into_bytes());
    let flat = flatten(&doc);
    assert!(!flat.claim_removed);
    let flat = lopdf::Document::load_mem(&flat.bytes).expect("a readable file");
    assert_eq!(metadata(&flat), Some(xmp("").into_bytes()));
}

#[test]
fn tags_stay() {
    let mut doc = common::document(&[page("/P <</MCID 0>> BDC BT /F1 12 Tf (A) Tj ET EMC")]);
    let web = doc.add_object(link(
        dictionary! { "A" => uri("https://a.b"), "StructParent" => 1 },
    ));
    add_annotation(&mut doc, 1, web);
    let page = doc.get_pages()[&1];
    let root = doc.new_object_id();
    let paragraph = doc.add_object(dictionary! {
        "Type" => "StructElem", "S" => "P", "P" => root, "Pg" => page, "K" => 0,
    });
    let reference = dictionary! { "Type" => "OBJR", "Obj" => web, "Pg" => page };
    let element = doc.add_object(dictionary! {
        "Type" => "StructElem", "S" => "Link", "P" => root, "K" => reference,
        "A" => dictionary! { "O" => "Layout", "Placement" => "Block" },
    });
    let numbers = vec![
        0.into(),
        vec![paragraph.into()].into(),
        1.into(),
        element.into(),
    ];
    let tree = dictionary! {
        "Type" => "StructTreeRoot",
        "K" => vec![paragraph.into(), element.into()],
        "ParentTree" => dictionary! { "Nums" => numbers },
        "RoleMap" => dictionary! { "Note" => "P" },
    };
    doc.set_object(root, tree);
    catalog(&mut doc).set("StructTreeRoot", root);
    catalog(&mut doc).set("MarkInfo", dictionary! { "Marked" => true });
    common::page_mut(&mut doc, 1).set("StructParents", 0);

    let flat = flat(&doc);
    for id in [root, paragraph, element] {
        assert_eq!(object(&flat, id), object(&doc, id));
    }
    let catalog = flat.catalog().expect("the catalog");
    assert!(catalog.has(b"StructTreeRoot") && catalog.has(b"MarkInfo"));
    let link = flat.get_dictionary(web).expect("the link");
    assert_eq!(link.get(b"StructParent").ok(), Some(&Object::from(1)));
}

type Change = fn(&mut lopdf::Document, ObjectId, &mut Dictionary);

/// Whether a layer that is on, or off, is refused after the change to the properties.
#[test]
fn layers_that_depend_on_more_than_the_default_view() {
    fn usage(doc: &mut lopdf::Document, layer: ObjectId, category: &str, usage: Dictionary) {
        let layer = doc.get_dictionary_mut(layer).expect("the layer");
        layer.set("Usage", dictionary! { category => usage });
    }
    fn set_automatic(layer: ObjectId, properties: &mut Dictionary, category: &str) {
        let states = dictionary! {
            "Event" => "View", "OCGs" => vec![layer.into()],
            "Category" => vec![Object::from(category)],
        };
        let default = properties.get_mut(b"D").and_then(Object::as_dict_mut);
        default
            .expect("the default view")
            .set("AS", vec![states.into()]);
    }
    fn view(properties: &mut Dictionary, view: Dictionary) {
        properties.set("Configs", vec![view.into()]);
    }
    fn expression(doc: &mut lopdf::Document, expression: Vec<Object>, layer: ObjectId) {
        let membership = dictionary! {
            "Type" => "OCMD", "OCGs" => layer, "VE" => expression,
        };
        common::add_resource(doc, 1, "Properties", "MC1", membership);
    }
    // The change, and whether it is refused with the layer on and off.
    let table: &[(&str, bool, bool, Change)] = &[
        ("nothing", false, false, |_, _, _| {}),
        ("no automatic states", false, false, |_, _, properties| {
            let default = properties.get_mut(b"D").and_then(Object::as_dict_mut);
            default
                .expect("the default view")
                .set("AS", Vec::<Object>::new());
        }),
        (
            "usage that nothing applies",
            false,
            false,
            |doc, layer, _| {
                usage(doc, layer, "Print", dictionary! { "PrintState" => "OFF" });
            },
        ),
        (
            "printed otherwise",
            true,
            false,
            |doc, layer, properties| {
                usage(doc, layer, "Print", dictionary! { "PrintState" => "OFF" });
                set_automatic(layer, properties, "Print");
            },
        ),
        ("shown otherwise", false, true, |doc, layer, properties| {
            usage(doc, layer, "View", dictionary! { "ViewState" => "ON" });
            set_automatic(layer, properties, "View");
        }),
        (
            "depends on the zoom",
            true,
            true,
            |doc, layer, properties| {
                usage(doc, layer, "Zoom", dictionary! { "min" => 2 });
                set_automatic(layer, properties, "Zoom");
            },
        ),
        (
            "the same second view",
            true,
            false,
            |_, layer, properties| {
                view(properties, dictionary! { "OFF" => vec![layer.into()] });
            },
        ),
        (
            "second view with all on",
            false,
            true,
            |_, _, properties| {
                view(properties, Dictionary::new());
            },
        ),
        (
            "second view that starts with all off",
            true,
            false,
            |_, _, properties| {
                view(properties, dictionary! { "BaseState" => "OFF" });
            },
        ),
        (
            "second view that changes nothing",
            false,
            false,
            |_, _, properties| {
                view(properties, dictionary! { "BaseState" => "Unchanged" });
            },
        ),
        ("layer for another purpose", false, true, |doc, layer, _| {
            let layer = doc.get_dictionary_mut(layer).expect("the layer");
            layer.set("Intent", "Design");
        }),
        ("the same expression", false, false, |doc, layer, _| {
            expression(doc, vec!["Or".into(), layer.into()], layer);
        }),
        ("another expression", true, true, |doc, layer, _| {
            expression(doc, vec!["Not".into(), layer.into()], layer);
        }),
        ("broken expression", true, true, |doc, layer, _| {
            expression(doc, vec!["Nor".into(), layer.into()], layer);
        }),
    ];
    for (case, with_on, with_off, change) in table {
        for (on, refused) in [(true, *with_on), (false, *with_off)] {
            let mut doc = common::document(&[page("/OC /MC0 BDC 9 9 9 9 re f EMC")]);
            let layer = common::add_layer(&mut doc, on);
            common::add_resource(&mut doc, 1, "Properties", "MC0", layer);
            let properties = catalog(&mut doc).remove(b"OCProperties").expect("layers");
            let mut properties = properties.as_dict().expect("layers").clone();
            change(&mut doc, layer, &mut properties);
            catalog(&mut doc).set("OCProperties", properties);
            let expected = if refused {
                Err(PdfError::LayersNotSupported)
            } else {
                Ok(())
            };
            assert_eq!(
                open(&doc).flatten().map(|_| ()),
                expected,
                "{case}, on: {on}"
            );
        }
    }
}

/// Page images show an annotation whose layer is off, and other viewers don't.
#[test]
fn annotations_on_layers() {
    for on in [true, false] {
        for is_member in [true, false] {
            for (is_hidden, refused) in [(false, !on), (true, false)] {
                let mut doc = one_page();
                let layer = common::add_layer(&mut doc, on);
                let membership = dictionary! { "Type" => "OCMD", "OCGs" => layer };
                let layer = if is_member {
                    doc.add_object(membership)
                } else {
                    layer
                };
                let flags = if is_hidden { 2 } else { 0 };
                let more = dictionary! { "OC" => layer, "F" => flags };
                annotation(&mut doc, "Stamp", more);
                let expected = if refused {
                    Err(PdfError::LayersNotSupported)
                } else {
                    Ok(())
                };
                let case = format!("on: {on}, member: {is_member}, hidden: {is_hidden}");
                assert_eq!(open(&doc).flatten().map(|_| ()), expected, "{case}");
            }
        }

        // The appearance has the layer.
        let mut doc = one_page();
        let layer = common::add_layer(&mut doc, on);
        let form = look(&mut doc, UPRIGHT, "1 0 0");
        let stream = doc.get_object_mut(form).and_then(Object::as_stream_mut);
        stream.expect("the form").dict.set("OC", layer);
        let id = annotation(&mut doc, "Stamp", Dictionary::new());
        let stamp = doc.get_dictionary_mut(id).expect("the annotation");
        stamp.set("AP", dictionary! { "N" => form });
        let flat = open(&doc).flatten().map(|_| ());
        let expected = if on {
            Ok(())
        } else {
            Err(PdfError::LayersNotSupported)
        };
        assert_eq!(flat, expected, "in the appearance, on: {on}");
    }
    // Not an object of its own, so it is no layer that can be looked up.
    let mut doc = one_page();
    let more = dictionary! { "OC" => dictionary! { "Type" => "OCMD" } };
    annotation(&mut doc, "Stamp", more);
    let flat = open(&doc).flatten().map(|_| ());
    assert_eq!(flat, Err(PdfError::LayersNotSupported));
}

/// Loops, and depth that a recursion would not survive.
#[test]
fn hostile_structures_end() {
    let mut doc = one_page();
    // An outline and a tree of names that lead back to themselves.
    let ids = set_outline(&mut doc, vec![Dictionary::new(), Dictionary::new()]);
    let last = doc.get_dictionary_mut(ids[1]).expect("an item");
    last.set("Next", ids[0]);
    last.set("First", ids[1]);
    let tree = doc.new_object_id();
    doc.set_object(tree, dictionary! { "Kids" => vec![tree.into()] });
    catalog(&mut doc).set(
        "Names",
        dictionary! { "Dests" => tree, "EmbeddedFiles" => tree },
    );
    // Actions that follow each other in a circle.
    let action = doc.new_object_id();
    let mut circle = uri("https://example.com");
    circle.set("Next", action);
    doc.set_object(action, circle);
    add_annotation(&mut doc, 1, link(dictionary! { "A" => action }));
    // A long chain of actions.
    let mut next = action;
    for _ in 0..50_000 {
        let mut step = uri("https://example.com");
        step.set("Next", next);
        next = doc.add_object(step);
    }
    add_annotation(&mut doc, 1, link(dictionary! { "A" => next }));
    // An appearance that draws itself.
    let look = doc.new_object_id();
    let dict = dictionary! {
        "Subtype" => "Form", "BBox" => rect(0, 0, 9, 9),
        "Resources" => dictionary! { "XObject" => dictionary! { "Me" => look } },
    };
    doc.set_object(look, Stream::new(dict, b"/Me Do".to_vec()));
    common::add_widget(&mut doc, 1, [9.0, 9.0, 99.0, 99.0], look);

    let flat = flat(&doc);
    assert_eq!(active_objects(&flat), Vec::<String>::new());
}

/// A small file can ask for any number of drawings.
#[test]
fn too_many_annotations_are_refused() {
    let mut doc = common::document(&vec![page(""); 300]);
    let look = add_form(&mut doc, UPRIGHT, "0 0 9 9 re f");
    let stamp = doc.add_object(dictionary! {
        "Subtype" => "Stamp", "Rect" => rect(9, 9, 99, 99), "AP" => dictionary! { "N" => look },
    });
    let list = doc.add_object(vec![Object::from(stamp); 400]);
    for id in doc.get_pages().into_values().collect::<Vec<_>>() {
        doc.get_dictionary_mut(id)
            .expect("a page")
            .set("Annots", list);
    }
    assert_eq!(open(&doc).flatten().map(|_| ()), Err(PdfError::TooComplex));
}

/// The same object can't be deleted and be drawn.
#[test]
fn active_objects_that_are_drawn_are_refused() {
    let mut doc = one_page();
    let page = common::page_mut(&mut doc, 1);
    let content = page
        .get(b"Contents")
        .and_then(Object::as_reference)
        .expect("the content");
    let stream = doc.get_object_mut(content).and_then(Object::as_stream_mut);
    stream.expect("a stream").dict.set("Type", "EmbeddedFile");
    assert_eq!(
        open(&doc).flatten().map(|_| ()),
        Err(PdfError::CannotRewrite)
    );
}

#[test]
fn encrypted_input() {
    let mut doc = one_page();
    add_filled_field(&mut doc, 1, [100.0, 100.0, 200.0, 130.0], "Ada");
    let plain = render(flatten(&doc).bytes, 1);
    common::encrypt(&mut doc, "owner", "");
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).expect("save");
    let flat = Document::open(bytes)
        .and_then(|doc| doc.flatten())
        .expect("a flattened file");
    assert_eq!(compare(&render(flat.bytes, 1), &plain), Ok(()));
}

#[test]
fn errors_name_nothing_of_the_document() {
    let mut doc = one_page();
    add_field(
        &mut doc,
        1,
        dictionary! { "FT" => "Tx", "V" => text(HIDDEN) },
    );
    let error = open(&doc).flatten().map(|_| ()).expect_err("an error");
    assert!(!format!("{error} {error:?}").contains(HIDDEN));
    let flat = flatten(&one_page());
    assert!(format!("{flat:?}").len() < 200);
}
