//! Builds the PDFs the tests use.
//!
//! Unit tests in `src/` include this file with `#[path]`, so it uses lopdf
//! only and never `signxline_pdf`. Each test binary uses a part of it.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Arc;

use lopdf::encryption::crypt_filters::{Aes128CryptFilter, CryptFilter};
use lopdf::xref::XrefType;
use lopdf::{
    Dictionary, Document, EncryptionState, EncryptionVersion, Object, ObjectId, Permissions,
    Stream, dictionary,
};

/// One page. The default is a Letter page with a line of text in Helvetica.
#[derive(Clone)]
pub struct Page {
    /// `[x0, y0, x1, y1]` in user space, like `crop_box`.
    pub media_box: [f64; 4],
    pub crop_box: Option<[f64; 4]>,
    pub rotate: Option<i64>,
    /// The content stream, written uncompressed.
    pub content: Vec<u8>,
    /// The font resources: name and font dictionary.
    pub fonts: Vec<(String, Dictionary)>,
}

impl Default for Page {
    fn default() -> Self {
        Page {
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box: None,
            rotate: None,
            content: b"BT /F1 12 Tf 72 720 Td (Hello) Tj ET".to_vec(),
            fonts: vec![("F1".to_string(), helvetica())],
        }
    }
}

/// The standard Helvetica, not embedded.
pub fn helvetica() -> Dictionary {
    dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    }
}

/// Builds a document with these pages in a flat page tree. It can be changed
/// before it is saved with [`save_classic`] or [`save_modern`]. The trailer has
/// an `/ID`, which encryption needs.
pub fn document(pages: &[Page]) -> Document {
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();

    let mut kids: Vec<Object> = Vec::new();
    for page in pages {
        let mut fonts = Dictionary::new();
        for (name, font) in &page.fonts {
            let font = doc.add_object(font.clone());
            fonts.set(name.as_str(), font);
        }
        let content = doc.add_object(Stream::new(Dictionary::new(), page.content.clone()));
        let mut dict = dictionary! {
            "Type" => "Page",
            "Parent" => tree,
            "MediaBox" => numbers(&page.media_box),
            "Resources" => dictionary! { "Font" => fonts },
            "Contents" => content,
        };
        if let Some(crop_box) = &page.crop_box {
            dict.set("CropBox", numbers(crop_box));
        }
        if let Some(rotate) = page.rotate {
            dict.set("Rotate", rotate);
        }
        kids.push(doc.add_object(dict).into());
    }

    let root = dictionary! {
        "Type" => "Pages",
        "Count" => kids.len() as i64,
        "Kids" => kids,
    };
    doc.set_object(tree, root);
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", catalog);
    let id = Object::string_literal("signxline-test-1");
    doc.trailer.set("ID", vec![id.clone(), id]);
    doc
}

fn numbers(values: &[f64]) -> Vec<Object> {
    values.iter().map(|value| Object::from(*value)).collect()
}

/// The root of the page tree.
pub fn page_tree(doc: &Document) -> ObjectId {
    let catalog = doc.catalog().expect("the catalog");
    let tree = catalog.get(b"Pages").and_then(Object::as_reference);
    tree.expect("the page tree")
}

/// The dictionary of a page. Page numbers start at 1.
pub fn page_mut(doc: &mut Document, page: u32) -> &mut Dictionary {
    let id = doc.get_pages()[&page];
    doc.get_dictionary_mut(id).expect("the page")
}

/// Adds an entry to the resources of a page, such as a form to `XObject`. Page
/// numbers start at 1.
pub fn add_resource(
    doc: &mut Document,
    page: u32,
    kind: &str,
    name: &str,
    value: impl Into<Object>,
) {
    let id = doc.get_pages()[&page];
    let page = doc.get_dictionary_mut(id).expect("the page");
    let resources = page.get_mut(b"Resources").and_then(Object::as_dict_mut);
    let resources = resources.expect("the resources");
    if !resources.has(kind.as_bytes()) {
        resources.set(kind, Dictionary::new());
    }
    let entries = resources.get_mut(kind.as_bytes());
    let entries = entries.and_then(Object::as_dict_mut).expect("the entries");
    entries.set(name, value);
}

/// Adds a form XObject as large as a Letter page. Its font `F1` is Helvetica.
pub fn add_form(doc: &mut Document, matrix: [f64; 6], content: &str) -> ObjectId {
    add_form_with_size(doc, (612.0, 792.0), matrix, content)
}

fn add_form_with_size(
    doc: &mut Document,
    (width, height): (f64, f64),
    matrix: [f64; 6],
    content: &str,
) -> ObjectId {
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => numbers(&[0.0, 0.0, width, height]),
        "Matrix" => numbers(&matrix),
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => helvetica() } },
    };
    doc.add_object(Stream::new(dict, content.into()))
}

/// Adds an image XObject with 8 bits per channel. The rows start at the top.
pub fn add_image(doc: &mut Document, width: u32, height: u32, rgb: Vec<u8>) -> ObjectId {
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => width,
        "Height" => height,
        "ColorSpace" => "DeviceRGB",
        "BitsPerComponent" => 8,
    };
    doc.add_object(Stream::new(dict, rgb))
}

/// Puts a text field on a page whose appearance shows the text in 18 point
/// Helvetica, 4 points from the left and 9 from the bottom of the field.
pub fn add_filled_field(doc: &mut Document, page: u32, rect: [f64; 4], text: &str) {
    let size = (rect[2] - rect[0], rect[3] - rect[1]);
    let content = format!("/Tx BMC q BT /F1 18 Tf 4 9 Td ({text}) Tj ET Q EMC");
    let appearance = add_form_with_size(doc, size, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &content);
    add_widget(doc, page, rect, appearance);
}

/// Puts a text field on a page, with this form XObject as its appearance.
pub fn add_widget(doc: &mut Document, page: u32, rect: [f64; 4], appearance: ObjectId) -> ObjectId {
    let widget = dictionary! {
        "FT" => "Tx",
        "T" => Object::string_literal("field"),
        "F" => 4,
        "Rect" => numbers(&rect),
        "AP" => dictionary! { "N" => appearance },
    };
    add_field(doc, page, widget)
}

/// Puts a widget with these entries on a page. Without a `/Rect` it is at
/// `100 100 200 120`.
pub fn add_field(doc: &mut Document, page: u32, entries: Dictionary) -> ObjectId {
    let mut widget = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "Rect" => numbers(&[100.0, 100.0, 200.0, 120.0]),
    };
    for (key, value) in entries {
        widget.set(key, value);
    }
    let widget = doc.add_object(widget);
    add_annotation(doc, page, widget);
    widget
}

/// Adds an annotation to the end of a page's list.
pub fn add_annotation(doc: &mut Document, page: u32, annotation: impl Into<Object>) {
    let id = doc.get_pages()[&page];
    let page = doc.get_dictionary_mut(id).expect("the page");
    if !page.has(b"Annots") {
        page.set("Annots", Vec::<Object>::new());
    }
    let list = page.get_mut(b"Annots").and_then(Object::as_array_mut);
    list.expect("the annotations").push(annotation.into());
}

/// Gives the document a form with these fields at the top of its tree.
pub fn set_form(doc: &mut Document, fields: &[ObjectId]) {
    let fields: Vec<Object> = fields.iter().map(|id| Object::Reference(*id)).collect();
    let catalog = doc.catalog_mut().expect("the catalog");
    catalog.set("AcroForm", dictionary! { "Fields" => fields });
}

/// Adds an optional content group that is switched on or off.
pub fn add_layer(doc: &mut Document, on: bool) -> ObjectId {
    let layer = doc.add_object(dictionary! {
        "Type" => "OCG",
        "Name" => Object::string_literal("Layer"),
    });
    let layers = vec![Object::Reference(layer)];
    let state = if on { "ON" } else { "OFF" };
    let properties = dictionary! {
        "OCGs" => layers.clone(),
        "D" => dictionary! { state => layers },
    };
    let catalog = doc.catalog_mut().expect("the catalog");
    catalog.set("OCProperties", properties);
    layer
}

/// Adds a `/ToUnicode` map with one entry. The code is in hexadecimal.
pub fn add_to_unicode(doc: &mut Document, code: &str, text: &str) -> ObjectId {
    let (low, high) = ("0".repeat(code.len()), "F".repeat(code.len()));
    let units = text.encode_utf16().map(|unit| format!("{unit:04X}"));
    let text: String = units.collect();
    let map = format!(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CMapName /Test def\n/CMapType 2 def\n\
         1 begincodespacerange\n<{low}> <{high}>\nendcodespacerange\n\
         1 beginbfchar\n<{code}> <{text}>\nendbfchar\n\
         endcmap\nend\nend\n"
    );
    doc.add_object(Stream::new(Dictionary::new(), map.into()))
}

/// A Type 3 font whose only glyph is `a`, a square half an em wide.
pub fn type3_font(doc: &mut Document) -> Dictionary {
    let square = b"500 0 0 0 500 500 d1 0 0 500 500 re f".to_vec();
    let square = doc.add_object(Stream::new(Dictionary::new(), square));
    dictionary! {
        "Type" => "Font",
        "Subtype" => "Type3",
        "FontBBox" => numbers(&[0.0, 0.0, 500.0, 500.0]),
        "FontMatrix" => numbers(&[0.001, 0.0, 0.0, 0.001, 0.0, 0.0]),
        "CharProcs" => dictionary! { "a" => square },
        "Encoding" => dictionary! {
            "Type" => "Encoding",
            "Differences" => vec![Object::from(97), Object::from("a")],
        },
        "FirstChar" => 97,
        "LastChar" => 97,
        "Widths" => numbers(&[500.0]),
        "Resources" => Dictionary::new(),
    }
}

/// The ways in which the content of a page can draw other content.
pub const WAYS: [&str; 9] = [
    "form",
    "form in a form",
    "form with borrowed names",
    "glyph",
    "font of a state",
    "pattern",
    "mask",
    "mask in a glyph",
    "mask of a shading",
];

/// Puts content into something that the first page can draw, and returns the operators that
/// draw it. The content can use `/Clear gs` and `/OC /Hidden BDC`.
pub fn nest(doc: &mut Document, way: &str, content: &str) -> &'static str {
    let layer = add_layer(doc, false);
    let clear = dictionary! { "ca" => 0, "CA" => 0 };
    let resources = dictionary! {
        "Properties" => dictionary! { "Hidden" => layer },
        "ExtGState" => dictionary! { "Clear" => clear },
    };
    let stream = |dict: Dictionary| Stream::new(dict, content.into());
    let form = |resources: Dictionary| {
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => numbers(&[0.0, 0.0, 612.0, 792.0]),
            "Resources" => resources,
        }
    };
    let mask = |doc: &mut Document| {
        let mut group = form(resources.clone());
        group.set(
            "Group",
            dictionary! { "S" => "Transparency", "CS" => "DeviceGray" },
        );
        let group = doc.add_object(stream(group));
        dictionary! { "SMask" => dictionary! { "S" => "Luminosity", "G" => group } }
    };
    let glyph = |doc: &mut Document, dict: Dictionary, content: Vec<u8>| {
        let glyph = doc.add_object(Stream::new(dict, content));
        let mut font = type3_font(doc);
        font.set("CharProcs", dictionary! { "a" => glyph });
        font.set("Resources", resources.clone());
        font
    };
    match way {
        "form" => {
            let form = doc.add_object(stream(form(resources)));
            add_resource(doc, 1, "XObject", "Nested", form);
            "/Nested Do"
        }
        "form in a form" => {
            let inner = doc.add_object(stream(form(resources.clone())));
            let outer = dictionary! { "XObject" => dictionary! { "Inner" => inner } };
            let outer = doc.add_object(Stream::new(form(outer), b"/Inner Do".to_vec()));
            add_resource(doc, 1, "XObject", "Nested", outer);
            "/Nested Do"
        }
        "form with borrowed names" => {
            let inner = doc.add_object(stream(form(resources.clone())));
            add_resource(doc, 1, "XObject", "Inner", inner);
            let mut outer = form(Dictionary::new());
            outer.remove(b"Resources");
            let outer = doc.add_object(Stream::new(outer, b"/Inner Do".to_vec()));
            add_resource(doc, 1, "XObject", "Nested", outer);
            "/Nested Do"
        }
        "glyph" => {
            let content = format!("500 0 d0 {content}");
            let font = glyph(doc, Dictionary::new(), content.into());
            add_resource(doc, 1, "Font", "Nested", font);
            "BT /Nested 9 Tf (a) Tj ET"
        }
        "font of a state" => {
            let content = format!("500 0 d0 {content}");
            let font = glyph(doc, Dictionary::new(), content.into());
            let font = doc.add_object(font);
            let state = dictionary! { "Font" => vec![font.into(), 9.into()] };
            add_resource(doc, 1, "ExtGState", "Nested", state);
            "BT /Nested gs (a) Tj ET"
        }
        "pattern" => {
            let pattern = dictionary! {
                "PatternType" => 1,
                "PaintType" => 1,
                "TilingType" => 1,
                "BBox" => numbers(&[0.0, 0.0, 5.0, 5.0]),
                "XStep" => 5,
                "YStep" => 5,
                "Resources" => resources,
            };
            let pattern = doc.add_object(stream(pattern));
            add_resource(doc, 1, "Pattern", "Nested", pattern);
            "/Pattern cs /Nested scn 0 0 9 9 re f"
        }
        "mask" => {
            let state = mask(doc);
            add_resource(doc, 1, "ExtGState", "Nested", state);
            "q /Nested gs 0 0 9 9 re f Q"
        }
        "mask in a glyph" => {
            let own = dictionary! { "ExtGState" => dictionary! { "Masked" => mask(doc) } };
            let own = dictionary! { "Resources" => own };
            let content = b"500 0 d0 /Masked gs 0 0 9 9 re f".to_vec();
            let font = glyph(doc, own, content);
            add_resource(doc, 1, "Font", "Nested", font);
            "BT /Nested 9 Tf (a) Tj ET"
        }
        "mask of a shading" => {
            let shading = dictionary! {
                "ShadingType" => 2,
                "ColorSpace" => "DeviceGray",
                "Coords" => numbers(&[0.0, 0.0, 9.0, 9.0]),
                "Function" => dictionary! {
                    "FunctionType" => 2,
                    "Domain" => numbers(&[0.0, 1.0]),
                    "N" => 1,
                },
            };
            let pattern = dictionary! {
                "PatternType" => 2, "Shading" => shading, "ExtGState" => mask(doc),
            };
            add_resource(doc, 1, "Pattern", "Nested", pattern);
            "/Pattern cs /Nested scn 0 0 9 9 re f"
        }
        _ => panic!("{way}"),
    }
}

/// Content that can change what is drawn after the content that uses it, in one viewer or
/// another.
pub const LEAVING: [&str; 25] = [
    "Q",
    "Q Q Q Q 0 0 1 1 re W n",
    "Q Q Q Q Q Q /Clear gs",
    "Q 0 0 1 1 re W n q",
    "/OC /Hidden BDC",
    "BT 7 Tr",
    "0 0 1 1 re W",
    "0 0 9 9 re",
    // Nobody knows what comes after these.
    "BI /W 1 /H 1 /BPC 8 /CS /G ID a",
    "(a",
    "<< /A",
    // Only some viewers see the end of the marked content here.
    "/OC /Hidden BDC E#4dC",
    "/OC /Hidden BDC -EMC",
    "/OC /Hidden BDC 1EMC",
    "/OC /Hidden BDC endstream EMC",
    "/OC /Hidden BDC {EMC}",
    "/OC /Hidden BDC [EMC]",
    "/OC /Hidden BDC <4z> EMC",
    "/OC /Hidden BDC ) EMC",
    "/OC /Hidden BDC BI /W 1 /H 1 /BPC 8 /CS /G ID a EI 0 EI EMC",
    "/OC /Hidden BDC BI /W 100 /H 1 /BPC 8 /CS /G ID a EI EMC",
    "Unknown",
    // Poppler doesn't see the end here, and other viewers end more than there is.
    "/OC /Hidden BDC 1 cm EMC",
    "/OC /Hidden BDC BI /W 1 /Width 9 /H 1 /BPC 8 /CS /G ID a EI EMC",
    "/OC /Hidden BDC EMC EMC",
];

/// Content that can't.
pub const BALANCED: [&str; 6] = [
    "q q 0 0 1 1 re W n /Clear gs",
    "/OC /Hidden BDC EMC",
    "BT 7 Tr ET q Q",
    "0 0 1 1 re W n 0 0 9 9 re f",
    "BI /W 1 /H 1 /BPC 8 /CS /G ID a EI % (",
    "/P <</A(\\)(EMC))/B[<4 1>true .5-1]>>BDC[(a)-1]0 d%EMC\rEMC",
];

/// Files in which only some viewers find the way to content that opens a hidden layer.
pub fn hidden_ways() -> Vec<(&'static str, Document)> {
    let ways = [
        "font as a state",
        "form as a font",
        "null in the way",
        "nothing in the way",
        "form as a glyph",
        "comment",
        "other page",
        "unknown entry",
        "content of a page",
        "image as a glyph",
        "font file as a form",
        "dictionary of a stream",
        "mask of an image",
        "data without an end",
        "compressed data without an end",
    ];
    let build = |way: &'static str| {
        let mut doc = document(&[Page::default(), Page::default()]);
        let layer = add_layer(&mut doc, false);
        let open = b"9 0 d0 /OC /Hidden BDC".to_vec();
        let resources = dictionary! { "Properties" => dictionary! { "Hidden" => layer } };
        let dict = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => numbers(&[0.0, 0.0, 612.0, 792.0]),
            "Resources" => resources.clone(),
        };
        let bad = doc.add_object(Stream::new(dict.clone(), open.clone()));
        let mut font = type3_font(&mut doc);
        let mut contents = vec!["/X Do BT /X 9 Tf (a) Tj ET"];
        match way {
            "font as a state" => {
                font.set("CharProcs", dictionary! { "a" => bad });
                let font = doc.add_object(font);
                add_resource(&mut doc, 1, "ExtGState", "X", font);
                add_resource(&mut doc, 1, "Font", "X", font);
            }
            "form as a font" => {
                add_resource(&mut doc, 1, "Font", "A", bad);
                add_resource(&mut doc, 1, "XObject", "X", bad);
            }
            "null in the way" | "nothing in the way" => {
                let gone = if way == "null in the way" {
                    Object::Null
                } else {
                    Object::Reference((9999, 0))
                };
                let user = add_form(&mut doc, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], "/Y Do");
                let names = dictionary! { "XObject" => dictionary! { "Y" => gone } };
                let stream = doc.get_object_mut(user).and_then(Object::as_stream_mut);
                stream.expect("the form").dict.set("Resources", names);
                add_resource(&mut doc, 1, "XObject", "Y", bad);
                add_resource(&mut doc, 1, "XObject", "X", user);
            }
            "form as a glyph" => {
                let inner = dictionary! { "XObject" => dictionary! {} };
                let user = add_form(&mut doc, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], "9 0 d0 /Y Do");
                let stream = doc.get_object_mut(user).and_then(Object::as_stream_mut);
                stream.expect("the form").dict.set("Resources", inner);
                font.set("CharProcs", dictionary! { "a" => user });
                let names = dictionary! { "XObject" => dictionary! { "Y" => bad } };
                font.set("Resources", names);
                add_resource(&mut doc, 1, "XObject", "X", user);
                add_resource(&mut doc, 1, "Font", "X", font);
            }
            "comment" => {
                contents = vec!["%", "/X Do"];
                add_resource(&mut doc, 1, "XObject", "X", bad);
            }
            "other page" => add_resource(&mut doc, 2, "XObject", "X", bad),
            "unknown entry" => page_mut(&mut doc, 1).set("Unknown", vec![bad.into()]),
            "content of a page" => {
                let content = doc.add_object(Stream::new(Dictionary::new(), open));
                page_mut(&mut doc, 2).set("Contents", content);
                add_resource(&mut doc, 1, "XObject", "X", content);
            }
            "image as a glyph" => {
                let image = dictionary! { "Subtype" => "Image", "Width" => 1, "Height" => 1 };
                let image = doc.add_object(Stream::new(image, open));
                font.set("CharProcs", dictionary! { "a" => image });
                add_resource(&mut doc, 1, "XObject", "X", image);
                add_resource(&mut doc, 1, "Font", "X", font);
            }
            "font file as a form" => {
                let file = doc.add_object(Stream::new(Dictionary::new(), open));
                font.set("FontDescriptor", dictionary! { "FontFile" => file });
                add_resource(&mut doc, 1, "Font", "X", font);
                add_resource(&mut doc, 1, "XObject", "X", file);
            }
            "dictionary of a stream" => {
                let names = dictionary! { "X" => bad };
                let names = doc.add_object(Stream::new(names, Vec::new()));
                let page = page_mut(&mut doc, 1);
                page.set("Resources", dictionary! { "XObject" => names });
            }
            // Ghostscript runs a mask that doesn't say that it is an image.
            "mask of an image" => {
                let mask = dictionary! { "Resources" => resources };
                let mask = doc.add_object(Stream::new(mask, open));
                let image = add_image(&mut doc, 1, 1, vec![0, 0, 0]);
                let stream = doc.get_object_mut(image).and_then(Object::as_stream_mut);
                stream.expect("the image").dict.set("SMask", mask);
                add_resource(&mut doc, 1, "XObject", "X", image);
            }
            // Poppler loses the last bytes, which end the marked content.
            "data without an end" | "compressed data without an end" => {
                let blanks = " ".repeat(500);
                let content = format!("/OC /Hidden BDC 0 0 1 1 re f EMC{blanks}");
                let mut stream = Stream::new(dict, content.into_bytes());
                if way == "data without an end" {
                    let text = br#"02FqX01]efA7]X$6:=0`0H`%l0d&1nEb-A*+<X*I6N"#;
                    stream.dict.set("Filter", "ASCII85Decode");
                    stream.content = text.to_vec();
                } else {
                    stream.compress().expect("the data");
                    stream.content.truncate(stream.content.len() - 5);
                }
                let bad = doc.add_object(stream);
                add_resource(&mut doc, 1, "XObject", "X", bad);
            }
            _ => panic!("{way}"),
        }
        let contents: Vec<Object> = contents
            .into_iter()
            .map(|content| doc.add_object(Stream::new(Dictionary::new(), content.into())))
            .map(Object::from)
            .collect();
        page_mut(&mut doc, 1).set("Contents", contents);
        (way, doc)
    };
    ways.map(build).into()
}

/// A file with streams that look like bad content, all where nothing runs them.
pub fn other_streams() -> Document {
    let mut doc = document(&[Page::default()]);
    let mut data = |dict: Dictionary| -> Object {
        doc.add_object(Stream::new(dict, b"Q Q (".to_vec())).into()
    };
    let image = dictionary! {
        "Subtype" => "Image", "Width" => 1, "Height" => 1,
        "ColorSpace" => vec!["ICCBased".into(), data(dictionary! { "N" => 1 })],
        "SMask" => data(dictionary! { "Subtype" => "Image" }),
        "Metadata" => data(Dictionary::new()),
    };
    let image = data(image);
    let thumb = data(dictionary! { "Subtype" => "Image" });
    let font = dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "A",
        "ToUnicode" => data(Dictionary::new()),
        "FontDescriptor" => dictionary! { "FontFile2" => data(Dictionary::new()) },
    };
    let states = dictionary! {
        "TR" => data(dictionary! { "FunctionType" => 4 }),
        "HT" => data(dictionary! { "HalftoneType" => 6 }),
    };
    let shading = data(dictionary! { "ShadingType" => 4 });
    let pattern = dictionary! { "PatternType" => 2, "Shading" => shading.clone() };
    let private = dictionary! { "Private" => data(Dictionary::new()) };
    let metadata = data(dictionary! { "Type" => "Metadata" });
    let page = page_mut(&mut doc, 1);
    page.set("Thumb", thumb);
    page.set("PieceInfo", dictionary! { "Program" => private });
    page.set("Metadata", metadata);
    for (kind, value) in [
        ("XObject", image),
        ("Font", font.into()),
        ("ExtGState", states.into()),
        ("Shading", shading),
        ("Pattern", pattern.into()),
    ] {
        add_resource(&mut doc, 1, kind, "A", value);
    }
    doc
}

/// Lets all colours of the device mean white on the first page. hayro ignores that.
pub fn add_white_defaults(doc: &mut Document) {
    for (name, count) in [("DefaultGray", 1), ("DefaultRGB", 3), ("DefaultCMYK", 4)] {
        let domain: Vec<Object> = [0, 1].repeat(count).into_iter().map(Object::from).collect();
        let dict = dictionary! {
            "FunctionType" => 4,
            "Domain" => domain,
            "Range" => numbers(&[0.0, 1.0, 0.0, 1.0, 0.0, 1.0]),
        };
        let code = format!("{{{} 1 1 1}}", "pop ".repeat(count));
        let function = doc.add_object(Stream::new(dict, code.into_bytes()));
        let inks: Vec<Object> = (0..count)
            .map(|at| Object::from(format!("Ink{at}").as_str()))
            .collect();
        let space: Vec<Object> = vec![
            "DeviceN".into(),
            inks.into(),
            "DeviceRGB".into(),
            function.into(),
        ];
        add_resource(doc, 1, "ColorSpace", name, space);
    }
}

/// How many forms say that the colours of the device are what they are.
pub fn plain_defaults(doc: &Document) -> usize {
    let is_plain = |object: &&Object| {
        let resources = object.as_stream().ok()?.dict.get_deref(b"Resources", doc);
        let spaces = resources
            .ok()?
            .as_dict()
            .ok()?
            .get_deref(b"ColorSpace", doc);
        let spaces = spaces.ok()?.as_dict().ok()?;
        let name = |key: &[u8]| spaces.get(key).and_then(Object::as_name).ok();
        let names = [
            name(b"DefaultGray"),
            name(b"DefaultRGB"),
            name(b"DefaultCMYK"),
        ];
        let plain: [&[u8]; 3] = [b"DeviceGray", b"DeviceRGB", b"DeviceCMYK"];
        (names == plain.map(Some)).then_some(())
    };
    doc.objects
        .values()
        .filter(|object| is_plain(object).is_some())
        .count()
}

/// A composite font with two-byte codes, not embedded and without `/ToUnicode`.
pub fn type0_font() -> Dictionary {
    let descendant = dictionary! {
        "Type" => "Font",
        "Subtype" => "CIDFontType2",
        "BaseFont" => "Helvetica",
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"),
            "Ordering" => Object::string_literal("Identity"),
            "Supplement" => 0,
        },
        "DW" => 500,
    };
    dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => "Helvetica",
        "Encoding" => "Identity-H",
        "DescendantFonts" => vec![Object::Dictionary(descendant)],
    }
}

/// Encrypts the document with 128-bit RC4 (`/V 2`).
pub fn encrypt(doc: &mut Document, owner_password: &str, user_password: &str) {
    let state = EncryptionState::try_from(EncryptionVersion::V2 {
        document: doc,
        owner_password,
        user_password,
        key_length: 128,
        permissions: Permissions::all(),
    })
    .expect("encryption state");
    doc.encrypt(&state).expect("encrypt");
}

/// Encrypts the document with 128-bit AES (`/V 4`), with the empty user
/// password. The crypt filter is called `StdCF`.
pub fn encrypt_aes(doc: &mut Document) {
    encrypt_aes_with(doc, true);
}

/// Like [`encrypt_aes`]. Objects of the type `Metadata` can be left out.
pub fn encrypt_aes_with(doc: &mut Document, encrypt_metadata: bool) {
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes128CryptFilter);
    let state = EncryptionState::try_from(EncryptionVersion::V4 {
        document: doc,
        encrypt_metadata,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: "owner",
        user_password: "",
        permissions: Permissions::all(),
    })
    .expect("encryption state");
    doc.encrypt(&state).expect("encrypt");
}

/// Saves with a classic cross-reference table.
pub fn save_classic(mut doc: Document) -> Vec<u8> {
    doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).expect("save");
    bytes
}

/// Saves with object streams and a cross-reference stream. lopdf leaves out
/// the object streams when the document is encrypted.
pub fn save_modern(mut doc: Document) -> Vec<u8> {
    let mut bytes = Vec::new();
    doc.save_modern(&mut bytes).expect("save");
    bytes
}

/// Where the entry of an object in use starts in the cross-reference table.
#[track_caller]
pub fn table_entry(bytes: &[u8], id: ObjectId) -> usize {
    let table = bytes.windows(6).rposition(|window| window == b"\nxref\n");
    let table = table.expect("the table") + 6;
    let first = bytes[table..].iter().position(|byte| *byte == b'\n');
    let first = table + first.expect("the first entry") + 1;
    assert!(bytes[table..].starts_with(b"0 "), "not one section");
    let entry = first + 20 * id.0 as usize;
    assert_eq!(bytes[entry + 17], b'n');
    entry
}

/// Gives the second object the offset of the first one.
#[track_caller]
pub fn copy_offset(bytes: &mut [u8], from: ObjectId, to: ObjectId) {
    let from = table_entry(bytes, from);
    let to = table_entry(bytes, to);
    bytes.copy_within(from..from + 10, to);
}
