//! How annotations look: the forms of fields, stamps and comments, and the borders of
//! links.

use std::collections::{HashMap, HashSet};

use hayro_interpret::kurbo::{Affine, Rect as Box, Shape};
use hayro_syntax::content::UntypedIter;
use hayro_syntax::object::{self as syntax, Dict, Name, ObjectIdentifier};
use lopdf::{Object, ObjectId};

use crate::PdfError;
use crate::active::{Look, Work, length};
use crate::flatten::lopdf_id;
use crate::layers::Off;

/// How many bytes all appearances may have when they are decoded, each counted once.
const MAX_APPEARANCES: usize = 1024 * 1024 * 1024;
/// The flags of an annotation that no viewer shows on the screen.
const HIDDEN: u32 = 1 << 1;
const NO_VIEW: u32 = 1 << 5;

/// The work of reading a byte of an object again. It is read more than once each time.
const READ: usize = 8;
/// How many dashes a border may have. Viewers don't take more.
const MAX_DASHES: usize = 16;

/// Something that is drawn into a page.
pub(crate) enum Shown {
    /// A form with the matrix that puts it at its place.
    Form(ObjectId, Affine),
    /// Operators, as for a border.
    Operators(String),
}

pub(crate) fn is_hidden(annotation: &Dict<'_>) -> bool {
    let flags = annotation.get::<u32>("F").unwrap_or(0);
    flags & (HIDDEN | NO_VIEW) != 0
}

/// Forms that annotations are shown with, each looked at once.
pub(crate) struct Appearances {
    off: Off,
    /// `None` if a form can't be drawn.
    forms: HashMap<ObjectId, Option<Appearance>>,
    /// Whether one of the states of a button can be drawn, by where they are written.
    states: HashMap<*const u8, bool>,
    /// How many bytes were decoded.
    size: usize,
    /// The objects that annotations refer to. Each is free once, and then costs work.
    shared: HashSet<ObjectIdentifier>,
    work: Work,
}

#[derive(Clone, Copy)]
struct Appearance {
    /// The box of the form, with its matrix applied.
    bounds: Box,
    paints: bool,
}

impl Appearances {
    pub(crate) fn new(off: Off) -> Self {
        Appearances {
            off,
            forms: HashMap::new(),
            states: HashMap::new(),
            size: 0,
            shared: HashSet::new(),
            work: Work::new(),
        }
    }

    /// All forms that were looked at.
    pub(crate) fn into_forms(self) -> impl Iterator<Item = ObjectId> {
        self.forms.into_keys()
    }

    /// Refuses what is on a layer that is off. hayro shows it on a page image, and other
    /// viewers don't.
    pub(crate) fn check_layer(
        &mut self,
        file: &lopdf::Document,
        dict: &Dict<'_>,
    ) -> Result<(), PdfError> {
        let is_hidden = match dict.get_ref("OC") {
            Some(layer) => self.off.hides(file, lopdf_id(layer.into())?)?,
            None => dict.get::<Dict<'_>>("OC").is_some(),
        };
        if is_hidden {
            return Err(PdfError::LayersNotSupported);
        }
        Ok(())
    }

    /// How an annotation is shown, as the page images have it. `None` if it isn't.
    pub(crate) fn of(
        &mut self,
        file: &mut lopdf::Document,
        annotation: &Dict<'_>,
    ) -> Result<Option<Shown>, PdfError> {
        if is_hidden(annotation) {
            return Ok(None);
        }
        let subtype = annotation.name("Subtype").unwrap_or_default();
        let refused = if subtype == b"Widget" {
            PdfError::FieldWithoutAppearance
        } else {
            PdfError::AnnotationWithoutAppearance
        };
        let normal = match self.read_dict(annotation, "AP")? {
            Some(looks) => self.read(&looks, "N")?,
            None => None,
        };
        if normal.is_none() && subtype == b"Popup" {
            return Ok(None);
        }
        let rect = annotation.get::<syntax::Rect>("Rect");
        let rect = rect.map(|rect| Box::new(rect.x0, rect.y0, rect.x1, rect.y1));
        let Some(rect) = rect.filter(|rect| rect.is_finite()) else {
            return Err(refused);
        };
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return Ok(None);
        }

        let form = match normal {
            None if subtype == b"Link" => return self.border(annotation, rect),
            Some(syntax::Object::Stream(form)) => Some(form),
            Some(syntax::Object::Dict(states)) => {
                let state = annotation.get::<Name<'_>>("AS");
                let is_off = state.as_ref().is_some_and(|state| **state == *b"Off");
                let state = state.as_deref().unwrap_or(b"Off");
                let form = states.get::<syntax::Stream<'_>>(state);
                let is_missing = matches!(
                    states.get::<syntax::Object<'_>>("Off"),
                    None | Some(syntax::Object::Null(_))
                );
                if is_off && is_missing && self.has_usable_state(&states)? {
                    return Ok(None);
                }
                form
            }
            _ => None,
        };
        let appearance = match form {
            Some(form) => {
                self.check_layer(file, form.dict())?;
                let id = lopdf_id(form.obj_id())?;
                self.form(file, id, &form)?.map(|look| (id, look))
            }
            None => None,
        };
        let (id, Appearance { bounds, paints }) = appearance.ok_or(refused.clone())?;
        if !paints {
            return Ok(None);
        }
        // As ISO 32000-1, 12.5.5 has it: the box of the form fills the rectangle.
        let (x, y) = (
            rect.width() / bounds.width(),
            rect.height() / bounds.height(),
        );
        let matrix = Affine::new([
            x,
            0.0,
            0.0,
            y,
            rect.x0 - x * bounds.x0,
            rect.y0 - y * bounds.y0,
        ]);
        if !matrix.is_finite() {
            return Err(refused);
        }
        Ok(Some(Shown::Form(id, matrix)))
    }

    /// An entry of an annotation, or of something that it leads to. Many annotations can
    /// share a long one, and hayro reads all of it each time.
    fn read<'a>(
        &mut self,
        dict: &Dict<'a>,
        key: &str,
    ) -> Result<Option<syntax::Object<'a>>, PdfError> {
        let object = dict.get::<syntax::Object<'a>>(key);
        let id = dict.get_ref(key).map(ObjectIdentifier::from);
        if let (Some(object), Some(id)) = (&object, id) {
            self.count_read(id, length(object))?;
        }
        Ok(object)
    }

    /// Counts that an object of this length is read. The first time is free.
    pub(crate) fn count_read(
        &mut self,
        id: ObjectIdentifier,
        length: usize,
    ) -> Result<(), PdfError> {
        if !self.shared.insert(id) && !self.work.spend(length.saturating_mul(READ)) {
            return Err(PdfError::TooComplex);
        }
        Ok(())
    }

    fn read_dict<'a>(&mut self, dict: &Dict<'a>, key: &str) -> Result<Option<Dict<'a>>, PdfError> {
        Ok(match self.read(dict, key)? {
            Some(syntax::Object::Dict(dict)) => Some(dict),
            _ => None,
        })
    }

    /// The first items of a list.
    fn read_list<'a>(
        &mut self,
        dict: &Dict<'a>,
        key: &str,
        count: usize,
    ) -> Result<Option<Vec<syntax::Object<'a>>>, PdfError> {
        Ok(match self.read(dict, key)? {
            Some(syntax::Object::Array(items)) => Some(items.iter().take(count).collect()),
            _ => None,
        })
    }

    /// Whether at least one state of a button can be drawn. Then it can be told from a
    /// button whose appearance was lost.
    fn has_usable_state(&mut self, states: &Dict<'_>) -> Result<bool, PdfError> {
        let place = states.data().as_ptr();
        if let Some(is_usable) = self.states.get(&place) {
            return Ok(*is_usable);
        }
        let mut is_usable = false;
        for state in states.keys() {
            if let Some(form) = states.get::<syntax::Stream<'_>>(&*state) {
                let content = form.decoded_data().ok();
                self.count(content.as_ref().map_or(0, |content| content.len()))?;
                if content.is_some_and(|content| measure(form.dict(), &content).is_some()) {
                    is_usable = true;
                    break;
                }
            }
        }
        self.states.insert(place, is_usable);
        Ok(is_usable)
    }

    /// The border of a link. The standard has one of 1 point as the default, but no common
    /// viewer draws a border that nothing asks for.
    ///
    /// It is simplified: a bevelled or inset one is a plain frame, a very thick one is as wide
    /// as the area allows, and a list of dashes that viewers may not take is a solid line.
    /// Signers see the flattened file, so this is what they sign, and a document needn't be
    /// refused because of a border.
    fn border(&mut self, annotation: &Dict<'_>, rect: Box) -> Result<Option<Shown>, PdfError> {
        let mut radius = (0.0, 0.0);
        let (width, style, dashes) = if let Some(style) = self.read_dict(annotation, "BS")? {
            let dashes = self.read_list(&style, "D", MAX_DASHES + 1)?;
            (
                style.get::<f64>("W").unwrap_or(1.0),
                style.name("S").unwrap_or_else(|| b"S".to_vec()),
                dashes.map_or_else(|| vec![3.0], |dashes| numbers(&dashes)),
            )
        } else {
            let Some(parts) = self.read_list(annotation, "Border", 4)? else {
                return Ok(None);
            };
            let number = |at: usize| match parts.get(at) {
                Some(syntax::Object::Number(number)) => Some(number.as_f64()),
                _ => None,
            };
            let (Some(across), Some(up), Some(width)) = (number(0), number(1), number(2)) else {
                return Ok(None);
            };
            radius = (across, up);
            let dashes = match parts.get(3) {
                Some(syntax::Object::Array(dashes)) => {
                    // It can be an object that is shared, too.
                    if !self.work.spend(dashes.data().len().saturating_mul(READ)) {
                        return Err(PdfError::TooComplex);
                    }
                    numbers(&dashes.iter().take(MAX_DASHES + 1).collect::<Vec<_>>())
                }
                _ => Vec::new(),
            };
            let style: &[u8] = if dashes.is_empty() { b"S" } else { b"D" };
            (width, style.to_vec(), dashes)
        };
        let color = match self.read_list(annotation, "C", 5)? {
            None => String::from("0 G"),
            Some(parts) => {
                let parts = numbers(&parts);
                let operator = match parts.len() {
                    1 => "G",
                    3 => "RG",
                    4 => "K",
                    _ => return Ok(None),
                };
                let parts = parts
                    .iter()
                    .map(|part| format!("{:.4}", part.clamp(0.0, 1.0)));
                format!("{} {operator}", parts.collect::<Vec<_>>().join(" "))
            }
        };
        if !(width > 0.0 && width.is_finite()) || color.contains("NaN") {
            return Ok(None);
        }
        let width = width.min(rect.width().min(rect.height()) / 2.0);
        let is_dash = |dash: &f64| dash.is_finite() && *dash >= 0.0;
        let is_dashed = style == b"D" && dashes.len() <= MAX_DASHES && dashes.iter().all(is_dash);
        let mut dashes: Vec<String> = dashes.iter().map(|dash| format!("{dash:.3}")).collect();
        // A list of zeros isn't valid. Very short dashes can be written as zeros too.
        if !is_dashed || dashes.iter().all(|dash| dash == "0.000") {
            dashes.clear();
        }
        let inner = rect.inset(-width / 2.0);
        let path = if style == b"U" {
            let Box { x0, y0, x1, .. } = inner;
            format!("{x0:.3} {y0:.3} m {x1:.3} {y0:.3} l S")
        } else {
            outline(inner, radius)
        };
        let dashes = dashes.join(" ");
        Ok(Some(Shown::Operators(format!(
            "q\n{color}\n{width:.3} w\n[{dashes}] 0 d\n{path}\nQ\n"
        ))))
    }

    fn count(&mut self, size: usize) -> Result<(), PdfError> {
        self.size = self.size.saturating_add(size);
        if self.size > MAX_APPEARANCES {
            return Err(PdfError::TooComplex);
        }
        Ok(())
    }

    fn form(
        &mut self,
        file: &mut lopdf::Document,
        id: ObjectId,
        form: &syntax::Stream<'_>,
    ) -> Result<Option<Appearance>, PdfError> {
        if let Some(known) = self.forms.get(&id) {
            return Ok(*known);
        }
        let dict = form.dict();
        let content = form.decoded_data().ok();
        self.count(content.as_ref().map_or(0, |content| content.len()))?;
        let look = content.and_then(|content| measure(dict, &content));
        if look.is_some() {
            let Some(Object::Stream(stream)) = file.objects.get_mut(&id) else {
                return Err(PdfError::CannotRewrite);
            };
            // It can be left out in an appearance, but not where a page draws a form.
            if !stream
                .dict
                .get(b"Subtype")
                .is_ok_and(|name| name == &Object::from("Form"))
            {
                stream.dict.set("Subtype", "Form");
            }
        }
        self.forms.insert(id, look);
        Ok(look)
    }
}

/// `None` if a form can't be drawn.
fn measure(form: &Dict<'_>, content: &[u8]) -> Option<Appearance> {
    let [x0, y0, x1, y1] = form.get::<[f32; 4]>("BBox")?.map(f64::from);
    let matrix = form.get::<[f64; 6]>("Matrix");
    let matrix = matrix.map_or(Affine::IDENTITY, Affine::new);
    let bounds = (matrix * Box::new(x0, y0, x1, y1).to_path(0.1)).bounding_box();
    let paints = paints(content);
    let has_area = bounds.width() > 0.0 && bounds.height() > 0.0;
    // One without a size is fine if there is nothing to see anyway.
    let is_usable = bounds.is_finite() && (has_area || !paints);
    is_usable.then_some(Appearance { bounds, paints })
}

/// Whether there is an operator that can leave a mark.
fn paints(content: &[u8]) -> bool {
    const PAINTING: [&[u8]; 17] = [
        b"f", b"F", b"f*", b"B", b"B*", b"b", b"b*", b"S", b"s", b"sh", b"Do", b"Tj", b"TJ", b"'",
        b"\"", b"BI", b"EI",
    ];
    let mut operators = UntypedIter::new(content);
    while let Some(instruction) = operators.next() {
        let operator: &[u8] = instruction.operator;
        if PAINTING.contains(&operator) {
            return true;
        }
    }
    false
}

fn numbers(items: &[syntax::Object<'_>]) -> Vec<f64> {
    let numbers = items.iter().filter_map(|item| match item {
        syntax::Object::Number(number) => Some(number.as_f64()),
        _ => None,
    });
    numbers.collect()
}

/// A rectangle, with round corners if it has a radius in both directions.
fn outline(rect: Box, (across, up): (f64, f64)) -> String {
    let Box { x0, y0, x1, y1 } = rect;
    if !(across > 0.0 && up > 0.0) {
        return format!(
            "{x0:.3} {y0:.3} {:.3} {:.3} re S",
            rect.width(),
            rect.height()
        );
    }
    let (rx, ry) = (across.min(rect.width() / 2.0), up.min(rect.height() / 2.0));
    // How far the control points of a quarter of a circle are from its corner.
    const CORNER: f64 = 0.447_715;
    let (cx, cy) = (rx * CORNER, ry * CORNER);
    let line = |x: f64, y: f64| format!("{x:.3} {y:.3} l");
    let curve = |a: (f64, f64), b: (f64, f64), end: (f64, f64)| {
        let (ax, ay) = a;
        let (bx, by) = b;
        let (x, y) = end;
        format!("{ax:.3} {ay:.3} {bx:.3} {by:.3} {x:.3} {y:.3} c")
    };
    [
        format!("{:.3} {y0:.3} m", x0 + rx),
        line(x1 - rx, y0),
        curve((x1 - cx, y0), (x1, y0 + cy), (x1, y0 + ry)),
        line(x1, y1 - ry),
        curve((x1, y1 - cy), (x1 - cx, y1), (x1 - rx, y1)),
        line(x0 + rx, y1),
        curve((x0 + cx, y1), (x0, y1 - cy), (x0, y1 - ry)),
        line(x0, y0 + ry),
        curve((x0, y0 + cy), (x0 + cx, y0), (x0 + rx, y0)),
        String::from("s"),
    ]
    .join("\n")
}
