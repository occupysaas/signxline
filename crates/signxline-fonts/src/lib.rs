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
use std::sync::{Arc, Mutex, PoisonError};

use harfrust::{Buffer, BufferFlags, ClusterLevel, ShapeOptions, ShapePlan, ShaperFont};
use icu_properties::CodePointMapData;
use icu_properties::props::JoiningType;
use krilla::Document;
use krilla::geom::Point;
use krilla::text::KrillaGlyph;
use sha2::{Digest, Sha256};
use signxline_core::layout::{
    Direction, Extent, FontId, Metrics, is_blank, is_sign, needs_no_glyph,
};
use skrifa::attribute::Weight;
use skrifa::bitmap::BitmapStrikes;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::DrawSettings;
use skrifa::outline::pen::ControlBoundsPen;
use skrifa::raw::{FileRef, TableProvider};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use unicode_segmentation::UnicodeSegmentation;

const ITALICS: [[&[u8]; 2]; 2] = [
    [
        include_bytes!("../fonts/LiberationSans-Italic.ttf"),
        include_bytes!("../fonts/LiberationSans-BoldItalic.ttf"),
    ],
    [
        include_bytes!("../fonts/LiberationSerif-Italic.ttf"),
        include_bytes!("../fonts/LiberationSerif-BoldItalic.ttf"),
    ],
];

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
    /// By script and direction, those used so far.
    plans: Mutex<Vec<Arc<ShapePlan>>>,
    /// Of the glyphs used so far.
    ink: Mutex<HashMap<u32, Ink>>,
    /// Whether a character on its own has a visible glyph, of those asked for so far.
    alone: Mutex<HashMap<char, bool>>,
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
            plans: Mutex::default(),
            ink: Mutex::default(),
            alone: Mutex::default(),
        })
    }

    /// A run as it is drawn.
    ///
    /// What of it is missing is judged by its glyphs, after shaping: characters that
    /// have none, or one with colours or as a picture. The glyph that the font's
    /// character map gives says little: some fonts build their letters from blank
    /// ones, and others lose a letter only beside certain others. With `thorough`,
    /// also what [`unseen`](Self::unseen) finds is missing.
    fn shape(
        &self,
        font: &FontRef,
        run: &str,
        direction: Direction,
        thorough: bool,
    ) -> Option<Shaped> {
        let mut glyphs = self.glyphs(font, run, direction)?;
        let mut missing = Vec::new();
        let mut ignored = Vec::new();
        for (cluster, inside) in clusters(run, &glyphs) {
            let text = &run[cluster.clone()];
            if text.chars().all(needs_no_glyph) {
                ignored.push(cluster.start);
            } else if inside.iter().any(|g| g.ink.is_none()) {
                missing.push(cluster);
            } else if thorough {
                missing.extend(self.unseen(font, run, direction, cluster, &inside));
            }
        }
        glyphs.retain(|g| ignored.binary_search(&g.cluster).is_err());
        Some(Shaped { glyphs, missing })
    }

    fn glyphs(&self, font: &FontRef, run: &str, direction: Direction) -> Option<Vec<Glyph>> {
        let mut buffer = Buffer::new();
        buffer.push_str(run);
        // An accent that isn't joined with its letter is told apart from it.
        buffer.set_cluster_level(ClusterLevel::MonotoneCharacters);
        buffer.set_direction(match direction {
            Direction::LeftToRight => harfrust::Direction::LeftToRight,
            Direction::RightToLeft => harfrust::Direction::RightToLeft,
        });
        // Under a sign without its letter, a shaper would put one that nobody typed.
        buffer.set_flags(BufferFlags::DO_NOT_INSERT_DOTTED_CIRCLE);
        // The script, from the first letter that belongs to one.
        buffer.guess_segment_properties();
        let plan = self.plan(&buffer);
        let shaper = ShaperFont::new(&self.shaped);
        harfrust::shape(&shaper, &mut buffer, ShapeOptions::new().plan(Some(&plan))).ok()?;

        let mut known = self.ink.lock().unwrap_or_else(PoisonError::into_inner);
        let mut outlines = None;
        let glyphs = buffer.glyph_infos().iter().zip(buffer.glyph_positions());
        let glyphs = glyphs.map(|(glyph, at)| Glyph {
            id: glyph.glyph_id,
            cluster: glyph.cluster as usize,
            advance: at.x_advance,
            offset: (at.x_offset, at.y_offset),
            rise: at.y_advance,
            ink: *known
                .entry(glyph.glyph_id)
                .or_insert_with(|| match glyph.glyph_id.into() {
                    GlyphId::NOTDEF => None,
                    id => outlines
                        .get_or_insert_with(|| Outlines::new(font))
                        .bounds(id),
                }),
        });
        Some(glyphs.collect())
    }

    /// Whether a character on its own has a visible glyph.
    fn shows_alone(&self, font: &FontRef, c: char, direction: Direction) -> bool {
        let alone = || self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shows) = alone().get(&c) {
            return *shows;
        }
        let glyphs = self.glyphs(font, c.encode_utf8(&mut [0; 4]), direction);
        let shows = glyphs.is_some_and(|glyphs| glyphs.iter().any(Glyph::is_seen));
        alone().insert(c, shows);
        shows
    }

    /// The font's rules for the buffer's script and direction. To collect them takes
    /// longer than to shape a word.
    fn plan(&self, buffer: &Buffer) -> Arc<ShapePlan> {
        let mut plans = self.plans.lock().unwrap_or_else(PoisonError::into_inner);
        let (direction, script) = (buffer.direction(), buffer.script());
        let known = plans
            .iter()
            .find(|p| p.direction() == direction && p.script() == script);
        if let Some(plan) = known {
            return plan.clone();
        }
        let plan = ShapePlan::new(&self.shaped, direction, script, None, &[]);
        let plan = Arc::new(plan);
        plans.push(plan.clone());
        plan
    }

    /// What of a cluster would vanish from what someone signs. `inside` are the glyphs of
    /// the cluster.
    ///
    /// A blank glyph alone is no loss. Fonts draw a vowel sign and the dot after it, or
    /// "->" for programmers, as one glyph and leave a blank one in the place of the
    /// other character. But this is a loss:
    /// - a character that is blank on its own too, so that no rule of the font has moved
    ///   it into another glyph. Signs are left out, since some only join letters or
    ///   always become a part of one, and have a blank glyph for that;
    /// - several characters with only blank glyphs;
    /// - a character that leaves no trace ([`lost`](Self::lost)).
    fn unseen(
        &self,
        font: &FontRef,
        run: &str,
        direction: Direction,
        cluster: Range<usize>,
        inside: &[&Glyph],
    ) -> Vec<Range<usize>> {
        let text = &run[cluster.clone()];
        let visible = text.char_indices().filter(|(_, c)| !is_blank(*c));
        let blank: Vec<Range<usize>> = visible
            .clone()
            .filter(|(_, c)| !is_sign(*c) && !self.shows_alone(font, *c, direction))
            .map(|(at, c)| cluster.start + at..cluster.start + at + c.len_utf8())
            .collect();
        if !blank.is_empty() {
            return blank;
        }
        match (visible.count(), inside.iter().any(|g| g.is_seen())) {
            (0, _) | (1, true) => Vec::new(),
            (1, false) | (_, true) => {
                self.lost(font, run, direction, &cluster, seen(inside.iter().copied()))
            }
            (_, false) => vec![cluster],
        }
    }

    /// The characters of a cluster that leave no trace: without them, the run has the
    /// same visible glyphs. That is so if the font has an empty glyph for a letter that
    /// shaping puts together with an accent, or rules that delete a letter. `whole` are
    /// the visible glyphs of the cluster.
    ///
    /// Those of the cluster alone don't tell: of two equal letters, the second takes the
    /// place of the first. The places of the glyphs aren't compared, since a blank letter
    /// still moves the others; their number is, so a repeated letter counts. Letters
    /// beside a missing one must keep their form, so a joiner takes its place too.
    ///
    /// A loss goes unnoticed if a letter's absence changes the form of the others in
    /// another way.
    fn lost(
        &self,
        font: &FontRef,
        run: &str,
        direction: Direction,
        cluster: &Range<usize>,
        whole: Vec<u32>,
    ) -> Vec<Range<usize>> {
        // A few letters around the cluster do, if they give the same glyphs.
        let mut around = (0..0, Vec::new());
        for letters in AROUND {
            let before = run[..cluster.start].char_indices().rev().take(letters);
            let start = before.last().map_or(cluster.start, |(at, _)| at);
            let after = run[cluster.end..].char_indices().nth(letters);
            let part = start..after.map_or(run.len(), |(at, _)| cluster.end + at);
            let Some(glyphs) = self.glyphs(font, &run[part.clone()], direction) else {
                return vec![cluster.clone()];
            };
            let inside = cluster.start - part.start..cluster.end - part.start;
            let same = seen_in(&glyphs, &inside) == whole;
            around = (part, glyphs);
            if same {
                break;
            }
        }
        let (part, glyphs) = around;
        let (before, after) = (&run[part.start..cluster.start], &run[cluster.end..part.end]);
        let all = seen(&glyphs);

        let text = &run[cluster.clone()];
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let visible: Vec<usize> = (0..chars.len())
            .filter(|i| !is_blank(chars[*i].1))
            .collect();
        for without in some_of(&visible) {
            let first = chars[without[0]].1;
            for joiner in ["", joiner(first)] {
                let mut rest = String::with_capacity(part.len() + joiner.len());
                rest.push_str(before);
                for (i, (_, c)) in chars.iter().enumerate() {
                    if i == without[0] {
                        rest.push_str(joiner);
                    } else if !without.contains(&i) {
                        rest.push(*c);
                    }
                }
                rest.push_str(after);
                let Some(glyphs) = self.glyphs(font, &rest, direction) else {
                    continue;
                };
                if seen(&glyphs) == all {
                    let lost = without.iter().map(|i| {
                        let (at, c) = chars[*i];
                        let at = cluster.start + at;
                        at..at + c.len_utf8()
                    });
                    return lost.collect();
                }
            }
        }
        Vec::new()
    }
}

/// How many letters on each side of a cluster are shaped with it to find lost ones:
/// more only if fewer give other glyphs.
const AROUND: [usize; 3] = [8, 32, 128];

/// The clusters of a run in the order of the text. A cluster is the text of one glyph
/// or of several together. It ends where the next one starts.
fn clusters<'a>(run: &str, glyphs: &'a [Glyph]) -> Vec<(Range<usize>, Vec<&'a Glyph>)> {
    let mut in_text: Vec<&Glyph> = glyphs.iter().collect();
    in_text.sort_by_key(|g| g.cluster);
    let mut clusters: Vec<(Range<usize>, Vec<&Glyph>)> = Vec::new();
    let first = in_text.first().map_or(run.len(), |g| g.cluster);
    if first > 0 {
        clusters.push((0..first, Vec::new()));
    }
    let mut parts = in_text.chunk_by(|a, b| a.cluster == b.cluster).peekable();
    while let Some(part) = parts.next() {
        let end = parts.peek().map_or(run.len(), |next| next[0].cluster);
        clusters.push((part[0].cluster..end, part.to_vec()));
    }
    clusters
}

/// The visible ones of these glyphs, in order.
fn seen<'a>(glyphs: impl IntoIterator<Item = &'a Glyph>) -> Vec<u32> {
    let mut seen: Vec<u32> = glyphs
        .into_iter()
        .filter(|g| g.is_seen())
        .map(|g| g.id)
        .collect();
    seen.sort_unstable();
    seen
}

/// The visible glyphs of a part of the text.
fn seen_in(glyphs: &[Glyph], part: &Range<usize>) -> Vec<u32> {
    seen(glyphs.iter().filter(|g| part.contains(&g.cluster)))
}

/// Characters that may be lost together: each, then several, but not all if there are
/// several. Of many, only the first ones up to each, since a letter comes before its
/// accents.
fn some_of(visible: &[usize]) -> Vec<Vec<usize>> {
    if let [one] = visible {
        return vec![vec![*one]];
    }
    let several = 1..visible.len();
    let mut some: Vec<Vec<usize>> = if visible.len() <= 4 {
        let sets = 1..(1_u32 << visible.len()) - 1;
        let of = |set: u32| {
            visible
                .iter()
                .enumerate()
                .filter(move |(i, _)| set >> i & 1 == 1)
        };
        sets.map(|set| of(set).map(|(_, at)| *at).collect())
            .collect()
    } else {
        let each = visible.iter().map(|at| vec![*at]);
        each.chain(several.map(|n| visible[..n].to_vec())).collect()
    };
    some.sort_by_key(Vec::len);
    some
}

/// What keeps the form of the letters on both sides of `c` when it is left out.
fn joiner(c: char) -> &'static str {
    match CodePointMapData::<JoiningType>::new().get(c) {
        JoiningType::DualJoining | JoiningType::JoinCausing => "\u{200d}",
        JoiningType::RightJoining => "\u{200d}\u{200c}",
        JoiningType::LeftJoining => "\u{200c}\u{200d}",
        _ => "\u{200c}",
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
    ink: Ink,
}

type Ink = Option<Option<[f64; 4]>>;

impl Glyph {
    /// Whether it shows something of the text.
    fn is_seen(&self) -> bool {
        self.ink != Some(None)
    }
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
    italics: [[FontId; 2]; 2],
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
        let italics = ITALICS.map(|pair| {
            pair.map(|bytes| File::new(Arc::new(bytes)).expect("the bundled fonts are sound"))
        });
        let mut fonts = Fonts {
            italics: italics.each_ref().map(|pair| {
                pair.each_ref().map(|file| FontId {
                    sha256: file.sha256,
                    index: 0,
                })
            }),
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
        // Keep template faces out of the fallback chain for existing tabs.
        for face in italics.into_iter().flatten() {
            fonts.add(face);
        }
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

    /// Choose the template face, keeping upright fallbacks for missing scripts.
    pub fn styled(&self, name: &str, bold: bool, italic: bool) -> Vec<FontId> {
        let name = if name.eq_ignore_ascii_case("serif") {
            "TimesNewRoman"
        } else {
            name
        };
        let mut chain = self.chain(name, bold);
        if italic && let Some(pair) = self.italics.get(Class::of(name) as usize) {
            chain[0] = pair[usize::from(bold)];
        }
        chain
    }

    /// A visible character with the largest horizontal advance for a trial.
    pub fn widest(&self, id: &FontId) -> Option<char> {
        let (_, font) = self.face(id)?;
        let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
        let mut best = 0.;
        let mut result = None;
        for (cp, glyph) in font.charmap().mappings() {
            let Some(c) = char::from_u32(cp) else {
                continue;
            };
            if c.is_control() || is_blank(c) || needs_no_glyph(c) || glyph == GlyphId::NOTDEF {
                continue;
            }
            if let Some(w) = metrics.advance_width(glyph)
                && w > best
                && self
                    .measure(id, 12., &c.to_string(), Direction::LeftToRight)
                    .is_some()
            {
                result = Some(c);
                best = w;
            }
        }
        result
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
        let shaped = face.shape(&font, run, direction, true)?;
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
    /// `None` for a character without a glyph or with one that has no outline, for an
    /// unknown font, and if a number would not be finite. A character that is lost in
    /// another way is found by [`missing`](Metrics::missing) only.
    fn measure(&self, id: &FontId, size: f32, run: &str, direction: Direction) -> Option<Extent> {
        let (face, font) = self.face(id)?;
        let shaped = face.shape(&font, run, direction, false)?;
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
            .and_then(|(face, font)| face.shape(&font, run, direction, true));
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
