//! Reads AcroForm fields, and finds signatures. No field may be missing without
//! an error because something before it in a list is damaged.

use std::collections::HashMap;
use std::fmt;

use hayro_syntax::Pdf;
use hayro_syntax::object::{self, Array, Dict, FromBytes, MaybeRef, Name, ObjRef, Object};
use hayro_syntax::xref::XRef;

use crate::geometry::Frame;
use crate::{PdfError, Point, Rect};

/// How many parents of a widget are looked at.
const MAX_PARENTS: usize = 32;

/// What an option or a selected choice counts against the text limit, besides
/// its text. A list of empty ones takes memory too.
const ITEM_BYTES: usize = 16;

/// A form field at one of its places. A field that is shown several times, such
/// as a radio group, has one entry for each.
#[derive(Clone, PartialEq)]
pub struct FormField {
    /// The names of the field and its parents from the outermost one, joined
    /// with ".". Empty if none of them has a name.
    pub name: String,
    pub tooltip: Option<String>,
    pub kind: FieldKind,
    /// Starts at 1.
    pub page: u32,
    pub bounds: Rect,
    /// For a check box or a radio button, the name of the state that is on.
    /// Selected choices are export values, joined with newlines.
    pub value: Option<String>,
    /// Like `value`.
    pub default_value: Option<String>,
    pub read_only: bool,
    pub required: bool,
    /// Not shown on the screen.
    pub hidden: bool,
}

/// The type of a form field, and what only that type has.
#[derive(Clone, PartialEq)]
pub enum FieldKind {
    Text {
        multiline: bool,
        max_length: Option<u32>,
    },
    CheckBox {
        /// The name of the state in which the box is ticked. Empty if the
        /// document doesn't say.
        on_state: String,
        checked: bool,
    },
    Radio {
        /// Tells the buttons of a group apart. Empty if the document doesn't
        /// say.
        on_state: String,
        checked: bool,
    },
    Choice {
        options: Vec<ChoiceOption>,
        combo: bool,
        multi_select: bool,
    },
    PushButton,
    Signature {
        signed: bool,
    },
}

/// An entry of a choice field.
#[derive(Clone, PartialEq, Eq)]
pub struct ChoiceOption {
    /// What the field's value is when this is selected.
    pub export: String,
    /// What is shown.
    pub display: String,
}

/// Leaves out all text, so that what someone typed can't end up in a log.
impl fmt::Debug for FormField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FormField")
            .field("kind", &self.kind)
            .field("page", &self.page)
            .field("bounds", &self.bounds)
            .field("read_only", &self.read_only)
            .field("required", &self.required)
            .field("hidden", &self.hidden)
            .finish_non_exhaustive()
    }
}

/// Leaves out the names of the states, and shows only how many options there
/// are.
impl fmt::Debug for FieldKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FieldKind::Text {
                multiline,
                max_length,
            } => f
                .debug_struct("Text")
                .field("multiline", multiline)
                .field("max_length", max_length)
                .finish(),
            FieldKind::CheckBox { checked, .. } => f
                .debug_struct("CheckBox")
                .field("checked", checked)
                .finish_non_exhaustive(),
            FieldKind::Radio { checked, .. } => f
                .debug_struct("Radio")
                .field("checked", checked)
                .finish_non_exhaustive(),
            FieldKind::Choice {
                options,
                combo,
                multi_select,
            } => f
                .debug_struct("Choice")
                .field("options", &options.len())
                .field("combo", combo)
                .field("multi_select", multi_select)
                .finish(),
            FieldKind::PushButton => f.write_str("PushButton"),
            FieldKind::Signature { signed } => {
                f.debug_struct("Signature").field("signed", signed).finish()
            }
        }
    }
}

/// Leaves out the text.
impl fmt::Debug for ChoiceOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChoiceOption").finish_non_exhaustive()
    }
}

/// What may be read from the form of one document.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) widgets: usize,
    /// All text in UTF-8. Text that several fields inherit counts for each.
    pub(crate) text_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            widgets: 100_000,
            text_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Returns the fields in page order, and on a page in the order of its
/// annotations, or `TooComplex` when there is more than the limits allow. The
/// result is never cut short.
pub(crate) fn read(pdf: &Pdf, limits: Limits) -> Result<Vec<FormField>, PdfError> {
    let mut reader = Reader {
        left: limits,
        tree: FieldTree::new(pdf),
    };
    let mut fields = Vec::new();
    for (number, page) in (1..).zip(pdf.pages().iter()) {
        let Some(annotations) = page.raw().get::<Array<'_>>("Annots") else {
            continue;
        };
        check_complete(&annotations)?;
        let frame = Frame::new(page)?;
        for item in annotations.raw_iter() {
            let Some((id, widget)) = reader.tree.widget(item) else {
                continue;
            };
            let widgets = reader.left.widgets.checked_sub(1);
            reader.left.widgets = widgets.ok_or(PdfError::TooComplex)?;
            let chain = reader.tree.chain(id, widget);
            fields.extend(reader.field(&chain, number, frame)?);
        }
    }
    Ok(fields)
}

/// Whether any object of the file is a signature. The tree of fields isn't
/// followed: it can be damaged or lack the field, and a missed signature would
/// be broken without a warning. A signature that nothing refers to any more
/// counts too.
pub(crate) fn has_signatures(pdf: &Pdf) -> bool {
    // hayro repairs its list of objects when it meets a wrong offset, but the
    // running scan still uses the old list. So what the repair found is only
    // seen by a second scan.
    let scan = || pdf.objects().into_iter().any(holds_signature);
    scan() || scan()
}

/// Looks at an object and at everything written directly inside it.
fn holds_signature(object: Object<'_>) -> bool {
    let mut pending = vec![object];
    while let Some(object) = pending.pop() {
        let dict = match object {
            Object::Dict(dict) => dict,
            Object::Stream(stream) => stream.dict().clone(),
            Object::Array(array) => {
                pending.extend(array.raw_iter().filter_map(direct));
                continue;
            }
            _ => continue,
        };
        if is_signature(&dict) || is_signed_field(&dict) {
            return true;
        }
        pending.extend(dict.entries().filter_map(|(_, value)| direct(value)));
    }
    false
}

fn direct(item: MaybeRef<Object<'_>>) -> Option<Object<'_>> {
    match item {
        MaybeRef::NotRef(object) => Some(object),
        MaybeRef::Ref(_) => None,
    }
}

/// `/Type` is optional in a signature, and `/ByteRange` is in all but very old
/// ones.
fn is_signature(dict: &Dict<'_>) -> bool {
    let has_type = matches!(
        own(dict, "Type"),
        Some(Object::Name(name)) if matches!(name.as_str(), "Sig" | "DocTimeStamp")
    );
    has_type || dict.contains_key("ByteRange")
}

/// Only a signature field has a dictionary as its value. The type isn't looked
/// at, because it can be inherited.
fn is_signed_field(dict: &Dict<'_>) -> bool {
    let is_field = ["FT", "T", "Kids", "Parent"]
        .iter()
        .any(|key| dict.contains_key(key));
    is_field && matches!(own(dict, "V"), Some(Object::Dict(_)))
}

/// The entry of a dictionary. `null` is the same as no entry.
fn own<'a>(dict: &Dict<'a>, key: &str) -> Option<Object<'a>> {
    let value = dict.get::<Object<'a>>(key);
    value.filter(|value| !matches!(value, Object::Null(_)))
}

/// The entry of the widget, or of the nearest parent that has one.
fn inherited<'a>(chain: &[Dict<'a>], key: &str) -> Option<Object<'a>> {
    chain.iter().find_map(|field| own(field, key))
}

/// The bits of a flags entry.
fn flags(value: Option<Object<'_>>) -> u32 {
    let number = value.and_then(Object::into_number);
    number.map_or(0, |number| number.as_i64() as u32)
}

/// Whether a bit is set. As in ISO 32000, the lowest one is bit 1.
fn has_bit(flags: u32, bit: u32) -> bool {
    flags & (1 << (bit - 1)) != 0
}

/// hayro ends an array without an error at an item that is damaged in certain
/// ways, and the items after it are lost. A copy with a mark at its end shows
/// whether the end is reached.
pub(crate) fn check_complete(array: &Array<'_>) -> Result<(), PdfError> {
    const MARK: &[u8] = b"SignxlineEnd";
    let copy = [b"[", array.data(), b"\n/", MARK, b"]"].concat();
    let copy = Array::from_bytes(&copy).ok_or(PdfError::Malformed)?;
    match copy.raw_iter().last() {
        Some(MaybeRef::NotRef(Object::Name(name))) if *name == *MARK => Ok(()),
        _ => Err(PdfError::Malformed),
    }
}

/// The items of an array, with `None` for each reference that leads nowhere.
/// `Array::iter` would stop there.
fn items<'a>(xref: &'a XRef, array: &Array<'a>) -> impl Iterator<Item = Option<Object<'a>>> {
    let items = array.raw_iter();
    items.map(move |item| match item {
        MaybeRef::Ref(id) => xref.get::<Object<'a>>(id.into()),
        MaybeRef::NotRef(object) => Some(object),
    })
}

/// Follows widgets to their parents.
struct FieldTree<'a> {
    xref: &'a XRef,
    /// Many widgets can share a parent with a long list of kids.
    parents: HashMap<ObjRef, Option<Dict<'a>>>,
}

impl<'a> FieldTree<'a> {
    fn new(pdf: &'a Pdf) -> Self {
        FieldTree {
            xref: pdf.xref(),
            parents: HashMap::new(),
        }
    }

    /// Returns `None` for an annotation that isn't a widget.
    fn widget(&self, item: MaybeRef<Object<'a>>) -> Option<(Option<ObjRef>, Dict<'a>)> {
        let id = item.as_obj_ref();
        let widget = match item {
            MaybeRef::Ref(id) => self.xref.get::<Dict<'a>>(id.into())?,
            MaybeRef::NotRef(object) => object.into_dict()?,
        };
        let subtype = widget.get::<Name<'a>>("Subtype")?;
        (subtype.as_str() == "Widget").then_some((id, widget))
    }

    /// The widget and its parents, nearest first. Ends at a cycle.
    fn chain(&mut self, id: Option<ObjRef>, widget: Dict<'a>) -> Vec<Dict<'a>> {
        let mut seen: Vec<ObjRef> = id.into_iter().collect();
        let mut chain = vec![widget];
        while let Some(field) = chain.last()
            && chain.len() <= MAX_PARENTS
        {
            let parent = match field.get_ref("Parent") {
                Some(id) if seen.contains(&id) => None,
                Some(id) => {
                    seen.push(id);
                    let xref = self.xref;
                    let parent = self.parents.entry(id);
                    parent.or_insert_with(|| xref.get(id.into())).clone()
                }
                None => field.get::<Dict<'a>>("Parent"),
            };
            let Some(parent) = parent else {
                break;
            };
            chain.push(parent);
        }
        chain
    }
}

struct Reader<'a> {
    /// What is left of the document's limits.
    left: Limits,
    tree: FieldTree<'a>,
}

impl<'a> Reader<'a> {
    /// Returns `None` for a widget without a known type or a usable position.
    fn field(
        &mut self,
        chain: &[Dict<'a>],
        page: u32,
        frame: Frame,
    ) -> Result<Option<FormField>, PdfError> {
        let widget = &chain[0];
        let Some(bounds) = bounds(widget, frame) else {
            return Ok(None);
        };
        let Some(Object::Name(field_type)) = inherited(chain, "FT") else {
            return Ok(None);
        };
        let field_flags = flags(inherited(chain, "Ff"));
        let value = inherited(chain, "V");
        let kind = match field_type.as_str() {
            "Tx" => FieldKind::Text {
                multiline: has_bit(field_flags, 13),
                max_length: inherited(chain, "MaxLen")
                    .and_then(Object::into_number)
                    .and_then(|length| u32::try_from(length.as_i64()).ok()),
            },
            "Btn" if has_bit(field_flags, 17) => FieldKind::PushButton,
            "Btn" => self.button(widget, has_bit(field_flags, 16), value.as_ref())?,
            "Ch" => FieldKind::Choice {
                options: self.options(inherited(chain, "Opt"))?,
                combo: has_bit(field_flags, 18),
                multi_select: has_bit(field_flags, 22),
            },
            "Sig" => FieldKind::Signature {
                signed: matches!(value, Some(Object::Dict(_))),
            },
            _ => return Ok(None),
        };
        let (value, default_value) = match kind {
            FieldKind::PushButton | FieldKind::Signature { .. } => (None, None),
            _ => (self.value(value)?, self.value(inherited(chain, "DV"))?),
        };
        let (name, tooltip) = self.name_and_tooltip(chain)?;
        let widget_flags = flags(own(widget, "F"));
        Ok(Some(FormField {
            name,
            tooltip,
            kind,
            page,
            bounds,
            value,
            default_value,
            read_only: has_bit(field_flags, 1),
            required: has_bit(field_flags, 2),
            // Hidden and NoView.
            hidden: has_bit(widget_flags, 2) || has_bit(widget_flags, 6),
        }))
    }

    /// A widget without a name is a part of the nearest parent that has one, so
    /// the tooltip is looked for up to there. A tooltip isn't inherited.
    fn name_and_tooltip(
        &mut self,
        chain: &[Dict<'a>],
    ) -> Result<(String, Option<String>), PdfError> {
        let mut tooltip = None;
        let mut parts = Vec::new();
        for field in chain {
            if parts.is_empty() && tooltip.is_none() {
                tooltip = self.text(own(field, "TU"))?;
            }
            let part = self.text(own(field, "T"))?;
            if let Some(part) = part.filter(|part| !part.is_empty()) {
                if !parts.is_empty() {
                    self.charge(1)?;
                }
                parts.push(part);
            }
        }
        parts.reverse();
        Ok((parts.join("."), tooltip))
    }

    /// A check box or a radio button. A missing `/AS` is replaced by the
    /// field's value.
    fn button(
        &mut self,
        widget: &Dict<'a>,
        radio: bool,
        value: Option<&Object<'a>>,
    ) -> Result<FieldKind, PdfError> {
        let shown = own(widget, "AS");
        let shown = shown.as_ref().and_then(state);
        let value = value.and_then(state);
        let is_on = |state: &&[u8]| **state != *b"Off";
        let on_state = first_on_state(widget)
            .or_else(|| shown.filter(is_on).map(<[u8]>::to_vec))
            // The value of a radio group says nothing about a single button.
            .or_else(|| {
                let value = value.filter(|_| !radio);
                value.filter(is_on).map(<[u8]>::to_vec)
            })
            .unwrap_or_default();
        let checked = !on_state.is_empty() && shown.or(value) == Some(on_state.as_slice());
        let on_state = self.name(&on_state)?;
        Ok(if radio {
            FieldKind::Radio { on_state, checked }
        } else {
            FieldKind::CheckBox { on_state, checked }
        })
    }

    /// Each option is a string, or an array of the export value and the text
    /// that is shown. Anything else is left out.
    fn options(&mut self, options: Option<Object<'a>>) -> Result<Vec<ChoiceOption>, PdfError> {
        let mut read = Vec::new();
        let Some(Object::Array(options)) = options else {
            return Ok(read);
        };
        let xref = self.tree.xref;
        for option in items(xref, &options) {
            self.charge(ITEM_BYTES)?;
            let (export, display) = match option {
                Some(Object::Array(pair)) => {
                    let mut pair = items(xref, &pair);
                    (pair.next().flatten(), pair.next().flatten())
                }
                option => (option, None),
            };
            let Some(export) = self.text(export)? else {
                continue;
            };
            let display = match self.text(display)? {
                Some(display) => display,
                None => {
                    self.charge(export.len())?;
                    export.clone()
                }
            };
            read.push(ChoiceOption { export, display });
        }
        check_complete(&options)?;
        Ok(read)
    }

    /// A text, the name of a state, or an array of selected choices.
    fn value(&mut self, value: Option<Object<'a>>) -> Result<Option<String>, PdfError> {
        let Some(Object::Array(selected)) = value else {
            return self.text(value);
        };
        let mut lines = Vec::new();
        for item in items(self.tree.xref, &selected) {
            self.charge(ITEM_BYTES)?;
            lines.extend(self.text(item)?);
        }
        check_complete(&selected)?;
        Ok((!lines.is_empty()).then(|| lines.join("\n")))
    }

    /// The text of a string, a stream or a name.
    fn text(&mut self, object: Option<Object<'a>>) -> Result<Option<String>, PdfError> {
        match object {
            Some(Object::String(text)) => self.decode(&text).map(Some),
            Some(Object::Stream(stream)) => {
                // Also when it can't be decoded, or it could be tried again for
                // each widget.
                self.charge(stream.raw_data().len())?;
                match stream.decoded_data() {
                    Ok(text) => self.decode(&text).map(Some),
                    Err(_) => Ok(None),
                }
            }
            Some(Object::Name(name)) => self.name(&name).map(Some),
            _ => Ok(None),
        }
    }

    fn decode(&mut self, bytes: &[u8]) -> Result<String, PdfError> {
        // Text is at least this long without its byte order mark, unless it has
        // language codes, which are skipped. They count too, or a long string
        // of them could be read again for each widget.
        let least = bytes.len().saturating_sub(3) / 2;
        if least > self.left.text_bytes {
            return Err(PdfError::TooComplex);
        }
        let text = decode_text(bytes);
        self.charge(text.len().max(least))?;
        Ok(text)
    }

    fn name(&mut self, bytes: &[u8]) -> Result<String, PdfError> {
        let name = String::from_utf8_lossy(bytes);
        self.charge(name.len())?;
        Ok(name.into_owned())
    }

    /// Takes bytes from what is left of the text limit.
    fn charge(&mut self, bytes: usize) -> Result<(), PdfError> {
        let left = self.left.text_bytes.checked_sub(bytes);
        self.left.text_bytes = left.ok_or(PdfError::TooComplex)?;
        Ok(())
    }
}

/// The place of a widget, or `None` if it isn't finite.
fn bounds(widget: &Dict<'_>, frame: Frame) -> Option<Rect> {
    let object::Rect { x0, y0, x1, y1 } = widget.get::<object::Rect>("Rect")?;
    if ![x0, y0, x1, y1].iter().all(|value| value.is_finite()) {
        return None;
    }
    Some(frame.rect_to_displayed(Point { x: x0, y: y0 }, Point { x: x1, y: y1 }))
}

/// The state that an entry names. Some writers use a string.
fn state<'o>(object: &'o Object<'_>) -> Option<&'o [u8]> {
    match object {
        Object::Name(name) => Some(name.as_ref()),
        Object::String(text) => Some(text.as_bytes()),
        _ => None,
    }
}

/// The first state in the normal appearance of a button that isn't `Off`.
fn first_on_state(widget: &Dict<'_>) -> Option<Vec<u8>> {
    let appearance = widget.get::<Dict<'_>>("AP")?;
    let Some(Object::Dict(states)) = own(&appearance, "N") else {
        return None;
    };
    let mut names: Vec<Name<'_>> = states.keys().filter(|name| **name != *b"Off").collect();
    if names.len() > 1 {
        // hayro doesn't keep the order, so the entries are read as an array.
        let entries = states.data().strip_prefix(b"<<")?.strip_suffix(b">>")?;
        let entries = [b"[".as_slice(), entries, b"]".as_slice()].concat();
        let first = Array::from_bytes(&entries).and_then(|entries| {
            entries.raw_iter().find_map(|item| match item {
                MaybeRef::NotRef(Object::Name(name)) => {
                    names.iter().position(|known| **known == *name)
                }
                _ => None,
            })
        });
        if let Some(first) = first {
            names.swap(0, first);
        }
    }
    names.first().map(|name| name.to_vec())
}

/// Decodes a text string (ISO 32000-2, 7.9.2.2).
fn decode_text(bytes: &[u8]) -> String {
    if let Some(text) = bytes.strip_prefix(b"\xFE\xFF") {
        decode_utf16(text)
    } else if let Some(text) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        String::from_utf8_lossy(text).into_owned()
    } else {
        bytes.iter().map(|byte| pdf_doc_char(*byte)).collect()
    }
}

/// Decodes UTF-16BE without the language codes, which stand between two escape
/// characters.
fn decode_utf16(bytes: &[u8]) -> String {
    const ESCAPE: u16 = 0x1B;
    /// A language and a country of two letters each. The standard packs two
    /// letters into a unit, but one letter for each is accepted too.
    const LONGEST_CODE: usize = 4;

    let units = bytes.as_chunks::<2>().0.iter();
    let units: Vec<u16> = units.map(|unit| u16::from_be_bytes(*unit)).collect();
    let mut text = Vec::with_capacity(units.len());
    let mut rest = units.as_slice();
    while let [unit, after @ ..] = rest {
        let mut code = after.iter().take(LONGEST_CODE + 1);
        if *unit == ESCAPE
            && let Some(end) = code.position(|unit| *unit == ESCAPE)
        {
            rest = &after[end + 1..];
        } else {
            text.push(*unit);
            rest = after;
        }
    }
    String::from_utf16_lossy(&text)
}

/// PDFDocEncoding (ISO 32000-2, Annex D). It is Latin-1 except for these two
/// ranges and the undefined codes 0x7F, 0x9F and 0xAD.
fn pdf_doc_char(byte: u8) -> char {
    const FROM_18: [char; 8] = [
        '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}',
        '\u{02DC}',
    ];
    const FROM_80: [char; 33] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}',
        '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}',
        '\u{201D}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}',
        '\u{0141}', '\u{0152}', '\u{0160}', '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}',
        '\u{0153}', '\u{0161}', '\u{017E}', '\u{FFFD}', '\u{20AC}',
    ];
    match byte {
        0x18..=0x1F => FROM_18[usize::from(byte - 0x18)],
        0x80..=0xA0 => FROM_80[usize::from(byte - 0x80)],
        0x7F | 0xAD => char::REPLACEMENT_CHARACTER,
        _ => char::from(byte),
    }
}

#[cfg(test)]
mod tests {
    use lopdf::{Dictionary, dictionary};

    use super::*;
    use crate::common;

    fn string(text: &str) -> lopdf::Object {
        lopdf::Object::string_literal(text)
    }

    /// A page with these fields.
    fn open(fields: &[Dictionary]) -> Pdf {
        let mut doc = common::document(&[common::Page::default()]);
        for field in fields {
            common::add_field(&mut doc, 1, field.clone());
        }
        Pdf::new(common::save_classic(doc)).expect("the file must open")
    }

    fn count(pdf: &Pdf, limits: Limits) -> Result<usize, PdfError> {
        read(pdf, limits).map(|fields| fields.len())
    }

    #[track_caller]
    fn assert_text_bytes(pdf: &Pdf, fields: usize, text_bytes: usize) {
        let limits = |text_bytes| Limits {
            text_bytes,
            ..Default::default()
        };
        assert_eq!(count(pdf, limits(text_bytes)), Ok(fields));
        assert_eq!(
            count(pdf, limits(text_bytes - 1)),
            Err(PdfError::TooComplex)
        );
    }

    #[test]
    fn field_limits_are_errors() {
        let field = dictionary! { "FT" => "Tx", "T" => string("a"), "V" => string("bcd") };
        let pdf = open(&[field.clone(), field]);
        let widgets = |widgets| Limits {
            widgets,
            ..Default::default()
        };
        assert_eq!(count(&pdf, widgets(1)), Err(PdfError::TooComplex));
        assert_eq!(count(&pdf, widgets(2)), Ok(2));
        assert_text_bytes(&pdf, 2, 8);
    }

    #[test]
    fn inherited_text_counts_for_each_widget() {
        let mut doc = common::document(&[common::Page::default()]);
        let parent = doc.add_object(dictionary! {
            "FT" => "Ch",
            "T" => string("c"),
            "Opt" => vec![string("x"), string("")],
        });
        for _ in 0..2 {
            common::add_field(&mut doc, 1, dictionary! { "Parent" => parent });
        }
        let pdf = Pdf::new(common::save_classic(doc)).expect("the file must open");
        // The name, and "x" for both the export value and the display text.
        assert_text_bytes(&pdf, 2, 2 * (1 + 2 + 2 * ITEM_BYTES));
    }

    #[test]
    fn empty_choices_and_streams_count() {
        let selected = vec![string(""); 3];
        let pdf = open(&[dictionary! { "FT" => "Ch", "V" => selected }]);
        // The newlines between them aren't counted as well.
        assert_text_bytes(&pdf, 1, 3 * ITEM_BYTES);

        let mut doc = common::document(&[common::Page::default()]);
        let text = lopdf::Stream::new(Dictionary::new(), b"abc".to_vec());
        let text = doc.add_object(text);
        common::add_field(&mut doc, 1, dictionary! { "FT" => "Tx", "V" => text });
        let pdf = Pdf::new(common::save_classic(doc)).expect("the file must open");
        // Once as it is in the file, and once decoded.
        assert_text_bytes(&pdf, 1, 3 + 3);
    }

    #[test]
    fn skipped_language_codes_count() {
        // Six bytes for each code, of which nothing is left.
        let codes = b"\x00\x1Ben\x00\x1B".repeat(100);
        let text = [b"\xFE\xFF".to_vec(), codes].concat();
        assert_eq!(decode_text(&text), "");
        let value = lopdf::Object::string_literal(text);
        let pdf = open(&[dictionary! { "FT" => "Tx", "V" => value }]);
        assert_text_bytes(&pdf, 1, 299);
    }

    #[test]
    fn pdf_doc_encoding_has_every_code() {
        let undefined: Vec<u8> = (0..=255)
            .filter(|byte| pdf_doc_char(*byte) == char::REPLACEMENT_CHARACTER)
            .collect();
        assert_eq!(undefined, [0x7F, 0x9F, 0xAD]);
        // The first and last of each range.
        let bytes = b"\t\x18\x1F ~\x80\x9E\xA0\xA1\xFF";
        assert_eq!(decode_text(bytes), "\t˘˜ ~•ž€¡ÿ");
        assert_eq!(decode_text(b"\x84\x8A\x90\x92\x93\x97"), "—−’™ﬁŠ");
    }
}
