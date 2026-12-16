// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the pixel sizes, the cache's sizes in use and fallbacks, and the reading of xcursor
//! files.

use koke_geom::{Point, Scale120, Size};
use koke_resource::census::Census;
use smithay::input::pointer::CursorIcon;

use super::arrow::arrow_cursor;
use super::cache::CURSOR_IMAGES;
use super::theme::from_file;
use super::{CursorCache, CursorImage, XcursorTheme, pixel_size};
use crate::testkit::fake_cursor::{FakeCursorLoads, FakeCursorTheme};

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a valid scale")
}

/// A cache of a fake theme with `names`, the loads asked of the theme, and the census.
fn fake_cache(names: &[&str]) -> (CursorCache, FakeCursorLoads, Census) {
    let theme = FakeCursorTheme::with(names);
    let loads = theme.loads();
    let census = Census::default();
    (CursorCache::new(Box::new(theme), &census), loads, census)
}

fn loaded(loads: &FakeCursorLoads) -> Vec<(String, u32)> {
    loads.borrow_mut().drain(..).collect()
}

fn load(name: &str, px: u32) -> (String, u32) {
    (name.to_owned(), px)
}

/// A size-24 cursor is 24 × scale pixels, rounded half away from zero.
#[test]
fn a_cursor_is_its_size_times_the_scale_in_pixels() {
    for (size, wire, px) in [
        (24, 120, 24),
        (24, 150, 30),
        (24, 180, 36),
        (24, 210, 42),
        (24, 240, 48),
        (25, 180, 38),
        (32, 140, 37),
        (8, 120, 8),
        (256, 360, 768),
    ] {
        assert_eq!(pixel_size(size, scale(wire)), px, "{size} at {wire}/120");
    }
}

/// Plan A6 (L0): whatever the churn of scales, the cache keeps the images of the sizes in
/// use only, and the census counts them.
#[test]
fn churn_keeps_only_the_sizes_in_use() {
    let (mut cache, _loads, census) = fake_cache(&["default", "text"]);
    let wires = [120, 180, 240, 150, 180, 120, 300, 125];
    for round in 0..50 {
        let wire = wires[round % wires.len()];
        let px = pixel_size(24, scale(wire));
        cache.retain_sizes(&[px]);
        cache.get(CursorIcon::Default, px);
        cache.get(CursorIcon::Text, px);
        assert_eq!(
            cache.kept(),
            [("default", px), ("text", px)],
            "round {round}, scale {wire}/120"
        );
        let snapshot = census.snapshot();
        assert_eq!(snapshot.count(CURSOR_IMAGES), 2);
        assert_eq!(
            snapshot.bytes(CURSOR_IMAGES),
            2 * 4 * u64::from(px) * u64::from(px)
        );
    }

    // Two outputs keep two sizes (the last round's was 36).
    cache.retain_sizes(&[24, 36]);
    cache.get(CursorIcon::Default, 24);
    cache.get(CursorIcon::Default, 36);
    assert_eq!(
        cache.kept(),
        [("default", 24), ("default", 36), ("text", 36)]
    );
    cache.retain_sizes(&[]);
    assert_eq!(cache.kept(), []);
    assert_eq!(census.snapshot().count(CURSOR_IMAGES), 0);
}

/// An image is loaded once while its size stays in use (the same pixels each time, so its
/// texture is imported once), and again once its size went and came back.
#[test]
fn a_kept_image_is_loaded_once() {
    let (mut cache, loads, _census) = fake_cache(&["default"]);
    let first = cache.get(CursorIcon::Default, 24);
    let again = cache.get(CursorIcon::Default, 24);
    assert!(std::rc::Rc::ptr_eq(&first.pixels, &again.pixels));
    assert_eq!(first, FakeCursorTheme::image("default", 24));
    assert_eq!(loaded(&loads), [load("default", 24)]);

    cache.retain_sizes(&[36]);
    cache.get(CursorIcon::Default, 24);
    assert_eq!(loaded(&loads), [load("default", 24)]);
}

/// Plan A6 (L0): a theme with the legacy X names only (as older themes are) still has the
/// shapes: each is looked for by its CSS name first.
#[test]
fn a_shape_falls_back_to_its_legacy_x_names() {
    let (mut cache, loads, _census) = fake_cache(&["left_ptr", "xterm", "hand2", "watch"]);
    for (shape, css, x) in [
        (CursorIcon::Default, "default", "left_ptr"),
        (CursorIcon::Text, "text", "xterm"),
        (CursorIcon::Pointer, "pointer", "hand2"),
        (CursorIcon::Wait, "wait", "watch"),
    ] {
        assert_eq!(cache.get(shape, 30), FakeCursorTheme::image(x, 30), "{css}");
        assert_eq!(loaded(&loads), [load(css, 30), load(x, 30)], "{css}");
    }
    // `grab`'s legacy names are `openhand`, then `fleur`.
    let (mut cache, loads, _census) = fake_cache(&["fleur"]);
    assert_eq!(
        cache.get(CursorIcon::Grab, 24),
        FakeCursorTheme::image("fleur", 24)
    );
    assert_eq!(
        loaded(&loads),
        [load("grab", 24), load("openhand", 24), load("fleur", 24)]
    );
}

/// A shape the theme has under none of its names shows the default shape.
#[test]
fn a_shape_the_theme_lacks_shows_the_default_one() {
    let (mut cache, loads, _census) = fake_cache(&["default"]);
    assert_eq!(
        cache.get(CursorIcon::ZoomIn, 24),
        FakeCursorTheme::image("default", 24)
    );
    assert_eq!(cache.kept(), [("default", 24), ("zoom-in", 24)]);
    assert_eq!(loaded(&loads), [load("zoom-in", 24), load("default", 24)]);
    cache.get(CursorIcon::ZoomIn, 24);
    cache.get(CursorIcon::Default, 24);
    assert_eq!(loaded(&loads), [], "both are kept");
}

/// A theme without a default cursor (or no theme at all) still shows one: the built-in
/// arrow at the size asked, its tip on the pointer.
#[test]
fn without_a_default_cursor_the_built_in_arrow_shows() {
    let (mut cache, _loads, _census) = fake_cache(&[]);
    let arrow = arrow_cursor(36);
    let image = cache.get(CursorIcon::Text, 36);
    assert_eq!(
        image,
        CursorImage {
            pixels: arrow.pixels,
            size: Size::new(36, 36).expect("a valid size"),
            hotspot: Point::new(2, 2),
        },
        "the tip at 1.5 rounds to 2"
    );
}

/// An xcursor file: a header, a table of contents and the image chunks. Each image is
/// (nominal size, edge, hotspot, seed); its pixels are (seed, x, y, 255) bytes.
fn xcursor_file(images: &[(u32, u32, (u32, u32), u8)]) -> Vec<u8> {
    const IMAGE_TYPE: u32 = 0xfffd_0002;
    let words = |out: &mut Vec<u8>, words: &[u32]| {
        for w in words {
            out.extend_from_slice(&w.to_le_bytes());
        }
    };
    let ntoc = u32::try_from(images.len()).expect("a few images");
    let mut file = Vec::new();
    words(
        &mut file,
        &[u32::from_le_bytes(*b"Xcur"), 16, 0x1_0000, ntoc],
    );
    let mut position = 16 + 12 * ntoc;
    for &(nominal, edge, _, _) in images {
        words(&mut file, &[IMAGE_TYPE, nominal, position]);
        position += 36 + 4 * edge * edge;
    }
    for &(nominal, edge, (x_hot, y_hot), seed) in images {
        words(
            &mut file,
            &[36, IMAGE_TYPE, nominal, 1, edge, edge, x_hot, y_hot, 50],
        );
        file.extend(pixels(edge, seed));
    }
    file
}

/// The pixels of an image of [`xcursor_file`].
fn pixels(edge: u32, seed: u8) -> Vec<u8> {
    (0..edge)
        .flat_map(|y| (0..edge).map(move |x| [seed, x as u8, y as u8, 255]))
        .flatten()
        .collect()
}

/// An xcursor file has its images at a few nominal sizes (and animated ones have several
/// frames per size): the first frame of the nearest size is drawn, its bytes as they are
/// in the file (premultiplied ARGB, little-endian: B, G, R, A).
#[test]
fn the_nearest_size_of_an_xcursor_file_is_drawn() {
    let file = xcursor_file(&[
        (24, 24, (3, 4), 1),
        (36, 36, (5, 6), 2),
        (36, 36, (5, 6), 3),
        (48, 48, (7, 8), 4),
    ]);
    for (px, edge, hotspot, seed) in [
        (36, 36, (5, 6), 2),
        (30, 36, (5, 6), 2),
        (29, 24, (3, 4), 1),
        (1, 24, (3, 4), 1),
        (43, 48, (7, 8), 4),
        (500, 48, (7, 8), 4),
    ] {
        let image = from_file(&file, px).expect("an image");
        assert_eq!(image.size, Size::new(edge, edge).expect("a size"), "{px}");
        assert_eq!(
            image.hotspot,
            Point::new(hotspot.0, hotspot.1),
            "{px}: the hotspot is the image's"
        );
        assert_eq!(
            &image.pixels[..],
            &pixels(edge as u32, seed)[..],
            "{px}: the first frame, as it is in the file"
        );
    }
}

#[test]
fn what_is_not_an_xcursor_file_has_no_image() {
    assert_eq!(from_file(b"not an xcursor file", 24), None);
    assert_eq!(from_file(&xcursor_file(&[]), 24), None, "no image in it");
    let mut cut = xcursor_file(&[(24, 24, (0, 0), 1)]);
    cut.truncate(cut.len() - 1);
    assert_eq!(from_file(&cut, 24), None, "cut short");
}

/// The installed `default` theme (this machine's, through the environment's search path)
/// has a default cursor near 24 pixels, and a theme that is not installed has the `default`
/// theme's cursors. Skipped where no theme has a default cursor.
#[test]
fn the_installed_default_theme_has_a_default_cursor() {
    use super::CursorImages;

    if xcursor::CursorTheme::load("default")
        .load_icon("default")
        .is_none()
    {
        eprintln!("no installed theme has a default cursor; skipped");
        return;
    }
    let image = XcursorTheme::load("default")
        .load("default", 24)
        .expect("the default cursor");
    let (w, h) = (image.size.w(), image.size.h());
    assert!((8..=64).contains(&w) && (8..=64).contains(&h), "{w}x{h}");
    assert_eq!(image.pixels.len(), (4 * w * h) as usize);
    assert!(
        (0..=w).contains(&image.hotspot.x()) && (0..=h).contains(&image.hotspot.y()),
        "{:?}",
        image.hotspot
    );
    assert_eq!(
        XcursorTheme::load("kokewm-no-such-theme").load("default", 24),
        Some(image),
        "the default theme's"
    );
}
