// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m6-plan 6.1, U3): the tables of setting a run (the fallback's order over fonts of
//! different coverage, the weight, the families, the ellipsis's place, clipping, the line and
//! the baseline, the shape cache), the raster's bytes (golden: the CPU raster is a fixed
//! value), and the CPU raster cache. The bundled fonts only (tests/fonts/README.md).

mod common;

use koke_geom::Scale120;
use koke_text::{
    FaceSpan, Families, FontEpoch, FontFamily, MAX_RASTER_PIXELS, MAX_RASTER_SIDE, NoRoom,
    Overflow, RasterCache, RasterCacheLimits, RasterError, RasterKey, RasterPaint, RasterSpec,
    ShapeKey, TextRaster, TextStyle, Typesetter, TypesetterLimits, Usage,
};
use sha2::{Digest, Sha256};

use common::{library, title, typesetter};

const WHITE: [u8; 4] = [255, 255, 255, 255];

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a scale")
}

fn spec(wire: u32) -> RasterSpec {
    RasterSpec {
        scale: scale(wire),
        paint: RasterPaint::Color(WHITE),
        subpixel_x: 0,
    }
}

/// The face that sets the character at byte `at`.
fn face_at(spans: &[FaceSpan], at: usize) -> &str {
    spans
        .iter()
        .find(|s| s.bytes.contains(&at))
        .map(|s| s.face.as_str())
        .unwrap_or_else(|| panic!("no face sets byte {at}: {spans:?}"))
}

fn faces(t: &mut Typesetter, text: &str, style: &TextStyle) -> Vec<FaceSpan> {
    let shape = t.shape(text, style, f32::INFINITY);
    t.face_spans(shape.id).expect("the shape is cached")
}

/// The fallback's order over fonts of different coverage: the primary family (Latin only)
/// sets what it covers, even what the CJK fonts cover too; under `ja-JP` the kanji are Noto
/// Sans CJK JP's, not SC's (KokeFallback; M6 P0 (1)).
#[test]
fn the_primary_family_sets_latin_and_cjk_jp_the_kanji_under_ja_jp() {
    let mut t = typesetter();
    let text = "端末 — kokeWM 直";
    let spans = faces(&mut t, text, &title());
    let at = |c: &str| text.find(c).expect("in the text");
    for c in ["端", "末", "直"] {
        assert_eq!(face_at(&spans, at(c)), "NotoSansCJKjp-Regular", "{c}");
    }
    for c in ["—", "k", "W", "M"] {
        assert_eq!(face_at(&spans, at(c)), "NotoSans-Regular", "{c}");
    }
}

/// The weight picks the face of that weight where the family has one; the kanji fall back
/// to the CJK face there is.
#[test]
fn a_weight_picks_the_face_of_that_weight() {
    let mut t = typesetter();
    let bold = TextStyle::new(FontFamily::SansSerif, 20.0, 700, Overflow::Ellipsis);
    let text = "kokeWM 端末";
    let spans = faces(&mut t, text, &bold);
    assert_eq!(face_at(&spans, 0), "NotoSans-Bold");
    assert_eq!(
        face_at(&spans, text.find('端').unwrap()),
        "NotoSansCJKjp-Regular"
    );
}

/// A named family sets what it covers (Noto Sans CJK SC covers Latin too); a generic family
/// maps through the library's families.
#[test]
fn named_and_generic_families_map_through_the_library() {
    let mut t = typesetter();
    let sc = TextStyle::new(
        FontFamily::Named("Noto Sans CJK SC".into()),
        20.0,
        400,
        Overflow::Ellipsis,
    );
    let spans = faces(&mut t, "k端", &sc);
    assert_eq!(face_at(&spans, 0), "NotoSansCJKsc-Regular");
    assert_eq!(face_at(&spans, 1), "NotoSansCJKsc-Regular");

    let families = Families {
        monospace: Some("Noto Sans CJK JP".into()),
        ..Families::default()
    };
    let mut t = Typesetter::load(
        &library().with_families(families),
        TypesetterLimits::default(),
    );
    let mono = TextStyle::new(FontFamily::Monospace, 20.0, 400, Overflow::Ellipsis);
    let spans = faces(&mut t, "k", &mono);
    assert_eq!(face_at(&spans, 0), "NotoSansCJKjp-Regular");
}

/// A paragraph separator is set as a space, as a line break is: cosmic-text panics on a line
/// whose paragraphs run in both directions, and a window's title is its application's to
/// choose.
#[test]
fn a_paragraph_separator_does_not_stop_the_typesetter() {
    let mut t = typesetter();
    for separator in ['\u{2029}', '\u{85}', '\u{1C}', '\u{1D}', '\u{1E}'] {
        let shape = t.shape(&format!("a{separator}\u{5D0}b"), &title(), f32::INFINITY);
        let spaced = t.shape("a \u{5D0}b", &title(), f32::INFINITY);
        assert_eq!(shape.natural_width, spaced.natural_width, "{separator:?}");
    }
}

/// A character no bundled font covers does not stop the rest of the run.
#[test]
fn a_character_no_font_covers_leaves_the_rest_set() {
    let mut t = typesetter();
    let text = "k\u{0E01}W";
    let shape = t.shape(text, &title(), f32::INFINITY);
    let spans = t.face_spans(shape.id).expect("cached");
    assert_eq!(face_at(&spans, 0), "NotoSans-Regular");
    assert_eq!(face_at(&spans, text.find('W').unwrap()), "NotoSans-Regular");
    assert!(shape.width > 0.0);
}

/// The ellipsis's place: a run wider than its room keeps a prefix and ends with the
/// ellipsis inside the room; one that fits is whole.
#[test]
fn the_ellipsis_ends_a_run_wider_than_its_room() {
    let mut t = typesetter();
    let text = "README.md - kokeWM";
    let natural = t.shape(text, &title(), f32::INFINITY);
    assert!(!natural.ellipsized);
    assert_eq!(natural.width, natural.natural_width);
    for room in [30.0, 60.0, 100.0, natural.natural_width - 1.0] {
        let shape = t.shape(text, &title(), room);
        assert!(shape.ellipsized, "{room}");
        assert!(shape.width <= room, "{room}: {}", shape.width);
        assert_eq!(shape.natural_width, natural.natural_width, "{room}");
        let spans = t.face_spans(shape.id).expect("cached");
        let kept = spans
            .iter()
            .filter(|s| s.bytes.start < text.len())
            .map(|s| s.bytes.end)
            .max()
            .unwrap_or(0);
        assert!(kept < text.len(), "{room}: a prefix is kept: {spans:?}");
    }
    for room in [natural.natural_width, natural.natural_width + 50.0, 1000.0] {
        let shape = t.shape(text, &title(), room);
        assert!(!shape.ellipsized, "{room}");
        assert_eq!(shape.width, natural.natural_width, "{room}");
    }
}

/// Clip keeps the run's glyphs and cuts its box (and so its raster) at the room.
#[test]
fn clip_cuts_the_box_at_the_room() {
    let mut t = typesetter();
    let clip = TextStyle::new(FontFamily::SansSerif, 20.0, 400, Overflow::Clip);
    let shape = t.shape("README.md - kokeWM", &clip, 60.0);
    assert!(!shape.ellipsized);
    assert_eq!(shape.width, 60.0);
    assert!(shape.natural_width > 60.0);
    let raster = t.raster(shape.id, spec(120)).expect("cached");
    assert_eq!(raster.size_px().0, 60);
}

/// The line's height is the size's, and the baseline is the primary family's: a run of
/// kanji (other faces, other ascents) sits on the same baseline as a Latin one.
#[test]
fn the_line_and_the_baseline_follow_the_size_not_the_faces() {
    let mut t = typesetter();
    for size in [10.0, 20.0, 32.0] {
        let style = TextStyle::new(FontFamily::SansSerif, size, 400, Overflow::Ellipsis);
        let latin = t.shape("Ag", &style, f32::INFINITY);
        let kanji = t.shape("端末", &style, f32::INFINITY);
        assert_eq!(latin.height, size * 1.25);
        assert_eq!(kanji.height, latin.height);
        assert_eq!(kanji.baseline, latin.baseline, "{size}");
        assert!(latin.baseline > size * 0.5 && latin.baseline < latin.height);
    }
}

/// A shape key is the text's digest, the style, the room (rounded up to 1/64 px) and the
/// font epoch.
#[test]
fn shape_keys_match_on_their_fields_only() {
    let style = title();
    let key = |text: &str, style: &TextStyle, room: f32, epoch: FontEpoch| {
        ShapeKey::new(text, style, room, epoch)
    };
    let e = FontEpoch::NONE;
    let base = key("a", &style, 100.0, e);
    assert_eq!(base, key("a", &style, 100.0 - 1.0 / 256.0, e));
    assert_ne!(base, key("b", &style, 100.0, e));
    assert_ne!(base, key("a", &style, 101.0, e));
    assert_ne!(base, key("a", &style, f32::INFINITY, e));
    let bold = TextStyle::new(FontFamily::SansSerif, 20.0, 700, Overflow::Ellipsis);
    assert_ne!(base, key("a", &bold, 100.0, e));
    let clip = TextStyle::new(FontFamily::SansSerif, 20.0, 400, Overflow::Clip);
    assert_ne!(base, key("a", &clip, 100.0, e));
    let mut t = typesetter();
    assert_ne!(base, key("a", &style, 100.0, t.epoch()));
    t.reload(&library());
    assert!(t.epoch() > key("a", &style, 100.0, e).epoch());
}

/// The same key is one shape; another room is another.
#[test]
fn a_shape_is_cached_by_its_key() {
    let mut t = typesetter();
    let a = t.shape("kokeWM", &title(), 200.0);
    assert_eq!(t.shape("kokeWM", &title(), 200.0).id, a.id);
    assert_ne!(t.shape("kokeWM", &title(), 30.0).id, a.id);
    let before = t.epoch();
    t.reload(&library());
    assert!(t.epoch() > before);
    assert_ne!(
        t.shape("kokeWM", &title(), 200.0).id,
        a.id,
        "a new epoch reshapes"
    );
}

/// The shape cache keeps its count: the least recently used shape goes, and its raster
/// cannot be made any more (the caller asks again).
#[test]
fn the_shape_cache_keeps_its_bounds() {
    let limits = TypesetterLimits {
        shapes: koke_text::Bound {
            count: 2,
            bytes: usize::MAX,
        },
        ..TypesetterLimits::default()
    };
    let mut t = Typesetter::load(&library(), limits);
    let a = t.shape("a", &title(), 100.0).id;
    let b = t.shape("b", &title(), 100.0).id;
    let _ = t.shape("a", &title(), 100.0);
    let c = t.shape("c", &title(), 100.0).id;
    let (shapes, fonts) = t.usage();
    assert_eq!(shapes.count, 2);
    assert!(shapes.bytes > 0);
    assert!(fonts.count >= 1 && fonts.bytes > 0, "{fonts:?}");
    assert!(t.raster(a, spec(120)).is_ok());
    assert!(t.raster(c, spec(120)).is_ok());
    assert_eq!(
        t.raster(b, spec(120)),
        Err(RasterError::NoShape),
        "b was the least recently used"
    );
}

fn ink(raster: &TextRaster) -> usize {
    raster
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 0)
        .count()
}

/// A raster is as large as the run's box at the scale, premultiplied (no channel above
/// alpha), with ink.
#[test]
fn rasters_are_the_box_at_the_scale_and_premultiplied() {
    let mut t = typesetter();
    let shape = t.shape("端末 — ~/git/kokeWM", &title(), 560.0);
    for wire in [120, 150, 180, 240] {
        let r = t.raster(shape.id, spec(wire)).expect("cached");
        let s = f64::from(wire) / 120.0;
        let (w, h) = r.size_px();
        assert_eq!(w, (f64::from(shape.width) * s).ceil() as u32, "{wire}");
        assert_eq!(h, (f64::from(shape.height) * s).ceil() as u32, "{wire}");
        assert_eq!(r.bytes(), (w * h * 4) as usize);
        assert_eq!(r.pixels().len(), r.bytes());
        assert!(
            r.pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]),
            "premultiplied at {wire}"
        );
        assert!(ink(&r) > (w * h / 10) as usize, "ink at {wire}");
        assert_eq!(
            r.baseline_px(),
            (f64::from(shape.baseline) * s).round() as u32
        );
    }
}

fn digest(raster: &TextRaster) -> String {
    let (w, h) = raster.size_px();
    let mut hash = Sha256::new();
    hash.update(w.to_le_bytes());
    hash.update(h.to_le_bytes());
    hash.update(raster.pixels());
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The raster's bytes are a fixed value of the bundled fonts (m6-plan 6.2): white at 1.0
/// and 1.5, a straight half-transparent blue at 1.25 with a quarter-pixel offset.
#[test]
fn raster_bytes_are_golden() {
    let mut t = typesetter();
    let shape = t.shape("端末 — kokeWM", &title(), 560.0);
    let blue = RasterSpec {
        scale: scale(150),
        paint: RasterPaint::Color([0x33, 0x66, 0xCC, 0x80]),
        subpixel_x: 1,
    };
    let got: Vec<String> = [spec(120), spec(180), blue]
        .into_iter()
        .map(|s| digest(&t.raster(shape.id, s).expect("cached")))
        .collect();
    assert_eq!(got, GOLDEN, "the raster bytes changed");
}

const GOLDEN: [&str; 3] = [
    "29c47c37553ede7c86f49c403ceb08b46dce8da548d60d8f9f1d205e38a98fa2",
    "089847a5aa8e2b6dd3bc14ea6cf962d611dac29a5e0b56af056560dc9bd726ef",
    "91fc3b2ee90480cfaf7aa637de8a4a7713d77ba4296a4dfa74a91835f21b8431",
];

/// A straight color goes in, premultiplied comes out: inside a stem the pixel is the color
/// at its alpha, never above it.
#[test]
fn a_straight_color_comes_out_premultiplied() {
    let mut t = typesetter();
    let shape = t.shape("lll", &title(), 100.0);
    let red = RasterSpec {
        paint: RasterPaint::Color([255, 0, 0, 128]),
        ..spec(240)
    };
    let r = t.raster(shape.id, red).expect("cached");
    let px: Vec<&[u8; 4]> = r.pixels().as_chunks::<4>().0.iter().collect();
    assert!(
        px.iter()
            .all(|p| p[1] == 0 && p[2] == 0 && p[0] <= 128 && p[3] <= 128)
    );
    assert!(px.iter().all(|p| p[0] == p[3]), "red at its own alpha");
    assert!(
        px.iter().any(|p| p[3] == 128),
        "a stem is fully covered at 2.0"
    );
}

/// A quarter-pixel offset moves the ink right and widens the raster by one pixel.
#[test]
fn a_subpixel_offset_moves_the_ink() {
    let mut t = typesetter();
    let shape = t.shape("l", &title(), 100.0);
    let left = |r: &TextRaster| {
        let (w, h) = r.size_px();
        (0..w)
            .find(|&x| (0..h).any(|y| r.pixels()[((y * w + x) * 4 + 3) as usize] > 0))
            .expect("ink")
    };
    let none = t.raster(shape.id, spec(120)).expect("cached");
    let three = t
        .raster(
            shape.id,
            RasterSpec {
                subpixel_x: 3,
                ..spec(120)
            },
        )
        .expect("cached");
    assert_eq!(three.size_px().0, none.size_px().0 + 1);
    assert!(left(&three) >= left(&none));
    assert_ne!(three.pixels(), none.pixels());
}

/// At 256 logical px on a scale-16 output the run is cut to one raster's bounds instead of
/// breaking (m6-plan 4.11).
#[test]
fn a_huge_run_is_cut_to_the_raster_bounds() {
    let mut t = typesetter();
    let big = TextStyle::new(FontFamily::SansSerif, 256.0, 400, Overflow::Ellipsis);
    let shape = t.shape(&"kokeWM ".repeat(8), &big, 10_000.0);
    let r = t
        .raster(shape.id, spec(Scale120::MAX_WIRE))
        .expect("cached");
    let (w, h) = r.size_px();
    assert!(w <= MAX_RASTER_SIDE && h <= MAX_RASTER_SIDE, "{w}x{h}");
    assert!(
        u64::from(w) * u64::from(h) <= u64::from(MAX_RASTER_PIXELS),
        "{w}x{h}"
    );
    assert!(ink(&r) > 0);
}

/// Row bands cover the raster in order, each within the bytes (at least one row).
#[test]
fn row_bands_cover_the_raster_within_the_bytes() {
    let mut t = typesetter();
    let shape = t.shape("kokeWM", &title(), 200.0);
    let shadow = RasterSpec {
        paint: RasterPaint::Shadow(koke_text::ShadowSpec::new(4.0, 1.0)),
        ..spec(240)
    };
    for (spec, pixel) in [(spec(240), 4), (shadow, 1)] {
        let r = t.raster(shape.id, spec).expect("cached");
        let (w, h) = r.size_px();
        let row = w as usize * pixel;
        assert_eq!(r.row_bytes(), row);
        for max in [1, row, row * 3 + 1, r.bytes(), usize::MAX] {
            let bands: Vec<_> = r.row_bands(max).collect();
            let mut y = 0;
            let mut joined = Vec::new();
            for band in &bands {
                assert_eq!(band.y, y);
                assert!(band.rows >= 1);
                assert!(band.pixels.len() <= max.max(row));
                assert_eq!(band.pixels.len(), band.rows as usize * row);
                joined.extend_from_slice(band.pixels);
                y += band.rows;
            }
            assert_eq!(y, h, "{max}");
            assert_eq!(joined, r.pixels(), "{max}");
        }
    }
}

fn raster_of(t: &mut Typesetter, color: [u8; 4]) -> (RasterKey, TextRaster) {
    let shape = t.shape("kokeWM", &title(), 200.0);
    let key = RasterKey {
        shape: shape.id,
        spec: RasterSpec {
            paint: RasterPaint::Color(color),
            ..spec(120)
        },
    };
    (key, t.raster(shape.id, key.spec).expect("cached"))
}

/// The CPU raster cache: shared by reference, the unreferenced in an LRU that keeps its
/// bytes (least recently released first), the referenced never evicted, and no room for new
/// requests once the referenced pass their bound.
#[test]
fn the_raster_cache_shares_by_reference_and_keeps_its_bounds() {
    let mut t = typesetter();
    let (ka, a) = raster_of(&mut t, [255, 0, 0, 255]);
    let (kb, b) = raster_of(&mut t, [0, 255, 0, 255]);
    let (kc, c) = raster_of(&mut t, [0, 0, 255, 255]);
    let size = a.bytes();
    assert!(b.bytes() == size && c.bytes() == size);
    let mut cache = RasterCache::new(RasterCacheLimits {
        lru_bytes: 2 * size,
        in_use_bytes: 3 * size,
    });
    let shared = cache.insert(ka, a);
    assert_eq!(cache.acquire(&ka).as_deref(), Some(&*shared));
    cache.insert(kb, b);
    cache.insert(kc, c);
    assert!(cache.acquire(&kc).is_some());
    assert_eq!(
        cache.usage().in_use,
        Usage {
            count: 3,
            bytes: 3 * size
        }
    );
    cache.release(&kc);
    assert!(!cache.has_room(), "the referenced reached their bound");
    cache.release(&ka);
    assert_eq!(cache.usage().in_use.count, 3, "a is still referenced once");
    cache.release(&ka);
    cache.release(&kb);
    assert!(cache.has_room());
    assert_eq!(cache.usage().lru.count, 2);
    cache.release(&kc);
    // a, b, c released in that order: c does not fit beside a and b, so a goes first.
    assert_eq!(cache.usage().lru.count, 2);
    assert_eq!(cache.usage().lru.bytes, 2 * size);
    assert!(cache.acquire(&ka).is_none(), "a was evicted");
    assert!(cache.acquire(&kc).is_some());
    assert_eq!(cache.usage().in_use.count, 1);
}

/// CP-M6-3 G3-5: the referenced rasters keep their bound where a raster comes in, not only
/// where a request goes: a new raster and one taken back from the LRU come in only if they
/// fit (or nothing else is referenced: no text waits forever); sharing one already
/// referenced adds nothing and always passes; a raster refused is handed back.
#[test]
fn the_raster_cache_takes_references_within_its_bound() {
    let mut t = typesetter();
    let (ka, a) = raster_of(&mut t, [255, 0, 0, 255]);
    let (kb, b) = raster_of(&mut t, [0, 255, 0, 255]);
    let (kc, c) = raster_of(&mut t, [0, 0, 255, 255]);
    let size = a.bytes();
    let used = |count, bytes| Usage { count, bytes };
    let mut cache = RasterCache::new(RasterCacheLimits {
        lru_bytes: 4 * size,
        in_use_bytes: 2 * size,
    });
    assert!(cache.try_insert(ka, a.clone()).is_ok(), "1 of 2");
    assert!(
        cache.try_insert(kb, b.clone()).is_ok(),
        "2 of 2: at the bound"
    );
    let Err(refused) = cache.try_insert(kc, c.clone()) else {
        panic!("past the bound");
    };
    assert_eq!(refused, c, "handed back");
    assert_eq!(cache.usage().in_use, used(2, 2 * size));
    assert!(
        cache.try_insert(ka, a.clone()).is_ok(),
        "shared at the bound"
    );
    assert!(matches!(cache.try_acquire(&ka), Ok(Some(_))), "shared");
    assert_eq!(
        cache.usage().in_use,
        used(2, 2 * size),
        "sharing adds nothing"
    );
    assert_eq!(
        cache.try_acquire(&kc).map(|r| r.is_some()),
        Ok(false),
        "absent"
    );
    for _ in 0..3 {
        cache.release(&ka);
    }
    assert_eq!(cache.usage().lru, used(1, size));
    assert!(cache.try_insert(kc, c.clone()).is_ok(), "a's room");
    assert_eq!(
        cache.try_acquire(&ka).map(|r| r.is_some()),
        Err(NoRoom { bytes: size }),
        "taking a back from the LRU is past the bound"
    );
    assert_eq!(cache.usage().lru, used(1, size), "a stays in the LRU");
    cache.release(&kc);
    assert!(matches!(cache.try_acquire(&ka), Ok(Some(_))), "room again");
    assert_eq!(cache.usage().in_use, used(2, 2 * size));

    let mut tiny = RasterCache::new(RasterCacheLimits {
        lru_bytes: 4 * size,
        in_use_bytes: 1,
    });
    assert!(tiny.try_insert(ka, a).is_ok(), "alone past the bound");
    assert!(tiny.try_insert(kb, b).is_err(), "not beside another");
    tiny.release(&ka);
    assert!(matches!(tiny.try_acquire(&ka), Ok(Some(_))), "alone again");
}

/// m8-plan 3.1 (census `ui.text.shadow_raster_bytes`): the cache counts the text shadows'
/// masks it holds, referenced or not, apart from the glyphs' rasters, until the LRU lets one
/// go.
#[test]
fn the_raster_cache_counts_the_shadows_masks_apart() {
    let mut t = typesetter();
    let shape = t.shape("kokeWM", &title(), 200.0);
    let (kg, glyphs) = raster_of(&mut t, WHITE);
    let shadow = RasterKey {
        shape: shape.id,
        spec: RasterSpec {
            paint: RasterPaint::Shadow(koke_text::ShadowSpec::new(4.0, 1.0)),
            ..spec(120)
        },
    };
    let mask = t.raster(shape.id, shadow.spec).expect("a mask");
    let (glyph_bytes, mask_bytes) = (glyphs.bytes(), mask.bytes());
    let mut cache = RasterCache::new(RasterCacheLimits {
        lru_bytes: glyph_bytes.max(mask_bytes),
        in_use_bytes: 64 << 20,
    });
    cache.insert(kg, glyphs);
    assert_eq!(cache.usage().shadows, Usage::default());
    cache.insert(shadow, mask);
    let held = Usage {
        count: 1,
        bytes: mask_bytes,
    };
    assert_eq!(cache.usage().shadows, held);
    cache.release(&shadow);
    assert_eq!(cache.usage().shadows, held, "in the LRU, still held");
    cache.release(&kg);
    assert_eq!(cache.usage().shadows, Usage::default(), "the LRU let it go");
    assert_eq!(
        cache.usage().lru,
        Usage {
            count: 1,
            bytes: glyph_bytes
        }
    );
}

/// A run with a character no font has says so: whoever must not show a box in its place (a
/// consent dialog) can tell.
#[test]
fn a_shape_tells_the_characters_no_font_has() {
    let mut t = typesetter();
    let mut missing = |text: &str| t.shape(text, &title(), f32::INFINITY).missing_glyphs;
    assert!(!missing("kokeWM 端末…"));
    assert!(!missing(""));
    assert!(missing("kokeWM \u{E000}"));
    assert!(missing("許可"), "not in the bundled subset");
}

/// Without any font every character is missing (an empty run has none).
#[test]
fn without_fonts_every_character_is_missing() {
    let none = koke_text::FontLibrary::from_dirs([], "en_US.UTF-8");
    let mut t = Typesetter::load(&none, TypesetterLimits::default());
    assert!(t.shape("a", &title(), f32::INFINITY).missing_glyphs);
    assert!(!t.shape("", &title(), f32::INFINITY).missing_glyphs);
}
