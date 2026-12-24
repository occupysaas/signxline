//! The fonts that values are drawn with, and how large text is in them
//! (Plan 1.6 spec §5.2, D-0161).
//!
//! Three families are built in, and a folder can add more. [`Fonts::shape`]
//! gives the glyphs of a run for `krilla` to draw, and the same glyphs are
//! measured, so a run takes the room on the page that was measured for it.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::iter;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use harfrust::{Buffer, ClusterLevel, ShapeOptions, ShaperFont};
use krilla::Document;
use krilla::geom::Point;
use krilla::text::KrillaGlyph;
use sha2::{Digest, Sha256};
use signxline_core::layout::{Direction, Extent, FontId, Metrics, is_blank, needs_no_glyph};
use skrifa::attribute::Weight;
use skrifa::bitmap::BitmapStrikes;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::DrawSettings;
use skrifa::outline::pen::ControlBoundsPen;
use skrifa::raw::{FileRef, TableProvider};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use unicode_segmentation::UnicodeSegmentation;

/// Regular and bold, by [`Class`]. `fonts/README.md` says where they are from.
const BUNDLED: [[&[u8]; 2]; 3] = [
    [
        include_bytes!("../fonts/LiberationSans-Regular.ttf"),
        include_bytes!("../fonts/LiberationSans-Bold.ttf"),
    ],
    [
        include_bytes!("../fonts/LiberationSerif-Regular.ttf"),
        include_bytes!("../fonts/LiberationSerif-Bold.ttf"),
    ],
    [
        include_bytes!("../fonts/LiberationMono-Regular.ttf"),
        include_bytes!("../fonts/LiberationMono-Bold.ttf"),
    ],
];

/// The files of a folder that are taken as fonts.
const EXTENSIONS: [&str; 4] = ["ttf", "otf", "ttc", "otc"];

/// The largest font file that is read, and the most of them together. A file with
/// all weights of Chinese, Japanese and Korean is about 100 MiB.
const MAX_FILE_BYTES: u64 = 128 << 20;
const MAX_FOLDER_BYTES: u64 = 512 << 20;

/// Why the fonts can't be loaded.
#[derive(thiserror::Error, Debug)]
pub enum FontError {
    #[error("the font folder {} can't be read: {source}", path.display())]
    Folder { path: PathBuf, source: io::Error },
    #[error("the font file {} can't be read: {source}", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("the font file {} is not a regular file", .0.display())]
    NotAFile(PathBuf),
    #[error("the font file {} is larger than {} MiB", .0.display(), MAX_FILE_BYTES >> 20)]
    TooLarge(PathBuf),
    #[error(
        "with the font file {}, the fonts of the folder are larger than {} MiB together",
        .0.display(), MAX_FOLDER_BYTES >> 20
    )]
    TooLargeTogether(PathBuf),
    #[error("the font file {} is broken or of an unknown kind", .0.display())]
    Broken(PathBuf),
    /// By its place in the list, from 1.
    #[error("the kept font {0} is broken or of an unknown kind")]
    Kept(usize),
}

/// What a bundled family looks like, and where it is in [`BUNDLED`].
#[derive(Clone, Copy)]
enum Class {
    Sans,
    Serif,
    Fixed,
}

impl Class {
    /// The class of a tab's `font`, one of those that the published API
    /// description lists, in any ASCII case. `Default` and unknown names are
    /// sans.
    fn of(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "garamond" | "georgia" | "timesnewroman" => Self::Serif,
            "couriernew" | "lucidaconsole" | "msgothic" | "msmincho" | "ocr-a" => Self::Fixed,
            _ => Self::Sans,
        }
    }
}

type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// A font file. A collection has several fonts.
struct File {
    sha256: [u8; 32],
    bytes: Bytes,
    faces: Vec<Face>,
}

/// One font of a file.
struct Face {
    /// Keeps what shaping reads from the font's tables.
    shaped: harfrust::Font,
    bold: bool,
}

impl File {
    /// `None` if one of its fonts can't be measured or drawn.
    fn new(bytes: Bytes) -> Option<Self> {
        let data: &[u8] = (*bytes).as_ref();
        let count = match FileRef::new(data).ok()? {
            FileRef::Font(_) => 1,
            FileRef::Collection(collection) => collection.len(),
        };
        // The fonts of a collection can share tables.
        let mut sums = HashMap::new();
        let faces = (0..count)
            .map(|index| Face::new(&bytes, index, &mut sums))
            .collect::<Option<Vec<Face>>>()?;
        if faces.is_empty() {
            return None;
        }
        Some(Self {
            sha256: Sha256::digest(data).into(),
            faces,
            bytes,
        })
    }

    fn ids(&self) -> impl Iterator<Item = (FontId, bool)> {
        (0..).zip(&self.faces).map(|(index, face)| {
            let sha256 = self.sha256;
            (FontId { sha256, index }, face.bold)
        })
    }
}

/// The checksums of tables, by where these start and how long they are.
type Sums = HashMap<(u32, u32), u32>;

impl Face {
    fn new(bytes: &Bytes, index: u32, sums: &mut Sums) -> Option<Self> {
        let font = FontRef::from_index((**bytes).as_ref(), index).ok()?;
        // Out of this range, the crates that read the font don't agree on it.
        let units = font.head().ok()?.units_per_em();
        if !is_whole(&font, sums) || !(16..=16384).contains(&units) {
            return None;
        }
        draw_one(krilla::text::Font::new(bytes.clone().into(), index)?, &font)?;
        Some(Self {
            shaped: harfrust::Font::new(bytes.clone(), index)?,
            bold: font.attributes().weight >= Weight::SEMI_BOLD,
        })
    }

    /// A run as it is drawn.
    ///
    /// What of it is missing is judged by its glyphs, after shaping: characters that
    /// have none, only blank ones, or one with colours or as a picture would vanish
    /// from what someone signs. The glyph that the font's character map gives says
    /// little: some fonts build their letters from blank ones, and others lose a
    /// letter only beside certain others.
    ///
    /// Some fonts for programmers draw signs such as "<~" as one wide glyph with a
    /// blank one before it. That looks just like a loss, so the blank one's
    /// character counts as missing there too.
    fn shape(&self, font: &FontRef, run: &str, direction: Direction) -> Option<Shaped> {
        let mut buffer = Buffer::new();
        buffer.push_str(run);
        // An accent that isn't joined with its letter is told apart from it.
        buffer.set_cluster_level(ClusterLevel::MonotoneCharacters);
        buffer.set_direction(match direction {
            Direction::LeftToRight => harfrust::Direction::LeftToRight,
            Direction::RightToLeft => harfrust::Direction::RightToLeft,
        });
        // The script, from the first letter that belongs to one.
        buffer.guess_segment_properties();
        let shaper = ShaperFont::new(&self.shaped);
        harfrust::shape(&shaper, &mut buffer, ShapeOptions::new()).ok()?;

        let outlines = Outlines::new(font);
        let mut glyphs: Vec<Glyph> = buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(glyph, at)| Glyph {
                id: glyph.glyph_id,
                cluster: glyph.cluster as usize,
                advance: at.x_advance,
                offset: (at.x_offset, at.y_offset),
                rise: at.y_advance,
                ink: match glyph.glyph_id.into() {
                    GlyphId::NOTDEF => None,
                    id => outlines.bounds(id),
                },
            })
            .collect();

        // A cluster is the text of one glyph or of several together. It ends where
        // the next one in the text starts.
        let mut in_text: Vec<&Glyph> = glyphs.iter().collect();
        in_text.sort_by_key(|g| g.cluster);
        let mut missing = Vec::new();
        let mut ignored = Vec::new();
        let mut check = |cluster: Range<usize>, glyphs: &[&Glyph]| {
            let text = &run[cluster.clone()];
            if text.chars().all(needs_no_glyph) {
                ignored.push(cluster.start);
            } else if glyphs.iter().any(|g| g.ink.is_none())
                || !text.chars().all(is_blank) && glyphs.iter().all(|g| g.ink == Some(None))
            {
                missing.push(cluster);
            }
        };
        let first = in_text.first().map_or(run.len(), |g| g.cluster);
        if first > 0 {
            check(0..first, &[]);
        }
        let mut clusters = in_text.chunk_by(|a, b| a.cluster == b.cluster).peekable();
        while let Some(glyphs) = clusters.next() {
            let end = clusters.peek().map_or(run.len(), |next| next[0].cluster);
            check(glyphs[0].cluster..end, glyphs);
        }
        glyphs.retain(|g| ignored.binary_search(&g.cluster).is_err());
        Some(Shaped { glyphs, missing })
    }
}

/// A run's glyphs, from left to right, in font units.
struct Shaped {
    glyphs: Vec<Glyph>,
    /// The parts of the text that these don't show, by their place in bytes.
    missing: Vec<Range<usize>>,
}

struct Glyph {
    id: u32,
    /// Where the text starts that it stands for.
    cluster: usize,
    advance: i32,
    offset: (i32, i32),
    /// The vertical advance.
    rise: i32,
    /// See [`Outlines::bounds`]; also `None` for the glyph of a missing character.
    ink: Option<Option<[f64; 4]>>,
}

/// Whether the file has every table that the font lists, each with the checksum
/// that the list gives. A parser leaves out a table that it can't read, or reads
/// other glyphs from it, so a damaged file could pass for a font.
fn is_whole(font: &FontRef, sums: &mut Sums) -> bool {
    let data = font.data().as_bytes();
    font.table_directory().table_records().iter().all(|t| {
        let (start, length) = (t.offset() as usize, t.length() as usize);
        let Some(table) = start
            .checked_add(length)
            .and_then(|end| data.get(start..end))
        else {
            return false;
        };
        let sum = sums.entry((t.offset(), t.length()));
        let mut sum = *sum.or_insert_with(|| checksum(table));
        if t.tag() == Tag::new(b"head") {
            // Summed up without the number that adjusts the whole file's.
            let Some(adjustment) = table.get(8..12) else {
                return false;
            };
            sum = sum.wrapping_sub(checksum(adjustment));
        }
        sum == t.checksum()
    })
}

/// The sum of a table's 32-bit numbers; the last one is filled up with zeros.
fn checksum(table: &[u8]) -> u32 {
    table.chunks(4).fold(0, |sum, part| {
        let mut word = [0; 4];
        word[..part.len()].copy_from_slice(part);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// Puts the font's first visible character into a document, which reads what
/// drawing needs. `None`: nothing is visible, or the font can't be embedded.
fn draw_one(drawn: krilla::text::Font, font: &FontRef) -> Option<()> {
    let outlines = Outlines::new(font);
    let mut characters = font.charmap().mappings();
    let (_, glyph) = characters.find(|(_, glyph)| {
        *glyph != GlyphId::NOTDEF && matches!(outlines.bounds(*glyph), Some(Some(_)))
    })?;
    let glyph = krilla::text::GlyphId::new(glyph.to_u32());
    let glyph = KrillaGlyph::new(glyph, 1.0, 0.0, 0.0, 0.0, 0..1, None);
    let mut document = Document::new();
    let mut page = document.start_page();
    let mut surface = page.surface();
    surface.draw_glyphs(Point::from_xy(0.0, 0.0), &[glyph], drawn, "a", 10.0, false);
    surface.finish();
    page.finish();
    document.finish().ok()?;
    Some(())
}

/// The bundled fonts and extra ones. A clone shares their bytes.
#[derive(Clone)]
pub struct Fonts {
    /// Each file once: the bundled ones in the order of [`BUNDLED`], those of
    /// the folder, and those that were kept.
    files: Vec<Arc<File>>,
    /// How many of them new text may use; the kept ones come after them.
    current: usize,
}

/// Leaves out the bytes.
impl fmt::Debug for Fonts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fonts")
            .field("files", &self.files.len())
            .field("current", &self.current)
            .finish()
    }
}

impl Fonts {
    /// The bundled fonts, and the font files that are directly in the folder
    /// `extra`, in the order of their names. Files that aren't named as fonts
    /// are left out. The fonts stay in memory.
    pub fn load(extra: Option<&Path>) -> Result<Fonts, FontError> {
        let mut fonts = Fonts {
            files: Vec::new(),
            current: 0,
        };
        for bytes in BUNDLED.into_iter().flatten() {
            fonts.add(File::new(Arc::new(bytes)).expect("the bundled fonts are sound"));
        }
        if let Some(folder) = extra {
            for path in font_files(folder)? {
                let bytes = read(&path)?;
                fonts.add(File::new(Arc::new(bytes)).ok_or(FontError::Broken(path))?);
            }
        }
        fonts.current = fonts.files.len();
        Ok(fonts)
    }

    /// These fonts, and font files that were kept with text laid out earlier.
    /// The kept ones only measure and draw: [`chain`](Self::chain) stays the
    /// same. One that can't be used is an error, since its text can't be drawn.
    pub fn with(&self, kept: Vec<Vec<u8>>) -> Result<Fonts, FontError> {
        let mut fonts = self.clone();
        for (i, bytes) in kept.into_iter().enumerate() {
            fonts.add(File::new(Arc::new(bytes)).ok_or(FontError::Kept(i + 1))?);
        }
        Ok(fonts)
    }

    fn add(&mut self, file: File) {
        if self.file(&file.sha256).is_none() {
            self.files.push(Arc::new(file));
        }
    }

    fn file(&self, sha256: &[u8; 32]) -> Option<&File> {
        let file = self.files.iter().find(|file| file.sha256 == *sha256)?;
        Some(file)
    }

    /// The fonts for new text in a tab's font `name`, the first choice first:
    /// the bundled font of that class, the other bundled ones, and the extra
    /// ones, of which those as bold as asked come first.
    pub fn chain(&self, name: &str, bold: bool) -> Vec<FontId> {
        let (bundled, extra) = self.files[..self.current].split_at(BUNDLED.as_flattened().len());
        let class = Class::of(name) as usize;
        let mut chain: Vec<FontId> = [class]
            .into_iter()
            .chain((0..BUNDLED.len()).filter(|other| *other != class))
            .map(|class| FontId {
                sha256: bundled[2 * class + usize::from(bold)].sha256,
                index: 0,
            })
            .collect();
        let (wanted, others): (Vec<_>, Vec<_>) = extra
            .iter()
            .flat_map(|file| file.ids())
            .partition(|(_, is_bold)| *is_bold == bold);
        chain.extend(wanted.into_iter().chain(others).map(|(font, _)| font));
        chain
    }

    /// The font's whole file; empty if there is no such font.
    pub fn bytes(&self, font: &FontId) -> &[u8] {
        self.file(&font.sha256)
            .map_or(&[], |file| (*file.bytes).as_ref())
    }

    fn face(&self, id: &FontId) -> Option<(&Face, FontRef<'_>)> {
        let file = self.file(&id.sha256)?;
        let face = file.faces.get(usize::try_from(id.index).ok()?)?;
        let font = FontRef::from_index((*file.bytes).as_ref(), id.index).ok()?;
        Some((face, font))
    }

    /// The glyphs of a run, for `krilla`'s `Surface::draw_glyphs` with this font
    /// and this run, from left to right. They are those that
    /// [`measure`](Metrics::measure) measures. `None`: the font doesn't show all of
    /// the run.
    pub fn shape(&self, id: &FontId, run: &str, direction: Direction) -> Option<Vec<KrillaGlyph>> {
        let (face, font) = self.face(id)?;
        let shaped = face.shape(&font, run, direction)?;
        if !shaped.missing.is_empty() {
            return None;
        }
        let units = f32::from(font.head().ok()?.units_per_em());

        // Of a letter with accents, each glyph stands for all, so that the text can
        // be found in the document although the glyphs are in another order.
        let letters: Vec<usize> = run.grapheme_indices(true).map(|(at, _)| at).collect();
        let glyphs = &shaped.glyphs;
        let start = |g: &Glyph| letters[letters.partition_point(|at| *at <= g.cluster) - 1];
        let mut starts: Vec<usize> = glyphs.iter().map(start).collect();
        starts.push(run.len());
        starts.sort_unstable();
        let drawn = glyphs.iter().map(|g| {
            let start = start(g);
            let end = starts[starts.partition_point(|s| *s <= start)];
            KrillaGlyph::new(
                krilla::text::GlyphId::new(g.id),
                g.advance as f32 / units,
                g.offset.0 as f32 / units,
                g.offset.1 as f32 / units,
                g.rise as f32 / units,
                start..end,
                None,
            )
        });
        Some(drawn.collect())
    }
}

/// The font files directly in `folder`, by name, if they aren't too large.
fn font_files(folder: &Path) -> Result<Vec<PathBuf>, FontError> {
    let failed = |source| FontError::Folder {
        path: folder.to_owned(),
        source,
    };
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        let extension = path.extension().and_then(|e| e.to_str());
        if extension.is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x))) {
            paths.push(path);
        }
    }
    paths.sort();

    let mut files = Vec::new();
    let mut together = 0;
    for path in paths {
        // Of what a link leads to. One that leads nowhere is an error.
        let found = match fs::metadata(&path) {
            Ok(found) => found,
            Err(source) => return Err(FontError::File { path, source }),
        };
        if found.is_dir() {
            continue;
        }
        if !found.is_file() {
            return Err(FontError::NotAFile(path));
        }
        if found.len() > MAX_FILE_BYTES {
            return Err(FontError::TooLarge(path));
        }
        together += found.len();
        if together > MAX_FOLDER_BYTES {
            return Err(FontError::TooLargeTogether(path));
        }
        files.push(path);
    }
    Ok(files)
}

fn read(path: &Path) -> Result<Vec<u8>, FontError> {
    let mut bytes = Vec::new();
    // It may have grown since its size was looked up.
    fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|source| FontError::File {
            path: path.to_owned(),
            source,
        })?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(FontError::TooLarge(path.to_owned()));
    }
    Ok(bytes)
}

impl Metrics for Fonts {
    /// `None` also for an unknown font, and if a number would not be finite.
    fn measure(&self, id: &FontId, size: f32, run: &str, direction: Direction) -> Option<Extent> {
        let (face, font) = self.face(id)?;
        let shaped = face.shape(&font, run, direction)?;
        if !shaped.missing.is_empty() {
            return None;
        }

        // In font units.
        let mut pen = 0.0_f64;
        let mut ink: Option<[f64; 4]> = None;
        for glyph in &shaped.glyphs {
            if let Some([left, bottom, right, top]) = glyph.ink? {
                let (x, y) = (pen + f64::from(glyph.offset.0), f64::from(glyph.offset.1));
                let [left, bottom, right, top] = [x + left, y + bottom, x + right, y + top];
                let i = ink.get_or_insert([left, bottom, right, top]);
                *i = [
                    i[0].min(left),
                    i[1].min(bottom),
                    i[2].max(right),
                    i[3].max(top),
                ];
            }
            pen += f64::from(glyph.advance);
        }

        let [left, bottom, right, top] = ink.unwrap_or_default();
        let line = font.metrics(Size::unscaled(), LocationRef::default());
        let points = |units: f64| {
            let points = units * f64::from(size) / f64::from(line.units_per_em);
            Some(points as f32).filter(|p| p.is_finite())
        };
        Some(Extent {
            advance: points(pen)?,
            ink_left: points(left)?,
            ink_right: points(right)?,
            ascent: points(top.max(line.ascent.into()))?,
            descent: points(-bottom.min(line.descent.into()))?,
        })
    }

    /// All of the run for an unknown font.
    fn missing(&self, id: &FontId, run: &str, direction: Direction) -> Vec<Range<usize>> {
        let shaped = self
            .face(id)
            .and_then(|(face, font)| face.shape(&font, run, direction));
        shaped.map_or_else(|| iter::once(0..run.len()).collect(), |s| s.missing)
    }
}

/// What there is to see of a font's glyphs.
struct Outlines<'a> {
    outlines: skrifa::outline::OutlineGlyphCollection<'a>,
    colours: skrifa::color::ColorGlyphCollection<'a>,
    pictures: BitmapStrikes<'a>,
    svg: Option<skrifa::raw::tables::svg::Svg<'a>>,
}

impl<'a> Outlines<'a> {
    fn new(font: &FontRef<'a>) -> Self {
        Self {
            outlines: font.outline_glyphs(),
            colours: font.color_glyphs(),
            pictures: font.bitmap_strikes(),
            svg: font.svg().ok(),
        }
    }

    /// Left, bottom, right and top of a glyph, or `Some(None)` if it is blank.
    /// `None` if it has no outline, or isn't drawn as that outline.
    fn bounds(&self, glyph: GlyphId) -> Option<Option<[f64; 4]>> {
        let outline = self.outlines.get(glyph)?;
        let in_colour = self.colours.get(glyph).is_some()
            || self
                .pictures
                .glyph_for_size(Size::unscaled(), glyph)
                .is_some()
            || self
                .svg
                .as_ref()
                .is_some_and(|svg| svg.glyph_data(glyph).is_some());
        if in_colour {
            return None;
        }
        let mut pen = ControlBoundsPen::new();
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
        outline.draw(settings, &mut pen).ok()?;
        let bounds = pen.bounding_box();
        let bounds = bounds.filter(|b| b.x_min < b.x_max && b.y_min < b.y_max);
        Some(bounds.map(|b| [b.x_min, b.y_min, b.x_max, b.y_max].map(f64::from)))
    }
}
