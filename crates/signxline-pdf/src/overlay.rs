//! Draws values over the pages of a flattened document. krilla makes one page for each
//! page with values, of the displayed size, and that becomes a form on the page.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::{self, Write};
use std::io::Cursor;
use std::sync::Arc;

use hayro_interpret::kurbo::{self, Affine, BezPath, Shape};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, SoftMask, TransformExt, font, interpret_page,
};
use hayro_syntax::object::Dict;
use hayro_syntax::page::Page;
use hayro_syntax::{Pdf, PdfData};
use krilla::SerializeSettings;
use krilla::color::luma;
use krilla::geom::{Path, PathBuilder, Point as Pen, Size, Transform};
use krilla::page::PageSettings;
use krilla::paint::{Fill, LineCap, LineJoin, Stroke};
use krilla::surface::Surface;
use krilla::text::Font;
use lopdf::{Dictionary, Object, ObjectId, Stream, dictionary};
use signxline_core::layout::{Area, FontId, Laid, Metrics};
use signxline_fonts::Fonts;

use crate::flatten::{is_kept_link, new_metadata, plain_metadata};
use crate::geometry::Frame;
use crate::rewrite::{
    Changes, Edits, Layer, add, add_stamp_font, check_stamp, damaged, dictionary_of, hayro_id,
    require, rewrite, stamp_content,
};
use crate::{PdfError, Point, form, text, xmp};

/// The largest image that is read, in pixels. A signature is far smaller.
const MAX_PIXELS: u64 = 16_000_000;
/// How far a value may reach over the edge of its page, for rounding.
const SLACK: f32 = 0.01;
/// How far a drawn value may be from its place in the written file, in points.
const TOLERANCE: f64 = 0.05;
/// Around the values in the content of a page, so that they can be told from the rest.
const TAG: &str = "SignxlineValues";

/// A value to draw. Page numbers start at 1. Positions are those of the displayed page.
#[derive(Clone, PartialEq)]
pub enum Drawn {
    /// Lines that were laid out with the fonts they are drawn with.
    Text { page: u32, laid: Laid },
    /// A PNG, whole and undistorted, at the bottom left of the area.
    Image { page: u32, area: Area, png: Vec<u8> },
    /// A box, with a mark in it if it is chosen.
    Check { page: u32, area: Area, on: bool },
    /// A circle, with a dot in it if it is chosen.
    Radio { page: u32, area: Area, on: bool },
}

impl Drawn {
    fn page(&self) -> u32 {
        match self {
            Drawn::Text { page, .. }
            | Drawn::Image { page, .. }
            | Drawn::Check { page, .. }
            | Drawn::Radio { page, .. } => *page,
        }
    }
}

/// Leaves out the value, so that what someone signed can't end up in a log.
impl fmt::Debug for Drawn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            Drawn::Text { .. } => "Text",
            Drawn::Image { .. } => "Image",
            Drawn::Check { .. } => "Check",
            Drawn::Radio { .. } => "Radio",
        };
        f.debug_struct(kind)
            .field("page", &self.page())
            .finish_non_exhaustive()
    }
}

/// What the file says about the envelope that it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub envelope_id: String,
    /// The hash of the audit trail, once that is complete.
    pub audit_hash: Option<[u8; 32]>,
    /// Whether the envelope's ID is written at the top of every page.
    pub stamp: bool,
}

/// What a page is drawn with, by its number.
type ByPage<'a> = BTreeMap<u32, Vec<&'a Drawn>>;

pub(crate) fn draw(
    data: &PdfData,
    items: &[Drawn],
    fonts: &Fonts,
    meta: &Meta,
) -> Result<Vec<u8>, PdfError> {
    let id = &meta.envelope_id;
    let printable = id.bytes().all(|byte| matches!(byte, 0x20..=0x7E));
    if !printable || id.trim().is_empty() {
        return Err(PdfError::UnsupportedText);
    }
    let stamp = meta.stamp.then(|| format!("Envelope ID: {id}"));

    let source = Pdf::new(data.clone()).map_err(|_| PdfError::CannotRewrite)?;
    if form::has_signatures(&source) {
        return Err(PdfError::Signed);
    }
    let count = source.pages().len() as u32;
    let mut by_page = ByPage::new();
    for item in items {
        let page = item.page();
        if page == 0 || page > count {
            return Err(PdfError::PageOutOfRange { page, pages: count });
        }
        by_page.entry(page).or_default().push(item);
    }
    let values = Pdf::new(values(&source, &by_page, fonts)?).map_err(|_| PdfError::Internal)?;

    let edit = |file: &mut lopdf::Document, pdf: &Pdf| {
        check_annotations(pdf)?;
        edit(file, pdf, &values, &by_page, stamp.as_deref(), meta).map(Changes::Edited)
    };
    rewrite(data, edit, |written| {
        if let Some(stamp) = &stamp {
            check_stamp(written, stamp)?;
        }
        for (number, value) in by_page.keys().zip(values.pages().iter()) {
            let page = &written.pages()[*number as usize - 1];
            require(is_drawn(page, value))?;
        }
        Ok(())
    })
}

/// Only bare links may be left, since a viewer draws all others over the values.
fn check_annotations(pdf: &Pdf) -> Result<(), PdfError> {
    let mut seen = HashSet::new();
    for page in pdf.pages().iter() {
        let list = form::annotations(pdf.xref(), page.raw());
        let list = list.map_err(|_| PdfError::CannotRewrite)?;
        let Some(list) = list.filter(|list| seen.insert(list.data().as_ptr())) else {
            continue;
        };
        for item in list.raw_iter() {
            let annotation = dictionary_of(pdf.xref(), &item);
            require(annotation.is_none_or(|annotation| is_bare(&annotation)))?;
        }
    }
    Ok(())
}

/// Whether an annotation is a link as `flatten` leaves it, which shows nothing.
fn is_bare(annotation: &Dict<'_>) -> bool {
    let border = annotation.get::<[f32; 3]>("Border");
    let has_look = annotation.contains_key("AP") || annotation.contains_key("BS");
    is_kept_link(annotation) && !has_look && border == Some([0.0; 3])
}

/// A file with one page for each page with values, in the same order.
fn values(source: &Pdf, by_page: &ByPage<'_>, fonts: &Fonts) -> Result<Vec<u8>, PdfError> {
    let mut document = krilla::Document::new_with(SerializeSettings {
        xmp_metadata: false,
        enable_tagging: false,
        ..Default::default()
    });
    let mut brush = Brush {
        fonts,
        loaded: HashMap::new(),
        width: 0.0,
        height: 0.0,
    };
    for (number, items) in by_page {
        let page = Frame::new(&source.pages()[*number as usize - 1])?.page_info(*number);
        (brush.width, brush.height) = (page.width as f32, page.height as f32);
        let settings = PageSettings::from_wh(brush.width, brush.height);
        let mut page = document.start_page_with(settings.ok_or(PdfError::UnusableValue)?);
        let mut surface = page.surface();
        for item in items {
            brush.draw(&mut surface, item)?;
        }
        surface.finish();
        page.finish();
    }
    if by_page.is_empty() {
        document.start_page();
    }
    document.finish().map_err(|_| PdfError::UnusableValue)
}

/// Draws values on a page of this size.
struct Brush<'a> {
    fonts: &'a Fonts,
    loaded: HashMap<FontId, Font>,
    width: f32,
    height: f32,
}

impl Brush<'_> {
    fn draw(&mut self, surface: &mut Surface<'_>, item: &Drawn) -> Result<(), PdfError> {
        match item {
            Drawn::Text { laid, .. } => self.text(surface, laid),
            Drawn::Image { area, png, .. } => self.image(surface, *area, png),
            Drawn::Check { area, on, .. } => self.check(surface, *area, *on),
            Drawn::Radio { area, on, .. } => self.radio(surface, *area, *on),
        }
    }

    /// Nothing may be cut off at the edge of the page.
    fn check_place(&self, [left, top, right, bottom]: [f32; 4]) -> Result<(), PdfError> {
        let sides = [left, top, right, bottom];
        let is_whole = sides.iter().all(|side| side.is_finite())
            && left >= -SLACK
            && top >= -SLACK
            && right <= self.width + SLACK
            && bottom <= self.height + SLACK;
        is_whole.then_some(()).ok_or(PdfError::UnusableValue)
    }

    fn check_area(&self, area: Area) -> Result<(), PdfError> {
        if !(area.width > 0.0 && area.height > 0.0) {
            return Err(PdfError::UnusableValue);
        }
        let Area {
            x,
            y,
            width,
            height,
            ..
        } = area;
        self.check_place([x, y, x + width, y + height])
    }

    /// Each run is shaped as it was when it was measured.
    fn text(&mut self, surface: &mut Surface<'_>, laid: &Laid) -> Result<(), PdfError> {
        let size = laid.size;
        for line in &laid.lines {
            let (mut pen, baseline) = (line.x, line.baseline);
            for run in &line.runs {
                let extent = self
                    .fonts
                    .measure(&run.font, size, &run.text, run.direction);
                let extent = extent.ok_or(PdfError::UnusableValue)?;
                self.check_place([
                    pen + extent.ink_left,
                    baseline - extent.ascent,
                    pen + extent.ink_right,
                    baseline + extent.descent,
                ])?;
                let glyphs = self.fonts.shape(&run.font, &run.text, run.direction);
                let glyphs = glyphs.ok_or(PdfError::UnusableValue)?;
                let font = self.font(&run.font)?;
                let start = Pen::from_xy(pen, baseline);
                surface.draw_glyphs(start, &glyphs, font, &run.text, size, false);
                pen += extent.advance;
            }
        }
        Ok(())
    }

    fn font(&mut self, id: &FontId) -> Result<Font, PdfError> {
        if let Some(font) = self.loaded.get(id) {
            return Ok(font.clone());
        }
        let bytes = Arc::new(self.fonts.bytes(id).to_vec());
        let font = Font::new(bytes.into(), id.index).ok_or(PdfError::UnusableValue)?;
        self.loaded.insert(*id, font.clone());
        Ok(font)
    }

    fn image(&self, surface: &mut Surface<'_>, area: Area, png: &[u8]) -> Result<(), PdfError> {
        self.check_area(area)?;
        let (width, height, pixels) = decode(png).ok_or(PdfError::UnusableValue)?;
        let (across, down) = (width as f32, height as f32);
        let scale = (area.width / across).min(area.height / down);
        // Rounding must not make it larger than its area.
        let (w, h) = (
            (across * scale).min(area.width),
            (down * scale).min(area.height),
        );
        let size = Size::from_wh(w, h).ok_or(PdfError::UnusableValue)?;
        let image = krilla::image::Image::from_rgba8(pixels, width, height);
        surface.push_transform(&Transform::from_translate(area.x, area.y + area.height - h));
        surface.draw_image(image, size);
        surface.pop();
        Ok(())
    }

    /// The largest square in the middle of the area, and how thick its lines are.
    fn square(&self, area: Area) -> Result<(f32, f32, f32, f32), PdfError> {
        self.check_area(area)?;
        let side = area.width.min(area.height);
        let x = area.x + (area.width - side) / 2.0;
        let y = area.y + (area.height - side) / 2.0;
        Ok((x, y, side, (side / 14.0).min(1.5)))
    }

    fn check(&self, surface: &mut Surface<'_>, area: Area, on: bool) -> Result<(), PdfError> {
        let (x, y, side, line) = self.square(area)?;
        let half = line / 2.0;
        let (right, bottom) = (x + side - half, y + side - half);
        let corners = [
            (x + half, y + half),
            (right, y + half),
            (right, bottom),
            (x + half, bottom),
        ];
        stroke(surface, polygon(&corners, true)?, line);
        if on {
            let at = |across: f32, down: f32| (x + across * side, y + down * side);
            let mark = [at(0.22, 0.53), at(0.42, 0.73), at(0.79, 0.27)];
            stroke(surface, polygon(&mark, false)?, side / 9.0);
        }
        Ok(())
    }

    fn radio(&self, surface: &mut Surface<'_>, area: Area, on: bool) -> Result<(), PdfError> {
        let (x, y, side, line) = self.square(area)?;
        let middle = (x + side / 2.0, y + side / 2.0);
        stroke(surface, circle(middle, (side - line) / 2.0)?, line);
        if on {
            surface.set_stroke(None);
            surface.set_fill(Some(black()));
            surface.draw_path(&circle(middle, side * 0.26)?);
            surface.set_fill(None);
        }
        Ok(())
    }
}

fn black() -> Fill {
    Fill {
        paint: luma::Color::black().into(),
        ..Default::default()
    }
}

fn stroke(surface: &mut Surface<'_>, path: Path, width: f32) {
    surface.set_fill(None);
    surface.set_stroke(Some(Stroke {
        paint: luma::Color::black().into(),
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Miter,
        ..Default::default()
    }));
    surface.draw_path(&path);
    surface.set_stroke(None);
}

fn polygon(corners: &[(f32, f32)], is_closed: bool) -> Result<Path, PdfError> {
    let mut path = PathBuilder::new();
    for (at, (x, y)) in corners.iter().enumerate() {
        if at == 0 {
            path.move_to(*x, *y);
        } else {
            path.line_to(*x, *y);
        }
    }
    if is_closed {
        path.close();
    }
    path.finish().ok_or(PdfError::UnusableValue)
}

fn circle((x, y): (f32, f32), radius: f32) -> Result<Path, PdfError> {
    // How far the control points of a quarter are along its tangents.
    let control = radius * 0.552_285;
    let mut path = PathBuilder::new();
    path.move_to(x + radius, y);
    let at = |across: f32, down: f32| (x + across, y + down);
    let quarters = [
        (at(radius, control), at(control, radius), at(0.0, radius)),
        (at(-control, radius), at(-radius, control), at(-radius, 0.0)),
        (
            at(-radius, -control),
            at(-control, -radius),
            at(0.0, -radius),
        ),
        (at(control, -radius), at(radius, -control), at(radius, 0.0)),
    ];
    for (a, b, end) in quarters {
        path.cubic_to(a.0, a.1, b.0, b.1, end.0, end.1);
    }
    path.close();
    path.finish().ok_or(PdfError::UnusableValue)
}

/// The size of a PNG and its pixels, four bytes for each.
fn decode(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    use png::{ColorType, Decoder, Limits, Transformations};

    let bytes = MAX_PIXELS as usize * 4;
    let mut decoder = Decoder::new_with_limits(Cursor::new(png), Limits { bytes });
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return None;
    }
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    // Reads the rest, so that an image that was cut off isn't drawn.
    reader.finish().ok()?;
    pixels.truncate(info.buffer_size());
    let pixels = match info.color_type {
        ColorType::Rgba => pixels,
        ColorType::GrayscaleAlpha => {
            let pixels = pixels.as_chunks::<2>().0.iter();
            pixels
                .flat_map(|[gray, alpha]| [*gray, *gray, *gray, *alpha])
                .collect()
        }
        _ => return None,
    };
    (pixels.len() as u64 == u64::from(width) * u64::from(height) * 4)
        .then_some((width, height, pixels))
}

fn edit(
    file: &mut lopdf::Document,
    pdf: &Pdf,
    values: &Pdf,
    by_page: &ByPage<'_>,
    stamp: Option<&str>,
    meta: &Meta,
) -> Result<Edits, PdfError> {
    let mut edits = Edits::default();
    let font = match stamp {
        Some(_) => Some(add_stamp_font(file)?),
        None => None,
    };
    edits.added.extend(font.map(hayro_id));
    let mut import = Import::new(values)?;
    let mut layer = Layer::new();
    let pages: Vec<ObjectId> = file.page_iter().collect();
    for ((number, id), page) in (1..).zip(pages).zip(pdf.pages().iter()) {
        let frame = Frame::new(page)?;
        let mut content = String::new();
        if by_page.contains_key(&number) {
            let form = import.next_page(file, frame)?;
            edits.added.insert(hayro_id(form));
            let name = layer.name(file, id, page, "XObject", form)?;
            let _ = write!(content, "/{TAG} BMC\nq\n/{name} Do\nQ\nEMC\n");
        }
        if let (Some(font), Some(stamp)) = (font, stamp) {
            let name = layer.name(file, id, page, "Font", font)?;
            content += &stamp_content(frame, &name, stamp);
        }
        edits.wrappers.push(if content.is_empty() {
            None
        } else {
            Some(layer.draw(file, pdf, id, page, content)?)
        });
    }

    let catalog = file.catalog().map_err(damaged)?;
    let old = catalog
        .get_deref(b"Metadata", file)
        .and_then(Object::as_stream);
    let old = match old {
        Ok(old) => plain_metadata(old)?,
        Err(_) => None,
    };
    let xmp = xmp::with_envelope(old.as_deref(), &meta.envelope_id, meta.audit_hash.as_ref());
    let metadata = add(file, new_metadata(xmp))?;
    edits.metadata = Some(Some(hayro_id(metadata)));
    file.catalog_mut()
        .map_err(damaged)?
        .set("Metadata", metadata);
    // The old metadata, unless something else uses it.
    file.prune_objects();
    Ok(edits)
}

/// Copies the pages of krilla's file into another one, as forms. What several of them
/// use, such as a font, is copied once.
struct Import {
    values: lopdf::Document,
    pages: std::vec::IntoIter<ObjectId>,
    copied: HashMap<ObjectId, ObjectId>,
}

impl Import {
    fn new(values: &Pdf) -> Result<Self, PdfError> {
        let values = lopdf::Document::load_mem(values.data().as_ref()).map_err(damaged)?;
        let pages: Vec<ObjectId> = values.page_iter().collect();
        Ok(Import {
            values,
            pages: pages.into_iter(),
            copied: HashMap::new(),
        })
    }

    fn next_page(
        &mut self,
        file: &mut lopdf::Document,
        frame: Frame,
    ) -> Result<ObjectId, PdfError> {
        let page = self.pages.next().ok_or(PdfError::Internal)?;
        let page = self.values.get_dictionary(page).map_err(damaged)?;
        let content = page.get_deref(b"Contents", &self.values);
        let content = content.and_then(Object::as_stream).map_err(damaged)?;
        let mut resources = page.get(b"Resources").map_err(damaged)?.clone();

        // The page of krilla has its origin at the bottom left, like any page.
        let info = frame.page_info(0);
        let at = |x, y| frame.to_user(Point { x, y });
        let origin = at(0.0, info.height);
        let right = at(1.0, info.height);
        let up = at(0.0, info.height - 1.0);
        let [a, b, c, d] = [
            right.x - origin.x,
            right.y - origin.y,
            up.x - origin.x,
            up.y - origin.y,
        ]
        .map(f64::round);
        let numbers = |numbers: &[f64]| -> Vec<Object> {
            numbers.iter().map(|number| Object::from(*number)).collect()
        };
        let mut form: Dictionary = content.dict.clone();
        let content = content.content.clone();
        self.copy_references(file, &mut resources)?;
        form.extend(&dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => numbers(&[0.0, 0.0, info.width, info.height]),
            "Matrix" => numbers(&[a, b, c, d, origin.x, origin.y]),
            "Resources" => resources,
        });
        add(file, Stream::new(form, content))
    }

    /// Copies what an object refers to, and gives it the new numbers. krilla nests only a
    /// few objects in each other.
    fn copy_references(
        &mut self,
        file: &mut lopdf::Document,
        object: &mut Object,
    ) -> Result<(), PdfError> {
        let mut pending = Vec::new();
        self.renumber(file, object, &mut pending)?;
        while let Some(old) = pending.pop() {
            let mut object = self.values.get_object(old).map_err(damaged)?.clone();
            self.renumber(file, &mut object, &mut pending)?;
            file.objects.insert(self.copied[&old], object);
        }
        Ok(())
    }

    fn renumber(
        &mut self,
        file: &mut lopdf::Document,
        object: &mut Object,
        pending: &mut Vec<ObjectId>,
    ) -> Result<(), PdfError> {
        let entries = match object {
            Object::Reference(id) => {
                *id = match self.copied.get(id) {
                    Some(new) => *new,
                    None => {
                        let new = add(file, Object::Null)?;
                        self.copied.insert(*id, new);
                        pending.push(*id);
                        new
                    }
                };
                return Ok(());
            }
            Object::Array(items) => {
                for item in items {
                    self.renumber(file, item, pending)?;
                }
                return Ok(());
            }
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => &mut stream.dict,
            _ => return Ok(()),
        };
        for (_, value) in entries.iter_mut() {
            self.renumber(file, value, pending)?;
        }
        Ok(())
    }
}

/// Whether the page draws exactly these values, all at their place, and nothing before
/// them can hide one: no clip, layer, mask, blend mode or group of the page is left.
fn is_drawn(page: &Page<'_>, values: &Page<'_>) -> bool {
    let expected = Watcher::watch(values, true);
    let found = Watcher::watch(page, false);
    // The form around the values has a clip of its own.
    let is_same = |(found, expected): (&Mark, &Mark)| {
        found.clips == expected.clips + 1
            && found.groups == expected.groups
            && found.shape == expected.shape
            && found.is_plain == expected.is_plain
            && found
                .place
                .iter()
                .zip(expected.place)
                .all(|(a, b)| (a - b).abs() <= TOLERANCE)
    };
    found.is_clear
        && found.marks.len() == expected.marks.len()
        && found.marks.iter().zip(&expected.marks).all(is_same)
}

/// Something that is drawn.
struct Mark {
    /// The code of a glyph, or the size of an image.
    shape: (u32, u32),
    /// The matrix, or the box of a path.
    place: [f64; 6],
    clips: usize,
    groups: usize,
    /// Without a mask and a blend mode.
    is_plain: bool,
}

/// Records the marks of the values on a page.
struct Watcher {
    marks: Vec<Mark>,
    clips: usize,
    groups: usize,
    /// How many marked contents are open, from that of the values on.
    open: usize,
    /// Whether nothing of the page was left when the values began.
    is_clear: bool,
}

impl Watcher {
    fn watch(page: &Page<'_>, is_open: bool) -> Self {
        let cache = InterpreterCache::new();
        let (width, height) = page.render_dimensions();
        let mut context = Context::new(
            page.initial_transform(true).to_kurbo(),
            kurbo::Rect::new(0.0, 0.0, width.into(), height.into()),
            &cache,
            page.xref(),
            text::settings(),
        );
        let mut watcher = Watcher {
            marks: Vec::new(),
            clips: 0,
            groups: 0,
            open: usize::from(is_open),
            is_clear: is_open,
        };
        interpret_page(page, &mut context, &mut watcher);
        watcher
    }

    fn add(&mut self, shape: (u32, u32), place: [f64; 6], is_plain: bool) {
        if self.open > 0 {
            self.marks.push(Mark {
                shape,
                place,
                clips: self.clips,
                groups: self.groups,
                is_plain,
            });
        }
    }
}

fn is_plain(mask: &Option<SoftMask<'_>>, blend_mode: BlendMode) -> bool {
    mask.is_none() && matches!(blend_mode, BlendMode::Normal)
}

impl<'a> Device<'a> for Watcher {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, _: &DrawMode) {
        let bounds = (props.transform * path.clone()).bounding_box();
        let place = [bounds.x0, bounds.y0, bounds.x1, bounds.y1, 0.0, 0.0];
        let is_plain = is_plain(&props.soft_mask, props.blend_mode);
        self.add((0, path.elements().len() as u32), place, is_plain);
    }

    fn push_clip_path(&mut self, _: &ClipPath) {
        self.clips += 1;
    }

    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {
        self.groups += 1;
    }

    fn draw_glyph_run(&mut self, run: &font::GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let is_plain = is_plain(&props.soft_mask, props.blend_mode);
        for glyph in run.glyphs() {
            let place: Affine = props.transform * glyph.transform();
            self.add((glyph.char_code(), 1), place.as_coeffs(), is_plain);
        }
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let is_plain = is_plain(&props.soft_mask, props.blend_mode);
        let size = (image.width(), image.height());
        self.add(size, props.transform.as_coeffs(), is_plain);
    }

    fn pop_clip(&mut self) {
        self.clips = self.clips.saturating_sub(1);
    }

    fn pop_transparency_group(&mut self) {
        self.groups = self.groups.saturating_sub(1);
    }

    fn begin_marked_content(&mut self, tag: &[u8], _: Option<&Dict<'_>>) {
        if self.open > 0 {
            self.open += 1;
        } else if tag == TAG.as_bytes() {
            // Only the last one is ours, which comes after all of the page.
            self.open = 1;
            self.marks.clear();
            self.is_clear = self.clips == 0 && self.groups == 0;
        }
    }

    fn end_marked_content(&mut self) {
        self.open = self.open.saturating_sub(1);
    }
}
