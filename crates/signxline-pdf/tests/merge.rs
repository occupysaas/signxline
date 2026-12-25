//! Putting several documents into one file.

mod common;
mod corpus_support;
mod golden_support;

use std::collections::{BTreeMap, BTreeSet};

use common::{Page, add_annotation, add_filled_field, add_layer, add_resource, page_mut};
use corpus_support::{BUILT, Line, MUTATED};
use golden_support::{GOLDEN_WIDTH, compare};
use lopdf::{Dictionary, Object, ObjectId, Stream, dictionary};
use signxline_fonts::Fonts;
use signxline_pdf::{Document, Meta, PageImage, PdfError, RenderSize, merge};

fn text(value: &str) -> Object {
    Object::string_literal(value)
}

fn numbers(values: &[i64]) -> Vec<Object> {
    values.iter().copied().map(Object::from).collect()
}

/// A page with this text on it.
fn page(shown: &str) -> Page {
    Page {
        content: format!("BT /F1 60 Tf 72 500 Td ({shown}) Tj ET").into(),
        ..Default::default()
    }
}

/// A document with one page for each text.
fn document(shown: &[&str]) -> lopdf::Document {
    let pages: Vec<Page> = shown.iter().map(|shown| page(shown)).collect();
    common::document(&pages)
}

#[track_caller]
fn open(doc: &lopdf::Document) -> Document {
    Document::open(common::save_classic(doc.clone())).expect("the file must open")
}

#[track_caller]
fn merged(docs: &[&lopdf::Document]) -> Vec<u8> {
    let parts: Vec<Document> = docs.iter().map(|doc| open(doc)).collect();
    let bytes = merge(&parts).expect("a merged file");
    if let Err(fault) = check_merged(&parts, &bytes) {
        panic!("{fault}");
    }
    bytes
}

/// The merged file, read with lopdf.
#[track_caller]
fn read(docs: &[&lopdf::Document]) -> lopdf::Document {
    lopdf::Document::load_mem(&merged(docs)).expect("a readable file")
}

fn render(doc: &Document, page: u32) -> PageImage {
    let image = doc.render(page, RenderSize::Width(GOLDEN_WIDTH));
    image.expect("an image")
}

/// Checks every page against its source.
fn check_merged(parts: &[Document], bytes: &[u8]) -> Result<(), String> {
    let written = Document::open(bytes.to_vec()).map_err(|error| format!("opening: {error:?}"))?;
    let sources = parts.iter().flat_map(|part| {
        let pages = part.pages().iter();
        pages.map(move |info| (part, info))
    });
    let sources: Vec<_> = sources.collect();
    if sources.len() != written.pages().len() {
        return Err(format!("{} pages", written.pages().len()));
    }
    for ((part, source), page) in sources.into_iter().zip(written.pages()) {
        let size = |info: &signxline_pdf::PageInfo| (info.width, info.height, info.rotation);
        if size(source) != size(page) {
            return Err(format!("{page:?} has another size"));
        }
        // The tall-page fixture exceeds the renderer's 8192 pixel limit at 480 wide.
        let size = if page.height * f64::from(GOLDEN_WIDTH) > page.width * 8192.0 {
            RenderSize::Scale(8192.0 / page.height)
        } else {
            RenderSize::Width(GOLDEN_WIDTH)
        };
        let image = |doc: &Document, page| doc.render(page, size);
        match (image(part, source.number), image(&written, page.number)) {
            (Ok(before), Ok(after)) => {
                compare(&after, &before).map_err(|fault| format!("{page:?}: {fault}"))?;
            }
            (before, after) => return Err(format!("{page:?}: {before:?}, {after:?}")),
        }
    }
    let file = lopdf::Document::load_mem(bytes).map_err(|error| format!("{error}"))?;
    check_objects(&file)
}

/// Nothing leads nowhere, nothing is left over, and the document has only what a merge
/// keeps.
fn check_objects(file: &lopdf::Document) -> Result<(), String> {
    let catalog = file.catalog().map_err(|error| format!("{error}"))?;
    for (key, _) in catalog.iter() {
        let kept: [&[u8]; 4] = [b"Type", b"Pages", b"Outlines", b"OCProperties"];
        if !kept.contains(&key.as_slice()) {
            return Err(format!("/{} in the catalog", String::from_utf8_lossy(key)));
        }
    }
    let mut reached: BTreeSet<ObjectId> = BTreeSet::new();
    let mut pending: Vec<&Object> = file.trailer.iter().map(|(_, value)| value).collect();
    while let Some(object) = pending.pop() {
        let dict = match object {
            Object::Reference(id) => {
                let object = file.objects.get(id);
                if object.is_none_or(Object::is_null) {
                    return Err(format!("{id:?} is missing"));
                }
                if reached.insert(*id) {
                    pending.extend(object);
                }
                continue;
            }
            Object::Array(items) => {
                pending.extend(items);
                continue;
            }
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => &stream.dict,
            _ => continue,
        };
        let kind = dict.get(b"Type").and_then(Object::as_name);
        if matches!(kind, Ok(b"StructElem" | b"StructTreeRoot")) {
            return Err("a tag is left".into());
        }
        for key in [b"StructParent".as_slice(), b"StructParents"] {
            if dict.get(key).is_ok_and(|value| value.as_i64().is_ok()) {
                return Err("a number of a tag is left".into());
            }
        }
        pending.extend(dict.iter().map(|(_, value)| value));
    }
    let unused = file.objects.keys().filter(|id| !reached.contains(id));
    match unused.count() {
        0 => Ok(()),
        count => Err(format!("{count} objects that nothing refers to")),
    }
}

fn catalog(doc: &mut lopdf::Document) -> &mut Dictionary {
    doc.catalog_mut().expect("the catalog")
}

fn page_id(doc: &lopdf::Document, page: u32) -> ObjectId {
    doc.get_pages()[&page]
}

/// The number of the page that a direct target leads to.
#[track_caller]
fn page_of(doc: &lopdf::Document, target: &Object) -> u32 {
    let list = target.as_array().expect("a direct target");
    let page = list[0].as_reference().expect("a page");
    let pages = doc.get_pages();
    let found = pages.iter().find(|(_, id)| **id == page);
    *found.expect("a page of the file").0
}

fn link(more: Dictionary) -> Dictionary {
    let mut dict = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Link",
        "Rect" => numbers(&[72, 700, 172, 730]),
        "Border" => numbers(&[0, 0, 0]),
    };
    dict.extend(&more);
    dict
}

fn action(kind: &str, key: &str, value: impl Into<Object>) -> Dictionary {
    dictionary! { "A" => dictionary! { "S" => kind, key => value } }
}

/// The links of a page.
fn links(doc: &lopdf::Document, page: u32) -> Vec<&Dictionary> {
    let page = doc.get_dictionary(page_id(doc, page)).expect("the page");
    let list = page.get_deref(b"Annots", doc).and_then(Object::as_array);
    let items = list.map(Vec::as_slice).unwrap_or_default().iter();
    items
        .map(|item| {
            let id = item.as_reference().expect("a link of its own");
            doc.get_dictionary(id).expect("a link")
        })
        .collect()
}

/// Gives the document an outline. Each item has a level, a title, and other entries.
fn set_outline(doc: &mut lopdf::Document, items: &[(usize, &str, Dictionary)]) {
    let root = doc.new_object_id();
    let mut dicts: BTreeMap<ObjectId, Dictionary> = BTreeMap::new();
    dicts.insert(root, dictionary! { "Type" => "Outlines" });
    let mut path = vec![root];
    for (level, title, more) in items {
        let id = doc.new_object_id();
        path.truncate(level + 1);
        let parent = path[*level];
        let mut item = dictionary! { "Title" => text(title), "Parent" => parent };
        for (key, value) in more.iter() {
            item.set(key.clone(), value.clone());
        }
        let holder = dicts.get_mut(&parent).expect("the parent");
        let last = holder.get(b"Last").and_then(Object::as_reference);
        holder.set("Last", id);
        if let Ok(last) = last {
            item.set("Prev", last);
            dicts.get_mut(&last).expect("the item").set("Next", id);
        } else {
            holder.set("First", id);
        }
        dicts.insert(id, item);
        path.push(id);
    }
    for (id, dict) in dicts {
        doc.set_object(id, dict);
    }
    catalog(doc).set("Outlines", root);
}

/// The outline as level, title, page and count of each item. All ways through it have to
/// agree.
fn outline(doc: &lopdf::Document) -> Vec<(usize, String, Option<u32>, Option<i64>)> {
    let root = doc.catalog().expect("the catalog").get(b"Outlines");
    let root = root.and_then(Object::as_reference).expect("an outline");
    let mut found = Vec::new();
    let mut stack = vec![(root, 0)];
    while let Some((id, level)) = stack.pop() {
        let dict = doc.get_dictionary(id).expect("an item");
        let of = |dict: &Dictionary, key: &str| dict.get(key.as_bytes())?.as_reference();
        if id != root {
            let title = dict.get(b"Title").and_then(Object::as_str).expect("title");
            let page = dict.get(b"Dest").ok().map(|target| page_of(doc, target));
            let count = dict.get(b"Count").and_then(Object::as_i64).ok();
            let title = String::from_utf8_lossy(title).into_owned();
            found.push((level - 1, title, page, count));
        }
        let mut children = Vec::new();
        let mut next = of(dict, "First").ok();
        while let Some(child) = next {
            let item = doc.get_dictionary(child).expect("an item");
            assert_eq!(of(item, "Parent").expect("a parent"), id);
            assert_eq!(of(item, "Prev").ok(), children.last().copied());
            children.push(child);
            next = of(item, "Next").ok();
        }
        assert_eq!(of(dict, "Last").ok(), children.last().copied());
        let children = children.into_iter().rev();
        stack.extend(children.map(|child| (child, level + 1)));
    }
    found
}

/// Names of the layers in a list of the default view, or of all layers.
fn layer_names(doc: &lopdf::Document, list: &str) -> Vec<String> {
    let properties = doc.catalog().and_then(|dict| dict.get(b"OCProperties"));
    let properties = properties.and_then(Object::as_dict).expect("the layers");
    let holder = match list {
        "OCGs" => properties,
        _ => properties.get(b"D").and_then(Object::as_dict).expect("D"),
    };
    let items = holder.get(list.as_bytes()).and_then(Object::as_array);
    let items = items.map(Vec::as_slice).unwrap_or_default().iter();
    let names = items.map(|item| {
        let layer = doc.get_dictionary(item.as_reference().expect("a layer"));
        let name = layer.and_then(|layer| layer.get(b"Name")?.as_str());
        String::from_utf8_lossy(name.expect("a name")).into_owned()
    });
    names.collect()
}

/// Shows a text in a layer on the first page.
fn show_in_layer(doc: &mut lopdf::Document, layer: ObjectId, name: &str) {
    let named = match doc.get_object_mut(layer).expect("the layer") {
        Object::Stream(stream) => &mut stream.dict,
        object => object.as_dict_mut().expect("the layer"),
    };
    named.set("Name", text(name));
    add_resource(doc, 1, "Properties", "Layer", layer);
    let content = b"/OC /Layer BDC BT /F1 60 Tf 72 300 Td (Layer) Tj ET EMC".to_vec();
    let content = doc.add_object(Stream::new(Dictionary::new(), content));
    let page = page_mut(doc, 1);
    let old = page.get(b"Contents").expect("the content").clone();
    page.set("Contents", vec![old, content.into()]);
}

#[test]
fn pages_are_those_of_the_parts_in_order() {
    let mut turned = page("Turned");
    turned.media_box = [-50.0, 20.0, 500.0, 700.0];
    turned.crop_box = Some([0.0, 100.0, 400.0, 600.0]);
    turned.rotate = Some(90);
    let first = common::document(&[page("One"), turned]);

    // Everything that a page can inherit is higher up, on two levels.
    let mut second = document(&["Three", "Four"]);
    let root = common::page_tree(&second);
    let resources = page_mut(&mut second, 1).remove(b"Resources").expect("them");
    page_mut(&mut second, 2).remove(b"Resources");
    page_mut(&mut second, 1).remove(b"MediaBox");
    page_mut(&mut second, 2).set("Rotate", 180);
    let kids = second.get_dictionary_mut(root).expect("the tree");
    let kids = kids.get(b"Kids").expect("the pages").clone();
    let node = second.add_object(dictionary! {
        "Type" => "Pages", "Parent" => root, "Kids" => kids, "Count" => 2,
        "Resources" => resources,
    });
    for page in [1, 2] {
        page_mut(&mut second, page).set("Parent", node);
    }
    let tree = second.get_dictionary_mut(root).expect("the tree");
    tree.set("Kids", vec![Object::from(node)]);
    tree.set("MediaBox", numbers(&[0, 0, 300, 600]));
    tree.set("Rotate", 270);
    tree.set("CropBox", numbers(&[10, 10, 300, 550]));

    let file = read(&[&first, &second, &first]);
    let pages: Vec<ObjectId> = file.get_pages().into_values().collect();
    assert_eq!(pages.len(), 6);
    let resources = |at: usize| {
        let page = file.get_dictionary(pages[at]).expect("the page");
        page.get(b"Resources").expect("the resources").clone()
    };
    // What pages share is there once.
    assert!(resources(2).as_reference().is_ok());
    assert_eq!(resources(2), resources(3));
}

#[test]
fn a_swapped_page_is_noticed() {
    let docs = [document(&["One", "Two"]), document(&["Six"])];
    let bytes = merged(&[&docs[0], &docs[1]]);
    let parts = docs.each_ref().map(open);
    let mut file = lopdf::Document::load_mem(&bytes).expect("a readable file");
    let tree = common::page_tree(&file);
    let tree = file.get_dictionary_mut(tree).expect("the tree");
    let kids = tree.get_mut(b"Kids").and_then(Object::as_array_mut);
    kids.expect("the pages").swap(1, 2);
    let swapped = common::save_classic(file);
    assert_eq!(check_merged(&parts, &bytes), Ok(()));
    let fault = check_merged(&parts, &swapped).expect_err("a difference");
    assert!(fault.contains("inked pixels differ"), "{fault}");
}

/// Both parts have the same numbers and names, and other things behind them.
#[test]
fn equal_names_stay_apart() {
    let mut first = document(&["aaa"]);
    let mut second = first.clone();
    let square = common::type3_font(&mut second);
    let fonts = dictionary! { "Font" => dictionary! { "F1" => square } };
    page_mut(&mut second, 1).set("Resources", fonts);
    let on = add_layer(&mut first, true);
    show_in_layer(&mut first, on, "Same");
    let off = add_layer(&mut second, false);
    show_in_layer(&mut second, off, "Same");

    let bytes = merged(&[&first, &second]);
    let written = Document::open(bytes.clone()).expect("the file must open");
    let (one, two) = (render(&written, 1), render(&written, 2));
    assert!(compare(&one, &two).is_err(), "the test shows nothing");
    let file = lopdf::Document::load_mem(&bytes).expect("a readable file");
    assert_eq!(layer_names(&file, "OCGs"), ["Same", "Same"]);
    assert_eq!(layer_names(&file, "OFF"), ["Same"]);
}

/// `chapter` is a string in the tree of names, and `Old` a name in the older list.
fn with_names(chapter: u32, old: u32) -> lopdf::Document {
    let mut doc = document(&["One", "Two", "Three"]);
    let target = |doc: &lopdf::Document, page| {
        let kind = vec![page_id(doc, page).into(), "XYZ".into(), 5.into()];
        Object::from([kind, vec![Object::Null, 0.into()]].concat())
    };
    let chapter = target(&doc, chapter);
    let leaf = doc.add_object(dictionary! {
        "Limits" => vec![text("a"), text("chapter")],
        "Names" => vec![text("a"), Object::Null, text("chapter"),
            dictionary! { "D" => chapter }.into()],
    });
    let old = target(&doc, old);
    let names = dictionary! { "Dests" => dictionary! { "Kids" => vec![Object::from(leaf)] } };
    catalog(&mut doc).set("Names", names);
    catalog(&mut doc).set("Dests", dictionary! { "Old" => old });
    doc
}

#[test]
fn targets_are_direct_and_lead_to_the_own_part() {
    let build = |chapter, old| {
        let mut doc = with_names(chapter, old);
        let third = page_id(&doc, 3);
        let fit = vec![Object::from(third), "FitR".into(), 1.into()];
        let by_number = vec![Object::from(1), "FitH".into(), 9.into()];
        for more in [
            dictionary! { "Dest" => text("chapter") },
            dictionary! { "Dest" => "Old" },
            action("GoTo", "D", text("chapter")),
            action("GoTo", "D", "Old"),
            dictionary! { "Dest" => fit },
            dictionary! { "Dest" => by_number },
            // These lead nowhere.
            dictionary! { "Dest" => text("other") },
            dictionary! { "Dest" => vec![Object::from((9999, 0)), "Fit".into()] },
        ] {
            let link = doc.add_object(link(more));
            add_annotation(&mut doc, 1, link);
        }
        let items = [(0, "Chapter", dictionary! { "Dest" => text("chapter") })];
        set_outline(&mut doc, &items);
        doc
    };
    let file = read(&[&build(2, 3), &build(3, 1)]);
    let pages = |page| {
        let links = links(&file, page).into_iter();
        let pages = links.map(|link| page_of(&file, link.get(b"Dest").expect("a target")));
        pages.collect::<Vec<u32>>()
    };
    assert_eq!(pages(1), [2, 3, 2, 3, 3, 2]);
    assert_eq!(pages(4), [6, 4, 6, 4, 6, 5]);
    let kept = links(&file, 1)[0].get(b"Dest").and_then(Object::as_array);
    let expected = ["XYZ".into(), 5.into(), Object::Null, 0.into()];
    assert_eq!(kept.expect("a target")[1..], expected);
    let found: Vec<_> = outline(&file).into_iter().map(|item| item.2).collect();
    assert_eq!(found, [Some(2), Some(6)]);
}

#[test]
fn web_links_stay() {
    let mut first = document(&["One"]);
    let mut second = document(&["Two"]);
    let base = dictionary! { "Base" => text("https://a.example/b/c") };
    catalog(&mut first).set("URI", base.clone());
    let base = dictionary! { "Base" => text("http://b.example/") };
    catalog(&mut second).set("URI", base);
    for doc in [&mut first, &mut second] {
        for address in ["https://x.example/?a#b", "../d.html", "mailto:a@b.example"] {
            let more = action("URI", "URI", text(address));
            let link = doc.add_object(link(more));
            add_annotation(doc, 1, link);
        }
    }
    let mut script = action("JavaScript", "JS", text("HIDDEN"));
    script.set("StructParent", 3);
    add_annotation(&mut first, 1, link(script));
    let bytes = merged(&[&first, &second]);
    assert!(!bytes.windows(6).any(|part| part == b"HIDDEN"));
    let file = lopdf::Document::load_mem(&bytes).expect("a readable file");
    let addresses = |page| {
        let links = links(&file, page).into_iter();
        let addresses = links.map(|link| {
            let action = link.get(b"A").and_then(Object::as_dict).expect("a link");
            let address = action.get(b"URI").and_then(Object::as_str);
            String::from_utf8_lossy(address.expect("an address")).into_owned()
        });
        addresses.collect::<Vec<String>>()
    };
    let (web, mail) = ("https://x.example/?a#b", "mailto:a@b.example");
    assert_eq!(addresses(1), [web, "https://a.example/d.html", mail]);
    assert_eq!(addresses(2), [web, "http://b.example/d.html", mail]);
}

#[test]
fn bookmarks_stay_nested() {
    let to = |doc: &lopdf::Document, page| {
        dictionary! { "Dest" => vec![page_id(doc, page).into(), "Fit".into()] }
    };
    let mut first = document(&["One", "Two"]);
    let mut open = to(&first, 1);
    open.set("Count", 7);
    let mut closed = to(&first, 1);
    closed.set("Count", -1);
    let items = [
        (0, "A", open),
        (1, "A.1", closed),
        (2, "A.1.1", to(&first, 2)),
        (1, "A.2", to(&first, 2)),
        (0, "B", dictionary! { "F" => 2 }),
    ];
    set_outline(&mut first, &items);
    let mut last = document(&["Four"]);
    let items = [(0, "C", to(&last, 1)), (1, "C.1", Dictionary::new())];
    set_outline(&mut last, &items);

    let file = read(&[&first, &document(&["Three"]), &last]);
    let item = |level, title: &str, page, count| (level, title.to_string(), page, count);
    let expected = [
        item(0, "A", Some(1), Some(2)),
        item(1, "A.1", Some(1), Some(-1)),
        item(2, "A.1.1", Some(2), None),
        item(1, "A.2", Some(2), None),
        item(0, "B", None, None),
        item(0, "C", Some(4), Some(-1)),
        item(1, "C.1", None, None),
    ];
    assert_eq!(outline(&file), expected);
}

#[test]
fn layers_keep_their_state() {
    let mut first = document(&["One"]);
    let hidden = add_layer(&mut first, false);
    show_in_layer(&mut first, hidden, "Hidden");
    let usage = dictionary! { "Print" => dictionary! { "PrintState" => "ON" } };
    let layer = first.get_dictionary_mut(hidden).expect("the layer");
    layer.set("Usage", usage);
    let mut second = document(&["Two"]);
    let shown = add_layer(&mut second, true);
    show_in_layer(&mut second, shown, "Shown");

    // Everything is off but one, and the page asks for one of two.
    let mut third = document(&["Three"]);
    let layers = ["Off", "On"]
        .map(|name| third.add_object(dictionary! { "Type" => "OCG", "Name" => text(name) }));
    let both = layers.map(Object::from).to_vec();
    let either = third.add_object(dictionary! { "Type" => "OCMD", "OCGs" => both.clone() });
    add_resource(&mut third, 1, "Properties", "Layer", either);
    let content = b"/OC /Layer BDC 0 0 200 200 re f EMC".to_vec();
    let content = third.add_object(Stream::new(Dictionary::new(), content));
    page_mut(&mut third, 1).set("Contents", content);
    let view = dictionary! { "BaseState" => "OFF", "ON" => vec![both[1].clone()] };
    let view = dictionary! { "OCGs" => both, "D" => view };
    catalog(&mut third).set("OCProperties", view);

    let file = read(&[&first, &second, &third]);
    let mut names = layer_names(&file, "OCGs");
    names.sort();
    assert_eq!(names, ["Hidden", "Off", "On", "Shown"]);
    let mut off = layer_names(&file, "OFF");
    off.sort();
    assert_eq!(off, ["Hidden", "Off"]);
    let all = file
        .objects
        .values()
        .filter_map(|object| object.as_dict().ok());
    assert!(all.into_iter().all(|dict| !dict.has(b"Usage")));
}

/// Content of a layer that is off is hidden even if there is no such object.
#[test]
fn a_missing_layer_does_not_show_its_content() {
    let mut doc = document(&["One"]);
    let missing = Object::from((9999, 0));
    let layers = dictionary! {
        "OCGs" => vec![missing.clone()], "D" => dictionary! { "OFF" => vec![missing.clone()] },
    };
    catalog(&mut doc).set("OCProperties", layers);
    add_resource(&mut doc, 1, "Properties", "Layer", missing);
    let part = open(&doc);
    assert_eq!(part.check_mergeable(), Err(PdfError::CannotRewrite));
}

#[test]
fn other_views_of_layers_are_refused() {
    for case in ["second view", "automatic", "usage of the reader"] {
        let mut doc = document(&["One"]);
        let layer = add_layer(&mut doc, false);
        show_in_layer(&mut doc, layer, "Hidden");
        let layers = vec![Object::from(layer)];
        let rule = |event: &str, category: &str| {
            let rule = dictionary! {
                "Event" => event, "Category" => vec![category.into()], "OCGs" => layers.clone(),
            };
            Object::from(vec![rule.into()])
        };
        let usage = match case {
            "automatic" => dictionary! { "Print" => dictionary! { "PrintState" => "ON" } },
            _ => dictionary! { "User" => dictionary! { "Type" => "Ind" } },
        };
        let dict = doc.get_dictionary_mut(layer).expect("the layer");
        dict.set("Usage", usage);
        let properties = catalog(&mut doc).get_mut(b"OCProperties");
        let properties = properties.and_then(Object::as_dict_mut).expect("them");
        let view = |properties: &mut Dictionary, rules| {
            let view = properties.get_mut(b"D").and_then(Object::as_dict_mut);
            view.expect("the view").set("AS", rules);
        };
        match case {
            "second view" => properties.set("Configs", vec![Dictionary::new().into()]),
            "automatic" => view(properties, rule("Print", "Print")),
            _ => view(properties, rule("View", "User")),
        }
        let parts = [open(&document(&["Two"])), open(&doc)];
        let refused = Err(PdfError::LayersNotSupported);
        assert_eq!(parts[1].check_mergeable(), refused, "{case}");
        assert_eq!(merge(&parts).map(|_| ()), refused, "{case}");
        assert_eq!(parts[0].check_mergeable(), Ok(()));
    }
}

#[test]
fn tags_and_labels_are_left_out() {
    let mut doc = document(&["One", "Two"]);
    let page = page_id(&doc, 1);
    let root = doc.new_object_id();
    let element = doc.add_object(dictionary! {
        "Type" => "StructElem", "S" => "P", "P" => root, "Pg" => page, "K" => 0,
    });
    let tree = dictionary! { "Type" => "StructTreeRoot", "K" => vec![Object::from(element)] };
    doc.set_object(root, tree);
    let labels = dictionary! { "Nums" => vec![0.into(), dictionary! { "S" => "r" }.into()] };
    let catalog = catalog(&mut doc);
    catalog.set("StructTreeRoot", root);
    catalog.set("MarkInfo", dictionary! { "Marked" => true });
    catalog.set("PageLabels", labels);
    catalog.set("Lang", text("en"));
    page_mut(&mut doc, 1).set("StructParents", 0);
    let form = common::add_form(&mut doc, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], "0 0 9 9 re f");
    let stream = doc.get_object_mut(form).and_then(Object::as_stream_mut);
    let dict = &mut stream.expect("the form").dict;
    dict.set("StructParents", 1);
    dict.set(
        "Unknown",
        vec![Object::from(element), page.into(), (9999, 0).into()],
    );
    add_resource(&mut doc, 1, "XObject", "X", form);
    // A resource can have the name of such a number.
    add_resource(&mut doc, 1, "XObject", "StructParent", form);
    add_resource(&mut doc, 1, "XObject", "Missing", (9998, 0));

    // `merged` looks for what is left.
    let file = read(&[&doc, &doc]);
    let forms = file.objects.values().filter_map(|object| {
        let dict = &object.as_stream().ok()?.dict;
        dict.get(b"Unknown").and_then(Object::as_array).ok()
    });
    let forms: Vec<_> = forms.collect();
    assert_eq!(forms.len(), 2);
    let nothing = vec![Object::Null; 3];
    assert!(forms.into_iter().all(|items| *items == nothing));
    let page = file.get_dictionary(page_id(&file, 1)).expect("the page");
    let resources = page.get(b"Resources").and_then(Object::as_dict);
    let names = resources.and_then(|dict| dict.get(b"XObject")?.as_dict());
    let names: Vec<_> = names.expect("the forms").iter().collect();
    assert_eq!(names.len(), 2);
}

#[test]
fn what_is_not_flattened_is_refused() {
    let refused = Err(PdfError::CannotRewrite);
    let mut field = document(&["One"]);
    add_filled_field(&mut field, 1, [100.0, 100.0, 200.0, 130.0], "value");
    assert_eq!(open(&field).check_mergeable(), refused);
    let flat = open(&field).flatten().expect("a flattened file").bytes;
    let flat = Document::open(flat).expect("the file must open");
    assert_eq!(flat.check_mergeable(), Ok(()));

    // Something that acts, in a place where nothing looks at it.
    let mut script = document(&["One"]);
    let action = dictionary! { "S" => "JavaScript", "JS" => text("a") };
    let action = script.add_object(action);
    add_resource(&mut script, 1, "ExtGState", "A", action);
    assert_eq!(open(&script).check_mergeable(), refused);

    let mut signed = document(&["One"]);
    let signature = signed.add_object(dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "Contents" => text("a"),
        "ByteRange" => numbers(&[0, 1, 2, 3]),
    });
    let field = dictionary! { "FT" => "Sig", "T" => text("a"), "V" => signature };
    let field = signed.add_object(field);
    common::set_form(&mut signed, &[field]);
    assert_eq!(open(&signed).check_mergeable(), Err(PdfError::Signed));

    assert_eq!(merge(&[]), Err(PdfError::NoPages));
}

/// A file can say the same thing in a loop, or let many pages share a long list. What is
/// written stays about as large as what was read.
#[test]
fn loops_and_shared_lists_stay_small() {
    let mut doc = document(&vec!["One"; 200]);
    let page = page_id(&doc, 1);
    let list = doc.new_object_id();
    let items: Vec<Object> = (0..500)
        .map(|_| {
            let more = dictionary! { "Dest" => vec![page.into(), "Fit".into()] };
            doc.add_object(link(more)).into()
        })
        .collect();
    doc.set_object(list, items);
    let states: Dictionary = (0..5000)
        .map(|at| {
            (
                format!("State{at}"),
                Object::from(dictionary! { "CA" => 1 }),
            )
        })
        .collect();
    let fonts = dictionary! { "F1" => common::helvetica() };
    let resources = dictionary! { "Font" => fonts, "ExtGState" => states };
    for page in 1..=200 {
        let page = page_mut(&mut doc, page);
        page.set("Annots", list);
        page.remove(b"Resources");
    }
    let root = common::page_tree(&doc);
    let tree = doc.get_dictionary_mut(root).expect("the tree");
    tree.set("Resources", resources);

    let outline = vec![(0, "A", Dictionary::new()), (1, "B", Dictionary::new())];
    set_outline(&mut doc, &outline);
    let first = catalog(&mut doc)
        .get(b"Outlines")
        .and_then(Object::as_reference);
    let first = first.expect("the outline");
    let item = doc
        .get_dictionary(first)
        .and_then(|root| root.get(b"First"));
    let item = item.and_then(Object::as_reference).expect("an item");
    let inner = doc.get_dictionary(item).and_then(|item| item.get(b"First"));
    let inner = inner.and_then(Object::as_reference).expect("an item");
    let looped = doc.get_dictionary_mut(inner).expect("the item");
    looped.set("First", item);
    looped.set("Next", inner);
    let names = doc.new_object_id();
    let kids = vec![Object::from(names), names.into()];
    doc.set_object(names, dictionary! { "Kids" => kids });
    catalog(&mut doc).set("Names", dictionary! { "Dests" => names });

    let size = common::save_classic(doc.clone()).len();
    let part = open(&doc);
    let bytes = merge(&[part]).expect("a merged file");
    assert!(bytes.len() < size + size / 4, "{} of {size}", bytes.len());
    let file = lopdf::Document::load_mem(&bytes).expect("a readable file");
    assert_eq!(check_objects(&file), Ok(()));
    assert_eq!(self::outline(&file).len(), 2);
}

/// A short address that is relative to a very long one, a very long name that many links
/// have, and a title that many items share.
#[test]
fn shared_texts_are_counted() {
    let long = "a".repeat(200_000);
    for case in ["base", "name", "title"] {
        let mut doc = document(&["One"]);
        let shared = doc.add_object(text(&long));
        let base = dictionary! { "Base" => text(&format!("http://a.example/{long}/")) };
        catalog(&mut doc).set("URI", base);
        if case == "title" {
            let more = dictionary! { "Title" => shared };
            set_outline(&mut doc, &vec![(0, "A", more); 1000]);
        } else {
            for _ in 0..1000 {
                let more = match case {
                    "base" => action("URI", "URI", text("b")),
                    _ => dictionary! { "Dest" => shared },
                };
                add_annotation(&mut doc, 1, link(more));
            }
        }
        let refused = Err(PdfError::TooComplex);
        assert_eq!(open(&doc).check_mergeable(), refused, "{case}");
    }
}

/// Nothing here may go as deep into itself as the file does.
#[test]
fn deep_structures_do_not_overflow() {
    let mut doc = document(&["One"]);
    let items: Vec<_> = (0..20_000)
        .map(|level| (level, "A", Dictionary::new()))
        .collect();
    set_outline(&mut doc, &items);
    let mut inner = doc.add_object(dictionary! { "CA" => 1 });
    for _ in 0..20_000 {
        inner = doc.add_object(dictionary! { "Next" => inner });
    }
    add_resource(&mut doc, 1, "ExtGState", "A", inner);
    let mut list = Object::from(1);
    for _ in 0..80 {
        list = vec![list].into();
    }
    add_resource(&mut doc, 1, "ExtGState", "B", list);
    let file = lopdf::Document::load_mem(&merge(&[open(&doc)]).expect("a merged file"));
    let file = file.expect("a readable file");
    assert_eq!(check_objects(&file), Ok(()));
    assert_eq!(outline(&file).len(), 20_000);
}

#[test]
fn the_same_parts_give_the_same_bytes() {
    let mut doc = with_names(1, 2);
    let layer = add_layer(&mut doc, false);
    show_in_layer(&mut doc, layer, "Hidden");
    let other = document(&["Two"]);
    let bytes = merged(&[&doc, &other]);
    assert!(bytes == merged(&[&doc, &other]));
    assert!(bytes != merged(&[&other, &doc]));
}

/// Files with object streams, encrypted files and merged files are parts like any other.
#[test]
fn other_kinds_of_files_can_be_merged() {
    let doc = document(&["One"]);
    let mut secret = document(&["Two"]);
    common::encrypt_aes(&mut secret);
    let again = merged(&[&doc, &doc]);
    let files = [
        common::save_modern(doc),
        common::save_classic(secret),
        again,
    ];
    let parts = files.map(|file| Document::open(file).expect("the file must open"));
    let bytes = merge(&parts).expect("a merged file");
    assert_eq!(check_merged(&parts, &bytes), Ok(()));
}

/// The metadata of a merged file is written afterwards.
#[test]
fn a_merged_file_can_be_drawn_on() {
    let mut doc = with_names(1, 2);
    add_annotation(&mut doc, 1, link(dictionary! { "Dest" => "Old" }));
    let written = Document::open(merged(&[&doc, &doc])).expect("the file must open");
    let meta = Meta {
        envelope_id: "00000000-0000-4000-8000-000000000001".into(),
        audit_hash: Some([7; 32]),
        stamp: false,
    };
    let fonts = Fonts::load(None).expect("the bundled fonts");
    let drawn = written.draw(&[], &fonts, &meta).expect("the drawn file");
    assert_eq!(Document::open(drawn).expect("a file").pages().len(), 6);
}

/// Flattens every file that can be, and merges each with the next one.
fn check_neighbours(files: impl Iterator<Item = (Line, Vec<u8>)>) {
    let (mut faults, mut pairs) = (Vec::new(), 0);
    let mut last: Option<(String, Document)> = None;
    let mut skipped = BTreeMap::new();
    for (line, bytes) in files {
        let path = line.path.clone();
        let next = corpus_support::without_panic_messages(&line, || {
            let doc = Document::open(bytes).map_err(|e| format!("open {e:?}"))?;
            let flat = doc.flatten().map_err(|e| format!("flatten {e:?}"))?;
            let flat = Document::open(flat.bytes).expect("a flattened file");
            flat.check_mergeable().map_err(|e| format!("merge {e:?}"))?;
            Ok::<_, String>(flat)
        });
        let flat = match next {
            Ok(flat) => flat,
            Err(reason) => {
                if line.expected.finish == "ok" {
                    faults.push(format!("{path}: {reason}"));
                }
                *skipped.entry(reason).or_insert(0usize) += 1;
                continue;
            }
        };
        if let Some((name, before)) = last {
            let parts = [before, flat];
            let result = corpus_support::without_panic_messages(&line, || {
                let bytes = merge(&parts).map_err(|error| format!("{error:?}"))?;
                check_merged(&parts, &bytes)
            });
            faults.extend(
                result
                    .err()
                    .map(|fault| format!("{name} and {path}: {fault}")),
            );
            pairs += 1;
            let [_, flat] = parts;
            last = Some((path, flat));
        } else {
            last = Some((path, flat));
        }
    }
    println!("{pairs} pairs, skips by reason: {skipped:?}");
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    assert!(pairs > 20, "{pairs} pairs");
}

fn built_files() -> impl Iterator<Item = (Line, Vec<u8>)> {
    let sets = [
        (BUILT, corpus_support::built::built_files()),
        (MUTATED, corpus_support::built::mutated_files()),
    ];
    let mut files: BTreeMap<_, _> = sets
        .into_iter()
        .flat_map(|(set, files)| {
            files
                .into_iter()
                .map(move |(name, bytes)| ((set.to_owned(), name), bytes))
        })
        .collect();
    let lines = corpus_support::read_manifest().expect("the manifest");
    lines
        .into_iter()
        .filter(|line| !line.is_fetched())
        .map(move |line| {
            let bytes = files
                .remove(&(line.set.clone(), line.path.clone()))
                .expect("a generated file");
            (line, bytes)
        })
}

#[test]
fn neighbours_in_the_built_corpus() {
    check_neighbours(built_files());
}

fn fetched_share(share: usize) {
    let lines = corpus_support::read_manifest().expect("the manifest");
    let lines: Vec<_> = lines.into_iter().filter(Line::is_fetched).collect();
    // Share a required file at each boundary so every pair runs exactly once.
    let boundary = |index| {
        let start = index * lines.len() / 4;
        start
            + lines[start..]
                .iter()
                .position(|line| line.expected.finish == "ok")
                .unwrap()
    };
    let start = if share == 0 { 0 } else { boundary(share) };
    let end = if share == 3 {
        lines.len()
    } else {
        boundary(share + 1) + 1
    };
    let fetched = lines[start..end].iter().map(|line| {
        let bytes = corpus_support::load_fetched(line).expect("the file");
        (line.clone(), bytes)
    });
    if share == 0 {
        check_neighbours(built_files().chain(fetched));
    } else {
        check_neighbours(fetched);
    }
}

#[test]
#[ignore = "needs the fetched files in corpus/.cache"]
fn neighbours_in_the_fetched_corpus_1() {
    fetched_share(0);
}

#[test]
#[ignore = "needs the fetched files in corpus/.cache"]
fn neighbours_in_the_fetched_corpus_2() {
    fetched_share(1);
}

#[test]
#[ignore = "needs the fetched files in corpus/.cache"]
fn neighbours_in_the_fetched_corpus_3() {
    fetched_share(2);
}

#[test]
#[ignore = "needs the fetched files in corpus/.cache"]
fn neighbours_in_the_fetched_corpus_4() {
    fetched_share(3);
}

#[test]
fn automatic_rules_without_a_layer_list_affect_no_layers() {
    let mut doc = document(&["One"]);
    let layer = add_layer(&mut doc, false);
    show_in_layer(&mut doc, layer, "Hidden");
    let usage = dictionary! { "Print" => dictionary! { "PrintState" => "ON" } };
    doc.get_dictionary_mut(layer).unwrap().set("Usage", usage);
    let properties = catalog(&mut doc)
        .get_mut(b"OCProperties")
        .unwrap()
        .as_dict_mut()
        .unwrap();
    let view = properties.get_mut(b"D").unwrap().as_dict_mut().unwrap();
    let rule = dictionary! { "Event" => "Print", "Category" => vec!["Print".into()] };
    view.set("AS", vec![rule.into()]);
    read(&[&doc]);
}

#[test]
fn resources_cannot_smuggle_in_targets_or_tags() {
    for hidden in [
        dictionary! { "S" => "GoTo", "D" => text("chapter") },
        dictionary! { "Type" => "StructElem", "S" => "P" },
        dictionary! { "S" => "URI", "URI" => text("relative") },
    ] {
        let mut doc = with_names(1, 2);
        catalog(&mut doc).set("URI", dictionary! { "Base" => text("https://a.example/") });
        add_resource(&mut doc, 1, "Properties", "Extra", hidden);
        assert_eq!(open(&doc).check_mergeable(), Err(PdfError::CannotRewrite));
    }
}

#[test]
fn every_page_box_and_unit_stays() {
    let mut doc = document(&["One"]);
    for key in ["TrimBox", "ArtBox", "BleedBox"] {
        let area = doc.add_object(numbers(&[1, 2, 300, 400]));
        page_mut(&mut doc, 1).set(key, area);
    }
    page_mut(&mut doc, 1).set("UserUnit", 2);
    let file = read(&[&document(&["Two"]), &doc]);
    let page = file.get_dictionary(page_id(&file, 2)).unwrap();
    for key in ["TrimBox", "ArtBox", "BleedBox"] {
        assert_eq!(
            page.get(key.as_bytes()).unwrap(),
            &Object::Array(numbers(&[1, 2, 300, 400]))
        );
    }
    assert_eq!(page.get(b"UserUnit").unwrap(), &Object::Integer(2));
}

#[test]
fn repeated_titles_count_across_parts() {
    let mut doc = document(&["One"]);
    let shared = doc.add_object(text(&"a".repeat(100_000)));
    let more = dictionary! { "Title" => shared };
    set_outline(&mut doc, &vec![(0, "A", more); 180]);
    assert_eq!(
        merge(&[open(&doc), open(&doc), open(&doc), open(&doc)]).map(drop),
        Err(PdfError::TooComplex)
    );
}

#[test]
fn relative_web_links_keep_their_query_and_escaped_path() {
    let mut doc = document(&["One"]);
    catalog(&mut doc).set(
        "URI",
        dictionary! { "Base" => text("https://a.example/a/b?q#old") },
    );
    for path in ["#new", "?other", "//b.example/x", "./%2e%2e/y", "/x/../z"] {
        add_annotation(&mut doc, 1, link(action("URI", "URI", text(path))));
    }
    let file = read(&[&doc]);
    let addresses: Vec<_> = links(&file, 1)
        .into_iter()
        .map(|link| {
            link.get(b"A")
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"URI")
                .unwrap()
                .clone()
        })
        .collect();
    assert_eq!(
        addresses,
        [
            "https://a.example/a/b?q#new",
            "https://a.example/a/b?other",
            "https://b.example/x",
            "https://a.example/a/%2e%2e/y",
            "https://a.example/z"
        ]
        .map(text)
    );
}

#[test]
fn copied_resources_cannot_reintroduce_a_named_link() {
    let mut doc = with_names(1, 2);
    let reused = doc.add_object(link(dictionary! { "Dest" => text("chapter") }));
    add_annotation(&mut doc, 1, reused);
    add_resource(&mut doc, 1, "Properties", "Link", reused);
    assert_eq!(open(&doc).check_mergeable(), Err(PdfError::CannotRewrite));
}

#[test]
fn a_shared_annotation_is_checked_once() {
    let mut doc = document(&["One"]);
    let mut note = link(dictionary! { "Dest" => vec![page_id(&doc, 1).into(), "Fit".into()] });
    note.set("Contents", text(&"a".repeat(100_000)));
    let note = doc.add_object(note);
    page_mut(&mut doc, 1).set("Annots", vec![Object::from(note); 1000]);
    let bytes = merge(&[open(&doc)]).expect("a single annotation");
    let file = lopdf::Document::load_mem(&bytes).expect("a file");
    assert_eq!(links(&file, 1).len(), 1000);
    assert!(bytes.len() < 200_000);
}

#[test]
fn stream_length_does_not_leave_a_spare_object() {
    let mut doc = document(&["One"]);
    let content = b"0 0 40 40 re f".to_vec();
    let length = doc.add_object(content.len() as i64);
    let mut stream = Stream::new(Dictionary::new(), content);
    stream.dict.set("Length", length);
    let id = doc.add_object(stream);
    page_mut(&mut doc, 1).set("Contents", id);
    merged(&[&doc]);
}

#[test]
fn membership_cannot_lose_a_layer() {
    for policy in ["AllOff", "AnyOff", "AnyOn"] {
        for missing in [true, false] {
            let mut doc = document(&["One"]);
            let lost = if missing { (9999, 0) } else { page_id(&doc, 1) };
            let mut groups = vec![Object::Reference(lost)];
            if policy == "AnyOn" {
                groups.push(add_layer(&mut doc, false).into());
            }
            let groups = doc.add_object(groups);
            let membership = dictionary! { "Type" => "OCMD", "P" => policy, "OCGs" => groups };
            // A reader also takes the dictionary of a stream for one.
            let stream = lopdf::Stream::new(membership.clone(), vec![]);
            for membership in [Object::from(membership), stream.into()] {
                let mut doc = doc.clone();
                let membership = doc.add_object(membership);
                show_in_layer(&mut doc, membership, "Group");
                assert_eq!(
                    open(&doc).check_mergeable(),
                    Err(PdfError::CannotRewrite),
                    "{policy} {lost:?}"
                );
            }
        }
    }
}

#[test]
fn hidden_links_keep_their_layer() {
    let mut doc = document(&["One"]);
    let layer = add_layer(&mut doc, false);
    let mut item = link(action("URI", "URI", text("https://a.example/")));
    item.set("OC", layer);
    let id = doc.add_object(item);
    add_annotation(&mut doc, 1, id);
    let file = read(&[&doc]);
    let oc = links(&file, 1)[0].get(b"OC").unwrap();
    let props = file
        .catalog()
        .unwrap()
        .get(b"OCProperties")
        .unwrap()
        .as_dict()
        .unwrap();
    let view = props.get(b"D").unwrap().as_dict().unwrap();
    assert_eq!(
        view.get(b"OFF").unwrap().as_array().unwrap(),
        std::slice::from_ref(oc)
    );
}

#[test]
fn newer_parts_raise_the_version() {
    let mut doc = document(&["Two"]);
    doc.version = "2.0".into();
    assert_eq!(read(&[&document(&["One"]), &doc]).version, "2.0");
}

#[test]
#[should_panic(expected = "required.pdf")]
fn required_files_cannot_be_skipped() {
    let mut line = Line::made_in_code(BUILT, "required.pdf");
    line.expected.finish = "ok".into();
    let bytes = common::save_classic(document(&["One"]));
    let good = (0..22).map(|_| (Line::made_in_code(BUILT, "sample"), bytes.clone()));
    check_neighbours(good.chain([(line, vec![])]));
}

#[test]
fn visibility_expressions_cannot_lose_a_layer() {
    for missing in [false, true] {
        let mut doc = document(&["One"]);
        let lost = if missing { (9999, 0) } else { page_id(&doc, 1) };
        let nested = doc.add_object(vec!["Or".into(), Object::Reference(lost)]);
        let membership = doc.add_object(
            dictionary! { "Type" => "OCMD", "VE" => vec!["And".into(), nested.into()] },
        );
        show_in_layer(&mut doc, membership, "Expression");
        assert_eq!(open(&doc).check_mergeable(), Err(PdfError::CannotRewrite));
    }
}
