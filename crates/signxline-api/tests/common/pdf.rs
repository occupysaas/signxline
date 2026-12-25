#![allow(dead_code)]
//! A small PDF writer for the tests of Plan 1.4b (reading 14).
//!
//! The 1.4a builder of `signxline-pdf` needs `lopdf`, which would be a new
//! dev-dependency here, so this one writes the file as text instead:
//! objects in order, a classic cross-reference table with computed offsets,
//! streams uncompressed. Its default page is the 1.4a one: Letter, "Hello"
//! in Helvetica 12 at 72, 720. It needs nothing but `std`, so the tests of
//! `apps/signxline` include it with `#[path]` too; each test binary uses
//! only some of its builders.

use std::fmt::Write as _;

/// A Letter page, `[x0, y0, x1, y1]` in points.
pub const LETTER: [f64; 4] = [0.0, 0.0, 612.0, 792.0];
/// An A4 page.
pub const A4: [f64; 4] = [0.0, 0.0, 595.2755905511812, 841.8897637795276];
/// The content of the default page.
pub const HELLO: &str = "BT /F1 12 Tf 72 720 Td (Hello) Tj ET";

/// One page. Its font `F1` is Helvetica.
#[derive(Clone)]
pub struct Page {
    pub media_box: [f64; 4],
    pub crop_box: Option<[f64; 4]>,
    pub rotate: Option<i32>,
    /// The content stream, written uncompressed; none when empty.
    pub content: Vec<u8>,
    /// Named XObjects in the page's resources.
    pub xobjects: Vec<(String, XObject)>,
}

impl Default for Page {
    fn default() -> Self {
        Page {
            media_box: LETTER,
            crop_box: None,
            rotate: None,
            content: HELLO.as_bytes().to_vec(),
            xobjects: Vec::new(),
        }
    }
}

impl Page {
    /// A page with no content.
    pub fn empty(media_box: [f64; 4]) -> Page {
        Page {
            media_box,
            content: Vec::new(),
            ..Page::default()
        }
    }

    /// A Letter page with one line of text in Helvetica 12 at 72, 720.
    pub fn with_text(text: &str) -> Page {
        Page::empty(LETTER).text(72.0, 720.0, 12.0, text)
    }

    /// Adds a line of black text in Helvetica.
    pub fn text(self, x: f64, y: f64, size: f64, text: &str) -> Page {
        let line = format!(
            "BT /F1 {} Tf {} {} Td {} Tj ET",
            num(size),
            num(x),
            num(y),
            literal(text)
        );
        self.append(&line)
    }

    /// Adds a line of white text, which a white page hides.
    pub fn white_text(self, x: f64, y: f64, size: f64, text: &str) -> Page {
        let line = format!(
            "q 1 1 1 rg BT /F1 {} Tf {} {} Td {} Tj ET Q",
            num(size),
            num(x),
            num(y),
            literal(text)
        );
        self.append(&line)
    }

    /// Adds raw content.
    pub fn append(mut self, content: &str) -> Page {
        if !self.content.is_empty() {
            self.content.push(b'\n');
        }
        self.content.extend_from_slice(content.as_bytes());
        self
    }

    pub fn rotate(mut self, degrees: i32) -> Page {
        self.rotate = Some(degrees);
        self
    }

    pub fn crop(mut self, crop_box: [f64; 4]) -> Page {
        self.crop_box = Some(crop_box);
        self
    }

    /// Draws an XObject under this name with the matrix `[a b c d e f]`.
    pub fn draw(mut self, name: &str, xobject: XObject, matrix: [f64; 6]) -> Page {
        self.xobjects.push((name.to_owned(), xobject));
        // `cm` takes six operands, not an array.
        let operands: Vec<String> = matrix.iter().map(|v| num(*v)).collect();
        let line = format!("q {} cm {} Do Q", operands.join(" "), pdf_name(name));
        self.append(&line)
    }
}

/// An XObject.
#[derive(Clone)]
pub enum XObject {
    /// A form; its font `F1` is Helvetica.
    Form {
        bbox: [f64; 4],
        content: Vec<u8>,
    },
    Image(Image),
}

/// An image with 8 bits per channel, rows from the top.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// `DeviceGray` when true, else `DeviceRGB`.
    pub gray: bool,
    /// A filter name such as `RunLengthDecode`, or none.
    pub filter: Option<String>,
    pub data: Vec<u8>,
}

/// A form XObject.
pub fn form_xobject(bbox: [f64; 4], content: &str) -> XObject {
    XObject::Form {
        bbox,
        content: content.as_bytes().to_vec(),
    }
}

/// An RGB image, uncompressed.
pub fn rgb_image(width: u32, height: u32, rgb: Vec<u8>) -> XObject {
    XObject::Image(Image {
        width,
        height,
        gray: false,
        filter: None,
        data: rgb,
    })
}

/// A grey image of one level, as a `/RunLengthDecode` stream.
pub fn gray_run_length_image(width: u32, height: u32, level: u8) -> XObject {
    let len = width as usize * height as usize;
    XObject::Image(Image {
        width,
        height,
        gray: true,
        filter: Some("RunLengthDecode".to_owned()),
        data: run_length(level, len),
    })
}

/// `len` bytes of `byte` as `/RunLengthDecode` data (PDF 32000-1, 7.4.5):
/// `0x81 byte` for each run of 128, one shorter run for the rest, then the
/// end mark `0x80`.
pub fn run_length(byte: u8, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len / 128 * 2 + 3);
    for _ in 0..len / 128 {
        out.extend_from_slice(&[0x81, byte]);
    }
    match len % 128 {
        0 => {}
        // A repeat needs at least 2 bytes; 1 byte is a literal run.
        1 => out.extend_from_slice(&[0, byte]),
        rest => out.extend_from_slice(&[(257 - rest) as u8, byte]),
    }
    out.push(0x80);
    out
}

/// `len` bytes that do not compress, the same for the same seed (a 64-bit
/// xorshift).
pub fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed ^ 0x9E37_79B9_7F4A_7C15;
    if x == 0 {
        x = 1;
    }
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(len);
    out
}

// ------------------------------------------------------------------ fields

/// A form field with its widgets.
#[derive(Clone)]
pub struct Field {
    pub name: String,
    pub kind: FieldKind,
    pub widgets: Vec<Widget>,
    pub tooltip: Option<String>,
    pub read_only: bool,
    pub required: bool,
}

/// One place where a field is shown.
#[derive(Clone)]
pub struct Widget {
    /// From 1.
    pub page: u32,
    /// `[x0, y0, x1, y1]` in user space.
    pub rect: [f64; 4],
    /// The state in which a check box or radio button is on.
    pub on_state: String,
    pub hidden: bool,
}

/// The type of a field and its value.
#[derive(Clone)]
pub enum FieldKind {
    Text {
        value: Option<String>,
        multiline: bool,
        max_length: Option<u32>,
    },
    CheckBox {
        checked: bool,
    },
    /// The widgets are the buttons; `selected` names one's on state.
    Radio {
        selected: Option<String>,
    },
    Choice {
        /// Export value and displayed text.
        options: Vec<(String, String)>,
        selected: Option<String>,
        combo: bool,
        multi_select: bool,
    },
    PushButton,
    Signature {
        signed: bool,
    },
}

fn widget(page: u32, rect: [f64; 4], on_state: &str) -> Widget {
    Widget {
        page,
        rect,
        on_state: on_state.to_owned(),
        hidden: false,
    }
}

impl Field {
    fn new(name: &str, kind: FieldKind, widgets: Vec<Widget>) -> Field {
        Field {
            name: name.to_owned(),
            kind,
            widgets,
            tooltip: None,
            read_only: false,
            required: false,
        }
    }

    pub fn tooltip(mut self, tooltip: &str) -> Field {
        self.tooltip = Some(tooltip.to_owned());
        self
    }

    pub fn read_only(mut self) -> Field {
        self.read_only = true;
        self
    }

    pub fn required(mut self) -> Field {
        self.required = true;
        self
    }

    /// Hides every widget.
    pub fn hidden(mut self) -> Field {
        for widget in &mut self.widgets {
            widget.hidden = true;
        }
        self
    }

    /// Shows the field once more, on this page.
    pub fn also_on(mut self, page: u32, rect: [f64; 4]) -> Field {
        let on_state = self
            .widgets
            .first()
            .map_or_else(String::new, |w| w.on_state.clone());
        self.widgets.push(Widget {
            page,
            rect,
            on_state,
            hidden: false,
        });
        self
    }
}

/// A single-line text field.
pub fn text_field(name: &str, page: u32, rect: [f64; 4], value: Option<&str>) -> Field {
    let kind = FieldKind::Text {
        value: value.map(str::to_owned),
        multiline: false,
        max_length: None,
    };
    Field::new(name, kind, vec![widget(page, rect, "")])
}

/// A multi-line text field with a maximum length.
pub fn multiline_field(
    name: &str,
    page: u32,
    rect: [f64; 4],
    value: Option<&str>,
    max_length: Option<u32>,
) -> Field {
    let kind = FieldKind::Text {
        value: value.map(str::to_owned),
        multiline: true,
        max_length,
    };
    Field::new(name, kind, vec![widget(page, rect, "")])
}

/// A check box whose on state is `Yes`.
pub fn check_box(name: &str, page: u32, rect: [f64; 4], checked: bool) -> Field {
    Field::new(
        name,
        FieldKind::CheckBox { checked },
        vec![widget(page, rect, "Yes")],
    )
}

/// A radio group: one button per `(page, rect, on state)`.
pub fn radio_group(name: &str, buttons: &[(u32, [f64; 4], &str)], selected: Option<&str>) -> Field {
    let widgets = buttons
        .iter()
        .map(|(page, rect, on_state)| widget(*page, *rect, on_state))
        .collect();
    let kind = FieldKind::Radio {
        selected: selected.map(str::to_owned),
    };
    Field::new(name, kind, widgets)
}

/// A list box, or a combo box with `combo`.
pub fn choice_field(
    name: &str,
    page: u32,
    rect: [f64; 4],
    options: &[(&str, &str)],
    selected: Option<&str>,
    combo: bool,
) -> Field {
    let kind = FieldKind::Choice {
        options: options
            .iter()
            .map(|(export, shown)| ((*export).to_owned(), (*shown).to_owned()))
            .collect(),
        selected: selected.map(str::to_owned),
        combo,
        multi_select: false,
    };
    Field::new(name, kind, vec![widget(page, rect, "")])
}

pub fn push_button(name: &str, page: u32, rect: [f64; 4]) -> Field {
    Field::new(name, FieldKind::PushButton, vec![widget(page, rect, "")])
}

/// A signature field; `signed` gives it a signature dictionary as value.
pub fn signature_field(name: &str, page: u32, rect: [f64; 4], signed: bool) -> Field {
    Field::new(
        name,
        FieldKind::Signature { signed },
        vec![widget(page, rect, "")],
    )
}

// -------------------------------------------------------------- documents

/// Pages and form fields.
#[derive(Clone, Default)]
pub struct Doc {
    pub pages: Vec<Page>,
    pub fields: Vec<Field>,
}

impl Doc {
    pub fn new(pages: Vec<Page>) -> Doc {
        Doc {
            pages,
            fields: Vec::new(),
        }
    }

    pub fn field(mut self, field: Field) -> Doc {
        self.fields.push(field);
        self
    }

    /// The file.
    pub fn build(&self) -> Vec<u8> {
        let mut w = Writer::default();
        let catalog = w.reserve();
        let tree = w.reserve();
        let font = w.add(
            b"<</Type/Font /Subtype/Type1 /BaseFont/Helvetica /Encoding/WinAnsiEncoding>>".to_vec(),
        );
        let page_ids: Vec<usize> = self.pages.iter().map(|_| w.reserve()).collect();

        let mut annots: Vec<Vec<usize>> = vec![Vec::new(); self.pages.len()];
        let mut fields = Vec::with_capacity(self.fields.len());
        for field in &self.fields {
            fields.push(write_field(&mut w, field, &page_ids, &mut annots, font));
        }

        for (i, page) in self.pages.iter().enumerate() {
            let mut resources = format!("/Font <</F1 {font} 0 R>>");
            if !page.xobjects.is_empty() {
                resources.push_str(" /XObject <<");
                for (name, xobject) in &page.xobjects {
                    let id = write_xobject(&mut w, xobject, font);
                    let _ = write!(resources, " {} {id} 0 R", pdf_name(name));
                }
                resources.push_str(" >>");
            }
            let mut dict = format!(
                "<</Type/Page /Parent {tree} 0 R /MediaBox {} /Resources <<{resources}>>",
                numbers(&page.media_box)
            );
            if let Some(crop_box) = &page.crop_box {
                let _ = write!(dict, " /CropBox {}", numbers(crop_box));
            }
            if let Some(rotate) = page.rotate {
                let _ = write!(dict, " /Rotate {rotate}");
            }
            if !page.content.is_empty() {
                let content = w.add_stream("", &page.content);
                let _ = write!(dict, " /Contents {content} 0 R");
            }
            if !annots[i].is_empty() {
                dict.push_str(" /Annots [");
                dict.push_str(&refs(&annots[i]));
                dict.push(']');
            }
            dict.push_str(">>");
            w.set(page_ids[i], dict.into_bytes());
        }

        let kids = refs(&page_ids);
        let pages = format!("<</Type/Pages /Count {} /Kids [{kids}]>>", self.pages.len());
        w.set(tree, pages.into_bytes());

        let mut root = format!("<</Type/Catalog /Pages {tree} 0 R");
        if !fields.is_empty() {
            let _ = write!(
                root,
                " /AcroForm <</Fields [{}] /DA (/Helv 0 Tf 0 g) /DR <</Font <</Helv {font} 0 R>>>>>>",
                refs(&fields)
            );
        }
        root.push_str(">>");
        w.set(catalog, root.into_bytes());
        w.finish(catalog)
    }
}

/// A document of these pages, without fields.
pub fn pdf(pages: &[Page]) -> Vec<u8> {
    Doc::new(pages.to_vec()).build()
}

/// The default page alone.
pub fn letter() -> Vec<u8> {
    pdf(&[Page::default()])
}

/// `count` pages without content, each with this box.
pub fn empty_pages(count: usize, media_box: [f64; 4]) -> Vec<u8> {
    Doc::new(vec![Page::empty(media_box); count]).build()
}

/// Page 1 Letter with `Sign /sn1/ here`, page 2 Letter turned by 90
/// degrees with `/sn1/`, each in Helvetica 12 at 72, 720 (Plan 1.4b Tasks
/// 9a and 9c).
pub fn two_pages() -> Vec<u8> {
    pdf(&[
        Page::with_text("Sign /sn1/ here"),
        Page::with_text("/sn1/").rotate(90),
    ])
}

/// The default page with one form field of each kind: a text field, a
/// multi-line text field, a check box, a radio group of two buttons, a
/// combo box, a list box, a push button and an unsigned signature field
/// (Plan 1.4b Tasks 9a and 9c).
pub fn form_pdf() -> Vec<u8> {
    Doc::new(vec![Page::default()])
        .field(text_field(
            "name",
            1,
            [72.0, 600.0, 272.0, 620.0],
            Some("Ada"),
        ))
        .field(multiline_field(
            "notes",
            1,
            [300.0, 560.0, 500.0, 620.0],
            Some("First line"),
            Some(200),
        ))
        .field(check_box("agree", 1, [72.0, 560.0, 86.0, 574.0], true))
        .field(radio_group(
            "pick",
            &[
                (1, [72.0, 520.0, 86.0, 534.0], "a"),
                (1, [100.0, 520.0, 114.0, 534.0], "b"),
            ],
            Some("b"),
        ))
        .field(choice_field(
            "color",
            1,
            [72.0, 480.0, 172.0, 500.0],
            &[("r", "Red"), ("g", "Green")],
            Some("g"),
            true,
        ))
        .field(choice_field(
            "size",
            1,
            [300.0, 440.0, 400.0, 500.0],
            &[("s", "Small"), ("l", "Large")],
            Some("s"),
            false,
        ))
        .field(push_button("reset", 1, [72.0, 400.0, 172.0, 420.0]))
        .field(signature_field(
            "sign",
            1,
            [72.0, 320.0, 272.0, 370.0],
            false,
        ))
        .build()
}

/// The default page alone: Letter, "Hello" (Plan 1.4b Task 9c).
pub fn letter_hello() -> Vec<u8> {
    letter()
}

/// The default page with a text field and a signed signature field (Plan
/// 1.4b Task 9c).
pub fn signed_form() -> Vec<u8> {
    Doc::new(vec![Page::default()])
        .field(text_field(
            "name",
            1,
            [72.0, 600.0, 272.0, 620.0],
            Some("Ada"),
        ))
        .field(signature_field(
            "sign",
            1,
            [72.0, 320.0, 272.0, 370.0],
            true,
        ))
        .build()
}

/// A Letter page whose text `text` is drawn in white at 72, 720, which the
/// white page hides (Plan 1.4b Task 9c, spec §14).
pub fn hidden_text(text: &str) -> Vec<u8> {
    pdf(&[Page::empty(LETTER).white_text(72.0, 720.0, 12.0, text)])
}

/// A Letter page with `count` letters `x` in Helvetica 6, separated by
/// spaces, 50 to a line
/// from 40, 760 down, all within the page (Plan 1.4b Task 9c).
pub fn many_x(count: usize) -> Vec<u8> {
    let mut page = Page::empty(LETTER);
    let mut left = count;
    let mut y = 760.0;
    while left > 0 {
        let n = left.min(50);
        // One word each: a run of letters is one match (`find_anchors`).
        page = page.text(40.0, y, 6.0, &vec!["x"; n].join(" "));
        left -= n;
        y -= 8.0;
    }
    pdf(&[page])
}

// ------------------------------------------------------------------ writer

/// Objects by number from 1.
#[derive(Default)]
struct Writer {
    objects: Vec<Vec<u8>>,
}

impl Writer {
    fn reserve(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len()
    }

    fn set(&mut self, id: usize, body: Vec<u8>) {
        self.objects[id - 1] = body;
    }

    fn add(&mut self, body: Vec<u8>) -> usize {
        self.objects.push(body);
        self.objects.len()
    }

    /// A stream with these extra dictionary entries.
    fn add_stream(&mut self, entries: &str, data: &[u8]) -> usize {
        let mut body = format!("<<{entries} /Length {}>>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.add(body)
    }

    fn finish(self, root: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::with_capacity(self.objects.len());
        for (i, body) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let size = self.objects.len() + 1;
        let mut table = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for offset in offsets {
            // Each entry is 20 bytes, its line end included.
            let _ = writeln!(table, "{offset:010} 00000 n ");
        }
        let id = "<7369676e786c696e652d74657374>";
        let _ = writeln!(
            table,
            "trailer\n<</Size {size} /Root {root} 0 R /ID [{id} {id}]>>\nstartxref\n{xref}\n%%EOF"
        );
        out.extend_from_slice(table.as_bytes());
        out
    }
}

fn write_xobject(w: &mut Writer, xobject: &XObject, font: usize) -> usize {
    match xobject {
        XObject::Form { bbox, content } => w.add_stream(
            &format!(
                "/Type/XObject /Subtype/Form /BBox {} /Resources <</Font <</F1 {font} 0 R>>>>",
                numbers(bbox)
            ),
            content,
        ),
        XObject::Image(image) => {
            let mut entries = format!(
                "/Type/XObject /Subtype/Image /Width {} /Height {} /ColorSpace /{} /BitsPerComponent 8",
                image.width,
                image.height,
                if image.gray {
                    "DeviceGray"
                } else {
                    "DeviceRGB"
                }
            );
            if let Some(filter) = &image.filter {
                let _ = write!(entries, " /Filter {}", pdf_name(filter));
            }
            w.add_stream(&entries, &image.data)
        }
    }
}

/// Ff bits (PDF 32000-1, 12.7.3.1, 12.7.4).
const READ_ONLY: u32 = 1;
const REQUIRED: u32 = 1 << 1;
const MULTILINE: u32 = 1 << 12;
const NO_TOGGLE_TO_OFF: u32 = 1 << 14;
const RADIO: u32 = 1 << 15;
const PUSH_BUTTON: u32 = 1 << 16;
const COMBO: u32 = 1 << 17;
const MULTI_SELECT: u32 = 1 << 21;

/// The longest text an appearance shows; the value itself is kept whole.
const APPEARANCE_TEXT: usize = 100;

/// Writes a field and its widgets; returns the field's object.
fn write_field(
    w: &mut Writer,
    field: &Field,
    page_ids: &[usize],
    annots: &mut [Vec<usize>],
    font: usize,
) -> usize {
    let mut flags = 0;
    if field.read_only {
        flags |= READ_ONLY;
    }
    if field.required {
        flags |= REQUIRED;
    }
    let mut entries = format!("/T {}", literal(&field.name));
    if let Some(tooltip) = &field.tooltip {
        let _ = write!(entries, " /TU {}", literal(tooltip));
    }
    match &field.kind {
        FieldKind::Text {
            value,
            multiline,
            max_length,
        } => {
            entries.push_str(" /FT/Tx");
            if *multiline {
                flags |= MULTILINE;
            }
            if let Some(value) = value {
                let _ = write!(entries, " /V {}", literal(value));
            }
            if let Some(max_length) = max_length {
                let _ = write!(entries, " /MaxLen {max_length}");
            }
        }
        FieldKind::CheckBox { checked } => {
            entries.push_str(" /FT/Btn");
            let on = field.widgets.first().map_or("Yes", |w| w.on_state.as_str());
            let value = if *checked { on } else { "Off" };
            let _ = write!(entries, " /V {}", pdf_name(value));
        }
        FieldKind::Radio { selected } => {
            entries.push_str(" /FT/Btn");
            flags |= RADIO | NO_TOGGLE_TO_OFF;
            let value = selected.as_deref().unwrap_or("Off");
            let _ = write!(entries, " /V {}", pdf_name(value));
        }
        FieldKind::Choice {
            options,
            selected,
            combo,
            multi_select,
        } => {
            entries.push_str(" /FT/Ch /Opt [");
            for (export, shown) in options {
                let _ = write!(entries, "[{} {}]", literal(export), literal(shown));
            }
            entries.push(']');
            if *combo {
                flags |= COMBO;
            }
            if *multi_select {
                flags |= MULTI_SELECT;
            }
            if let Some(selected) = selected {
                let _ = write!(entries, " /V {}", literal(selected));
            }
        }
        FieldKind::PushButton => {
            entries.push_str(" /FT/Btn");
            flags |= PUSH_BUTTON;
        }
        FieldKind::Signature { signed } => {
            entries.push_str(" /FT/Sig");
            if *signed {
                let signature = w.add(
                    b"<</Type/Sig /Filter/Adobe.PPKLite /SubFilter/adbe.pkcs7.detached /ByteRange [0 10 20 10] /Contents <0000000000000000>>>"
                        .to_vec(),
                );
                let _ = write!(entries, " /V {signature} 0 R");
            }
        }
    }
    if flags != 0 {
        let _ = write!(entries, " /Ff {flags}");
    }

    let merged = field.widgets.len() == 1 && !matches!(field.kind, FieldKind::Radio { .. });
    if merged {
        let widget = &field.widgets[0];
        let own = widget_entries(w, field, widget, page_ids, font);
        let id = w.add(format!("<<{entries} {own}>>").into_bytes());
        annots[widget.page as usize - 1].push(id);
        return id;
    }
    let parent = w.reserve();
    let mut kids = Vec::with_capacity(field.widgets.len());
    for widget in &field.widgets {
        let own = widget_entries(w, field, widget, page_ids, font);
        let id = w.add(format!("<</Parent {parent} 0 R {own}>>").into_bytes());
        annots[widget.page as usize - 1].push(id);
        kids.push(id);
    }
    w.set(
        parent,
        format!("<<{entries} /Kids [{}]>>", refs(&kids)).into_bytes(),
    );
    parent
}

/// A widget's own entries, its appearance included.
fn widget_entries(
    w: &mut Writer,
    field: &Field,
    widget: &Widget,
    page_ids: &[usize],
    font: usize,
) -> String {
    let page = page_ids[widget.page as usize - 1];
    let flags = if widget.hidden { 2 } else { 4 };
    let mut entries = format!(
        "/Type/Annot /Subtype/Widget /Rect {} /P {page} 0 R /F {flags}",
        numbers(&widget.rect)
    );
    let (width, height) = (
        (widget.rect[2] - widget.rect[0]).abs(),
        (widget.rect[3] - widget.rect[1]).abs(),
    );
    let bbox = [0.0, 0.0, width, height];
    let form = |w: &mut Writer, content: &str| {
        w.add_stream(
            &format!(
                "/Type/XObject /Subtype/Form /BBox {} /Resources <</Font <</F1 {font} 0 R>>>>",
                numbers(&bbox)
            ),
            content.as_bytes(),
        )
    };
    let shown_text = |text: &str| {
        let text: String = text.chars().take(APPEARANCE_TEXT).collect();
        format!(
            "/Tx BMC q BT /F1 10 Tf 2 4 Td {} Tj ET Q EMC",
            literal(&text)
        )
    };
    match &field.kind {
        FieldKind::Text { value, .. } => {
            if let Some(value) = value {
                let appearance = form(w, &shown_text(value));
                let _ = write!(entries, " /AP <</N {appearance} 0 R>>");
            }
        }
        FieldKind::Choice {
            options, selected, ..
        } => {
            let shown = selected
                .as_ref()
                .and_then(|s| options.iter().find(|(export, _)| export == s))
                .map_or("", |(_, shown)| shown.as_str());
            let appearance = form(w, &shown_text(shown));
            let _ = write!(entries, " /AP <</N {appearance} 0 R>>");
        }
        FieldKind::CheckBox { .. } | FieldKind::Radio { .. } => {
            let on_content = format!(
                "0 0 0 rg 2 2 {} {} re f",
                num((width - 4.0).max(0.0)),
                num((height - 4.0).max(0.0))
            );
            let on = form(w, &on_content);
            let off = form(w, "");
            let is_on = match &field.kind {
                FieldKind::CheckBox { checked } => *checked,
                FieldKind::Radio { selected } => {
                    selected.as_deref() == Some(widget.on_state.as_str())
                }
                _ => false,
            };
            let state = if is_on {
                widget.on_state.as_str()
            } else {
                "Off"
            };
            let _ = write!(
                entries,
                " /AS {} /AP <</N <<{} {on} 0 R /Off {off} 0 R>>>>",
                pdf_name(state),
                pdf_name(&widget.on_state)
            );
        }
        FieldKind::PushButton => {
            let content = format!("0.8 g 0 0 {} {} re f", num(width), num(height));
            let appearance = form(w, &content);
            let _ = write!(entries, " /AP <</N {appearance} 0 R>>");
        }
        FieldKind::Signature { .. } => {
            let appearance = form(w, "");
            let _ = write!(entries, " /AP <</N {appearance} 0 R>>");
        }
    }
    entries
}

// ---------------------------------------------------------------- syntax

/// A number as PDF writes it. `f64`'s `Display` never uses an exponent.
fn num(value: f64) -> String {
    format!("{value}")
}

/// `[a b c …]`.
fn numbers(values: &[f64]) -> String {
    let parts: Vec<String> = values.iter().map(|v| num(*v)).collect();
    format!("[{}]", parts.join(" "))
}

/// `1 0 R 2 0 R …`.
fn refs(ids: &[usize]) -> String {
    let mut out = String::with_capacity(ids.len() * 10);
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let _ = write!(out, "{id} 0 R");
    }
    out
}

/// A text string: a literal for ASCII, else UTF-16BE with its byte order
/// mark, in hex.
pub fn literal(text: &str) -> String {
    if text.is_ascii() {
        let mut out = String::with_capacity(text.len() + 2);
        out.push('(');
        for c in text.chars() {
            match c {
                '(' | ')' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                '\r' => out.push_str("\\r"),
                '\n' => out.push_str("\\n"),
                c => out.push(c),
            }
        }
        out.push(')');
        out
    } else {
        let mut out = String::from("<FEFF");
        for unit in text.encode_utf16() {
            let _ = write!(out, "{unit:04X}");
        }
        out.push('>');
        out
    }
}

/// A name, with `#xx` for every byte that is not a regular character.
pub fn pdf_name(name: &str) -> String {
    let mut out = String::from("/");
    for byte in name.bytes() {
        let regular = (0x21..=0x7E).contains(&byte) && !b"#()<>[]{}/%".contains(&byte);
        if regular {
            out.push(byte as char);
        } else {
            let _ = write!(out, "#{byte:02X}");
        }
    }
    out
}
