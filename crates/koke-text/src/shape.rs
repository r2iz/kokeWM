// SPDX-License-Identifier: GPL-3.0-or-later
//! Setting runs: a run of text shaped once in logical px on one line (with the fallback and
//! the ellipsis) into a bounded cache, and rasterized from there at any scale (the first of
//! the two caches of ADR-031 decision 19; the CPU rasters are the [`RasterCache`]'s).
//!
//! [`RasterCache`]: crate::RasterCache

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use cosmic_text::{
    Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Hinting, Metrics, Shaping,
    Weight, Wrap, fontdb,
};
use sha2::{Digest, Sha256};

use crate::fonts::{FontEpoch, FontLibrary};
use crate::glyphs::GlyphImages;
use crate::raster::{self, RasterError, RasterPaint, RasterSpec, TextRaster};
use crate::shadow::{self, ShadowWork};
use crate::style::{FontFamily, Overflow, TextStyle};
use crate::worker::{Bound, Usage};

/// What a shape is of: the text's SHA-256, the style, the room (rounded up to 1/64 logical
/// px, so that a room of the run's natural width does not ellipsize it; `u32::MAX` for none) and the font epoch (ADR-031 decision 19). The direction is the text's own
/// (bidi), so the text's digest covers it; the alignment is the layout's (a run's box is
/// its line).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShapeKey {
    text: [u8; 32],
    epoch: FontEpoch,
    style: TextStyle,
    room_64: u32,
}

impl ShapeKey {
    /// The key of `text` in `style` within `room` logical px (infinite: no room limit;
    /// negative or not a number: none) under the fonts of `epoch`.
    pub fn new(text: &str, style: &TextStyle, room: f32, epoch: FontEpoch) -> Self {
        Self {
            text: Sha256::digest(text.as_bytes()).into(),
            epoch,
            style: style.clone(),
            room_64: room_64(room),
        }
    }

    /// The font epoch it is of.
    pub fn epoch(&self) -> FontEpoch {
        self.epoch
    }

    /// The same key without a room limit (the run's natural width): the shape of every room
    /// the run fits in.
    pub fn unbounded(&self) -> Self {
        Self {
            room_64: u32::MAX,
            ..self.clone()
        }
    }
}

fn room_64(room: f32) -> u32 {
    if room.is_nan() || room <= 0.0 {
        0
    } else if room.is_infinite() || room * 64.0 >= u32::MAX as f32 {
        u32::MAX
    } else {
        (room * 64.0).ceil() as u32
    }
}

fn room_of(room_64: u32) -> Option<f32> {
    (room_64 != u32::MAX).then(|| room_64 as f32 / 64.0)
}

/// A shape in a [`Typesetter`]'s cache (and so its rasters' [`RasterKey`]s). Unique for
/// the typesetter's life, across font epochs.
///
/// [`RasterKey`]: crate::RasterKey
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShapeId(u64);

#[cfg(test)]
impl ShapeId {
    /// The id of number `n`, for tests that make metrics of no typesetter.
    pub(crate) fn for_tests(n: u64) -> Self {
        Self(n)
    }
}

/// A shaped run's box and line, in logical px.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeMetrics {
    /// The shape.
    pub id: ShapeId,
    /// The box's width: the line's, within the room.
    pub width: f32,
    /// The line's width without a room limit (what a layout measures the run by).
    pub natural_width: f32,
    /// The line's height ([`TextStyle::line_height`]).
    pub height: f32,
    /// The baseline below the box's top: the primary family's, whichever faces set the run.
    pub baseline: f32,
    /// Whether the run ends with the ellipsis.
    pub ellipsized: bool,
    /// Whether a character it shows has no glyph in any font (a box is drawn in its place, or
    /// nothing without any font).
    pub missing_glyphs: bool,
}

/// The face that sets a part of a run (`kokectl debug ui`, the fallback's tests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceSpan {
    /// The part's bytes of the text.
    pub bytes: Range<usize>,
    /// The face's PostScript name.
    pub face: String,
}

/// The bounds of a [`Typesetter`]'s caches (m6-plan 4.11; values inferred).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypesetterLimits {
    /// Shapes: entries and their glyphs' bytes, the least recently used evicted.
    pub shapes: Bound,
    /// Font files read (a collection's faces are one file) and their mapped bytes: past it,
    /// the font system drops what it read before the next shape reads again. One shape may
    /// read every font the fallback has to look at, so the bound holds between shapes.
    pub fonts: Bound,
    /// Glyph images kept for rasterizing and their bytes, the least recently used evicted
    /// (an image past the bytes alone is used once and not kept).
    pub glyph_images: Bound,
}

impl Default for TypesetterLimits {
    fn default() -> Self {
        Self {
            shapes: Bound {
                count: 4096,
                bytes: 16 << 20,
            },
            fonts: Bound {
                count: 64,
                bytes: 128 << 20,
            },
            glyph_images: Bound {
                count: 4096,
                bytes: 8 << 20,
            },
        }
    }
}

struct Shaped {
    text: String,
    style: TextStyle,
    buffer: Buffer,
    metrics: ShapeMetrics,
    bytes: usize,
    used: u64,
}

/// Shapes runs with one font system into a bounded cache and rasterizes them per scale, on
/// the calling thread. Making one loads the fonts (slow: never on the main loop; the
/// [`TextWorker`](crate::TextWorker) owns one on its thread).
pub struct Typesetter {
    library: FontLibrary,
    fonts: FontSystem,
    glyphs: GlyphImages,
    epoch: FontEpoch,
    limits: TypesetterLimits,
    keys: HashMap<ShapeKey, ShapeId>,
    shapes: HashMap<ShapeId, Shaped>,
    shape_bytes: usize,
    next_id: u64,
    clock: u64,
    baselines: HashMap<(FontFamily, u32, u16), f32>,
    shadow_work: ShadowWork,
}

impl Typesetter {
    /// Loads `library`'s fonts (the first epoch).
    pub fn load(library: &FontLibrary, limits: TypesetterLimits) -> Self {
        Self {
            library: library.clone(),
            fonts: library.load(),
            glyphs: GlyphImages::new(limits.glyph_images),
            epoch: FontEpoch::NONE.next(),
            limits,
            keys: HashMap::new(),
            shapes: HashMap::new(),
            shape_bytes: 0,
            next_id: 0,
            clock: 0,
            baselines: HashMap::new(),
            shadow_work: ShadowWork::default(),
        }
    }

    /// Loads `library`'s fonts again (a new epoch): every shape of the old fonts goes.
    pub fn reload(&mut self, library: &FontLibrary) {
        self.library = library.clone();
        self.fonts = library.load();
        self.glyphs = GlyphImages::new(self.limits.glyph_images);
        self.epoch = self.epoch.next();
        self.keys.clear();
        self.shapes.clear();
        self.shape_bytes = 0;
        self.baselines.clear();
    }

    /// The epoch of the loaded fonts.
    pub fn epoch(&self) -> FontEpoch {
        self.epoch
    }

    /// The faces the loaded fonts have.
    pub fn faces(&self) -> usize {
        self.fonts.db().len()
    }

    /// Shapes `text` in `style` on one line within `room` logical px (infinite: no limit),
    /// or finds it in the cache. Line breaks in the text are set as spaces.
    pub fn shape(&mut self, text: &str, style: &TextStyle, room: f32) -> ShapeMetrics {
        let key = ShapeKey::new(text, style, room, self.epoch);
        self.clock += 1;
        if let Some(shaped) = self.keys.get(&key).and_then(|id| self.shapes.get_mut(id)) {
            shaped.used = self.clock;
            return shaped.metrics.clone();
        }
        self.keep_faces_bound();
        let text = text.replace(['\n', '\r'], " ");
        let room = room_of(key.room_64);
        let baseline = self.baseline(style);
        let (buffer, natural, line) = self.lay_out(&text, style, room);
        let ellipsized =
            style.overflow() == Overflow::Ellipsis && room.is_some_and(|room| natural > room);
        let width = match room {
            Some(room) if ellipsized => line.min(room),
            Some(room) => natural.min(room),
            None => natural,
        };
        let missing_glyphs = if self.fonts.db().is_empty() {
            !text.is_empty()
        } else {
            (buffer.layout_runs()).any(|run| run.glyphs.iter().any(|g| g.glyph_id == 0))
        };
        let id = ShapeId(self.next_id);
        self.next_id += 1;
        let metrics = ShapeMetrics {
            id,
            width,
            natural_width: natural,
            height: style.line_height(),
            baseline,
            ellipsized,
            missing_glyphs,
        };
        let glyphs: usize = buffer.layout_runs().map(|run| run.glyphs.len()).sum();
        let bytes = text.len() + glyphs * GLYPH_BYTES + SHAPE_BYTES;
        self.shapes.insert(
            id,
            Shaped {
                text,
                style: style.clone(),
                buffer,
                metrics: metrics.clone(),
                bytes,
                used: self.clock,
            },
        );
        self.keys.insert(key, id);
        self.shape_bytes += bytes;
        self.keep_shapes_bound(id);
        metrics
    }

    /// Rasterizes the shape `shape` by `spec` (`raster(run, scale)`): its glyphs, or a
    /// shadow's mask of them ([`RasterPaint`]). A run wider than one raster's bounds at the
    /// scale is set again within them (its overflow at the cut), its mask of that cut; a mask
    /// past the bounds is not made ([`RasterError::PastBounds`]). [`RasterError::NoShape`]
    /// when the shape is no longer in the cache (shape the run again).
    pub fn raster(&mut self, shape: ShapeId, spec: RasterSpec) -> Result<TextRaster, RasterError> {
        self.clock += 1;
        let shaped = self.shapes.get_mut(&shape).ok_or(RasterError::NoShape)?;
        shaped.used = self.clock;
        let size = raster::size(&shaped.metrics, spec);
        if let Some(room) = raster::room_within_bounds(&shaped.metrics, spec, size) {
            let (text, style) = (shaped.text.clone(), shaped.style.clone());
            let cut = self.shape(&text, &style, room);
            return self.raster(cut.id, spec);
        }
        let shaped = self.shapes.get(&shape).ok_or(RasterError::NoShape)?;
        let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
        match spec.paint {
            RasterPaint::Color(color) => Ok(raster::rasterize(
                fonts,
                glyphs,
                &shaped.buffer,
                &shaped.metrics,
                spec,
                color,
                size,
            )),
            RasterPaint::Shadow(shadow) => {
                let mask = shadow::mask(
                    &mut self.shadow_work,
                    shadow,
                    spec.scale,
                    size,
                    raster::baseline_px(&shaped.metrics, spec.scale),
                    |coverage| {
                        raster::draw_glyphs(
                            fonts,
                            glyphs,
                            &shaped.buffer,
                            &shaped.metrics,
                            spec,
                            [255; 4],
                            coverage,
                        );
                    },
                );
                self.shadow_work.settle();
                mask
            }
        }
    }

    /// The bytes the shadows' work area holds between masks (J-8466: at most
    /// 1 MiB; the masks' rasters are apart).
    pub fn shadow_work_bytes(&self) -> usize {
        self.shadow_work.bytes()
    }

    /// Lets go of all the shadows' work area holds (the worker, idle; the next mask takes
    /// what it needs again).
    pub(crate) fn let_go_of_shadow_work(&mut self) {
        self.shadow_work = ShadowWork::default();
    }

    /// The faces that set the shape `shape`'s parts, in the line's order.
    pub fn face_spans(&self, shape: ShapeId) -> Option<Vec<FaceSpan>> {
        let shaped = self.shapes.get(&shape)?;
        let mut spans: Vec<(Range<usize>, fontdb::ID)> = Vec::new();
        for glyph in shaped.buffer.layout_runs().flat_map(|run| run.glyphs) {
            match spans.last_mut() {
                Some((bytes, id)) if *id == glyph.font_id => {
                    bytes.start = bytes.start.min(glyph.start);
                    bytes.end = bytes.end.max(glyph.end);
                }
                _ => spans.push((glyph.start..glyph.end, glyph.font_id)),
            }
        }
        Some(
            spans
                .into_iter()
                .map(|(bytes, id)| FaceSpan {
                    bytes,
                    face: self
                        .fonts
                        .db()
                        .face(id)
                        .map_or_else(String::new, |f| f.post_script_name.clone()),
                })
                .collect(),
        )
    }

    /// The shapes' account and the font files' read (ADR-031 decision 18's shape and font
    /// accounts).
    pub fn usage(&self) -> (Usage, Usage) {
        let shapes = Usage {
            count: self.shapes.len(),
            bytes: self.shape_bytes,
        };
        (shapes, files_read(self.fonts.db()))
    }

    #[cfg(test)]
    fn glyph_usage(&self) -> Usage {
        self.glyphs.usage()
    }

    /// `text` laid out without a room limit, then within `room` when it ellipsizes there:
    /// the buffer, the natural width and the laid-out line's width.
    fn lay_out(&mut self, text: &str, style: &TextStyle, room: Option<f32>) -> (Buffer, f32, f32) {
        let height = style.line_height();
        if self.fonts.db().is_empty() {
            // No face at all (an empty `--font-dir`, a machine without fonts): cosmic-text's
            // shaping would panic on the worker's thread, so the run is set empty, without
            // glyphs or width (J-4814).
            return (
                Buffer::new_empty(Metrics::new(style.size(), height)),
                0.0,
                0.0,
            );
        }
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(style.size(), height));
        let family = match style.family() {
            FontFamily::SansSerif => Family::SansSerif,
            FontFamily::Serif => Family::Serif,
            FontFamily::Monospace => Family::Monospace,
            FontFamily::Named(name) => Family::Name(name.as_str()),
        };
        let attrs = Attrs::new().family(family).weight(Weight(style.weight()));
        let mut b = buffer.borrow_with(&mut self.fonts);
        b.set_wrap(Wrap::None);
        b.set_hinting(Hinting::Disabled);
        b.set_size(None, Some(height));
        b.set_text(text, &attrs, Shaping::Advanced, None);
        b.shape_until_scroll(true);
        let natural = b.layout_runs().map(|run| run.line_w).fold(0.0, f32::max);
        let mut line = natural;
        if let Some(room) = room
            && style.overflow() == Overflow::Ellipsis
            && natural > room
        {
            b.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
            b.set_size(Some(room), Some(height));
            b.shape_until_scroll(true);
            line = b.layout_runs().map(|run| run.line_w).fold(0.0, f32::max);
        }
        (buffer, natural, line)
    }

    /// The primary family's baseline for `style` ("Ag" alone, so that no fallback face
    /// moves it: the M4 text spike's finding 6).
    fn baseline(&mut self, style: &TextStyle) -> f32 {
        let key = (
            style.family().clone(),
            (style.size() * 64.0) as u32,
            style.weight(),
        );
        if let Some(&baseline) = self.baselines.get(&key) {
            return baseline;
        }
        let (buffer, _, _) = self.lay_out("Ag", style, None);
        let baseline = buffer
            .layout_runs()
            .next()
            .map_or(style.size(), |run| run.line_y);
        self.baselines.insert(key, baseline);
        baseline
    }

    /// Past the fonts' bound, the font system drops the files it read: their mappings are
    /// closed, and they are read again as shapes and rasters need them.
    fn keep_faces_bound(&mut self) {
        let bound = self.limits.fonts;
        let read = files_read(self.fonts.db());
        if read.count <= bound.count && read.bytes <= bound.bytes {
            return;
        }
        let fonts = std::mem::replace(&mut self.fonts, crate::fonts::empty_system());
        let (locale, mut db) = fonts.into_locale_and_db();
        let mapped: Vec<fontdb::ID> = db
            .faces()
            .filter(|face| matches!(face.source, fontdb::Source::SharedFile(..)))
            .map(|face| face.id)
            .collect();
        for id in mapped {
            db.make_face_data_unshared(id);
        }
        self.fonts = self.library.font_system(locale, db);
        self.glyphs.release_fonts();
    }

    /// Evicts the least recently used shapes past the bound, never `keep`.
    fn keep_shapes_bound(&mut self, keep: ShapeId) {
        let bound = self.limits.shapes;
        while self.shapes.len() > bound.count.max(1) || self.shape_bytes > bound.bytes {
            let Some(oldest) = self
                .shapes
                .iter()
                .filter(|(id, _)| **id != keep)
                .min_by_key(|(_, shaped)| shaped.used)
                .map(|(id, _)| *id)
            else {
                break;
            };
            if let Some(shaped) = self.shapes.remove(&oldest) {
                self.shape_bytes -= shaped.bytes;
            }
            self.keys.retain(|_, id| *id != oldest);
        }
    }
}

/// The font files `db` holds mapped (cosmic-text maps a file when it reads a face of it):
/// each file once, its mapping's bytes.
fn files_read(db: &fontdb::Database) -> Usage {
    let mut files = HashSet::new();
    let mut read = Usage::default();
    for face in db.faces() {
        if let fontdb::Source::SharedFile(path, data) = &face.source
            && files.insert(path)
        {
            read.count += 1;
            read.bytes += (**data).as_ref().len();
        }
    }
    read
}

/// A glyph's bytes in a shape (its shaped and laid-out records), and a shape's own: an
/// estimate for the account.
const GLYPH_BYTES: usize = 2 * std::mem::size_of::<cosmic_text::LayoutGlyph>();
const SHAPE_BYTES: usize = 512;

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use koke_geom::Scale120;

    use super::*;

    const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";

    fn fonts_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts")
    }

    fn typesetter(limits: TypesetterLimits) -> Typesetter {
        Typesetter::load(&FontLibrary::from_dirs([fonts_dir()], "ja-JP"), limits)
    }

    fn title() -> TextStyle {
        TextStyle::new(FontFamily::SansSerif, 20.0, 400, Overflow::Ellipsis)
    }

    fn spec(wire: u32) -> RasterSpec {
        RasterSpec {
            scale: Scale120::from_wire(wire).expect("a scale"),
            paint: crate::RasterPaint::Color([255; 4]),
            subpixel_x: 0,
        }
    }

    fn image_budget(bytes: usize) -> TypesetterLimits {
        TypesetterLimits {
            glyph_images: Bound { count: 4096, bytes },
            ..TypesetterLimits::default()
        }
    }

    fn font_bound(count: usize) -> TypesetterLimits {
        TypesetterLimits {
            fonts: Bound {
                count,
                bytes: usize::MAX,
            },
            ..TypesetterLimits::default()
        }
    }

    /// The font files the font system holds mapped, by name.
    fn mapped_files(t: &Typesetter) -> Vec<String> {
        let mut files: Vec<String> = t
            .fonts
            .db()
            .faces()
            .filter_map(|face| match &face.source {
                fontdb::Source::SharedFile(path, _) => path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        files.sort();
        files.dedup();
        files
    }

    /// A clipped run of large glyphs at a high scale (D2-01 of CP-M6-2): only the glyphs
    /// near the box become images, and the images kept stay within their bytes.
    #[test]
    fn only_glyphs_near_the_box_are_rasterized_within_the_images_bytes() {
        let mut t = typesetter(image_budget(1 << 20));
        let style = TextStyle::new(FontFamily::SansSerif, 256.0, 400, Overflow::Clip);
        let shape = t.shape(ALPHABET, &style, 8.0);
        assert_eq!(shape.width, 8.0);
        t.raster(shape.id, spec(480)).expect("cached");
        let near = t.shapes[&shape.id]
            .buffer
            .layout_runs()
            .flat_map(|run| run.glyphs)
            .filter(|g| g.x - g.font_size < shape.width && g.x + g.w + g.font_size > 0.0)
            .count();
        assert!(near < ALPHABET.len(), "{near}");
        let images = t.glyph_usage();
        assert!(images.bytes <= 1 << 20, "{images:?}");
        assert!(images.count <= near, "{images:?} of {near} near the box");
    }

    /// The same run with no bytes bound (D2-01): the glyphs far from the box are not
    /// rendered at all, so the LRU cannot hide them.
    #[test]
    fn glyphs_far_from_the_box_are_not_rendered() {
        let mut t = typesetter(image_budget(usize::MAX));
        let style = TextStyle::new(FontFamily::SansSerif, 256.0, 400, Overflow::Clip);
        let shape = t.shape(ALPHABET, &style, 8.0);
        t.raster(shape.id, spec(480)).expect("cached");
        let near = t.shapes[&shape.id]
            .buffer
            .layout_runs()
            .flat_map(|run| run.glyphs)
            .filter(|g| g.x - g.font_size < shape.width && g.x + g.w + g.font_size > 0.0)
            .count();
        assert!(near < ALPHABET.len(), "{near}");
        assert_eq!(t.glyph_usage().count, near);
    }

    /// Rasters of many sizes, again and again (D2-01): the images kept stay within their
    /// bytes.
    #[test]
    fn glyph_images_stay_within_their_bytes_across_sizes() {
        let mut t = typesetter(image_budget(1 << 20));
        for round in 0..2 {
            for size in (4..=256).step_by(28) {
                let style =
                    TextStyle::new(FontFamily::SansSerif, size as f32, 400, Overflow::Ellipsis);
                let shape = t.shape(ALPHABET, &style, f32::INFINITY);
                t.raster(shape.id, spec(240)).expect("cached");
                let images = t.glyph_usage();
                assert!(images.bytes <= 1 << 20, "{round}, {size}: {images:?}");
            }
        }
    }

    /// A character no font has makes the fallback read every face (D2-02): each read file
    /// is counted, and past the bound the next shape starts from the faces it reads.
    #[test]
    fn every_font_file_a_shape_reads_is_counted() {
        let mut t = typesetter(font_bound(2));
        t.shape("\u{E000}", &title(), f32::INFINITY);
        let (_, fonts) = t.usage();
        let files = std::fs::read_dir(fonts_dir())
            .expect("the test fonts")
            .map(|entry| entry.expect("an entry").path())
            .filter(|path| path.extension().is_some_and(|e| e == "ttf" || e == "otf"))
            .collect::<Vec<_>>();
        let bytes: u64 = files
            .iter()
            .map(|path| path.metadata().expect("a font").len())
            .sum();
        assert_eq!(fonts.count, files.len(), "{fonts:?}");
        assert_eq!(fonts.bytes as u64, bytes, "{fonts:?}");
        t.shape("k", &title(), f32::INFINITY);
        assert_eq!(t.usage().1.count, 1, "rebuilt before the shape");
    }

    /// Past the bound, the rebuilt font system keeps no file mapped from before (D2-03).
    #[test]
    fn a_rebuild_unmaps_the_files_read_before() {
        let mut t = typesetter(font_bound(1));
        t.shape("k", &title(), f32::INFINITY);
        t.shape("端", &title(), f32::INFINITY);
        assert!(mapped_files(&t).len() >= 2, "{:?}", mapped_files(&t));
        t.shape("kk", &title(), f32::INFINITY);
        assert_eq!(mapped_files(&t), ["NotoSans-Regular.subset.ttf"]);
        assert_eq!(t.usage().1.count, 1);
    }

    /// Characterization (M6 P0 (1), README 8.5): cosmic-text's stock chain gives the kanji
    /// Noto Sans CJK SC under `ja-JP`, which is why kokeWM's chain is a must.
    #[test]
    fn the_stock_chain_sets_the_kanji_in_cjk_sc_under_ja_jp() {
        let mut library = FontLibrary::from_dirs([fonts_dir()], "ja-JP");
        library.stock_chain = true;
        let mut t = Typesetter::load(&library, TypesetterLimits::default());
        let style = TextStyle::new(FontFamily::SansSerif, 20.0, 400, Overflow::Ellipsis);
        let shape = t.shape("k端末", &style, f32::INFINITY);
        let spans = t.face_spans(shape.id).expect("cached");
        let face = |at: usize| {
            spans
                .iter()
                .find(|s| s.bytes.contains(&at))
                .map(|s| s.face.clone())
        };
        assert_eq!(face(0).as_deref(), Some("NotoSans-Regular"));
        assert_eq!(face(1).as_deref(), Some("NotoSansCJKsc-Regular"));
        assert_eq!(face(4).as_deref(), Some("NotoSansCJKsc-Regular"));
    }
}
