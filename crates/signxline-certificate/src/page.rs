use crate::{
    CertificateError as Error, Facts, Signature,
    wording::{self, Block},
};
use krilla::{
    Document, SerializeSettings,
    color::rgb,
    configure::{Archival, ConfigurationBuilder},
    geom::{Point, Size, Transform},
    image::Image,
    metadata::{DateTime, Metadata},
    page::PageSettings,
    paint::Fill,
    surface::Surface,
    tagging::{ContentTag, TableHeaderScope, Tag, TagGroup, TagTree},
    text::Font,
};
use signxline_core::layout::{Area, FontId, Line, Metrics, lay_out};
use signxline_fonts::Fonts;
use std::{collections::HashMap, sync::Arc};

struct Writer<'a> {
    fonts: &'a Fonts,
    loaded: HashMap<FontId, Font>,
}
const LEFT: f32 = 42.;
const VALUE: f32 = 185.;
const RIGHT: f32 = 553.;
const BOTTOM: f32 = 800.;
struct Text {
    line: Line,
    size: f32,
    bold: bool,
    height: f32,
}
enum Item<'a> {
    Heading(Text),
    Note(Text),
    Row(Text, Text),
    Image(Text, &'a Signature, String),
}
impl Item<'_> {
    fn height(&self) -> f32 {
        match self {
            Self::Heading(t) => t.height + 16.,
            Self::Note(t) => t.height,
            Self::Row(l, r) => l.height.max(r.height),
            Self::Image(..) => 52.,
        }
    }
}
impl Writer<'_> {
    fn lines(&self, s: &str, x: f32, end: f32, size: f32, bold: bool) -> Result<Vec<Text>, Error> {
        let chain = self.fonts.chain("", bold);
        let area = Area {
            x,
            y: 0.,
            width: end - x,
            height: 100000.,
            one_line: false,
        };
        let laid = lay_out(
            if s.is_empty() { " " } else { s },
            &chain,
            size,
            area,
            self.fonts,
        )
        .map_err(|_| Error::Text)?;
        laid.lines
            .into_iter()
            .map(|mut line| {
                let (mut above, mut below) = (size, 0.35 * size);
                for run in &line.runs {
                    let e = self
                        .fonts
                        .measure(&run.font, laid.size, &run.text, run.direction)
                        .ok_or(Error::Text)?;
                    above = above.max(e.ascent);
                    below = below.max(e.descent);
                }
                line.baseline = above;
                Ok(Text {
                    line,
                    size: laid.size,
                    bold,
                    height: above + below + 4.,
                })
            })
            .collect()
    }
    fn single(&self, s: &str, x: f32, end: f32, size: f32) -> Result<Text, Error> {
        let mut lines = self.lines(s, x, end, size, true)?;
        if lines.len() != 1 {
            return Err(Error::Text);
        }
        lines.pop().ok_or(Error::Text)
    }
    fn items<'a>(&self, a: &'a Facts) -> Result<Vec<Item<'a>>, Error> {
        let mut items = vec![];
        for block in wording::content(a, self.fonts) {
            match block {
                Block::Heading(s) => items.push(Item::Heading(self.single(&s, LEFT, RIGHT, 15.)?)),
                Block::Note(s) => items.extend(
                    self.lines(s, LEFT, RIGHT, 10., false)?
                        .into_iter()
                        .map(Item::Note),
                ),
                Block::Row(label, value) => {
                    let lines =
                        self.lines(&crate::shown(&value, self.fonts), VALUE, RIGHT, 10., false)?;
                    for line in lines {
                        items.push(Item::Row(self.single(label, LEFT, VALUE, 10.)?, line));
                    }
                }
                Block::Image(s, alt) => items.push(Item::Image(
                    self.single(wording::SIGNATURE, LEFT, VALUE, 10.)?,
                    s,
                    alt,
                )),
            }
        }
        Ok(items)
    }
    fn draw(
        &mut self,
        s: &mut Surface,
        t: &Text,
        y: f32,
        mut group: TagGroup,
    ) -> Result<TagGroup, Error> {
        let color = if t.bold {
            rgb::Color::new(0, 94, 98)
        } else {
            rgb::Color::new(28, 44, 61)
        };
        s.set_fill(Some(Fill {
            paint: color.into(),
            ..Default::default()
        }));
        group.push(s.start_tagged(ContentTag::Other));
        let mut x = t.line.x;
        for r in &t.line.runs {
            let glyphs = self
                .fonts
                .shape(&r.font, &r.text, r.direction)
                .ok_or(Error::Text)?;
            let font = match self.loaded.entry(r.font) {
                std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let data = Arc::new(self.fonts.bytes(&r.font).to_vec());
                    e.insert(Font::new(data.into(), r.font.index).ok_or(Error::Text)?)
                        .clone()
                }
            };
            s.draw_glyphs(
                Point::from_xy(x, y + t.line.baseline),
                &glyphs,
                font,
                &r.text,
                t.size,
                false,
            );
            x += self
                .fonts
                .measure(&r.font, t.size, &r.text, r.direction)
                .ok_or(Error::Text)?
                .advance;
        }
        s.end_tagged();
        Ok(group)
    }
    fn page(
        &mut self,
        s: &mut Surface,
        tree: &mut TagTree,
        items: &[Item],
        number: usize,
        completed: bool,
    ) -> Result<(), Error> {
        let running = self.single(&wording::running(number), LEFT, RIGHT, 10.)?;
        tree.push(self.draw(s, &running, 28., TagGroup::new(Tag::P))?);
        if !completed {
            let warning = self.single(wording::WARNING, 430., RIGHT, 14.)?;
            tree.push(self.draw(s, &warning, 24., TagGroup::new(Tag::P))?);
        }
        if number == 1 {
            let title = self.single(wording::TITLE, LEFT, RIGHT, 25.)?;
            tree.push(self.draw(
                s,
                &title,
                54.,
                TagGroup::new(Tag::Hn(1.try_into().unwrap(), None)),
            )?);
        }
        let mut y = start(number);
        let mut table = TagGroup::new(Tag::Table);
        for item in items {
            if !matches!(item, Item::Row(..) | Item::Image(..)) && !table.children.is_empty() {
                tree.push(table);
                table = TagGroup::new(Tag::Table);
            }
            match item {
                Item::Heading(t) => tree.push(self.draw(
                    s,
                    t,
                    y + 10.,
                    TagGroup::new(Tag::Hn(2.try_into().unwrap(), None)),
                )?),
                Item::Note(t) => tree.push(self.draw(s, t, y, TagGroup::new(Tag::P))?),
                Item::Row(label, _) | Item::Image(label, ..) => {
                    let mut row = TagGroup::new(Tag::TR);
                    row.push(self.draw(
                        s,
                        label,
                        y,
                        TagGroup::new(Tag::TH(TableHeaderScope::Row)),
                    )?);
                    let mut cell = TagGroup::new(Tag::TD);
                    match item {
                        Item::Row(_, value) => cell = self.draw(s, value, y, cell)?,
                        Item::Image(_, sig, alt) => {
                            let pixels = u64::from(sig.width) * u64::from(sig.height);
                            if pixels == 0
                                || pixels > 16_000_000
                                || pixels * 4 != sig.rgba.len() as u64
                            {
                                return Err(Error::Image);
                            }
                            let (w, h) = (sig.width as f32, sig.height as f32);
                            let scale = (165. / w).min(44. / h);
                            let size = Size::from_wh(w * scale, h * scale).ok_or(Error::Image)?;
                            let mut figure = TagGroup::new(Tag::Figure(Some(alt.clone())));
                            figure.push(s.start_tagged(ContentTag::Other));
                            s.push_transform(&Transform::from_translate(VALUE, y));
                            s.draw_image(
                                Image::from_rgba8(sig.rgba.clone(), sig.width, sig.height),
                                size,
                            );
                            s.pop();
                            s.end_tagged();
                            cell.push(figure);
                        }
                        _ => unreachable!(),
                    }
                    row.push(cell);
                    table.push(row);
                }
            }
            y += item.height();
        }
        if !table.children.is_empty() {
            tree.push(table);
        }
        Ok(())
    }
}
fn start(number: usize) -> f32 {
    if number == 1 { 95. } else { 60. }
}
/// Produce an unsigned PDF. All dates come from the supplied snapshot.
pub fn render(a: &Facts, fonts: &Fonts) -> Result<Vec<u8>, Error> {
    let configuration = ConfigurationBuilder::new()
        .with_archival_validator(Archival::A2_B)
        .finish()
        .map_err(|_| Error::Configuration)?;
    let mut doc = Document::new_with(SerializeSettings {
        configuration,
        enable_tagging: true,
        ..Default::default()
    });
    let t = a.issued_at.to_offset(time::UtcOffset::UTC);
    let date = DateTime::new(t.year().try_into().map_err(|_| Error::Configuration)?)
        .month(t.month() as u8)
        .day(t.day())
        .hour(t.hour())
        .minute(t.minute())
        .second(t.second());
    doc.set_metadata(
        Metadata::new()
            .title(wording::TITLE.into())
            .description(format!(
                "Envelope {} audit SHA-256 {}",
                a.envelope_id,
                wording::hash(&a.audit_hash)
            ))
            .language("en".into())
            .creation_date(date),
    );
    let mut tree = TagTree::new().with_lang(Some("en".into()));
    let mut writer = Writer {
        fonts,
        loaded: HashMap::new(),
    };
    let items = writer.items(a)?;
    let mut rest = &items[..];
    let mut number = 1;
    while !rest.is_empty() {
        let mut y = start(number);
        let mut count = 0;
        for (i, item) in rest.iter().enumerate() {
            let keep = if matches!(item, Item::Heading(_)) {
                // Keep a whole entry together when it fits on a fresh page.
                // For longer entries keep at least the first row with its heading.
                let rows = &rest[i + 1..];
                let height: f32 = rows
                    .iter()
                    .take_while(|r| !matches!(r, Item::Heading(_)))
                    .map(Item::height)
                    .sum();
                if i > 0 && height + item.height() <= BOTTOM - start(2) {
                    height
                } else {
                    rows.first().map_or(0., Item::height)
                }
            } else {
                0.
            };
            y += item.height();
            if y + keep > BOTTOM {
                break;
            }
            count += 1;
        }
        if count == 0 {
            return Err(Error::Text);
        }
        let mut page =
            doc.start_page_with(PageSettings::from_wh(595., 842.).ok_or(Error::Configuration)?);
        writer.page(
            &mut page.surface(),
            &mut tree,
            &rest[..count],
            number,
            a.completed,
        )?;
        rest = &rest[count..];
        number += 1;
    }
    doc.set_tag_tree(tree);
    Ok(doc.finish()?)
}
