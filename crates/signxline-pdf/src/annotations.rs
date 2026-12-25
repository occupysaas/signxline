//! How annotations look: the forms of fields, stamps and comments, and the borders of
//! links.

use std::collections::{HashMap, HashSet};

use hayro_interpret::kurbo::{Affine, Rect as Box, Shape};
use hayro_syntax::content::UntypedIter;
use hayro_syntax::object::{self as syntax, Dict, Name, ObjectIdentifier};
use lopdf::{Object, ObjectId};

use crate::PdfError;
use crate::active::Look;
use crate::flatten::lopdf_id;
use crate::layers::Off;
use crate::rewrite::require;

/// How many bytes all appearances may have when they are decoded, each counted once.
const MAX_APPEARANCES: usize = 1024 * 1024 * 1024;
/// The flags of an annotation that no viewer shows on the screen.
const HIDDEN: u32 = 1 << 1;
const NO_VIEW: u32 = 1 << 5;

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
    /// The forms that were looked at for layers that they leave open, and the lists of
    /// names that lead to them. Pages can share both.
    seen: HashSet<ObjectIdentifier>,
    lists: HashSet<*const u8>,
    /// How many bytes were decoded.
    size: usize,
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
            seen: HashSet::new(),
            lists: HashSet::new(),
            size: 0,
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
        let normal = annotation.get::<Dict<'_>>("AP");
        let normal = normal.and_then(|looks| looks.get::<syntax::Object<'_>>("N"));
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
            None if subtype == b"Link" => return Ok(border(annotation, rect)),
            Some(syntax::Object::Stream(form)) => Some(form),
            Some(syntax::Object::Dict(states)) => {
                let state = annotation.get::<Name<'_>>("AS");
                let is_off = state.as_ref().is_some_and(|state| **state == *b"Off");
                let state = state.as_deref().unwrap_or(b"Off");
                let form = states.get::<syntax::Stream<'_>>(state);
                if form.is_none() && is_off {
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
                let look = self.form(file, id, &form)?;
                if look.is_some_and(|look| look.paints) {
                    self.check_layers_end(vec![form])?;
                }
                look.map(|look| (id, look))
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

    /// Refuses a list of forms if one of them leaves marked content open, also through
    /// another form. In a hidden layer, that hides what is drawn afterwards. A form that
    /// nothing draws is refused too.
    pub(crate) fn check_forms(&mut self, forms: &Dict<'_>) -> Result<(), PdfError> {
        let forms = self.new_forms(forms);
        self.check_layers_end(forms)
    }

    fn new_forms<'a>(&mut self, forms: &Dict<'a>) -> Vec<syntax::Stream<'a>> {
        if forms.is_empty() || !self.lists.insert(forms.data().as_ptr()) {
            return Vec::new();
        }
        let streams = forms
            .keys()
            .filter_map(|name| forms.get::<syntax::Stream<'a>>(&*name));
        let is_image = |dict: &Dict<'_>| dict.name("Subtype").as_deref() == Some(b"Image");
        streams.filter(|form| !is_image(form.dict())).collect()
    }

    fn check_layers_end(&mut self, mut pending: Vec<syntax::Stream<'_>>) -> Result<(), PdfError> {
        while let Some(form) = pending.pop() {
            if !self.seen.insert(form.obj_id()) {
                continue;
            }
            // hayro draws nothing of a form that it can't decode.
            let Ok(content) = form.decoded_data() else {
                continue;
            };
            self.count(content.len())?;
            require(!leaves_marks(&content))?;
            let resources = form.dict().get::<Dict<'_>>("Resources");
            if let Some(forms) = resources.and_then(|all| all.get::<Dict<'_>>("XObject")) {
                pending.extend(self.new_forms(&forms));
            }
        }
        Ok(())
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
        let look = content
            .zip(dict.get::<[f32; 4]>("BBox"))
            .and_then(|(content, bounds)| {
                let [x0, y0, x1, y1] = bounds.map(f64::from);
                let matrix = dict.get::<[f64; 6]>("Matrix");
                let matrix = matrix.map_or(Affine::IDENTITY, Affine::new);
                let bounds = (matrix * Box::new(x0, y0, x1, y1).to_path(0.1)).bounding_box();
                let paints = paints(&content);
                let has_area = bounds.width() > 0.0 && bounds.height() > 0.0;
                // One without a size is fine if there is nothing to see anyway.
                let is_usable = bounds.is_finite() && (has_area || !paints);
                is_usable.then_some(Appearance { bounds, paints })
            });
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

/// Whether marked content is open at the end.
fn leaves_marks(content: &[u8]) -> bool {
    let mut open = 0_usize;
    let mut operators = UntypedIter::new(content);
    while let Some(instruction) = operators.next() {
        let operator: &[u8] = instruction.operator;
        match operator {
            b"BMC" | b"BDC" => open += 1,
            b"EMC" => open = open.saturating_sub(1),
            _ => {}
        }
    }
    open > 0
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

/// The border of a link. The standard has one of 1 point as the default, but no common
/// viewer draws a border that nothing asks for.
///
/// It is simplified: a bevelled or inset one is a plain frame, a very thick one is as wide
/// as the area allows, and a list of dashes that viewers may not take is a solid line.
/// Signers see the flattened file, so this is what they sign, and a document needn't be
/// refused because of a border.
fn border(annotation: &Dict<'_>, rect: Box) -> Option<Shown> {
    let numbers = |list: syntax::Array<'_>| -> Vec<f64> { list.iter::<f64>().collect() };
    let mut radius = (0.0, 0.0);
    let (width, style, dashes) = if let Some(style) = annotation.get::<Dict<'_>>("BS") {
        let dashes = style.get::<syntax::Array<'_>>("D").map(numbers);
        (
            style.get::<f64>("W").unwrap_or(1.0),
            style.name("S").unwrap_or_else(|| b"S".to_vec()),
            dashes.unwrap_or_else(|| vec![3.0]),
        )
    } else {
        let parts = annotation.get::<syntax::Array<'_>>("Border")?;
        let parts: Vec<syntax::Object<'_>> = parts.iter().collect();
        let number = |at: usize| match parts.get(at) {
            Some(syntax::Object::Number(number)) => Some(number.as_f64()),
            _ => None,
        };
        radius = (number(0)?, number(1)?);
        let dashes = match parts.get(3) {
            Some(syntax::Object::Array(dashes)) => numbers(dashes.clone()),
            _ => Vec::new(),
        };
        let style: &[u8] = if dashes.is_empty() { b"S" } else { b"D" };
        (number(2)?, style.to_vec(), dashes)
    };
    let color = match annotation.get::<syntax::Array<'_>>("C").map(numbers) {
        None => String::from("0 G"),
        Some(parts) => {
            let operator = match parts.len() {
                1 => "G",
                3 => "RG",
                4 => "K",
                _ => return None,
            };
            let parts = parts
                .iter()
                .map(|part| format!("{:.4}", part.clamp(0.0, 1.0)));
            format!("{} {operator}", parts.collect::<Vec<_>>().join(" "))
        }
    };
    if !(width > 0.0 && width.is_finite()) || color.contains("NaN") {
        return None;
    }
    let width = width.min(rect.width().min(rect.height()) / 2.0);
    let is_dash = |dash: &f64| dash.is_finite() && *dash >= 0.0;
    let has_dashes = style == b"D"
        && (1..=16).contains(&dashes.len())
        && dashes.iter().all(is_dash)
        && dashes.iter().sum::<f64>() > 0.0;
    let dashes: Vec<String> = if has_dashes {
        dashes.iter().map(|dash| format!("{dash:.3}")).collect()
    } else {
        Vec::new()
    };
    let inner = rect.inset(-width / 2.0);
    let path = if style == b"U" {
        let Box { x0, y0, x1, .. } = inner;
        format!("{x0:.3} {y0:.3} m {x1:.3} {y0:.3} l S")
    } else {
        outline(inner, radius)
    };
    let dashes = dashes.join(" ");
    Some(Shown::Operators(format!(
        "q\n{color}\n{width:.3} w\n[{dashes}] 0 d\n{path}\nQ\n"
    )))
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
