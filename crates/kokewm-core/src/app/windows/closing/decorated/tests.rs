// SPDX-License-Identifier: GPL-3.0-or-later
//! L0/L2 of a closing window's decorated ghost image (judgment-log 139): a ghost is dressed
//! only in what its output's latest frame drew of a window whose surfaces need no adaptation,
//! at the seed's scale, and only if that draws something in an image or blurs for the window's
//! client (ADR-040); the image is the snapshot in front of the pieces, moved into it by whole
//! px as the bent layer moves them (the glass left out, its tint kept, the shadow inside it);
//! its area is the window's frame grown by its decoration's reach. The image carries the
//! decoration's glasses, moved into it, to be blurred under it; one that fell back to its
//! surfaces carries none. The image holds every piece the frame drew (a shadow still springing
//! too), its area lies on its output's pixel grid, and a loop's compositions never take the
//! room of its copies (judgment-log 139.5).

use std::rc::Rc;

use koke_geom::{OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_ui::{Backdrop, Color, Shadow, Style};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::{Element, Id};
use smithay::backend::renderer::{Color32F, ImportMem as _};
use smithay::utils::{Logical, Physical, Rectangle, Scale};

use super::{
    DecoratedElement, GhostDecoration, Undressed, decorated_elements, dress, dressed_area,
    dressed_image, seeds_imaged,
};
use crate::app::ui::paint::decorations::LatestPieces;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::window_layers::bent::testing::{INSETS, framed, framed_looking};
use crate::app::windows::closing::WaitingSeed;
use crate::elements::effect::{Radii, RoundedArea, SdfShape};
use crate::elements::ghost::GhostMask;
use crate::elements::ui::aero::{
    AeroFrame, ClientCover, ClientGlass, GlassDrawn, GlassLie, GlassRegion, LyingImage,
};
use crate::elements::ui::{
    UiDraw, UiElement, UiElementIds, UiImage, UiOps, UiPiece, UiPlace, UiTextBands, UiTextRun,
    bent_elements, scene_pieces, ui_elements,
};
use crate::testkit::log_capture::capture;
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};
use crate::vk_smithay::renderer::snapshots::SnapshotSeed;
use crate::wm::WindowId;

/// The client area of the tests' window.
const SIZE: (i32, i32) = (64, 48);

/// The tests' window's geometry: its client area from its surface's corner.
fn geometry() -> Rectangle<i32, Logical> {
    Rectangle::from_size(SIZE.into())
}

/// The frame's color: opaque red.
const RED: Color = Color(0xFF00_00FF);
/// The bar's shadow: its reach is 8 + 2 + 4, and a pixel more.
const SHADOW: Shadow = Shadow {
    color: Color(0x0000_0080),
    radius: 8.0,
    offset_x: 0.0,
    offset_y: 4.0,
    spread: 2.0,
    blend: None,
};
const REACH: i32 = 8 + 2 + 4 + 1;

/// The tests' window.
fn window() -> WindowId {
    WindowId::from_parts(1, 1)
}

/// A framed decoration ([`framed`]: its box is the window manager's frame) whose bar casts
/// [`SHADOW`], with a glass (a tinted backdrop) if `glass`.
fn shadowed(glass: bool) -> UiSceneRevision {
    casting(SHADOW, glass)
}

/// A framed decoration whose bar casts `shadow`, with a glass if `glass`.
fn casting(shadow: Shadow, glass: bool) -> UiSceneRevision {
    framed(
        (SIZE.0 as u32, SIZE.1 as u32),
        RED,
        Some(Style {
            shadows: Some(vec![shadow]),
            backdrop: glass.then_some(Backdrop {
                blur_radius: 12.0,
                saturation: None,
                tint: Color(0xFFFF_FF40),
                under_client: None,
            }),
            ..Style::default()
        }),
    )
}

/// The colors of the tests' pieces (premultiplied, untinted) and an output's Aero frame whose
/// glasses blur, of no texture.
struct AeroDraw(AeroFrame);

impl UiDraw<RecordingTexture> for AeroDraw {
    fn shape_color(&self, color: Color, opacity: f32, _tint: Color) -> Color32F {
        let [r, g, b, a] = color.rgba().map(|c| f32::from(c) / 255.0);
        let a = a * opacity;
        Color32F::new(r * a, g * a, b * a, a)
    }

    fn texture_tint(&self, opacity: f32, _tint: Color) -> [f32; 4] {
        [opacity; 4]
    }

    fn text(&mut self, _run: &UiTextRun<'_>) -> Option<UiTextBands<RecordingTexture>> {
        None
    }

    fn image(&mut self, _key: &[u8]) -> Option<UiImage<RecordingTexture>> {
        None
    }

    fn aero(&mut self) -> Option<&mut AeroFrame> {
        Some(&mut self.0)
    }
}

/// Where the decorated box lies on the tests' output (physical px at scale 1).
const ORIGIN: (i32, i32) = (40, 30);

/// What an output of scale 1 drew of [`shadowed`]'s decoration, its box at [`ORIGIN`]: its
/// pieces (the glass's among them), the surface tree's origin (inside the insets) and the
/// box grown by the reach and a pixel.
fn latest(glass: bool) -> LatestPieces<RecordingTexture> {
    latest_of(&shadowed(glass))
}

/// What an output of scale 1 drew of `revision`, its box at [`ORIGIN`], kept within
/// [`the_covers`] ([`shadowed`]'s box: the one the shown revision's reach gives).
fn latest_of(revision: &UiSceneRevision) -> LatestPieces<RecordingTexture> {
    let window = window();
    let mut frame = AeroFrame::new((400, 300).into(), true);
    frame.window(window, ClientCover::none());
    let mut draw = AeroDraw(frame);
    let place = UiPlace {
        window,
        origin: Point::new(f64::from(ORIGIN.0), f64::from(ORIGIN.1)),
        scale: Scale120::ONE,
    };
    let pieces = scene_pieces(
        revision.scene(),
        &place,
        &mut draw,
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    );
    let (l, t) = (INSETS.left as i32, INSETS.top as i32);
    let tree = (ORIGIN.0 + l, ORIGIN.1 + t);
    LatestPieces::new(
        Rc::new(pieces),
        tree.into(),
        Scale120::ONE,
        the_covers(),
        geometry(),
    )
}

/// [`shadowed`]'s decorated box grown by its reach and a pixel, from the tree's origin.
fn the_covers() -> Rectangle<i32, Physical> {
    let (l, t, r, b) = (
        INSETS.left as i32,
        INSETS.top as i32,
        INSETS.right as i32,
        INSETS.bottom as i32,
    );
    let grow = REACH + 1;
    Rectangle::new(
        (-l - grow, -t - grow).into(),
        (SIZE.0 + l + r + 2 * grow, SIZE.1 + t + b + 2 * grow).into(),
    )
}

fn surfaces() -> Rectangle<i32, Physical> {
    Rectangle::from_size(SIZE.into())
}

/// Judgment-log 139 (D4): a ghost is dressed in what its output's latest frame drew of its
/// window (the image's box: the surfaces and the pieces' box; the pieces moved by minus the
/// box's corner and the tree's origin on the output), only if there is such a frame, at the
/// seed's scale, the surfaces need no adaptation, and the pieces draw something in an image (or
/// blur: the next tests); else it keeps its surfaces alone, and says why.
#[test]
fn a_ghost_is_decorated_only_from_its_outputs_latest_pieces_of_a_plain_window_at_its_scale() {
    let latest = latest(true);
    let dressed = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&latest),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed in its decoration");
    let covers = the_covers();
    assert_eq!(dressed.rect(), covers, "the pieces' box holds the surfaces");
    let tree = latest.tree();
    assert_eq!(
        dressed.by,
        (-covers.loc.x - tree.x, -covers.loc.y - tree.y),
        "from the output into the image"
    );
    assert!(
        Rc::ptr_eq(&dressed.pieces, latest.pieces()),
        "the frame's own"
    );

    // Surfaces past the pieces' box (a subsurface below the frame's reach): the union.
    let below = Rectangle::new((0, 0).into(), (SIZE.0, 300).into());
    let wider = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&latest),
        Scale120::ONE,
        below,
        true,
        geometry(),
    )
    .expect("dressed");
    assert_eq!(wider.rect(), covers.merge(below));

    let undressed = |latest: Option<&LatestPieces<RecordingTexture>>, scale, plain| {
        GhostDecoration::of::<RecordingRenderer>(
            window(),
            latest,
            scale,
            surfaces(),
            plain,
            geometry(),
        )
        .map(|_| ())
    };
    assert_eq!(
        undressed(None, Scale120::ONE, true),
        Err(Undressed::NoFrame),
        "no frame drew it"
    );
    let other = Scale120::from_wire(180).expect("a scale");
    assert_eq!(
        undressed(Some(&latest), other, true),
        Err(Undressed::OtherScale),
        "drawn at another scale"
    );
    assert_eq!(
        undressed(Some(&latest), Scale120::ONE, false),
        Err(Undressed::ManagedColor),
        "a managed decode"
    );
    let empty = LatestPieces::new(
        latest.pieces().clone(),
        tree,
        Scale120::ONE,
        Rectangle::new(covers.loc, (0, 0).into()),
        geometry(),
    );
    assert_eq!(
        undressed(Some(&empty), Scale120::ONE, true),
        Err(Undressed::NothingDrawn),
        "a box of nothing"
    );
}

/// A decoration that is a clear glass alone goes with its closing window: the ghost is dressed
/// in the blur, its image is the snapshot as it is, and the glass lies whole in it, however far
/// past the surfaces and the pieces' box.
#[test]
fn a_ghost_is_dressed_in_its_decorations_glass_alone() {
    let latest = latest(true);
    let glasses: Vec<UiPiece<RecordingTexture>> = latest
        .pieces()
        .iter()
        .filter(|p| matches!(p, UiPiece::Glass(_)))
        .cloned()
        .collect();
    let [UiPiece::Glass(glass)] = &glasses[..] else {
        panic!("its glass alone: {glasses:?}");
    };
    let whole = glass.whole().expect("a box");
    let tree = latest.tree();
    let alone = LatestPieces::new(
        Rc::new(glasses.clone()),
        tree,
        Scale120::ONE,
        surfaces(),
        geometry(),
    );
    let dressed = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&alone),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed in its glass");
    let from_the_tree = Rectangle::new(whole.loc - tree, whole.size);
    assert_eq!(dressed.rect(), surfaces().merge(from_the_tree));
    let mut composed = false;
    let compose = |_: &u32| -> Result<u32, String> {
        composed = true;
        Ok(2)
    };
    let (image, glasses, client) = dressed_image(1, compose, &dressed);
    assert_eq!((image, glasses.len(), client), (1, 1, None));
    assert!(!composed, "the snapshot is its image");
}

/// The mask of a ghost's glass is drawn once in the glass's shape, whatever the image under it
/// holds there: its rounded corners' pixels are covered by the shape alone, not again by the
/// colors over the black.
#[test]
fn the_mask_of_a_ghosts_glass_covers_its_shape_once() {
    let coverage = mask_in_the_image(&latest(true)).0;
    assert_eq!(coverage.len(), 1, "one draw: {coverage:?}");
}

/// What the mask of the one glass of a ghost dressed as `latest` draws, and the ghost's client box
/// in its image.
fn mask_in_the_image(
    latest: &LatestPieces<RecordingTexture>,
) -> (Vec<UiPiece<RecordingTexture>>, Rectangle<i32, Physical>) {
    let dressed = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(latest),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed");
    let [glass] = &dressed.glasses[..] else {
        panic!("its glass alone: {:?}", dressed.glasses);
    };
    let size = dressed.rect().size;
    let bytes = 4 * (size.w * size.h) as usize;
    let image = LyingImage {
        texture: RecordingRenderer::new()
            .import_memory(
                &vec![0; bytes],
                Fourcc::Argb8888,
                (size.w, size.h).into(),
                false,
            )
            .expect("a texture"),
        size: (size.w.unsigned_abs(), size.h.unsigned_abs()),
        at: Rect::from_edges(0.0, 0.0, f64::from(size.w), f64::from(size.h)).expect("a rect"),
        identity: 7,
    };
    let by = smithay::utils::Point::from(dressed.by);
    let client = Rectangle::new(latest.tree() + by, SIZE.into());
    (glass.coverage_showing(&image), client)
}

/// The mask of a ghost's glass that leaves out its client (`under_client: false`) does so too, as
/// a live bent window's: nothing blurs behind a translucent client that it does not blur behind.
#[test]
fn the_mask_of_a_ghosts_glass_leaves_out_the_client_the_glass_does() {
    for (under_client, blurs) in [(None, true), (Some(true), true), (Some(false), false)] {
        let look = Style {
            backdrop: Some(Backdrop {
                blur_radius: 12.0,
                saturation: None,
                tint: Color(0xFFFF_FF40),
                under_client,
            }),
            ..Style::default()
        };
        let size = (SIZE.0 as u32, SIZE.1 as u32);
        let (coverage, client) = mask_in_the_image(&latest_of(&framed_looking(size, look, None)));
        let mask: Vec<UiElement<RecordingRenderer>> = bent_elements(&coverage, (0, 0));
        let drawn: Vec<_> = mask.iter().map(|m| m.geometry(Scale::from(1.0))).collect();
        let under = drawn.iter().any(|r| r.overlaps(client));
        assert_eq!(under, blurs, "{under_client:?}: {drawn:?} over {client:?}");
        let bar = Rectangle::new((client.loc.x, client.loc.y - 5).into(), (SIZE.0, 5).into());
        assert!(
            drawn.iter().any(|r| r.contains_rect(bar)),
            "{under_client:?}: the bar, {drawn:?}"
        );
    }
}

/// ADR-040: the blur a client asked for goes with its closing window though the decoration draws
/// nothing: the ghost is dressed in it alone, and its image is the snapshot as it is, shown
/// through the client's corners, with no other composed of it.
#[test]
fn a_ghost_is_dressed_in_its_clients_blur_alone() {
    use crate::elements::layer::ClientClip;

    let radii = Radii([8.0; 4]);
    let rect = Rectangle::new((43, 40).into(), SIZE.into());
    let client = GlassLie::of_client(ClientGlass {
        surface: 7,
        window: Some(window()),
        shape: RoundedArea {
            rect: Rect::from_edges(43.0, 40.0, 107.0, 88.0).expect("a rect"),
            radii,
        },
        region: GlassRegion::new(vec![rect]).expect("a region"),
        radius: 12.0,
        saturation: 1.5,
        alpha: 1.0,
    });
    let frame = AeroFrame::new((400, 300).into(), true);
    let glass = client
        .glass(&GlassDrawn::Lying, &[None], &frame, Id::new)
        .expect("a glass");
    let latest = LatestPieces::<RecordingTexture>::new(
        Rc::new(vec![UiPiece::Glass(Box::new(glass))]),
        rect.loc,
        Scale120::ONE,
        the_covers(),
        geometry(),
    )
    .with_client_clip(Some(ClientClip { rect, radii }));
    let dressed = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&latest),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed");
    let compose = |_: &&str| -> Result<&str, String> { panic!("nothing to compose") };
    let (image, glasses, clip) = dressed_image("the snapshot", compose, &dressed);
    assert_eq!(image, "the snapshot");
    assert_eq!(glasses.len(), 1, "blurred under the ghost");
    let clip = clip.expect("its corners");
    let client = Rectangle::new(
        rect.loc + smithay::utils::Point::from(dressed.by),
        rect.size,
    );
    assert_eq!((clip.rect, clip.radii), (client, radii));
}

/// Judgment-log 141 (T-W2), 145: a ghost is dressed only if the window's geometry is still the
/// one its output's latest frame drew the decoration around, whatever its seed shows (J-10572
/// (b) revised): another size, or the same size moved in its surface, goes undressed
/// (`Resized`), after the reasons of a missing frame and another scale.
#[test]
fn a_ghost_of_another_geometry_goes_undressed() {
    let latest = latest(false);
    let of = |latest: Option<&LatestPieces<RecordingTexture>>, scale, geometry| {
        GhostDecoration::of::<RecordingRenderer>(
            window(),
            latest,
            scale,
            surfaces(),
            true,
            geometry,
        )
        .map(|_| ())
    };
    let one = Scale120::ONE;
    let larger = Rectangle::from_size((SIZE.0 + 16, SIZE.1).into());
    let moved = Rectangle::new((4, 0).into(), SIZE.into());
    assert_eq!(
        latest.geometry(),
        geometry(),
        "drawn around the window's geometry"
    );
    assert_eq!(
        of(Some(&latest), one, geometry()),
        Ok(()),
        "the geometry it was drawn around"
    );
    assert_eq!(
        of(Some(&latest), one, larger),
        Err(Undressed::Resized),
        "another size"
    );
    assert_eq!(
        of(Some(&latest), one, moved),
        Err(Undressed::Resized),
        "the same size moved"
    );
    assert_eq!(of(None, one, larger), Err(Undressed::NoFrame));
    let other = Scale120::from_wire(180).expect("a scale");
    assert_eq!(of(Some(&latest), other, larger), Err(Undressed::OtherScale));
}

/// Judgment-log 141 (F1 of the fixup's review), 145: a seed whose piece is a persistent shm
/// texture (the commit last drawn, placed by the latest commit no frame drew) is dressed only
/// while the window's geometry is the one its output's latest frame drew the decoration
/// around, else its surfaces alone (`Resized`); so is a seed of drawn commits now (J-10572
/// (b) revised: a commit of the geometry alone).
#[test]
fn a_seed_of_a_kept_shm_texture_of_another_geometry_goes_undressed() {
    let latest = latest(false);
    let larger = Rectangle::from_size((SIZE.0 + 16, SIZE.1).into());
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    let kept = || SnapshotSeed::of_kept_shm(surfaces(), 1.0);
    let drawn = || SnapshotSeed::of_solids(&[(surfaces(), white)], 1.0).expect("a seed");
    let dressed = |seed, geometry| {
        dress::<RecordingRenderer>(window(), seed, Some(&latest), Scale120::ONE, true, geometry)
            .1
            .map(|_| ())
    };
    assert_eq!(
        dressed(kept(), geometry()),
        Ok(()),
        "the geometry it was drawn around"
    );
    assert_eq!(
        dressed(kept(), larger),
        Err(Undressed::Resized),
        "another geometry"
    );
    assert_eq!(
        dressed(drawn(), larger),
        Err(Undressed::Resized),
        "drawn commits too (J-10572 (b) revised)"
    );
}

/// Judgment-log 145 (C8-3 of the M8 review; J-10572 (b) revised): a ghost is dressed only if
/// the window's geometry is still the one its output's latest frame drew the decoration
/// around, whatever its seed's pieces are: a commit of the geometry alone (no buffer: the seed
/// keeps the latest frame's textures) after that frame moves or sizes the decoration's box, so
/// that it goes undressed (`Resized`), as after a commit of a buffer no frame drew.
#[test]
fn a_seed_of_drawn_commits_of_another_geometry_goes_undressed() {
    let latest = latest(false);
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    let drawn = || SnapshotSeed::of_solids(&[(surfaces(), white)], 1.0).expect("a seed");
    let dressed = |geometry| {
        dress::<RecordingRenderer>(
            window(),
            drawn(),
            Some(&latest),
            Scale120::ONE,
            true,
            geometry,
        )
        .1
        .map(|_| ())
    };
    let larger = Rectangle::from_size((SIZE.0 + 16, SIZE.1).into());
    let moved = Rectangle::new((4, 0).into(), SIZE.into());
    assert_eq!(
        dressed(geometry()),
        Ok(()),
        "the geometry it was drawn around"
    );
    assert_eq!(dressed(moved), Err(Undressed::Resized), "its origin moved");
    assert_eq!(dressed(larger), Err(Undressed::Resized), "another size");
}

/// Judgment-log 145 (C8-1 of the M8 review): a ghost whose image's box, or whose pieces' move
/// from the output into it, does not fit `i32` goes undressed (`Unplaceable`), its surfaces
/// alone, instead of overflowing (the session's build checks overflow: a client would end
/// kokeWM with a close): surfaces that fit alone but not with the decoration's box (a
/// subsurface placed far from its root), and a surface tree's origin on the output near the
/// limits (a client's window geometry far from its surface's corner), or at `i32::MIN`.
#[test]
fn a_ghost_whose_box_does_not_fit_the_coordinates_goes_undressed() {
    let latest = latest(true);
    let of = |latest: &LatestPieces<RecordingTexture>, surfaces| {
        GhostDecoration::of::<RecordingRenderer>(
            window(),
            Some(latest),
            Scale120::ONE,
            surfaces,
            true,
            geometry(),
        )
        .map(|_| ())
    };
    assert_eq!(of(&latest, surfaces()), Ok(()), "a box that fits");
    // Smithay's rectangles saturate: a piece placed past `i32` lies at `i32::MIN`.
    let saturated = Rectangle::new((i32::MIN, 0).into(), (i32::MAX, SIZE.1).into());
    // From `i32::MIN + 65` to the root's far edge: `i32::MAX` wide, high.
    let left = Rectangle::new((i32::MIN + 65, 0).into(), (i32::MAX, SIZE.1).into());
    let above = Rectangle::new((0, i32::MIN + 65).into(), (SIZE.0, i32::MAX).into());
    for band in [saturated, left, above] {
        assert_eq!(
            of(&latest, band),
            Err(Undressed::Unplaceable),
            "the surfaces {band:?} with the decoration's box"
        );
    }
    let tree = latest.tree();
    for at in [
        (i32::MIN + 5, tree.y),
        (tree.x, i32::MIN + 5),
        (i32::MIN, tree.y),
        (tree.x, i32::MIN),
        (i32::MAX - 5, tree.y),
    ] {
        let far = LatestPieces::new(
            latest.pieces().clone(),
            at.into(),
            Scale120::ONE,
            the_covers(),
            geometry(),
        );
        assert_eq!(
            of(&far, surfaces()),
            Err(Undressed::Unplaceable),
            "the tree's origin at {at:?}"
        );
    }
}

/// Judgment-log 139 (D2): the decorated image's elements, front to back, are its snapshot
/// whole and then the decoration's pieces as the bent layer draws them: each moved by whole px
/// from where it lay on the output into the image, the same size and kind; the shadow reaches
/// past the frame and stays inside the image; the glass (which blurs what is under it on the
/// output) is left out, its tint drawn.
#[test]
fn the_decorated_image_draws_the_pieces_behind_the_snapshot_moved_by_whole_px() {
    let latest = latest(true);
    let decoration = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&latest),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed");
    let rect = decoration.rect();
    let size = (rect.size.w, rect.size.h);
    let mut renderer = RecordingRenderer::new();
    let texture = renderer
        .import_memory(
            &vec![255; usize::try_from(4 * size.0 * size.1).expect("a size")],
            Fourcc::Argb8888,
            size.into(),
            false,
        )
        .expect("a texture");
    let elements: Vec<DecoratedElement<RecordingRenderer>> =
        decorated_elements(texture, size.into(), &decoration);
    let scale = Scale::from(1.0);
    let image = Rectangle::from_size(size.into());

    let Some(DecoratedElement::Snapshot(snapshot)) = elements.first() else {
        panic!("the snapshot in front: {elements:?}");
    };
    assert_eq!(snapshot.geometry(scale), image, "whole");
    let whole = smithay::utils::Size::<f64, smithay::utils::Buffer>::from((
        f64::from(size.0),
        f64::from(size.1),
    ));
    assert_eq!(snapshot.src(), Rectangle::from_size(whole), "all of it");
    let moved: Vec<&UiElement<RecordingRenderer>> = elements[1..]
        .iter()
        .map(|e| match e {
            DecoratedElement::Ui(ui) => ui,
            other => panic!("the pieces behind it: {other:?}"),
        })
        .collect();
    assert!(
        !moved.iter().any(|e| e.is_framebuffer_effect()),
        "no glass: {moved:?}"
    );
    let lying: Vec<UiElement<RecordingRenderer>> = ui_elements(latest.pieces(), None);
    assert!(
        lying.iter().any(|e| e.is_framebuffer_effect()),
        "a glass where it lies"
    );
    let lying: Vec<&UiElement<RecordingRenderer>> = lying
        .iter()
        .filter(|e| !e.is_framebuffer_effect())
        .collect();
    assert_eq!(
        lying.len(),
        moved.len(),
        "every piece but the glass: its tint too"
    );
    let by = decoration.by;
    for (l, m) in lying.iter().zip(&moved) {
        let (lg, mg) = (l.geometry(scale), m.geometry(scale));
        assert_eq!(mg.size, lg.size, "{l:?} → {m:?}");
        assert_eq!(
            (mg.loc.x - lg.loc.x, mg.loc.y - lg.loc.y),
            by,
            "{l:?} → {m:?}"
        );
        assert!(
            image.contains_rect(mg),
            "inside the image: {mg:?} {image:?}"
        );
    }
    // The shadow, past the frame's box in the image (its bottom, offset down).
    let shadows: Vec<usize> = latest
        .pieces()
        .iter()
        .filter(|p| !matches!(p, UiPiece::Glass(_)))
        .enumerate()
        .filter(|(_, p)| {
            matches!(
                p,
                UiPiece::Shape {
                    shape: SdfShape::Shadow { .. },
                    ..
                }
            )
        })
        .map(|(at, _)| at)
        .collect();
    assert_eq!(shadows.len(), 1, "the bar's shadow");
    let shadow = moved[shadows[0]].geometry(scale);
    let (l, t) = (INSETS.left as i32, INSETS.top as i32);
    let frame_in_image = Rectangle::<i32, Physical>::new(
        (-l - rect.loc.x, -t - rect.loc.y).into(),
        (
            SIZE.0 + l + INSETS.right as i32,
            SIZE.1 + t + INSETS.bottom as i32,
        )
            .into(),
    );
    assert!(
        !frame_in_image.contains_rect(shadow),
        "the shadow reaches past the frame: {shadow:?} {frame_in_image:?}"
    );
}

/// UB4-7: the decorated ghost image of a window whose frame clipped its client to rounded
/// corners draws its snapshot through them alone: its client box (where the frame drew it,
/// moved into the image as the pieces are) on a plane rounded as the frame's clip, sampling
/// the snapshot there as it lies (W7C-R3-10), and none of the snapshot square over the
/// decoration's corners.
#[test]
fn a_rounded_windows_ghost_image_draws_its_client_through_its_corners() {
    use crate::elements::layer::ClientClip;
    use crate::testkit::recording::{RecordedOp, RecordingFramebuffer};
    use koke_geom::OutputPhysical;
    use smithay::backend::renderer::damage::OutputDamageTracker;

    let (l, t) = (INSETS.left as i32, INSETS.top as i32);
    let tree = (ORIGIN.0 + l, ORIGIN.1 + t);
    let radii = Radii([0.0, 0.0, 8.0, 8.0]);
    let latest = latest(false).with_client_clip(Some(ClientClip {
        rect: Rectangle::new(tree.into(), SIZE.into()),
        radii,
    }));
    let decoration = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&latest),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed");
    let rect = decoration.rect();
    let size = (rect.size.w, rect.size.h);
    let mut renderer = RecordingRenderer::new();
    let texture = renderer
        .import_memory(
            &vec![255; usize::try_from(4 * size.0 * size.1).expect("a size")],
            Fourcc::Argb8888,
            size.into(),
            false,
        )
        .expect("a texture");
    let elements: Vec<DecoratedElement<RecordingRenderer>> =
        decorated_elements(texture.clone(), size.into(), &decoration);
    let mut framebuffer = RecordingFramebuffer::new(size.into());
    OutputDamageTracker::new(size, 1.0, smithay::utils::Transform::Normal)
        .render_output(
            &mut renderer,
            &mut framebuffer,
            1,
            &elements,
            Color32F::new(0.0, 0.0, 0.0, 0.0),
        )
        .expect("the recording renderer does not fail");
    let ops: Vec<RecordedOp> = renderer
        .take_frames()
        .into_iter()
        .flat_map(|frame| frame.ops)
        .collect();

    // Where the frame drew the client on the output (from the tree's origin), in the image.
    let client: Rect<f64, OutputPhysical> = Rect::from_edges(
        f64::from(-rect.loc.x),
        f64::from(-rect.loc.y),
        f64::from(SIZE.0 - rect.loc.x),
        f64::from(SIZE.1 - rect.loc.y),
    )
    .expect("a rectangle");
    // W7C-R3-10: it samples the snapshot where the client lies in it, as it lies (the image's
    // px are the snapshot's).
    let sampled = Rectangle::<f64, smithay::utils::Buffer>::new(
        (client.left(), client.top()).into(),
        (client.width(), client.height()).into(),
    );
    let rounded = ops.iter().any(|op| {
        matches!(
            op,
            RecordedOp::Plane { texture: drawn, effect, src, src_transform, .. }
                if *drawn == texture
                    && effect.area == RoundedArea { rect: client, radii }
                    && *src == sampled
                    && *src_transform == smithay::utils::Transform::Normal
        )
    });
    let square = ops
        .iter()
        .any(|op| matches!(op, RecordedOp::Texture { texture: drawn, .. } if *drawn == texture));
    assert!(
        rounded && !square,
        "the snapshot through its client's corners alone (rounded {rounded}, square {square}): \
         {ops:?}"
    );
}

/// Judgment-log 139 (D3, D7): a dressed ghost's area (what its grown seed covers where its
/// surface tree starts) is its window's frame (the decorated box, unchanged) grown by its
/// decoration's reach, within a physical pixel; an undressed one's is its surfaces'.
#[test]
fn a_decorated_ghosts_area_is_its_frame_grown_by_its_decorations_reach() {
    use crate::app::policy::images::{ImageBudget, ImageStore};
    use crate::app::ui::paint::decorations::{UiPaint, UiShows};
    use crate::app::ui::paint::frames::{AtRest, attach};
    use crate::app::ui::paint::testing::RecordingStore;
    use crate::app::ui::text_cache::testing::library;
    use crate::app::window_layers::bent::testing::ssd;
    use crate::app::windows::closing::seed_area;
    use crate::app::windows::surface_tree_origin;
    use crate::testkit::fixture::Fixture;
    use koke_resource::census::Census;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client, SIZE);
    std::mem::forget(client);
    fixture
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(shadowed(false))));
    let census = Census::default();
    let mut paint = UiPaint::<RecordingTexture>::new(&census, library());
    paint.published(window, Some(UiShows::Decoration(shadowed(false))));
    let mut images = ImageStore::new(&census, ImageBudget::PLAN);
    let output = fixture.output_id();
    let out = fixture.state().output_frame(output).expect("the output");
    let mut scene = fixture.state_mut().scene_for(output);
    attach(
        &mut paint,
        &mut images,
        &RecordingStore::default(),
        output,
        &out,
        &mut scene,
        &AtRest,
        None,
    );

    let frame = fixture.state().windows().rect(window).expect("its frame");
    let record = fixture.state().windows().get(window).expect("the window");
    let insets = record.shown_insets;
    let tree = surface_tree_origin(
        record.window(),
        Point::new(frame.left() + insets.left, frame.top() + insets.top),
    );
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    let seed = || SnapshotSeed::of_solids(&[(surfaces(), white)], 1.0).expect("a seed");

    let (grown, dressed) = dress::<RecordingRenderer>(
        window,
        seed(),
        paint.latest_pieces(window, output),
        out.scale(),
        true,
        geometry(),
    );
    let area = seed_area(&grown, tree).expect("an area");
    let want = frame.grown(f64::from(REACH)).expect("a rectangle");
    let px = 1.0 / out.scale().as_f64() + 1e-9;
    for (got, want, what) in [
        (area.left(), want.left(), "left"),
        (area.top(), want.top(), "top"),
        (area.right(), want.right(), "right"),
        (area.bottom(), want.bottom(), "bottom"),
    ] {
        assert!(
            (got - want).abs() <= px,
            "{what}: {area:?} is the frame {frame:?} grown by {REACH}"
        );
    }
    assert!(dressed.is_ok(), "dressed: {dressed:?}");
    assert_eq!(
        fixture.state().windows().rect(window),
        Some(frame),
        "the frame is the window's own"
    );

    let (plain, undressed) =
        dress::<RecordingRenderer>(window, seed(), None, out.scale(), true, geometry());
    assert_eq!(undressed.map(|_| ()), Err(Undressed::NoFrame));
    let area = seed_area(&plain, tree).expect("an area");
    assert_eq!(
        (area.left(), area.top(), area.width(), area.height()),
        (tree.x(), tree.y(), f64::from(SIZE.0), f64::from(SIZE.1)),
        "its surfaces' area"
    );
}

/// Judgment-log 139 (D5, D14): the image a dressed ghost is given carries its decoration's
/// glasses as the frame admitted them, where they lay moved into the image by the pieces' own
/// whole px, at the image's scale; the grown snapshot a ghost falls back to (its layer could
/// not be drawn: the surfaces alone) carries none: nothing in it shows where a glass lay.
#[test]
fn a_fallen_back_ghost_carries_no_glass() {
    let latest = latest(true);
    let decoration = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&latest),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed");
    let lying = latest
        .pieces()
        .iter()
        .find_map(|p| match p {
            UiPiece::Glass(glass) => Some(glass.lie().clone()),
            _ => None,
        })
        .expect("its glass where it lay");

    let (image, glasses, clip) = dressed_image("snapshot", |_| Ok::<_, &str>("layer"), &decoration);
    assert_eq!(image, "layer", "the image drawn with its decoration");
    assert_eq!(clip, None, "its image whole");
    let [glass] = &glasses[..] else {
        panic!("its glass: {glasses:?}");
    };
    assert_eq!(
        Some(glass.lie()),
        lying.moved(decoration.by).as_ref(),
        "where it lay, moved into the image"
    );
    assert_eq!(glass.scale(), Scale120::ONE, "the image's scale");
    assert_eq!(glass.window(), lying.window());

    let ((image, glasses, clip), log) = capture(|| {
        dressed_image(
            "snapshot",
            |_| Err::<&str, _>("the pool refused the layer"),
            &decoration,
        )
    });
    assert_eq!(image, "snapshot", "its surfaces alone");
    assert_eq!(
        clip, decoration.client,
        "through its client's corners, if rounded"
    );
    assert!(glasses.is_empty(), "no glass: {glasses:?}");
    // One DEBUG line, naming the window (judgment-log 139.5), as the undressed one does.
    let lines = log.lines(
        "a closing window's ghost image cannot be drawn with its decoration: its surfaces alone",
    );
    let [line] = &lines[..] else {
        panic!("one line: {lines:?}");
    };
    assert_eq!(line.level, tracing::Level::DEBUG);
    assert_eq!(
        line.field("window"),
        Some(format!("{:?}", window()).as_str()),
        "the window: {line:?}"
    );
    assert_eq!(line.field("e"), Some("the pool refused the layer"));
}

/// Judgment-log 139.5 (the review's M1): the image holds every piece the window's output's
/// latest frame drew, as the bent layer sizes its image (the union of the pieces' own
/// geometry), not only the box the shown revision's reach gives: a shadow still springing
/// from a larger one (the window lost its focus, or was maximized, and closes within the
/// spring) reaches past that box, and would be cut square at the image's edge.
#[test]
fn a_dressed_ghosts_image_holds_every_piece_its_frame_drew() {
    // The frame drew a shadow reaching 24 + 2 + 12 + 1 px; the shown revision's reach
    // ([`the_covers`]) is [`REACH`].
    let springing = Shadow {
        radius: 24.0,
        offset_y: 12.0,
        ..SHADOW
    };
    let latest = latest_of(&casting(springing, true));
    assert_eq!(latest.covers(), the_covers());
    let decoration = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&latest),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed");
    let rect = decoration.rect();
    assert!(
        rect.contains_rect(the_covers()) && rect.contains_rect(surfaces()),
        "at least the decorated box grown by the reach, and the surfaces: {rect:?}"
    );
    let image = Rectangle::<i32, Physical>::from_size(rect.size);
    let moved: Vec<UiElement<RecordingRenderer>> = bent_elements(latest.pieces(), decoration.by);
    assert!(!moved.is_empty(), "its pieces");
    let scale = Scale::from(1.0);
    for piece in &moved {
        let g = piece.geometry(scale);
        assert!(
            g.is_empty() || image.contains_rect(g),
            "inside the image {image:?}: {g:?} of {piece:?}"
        );
    }
}

/// Judgment-log 139.5 (the review's M2): a dressed ghost's area lies on its output's pixel
/// grid where the output's frames put its surface tree (`OutputFrame::snap`), so that its
/// first frame draws the image on the pixels the window's last frame drew it on, the same
/// size: at scale 1.5 a tree at an odd logical coordinate lies half way between two pixels,
/// and its corner moved by the box's (in logical px) rounds the other way past the output's
/// edge, or by float error.
#[test]
fn a_dressed_ghosts_area_lies_on_its_outputs_pixel_grid() {
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    for (origin, tree, corner) in [
        ((0, 0), (33.0, 33.0), (-75, -75)),
        ((0, 0), (47.0, 12.0), (-120, -50)),
        ((0, 0), (65.0, 65.0), (-74, -74)),
        ((0, 0), (65.0, 33.0), (-74, -73)),
        ((1920, 0), (1920.0 + 33.0, 101.0), (-75, -74)),
    ] {
        let out = OutputFrame::new(
            Point::new(origin.0, origin.1),
            Size::new(3840, 2160).expect("a size"),
            Scale120::from_wire(180).expect("a scale"),
            Transform::Normal,
        )
        .expect("an output");
        // The surfaces, grown on every side as a decoration grows them.
        let surfaces = Rectangle::<i32, Physical>::from_size((1035, 700).into());
        let size = (1035 - 2 * corner.0, 700 - 2 * corner.1);
        let grown = Rectangle::new(corner.into(), size.into());
        let seed = SnapshotSeed::of_solids(&[(surfaces, white)], 1.5)
            .expect("a seed")
            .grown(grown);
        let tree = Point::new(tree.0, tree.1);
        let area = dressed_area(&seed, tree, &out).expect("an area");
        let drawn = out.rect_to_physical(area).expect("on the output's grid");
        let at = out.snap(tree).expect("where the frames put the tree");
        assert_eq!(
            (drawn.left(), drawn.top(), drawn.width(), drawn.height()),
            (at.x() + corner.0, at.y() + corner.1, size.0, size.1),
            "the tree at {tree:?} on {origin:?}: {area:?}"
        );
    }
}

/// Judgment-log 139.5 (the review's M3): a loop's seeds are all copied before any dressed
/// ghost's image is composed, so that a composition never takes the room a later seed's copy
/// needs: with room for two images, two dressed closes keep a ghost each (their surfaces
/// alone); with room for three, the first is composed and the second keeps its copy.
#[test]
fn a_composition_never_takes_a_later_copys_room() {
    let latest = latest(true);
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    let seed = || SnapshotSeed::of_solids(&[(surfaces(), white)], 1.0).expect("a seed");
    let dressed = || {
        GhostDecoration::of::<RecordingRenderer>(
            window(),
            Some(&latest),
            Scale120::ONE,
            surfaces(),
            true,
            geometry(),
        )
        .expect("dressed")
    };
    /// A renderer's pool with room for `.0` images, and what it did.
    struct Pool(usize, Vec<String>);
    let made = |room: usize| {
        let mut pool = Pool(room, Vec::new());
        let waiting = |what| WaitingSeed {
            what,
            seed: seed(),
            decoration: Some(dressed()),
            clip: None,
            masked: false,
        };
        let seeds = vec![waiting(0), waiting(1)];
        let images = seeds_imaged(
            &mut pool,
            seeds,
            |pool: &mut Pool, _: &_, _| {
                let room = pool.0.checked_sub(1)?;
                pool.0 = room;
                let copy = format!("copy {}", pool.1.len());
                pool.1.push(copy.clone());
                Some(copy)
            },
            |pool: &mut Pool, copy: &String, _| {
                let Some(room) = pool.0.checked_sub(1) else {
                    return Err("the pool refused the layer");
                };
                pool.0 = room;
                pool.1.push(format!("layer of {copy}"));
                Ok(format!("layer of {copy}"))
            },
            |_: &mut Pool, _: &String, _| Vec::new(),
        );
        let images: Vec<(i32, Option<String>, usize)> = images
            .into_iter()
            .map(|image| (image.what, image.image, image.glasses.len()))
            .collect();
        (images, pool.1)
    };
    let (images, done) = made(2);
    assert_eq!(
        images,
        vec![
            (0, Some("copy 0".to_owned()), 0),
            (1, Some("copy 1".to_owned()), 0)
        ],
        "a ghost each, their surfaces alone: {done:?}"
    );
    let (images, done) = made(3);
    assert_eq!(
        images,
        vec![
            (0, Some("layer of copy 0".to_owned()), 1),
            (1, Some("copy 1".to_owned()), 0)
        ],
        "the copies first: {done:?}"
    );
}

/// A ghost its close effect bends gets the masks its glasses blur through on the mesh once
/// every copy and every composition of the loop is made, so that a mask never takes their
/// room; a ghost it does not bend asks for none, nor one whose composition was refused (its
/// surfaces alone, no glass).
#[test]
fn a_bent_ghosts_masks_come_after_every_composition() {
    let latest = latest(true);
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    let waiting = |what: &'static str, masked: bool| WaitingSeed {
        what,
        seed: SnapshotSeed::of_solids(&[(surfaces(), white)], 1.0).expect("a seed"),
        decoration: Some(
            GhostDecoration::of::<RecordingRenderer>(
                window(),
                Some(&latest),
                Scale120::ONE,
                surfaces(),
                true,
                geometry(),
            )
            .expect("dressed"),
        ),
        clip: None,
        masked,
    };
    let mut done = Vec::new();
    let images = seeds_imaged(
        &mut done,
        vec![
            waiting("bent", true),
            waiting("flat", false),
            waiting("refused", true),
        ],
        |done: &mut Vec<String>, what: &&str, _| {
            done.push(format!("copy {what}"));
            Some((*what).to_owned())
        },
        |done: &mut Vec<String>, copy: &String, _| {
            if copy == "refused" {
                return Err("the pool refused the layer");
            }
            done.push(format!("compose {copy}"));
            Ok(format!("composed {copy}"))
        },
        |done: &mut Vec<String>, image: &String, glasses| {
            done.push(format!("mask {image}"));
            let masks = glasses.iter();
            masks
                .map(|glass| GhostMask::of(glass, format!("mask of {image}")))
                .collect()
        },
    );
    let images: Vec<(&str, usize, Vec<String>)> = images
        .into_iter()
        .map(|image| {
            let masks = image.masks.into_iter().map(|mask| mask.image).collect();
            (image.what, image.glasses.len(), masks)
        })
        .collect();
    assert_eq!(
        images,
        [
            ("bent", 1, vec!["mask of composed bent".to_owned()]),
            ("flat", 1, vec![]),
            ("refused", 0, vec![]),
        ]
    );
    assert_eq!(
        done,
        [
            "copy bent",
            "copy flat",
            "copy refused",
            "compose bent",
            "compose flat",
            "mask composed bent"
        ]
    );
}

/// Judgment-log 145 (C2-4 of the M8 review; J-3547, J-10360): a piece of the decoration mixed
/// by Screen or Multiply is mixed in the ghost's image, as in a bent layer (an isolated group),
/// not with what lies under the ghost on the output: the image's elements hold it, behind the
/// snapshot, as a blended element of its blend, and the output draws the one image. Where such
/// a piece lies over something not transparent, the ghost's first frame can differ from the
/// window's last (the live mix is judgment-log appendix A's).
#[test]
fn a_screen_or_multiply_piece_is_mixed_inside_the_ghosts_image() {
    use crate::elements::ui::aero::{AeroElement, blend_mode};
    for blend in [koke_ui::Blend::Screen, koke_ui::Blend::Multiply] {
        let latest = latest_of(&casting(
            Shadow {
                blend: Some(blend),
                ..SHADOW
            },
            false,
        ));
        let lying = latest
            .pieces()
            .iter()
            .filter(|p| matches!(p, UiPiece::Blended { .. }))
            .count();
        assert_eq!(lying, 1, "{blend:?}: the shadow, mixed where it lies");
        let decoration = GhostDecoration::of::<RecordingRenderer>(
            window(),
            Some(&latest),
            Scale120::ONE,
            surfaces(),
            true,
            geometry(),
        )
        .expect("dressed");
        let rect = decoration.rect();
        let mut renderer = RecordingRenderer::new();
        let texture = renderer
            .import_memory(
                &vec![255; usize::try_from(4 * rect.size.w * rect.size.h).expect("a size")],
                Fourcc::Argb8888,
                (rect.size.w, rect.size.h).into(),
                false,
            )
            .expect("a texture");
        let elements: Vec<DecoratedElement<RecordingRenderer>> =
            decorated_elements(texture, (rect.size.w, rect.size.h).into(), &decoration);
        let mixed: Vec<(usize, koke_render::ops::BlendMode)> = elements
            .iter()
            .enumerate()
            .filter_map(|(at, e)| match e {
                DecoratedElement::Ui(UiElement::Aero(aero)) => match &**aero {
                    AeroElement::Blended(b) => Some((at, b.blend())),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(mixed.len(), 1, "{blend:?}: mixed in the image");
        assert!(mixed[0].0 > 0, "behind the snapshot");
        assert_eq!(mixed[0].1, blend_mode(blend));
    }
}

/// UB4-7's rest: a ghost of a window's surfaces as they are (not dressed in its decoration, or
/// its composition refused) shows its client through the corners its frame rounded: the
/// client's box in the seed's image is its geometry from where the image's corner lies in its
/// surface tree (none for square corners); a seed the loop images as it is keeps that box, and
/// a dressed one whose composition is refused shows the frame's clip moved into its image.
#[test]
fn a_ghost_of_the_surfaces_alone_keeps_its_clients_rounded_box() {
    use super::{SeedImage, client_in_image};
    use crate::elements::layer::ClientClip;
    use crate::testkit::client::ShmContents;
    use crate::testkit::fixture::Fixture;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |c, t| {
            c.set_window_geometry(t, [4, 2, 56, 40])
        })
        .expect("a mapped toplevel");
    let (_, record) = fixture.state().windows().iter().next().expect("one window");
    let scale = Scale120::from_wire(180).expect("1.5");
    let radii = Radii([0.0, 0.0, 12.0, 12.0]);
    // The seed of its surfaces (64 x 48 at 1.5, from the tree's origin).
    let bounds = Rectangle::<i32, Physical>::from_size((96, 72).into());
    assert_eq!(
        client_in_image(record.window(), scale, bounds, radii),
        Some(ClientClip {
            rect: Rectangle::new((6, 3).into(), (84, 60).into()),
            radii,
        }),
        "its geometry at 1.5 in the image"
    );
    assert_eq!(
        client_in_image(record.window(), scale, bounds, Radii::SQUARE),
        None,
        "square corners: the image whole"
    );

    let tree = (ORIGIN.0 + INSETS.left as i32, ORIGIN.1 + INSETS.top as i32);
    let rounded = latest(false).with_client_clip(Some(ClientClip {
        rect: Rectangle::new(tree.into(), SIZE.into()),
        radii,
    }));
    let dressed = GhostDecoration::of::<RecordingRenderer>(
        window(),
        Some(&rounded),
        Scale120::ONE,
        surfaces(),
        true,
        geometry(),
    )
    .expect("dressed");
    let frame_clip = dressed.client.expect("the frame's clip in its image");
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    let seed = || SnapshotSeed::of_solids(&[(surfaces(), white)], 1.0).expect("a seed");
    let undressed_clip = ClientClip {
        rect: Rectangle::new((0, 0).into(), SIZE.into()),
        radii,
    };
    let images = seeds_imaged(
        &mut (),
        vec![
            WaitingSeed {
                what: 0,
                seed: seed(),
                decoration: None,
                clip: Some(undressed_clip),
                masked: false,
            },
            WaitingSeed {
                what: 1,
                seed: seed(),
                decoration: Some(dressed),
                clip: None,
                masked: false,
            },
        ],
        |_: &mut (), what: &i32, _| Some(*what),
        |_: &mut (), _: &i32, _| Err::<i32, _>("the pool refused the layer"),
        |_: &mut (), _: &i32, _| Vec::new(),
    );
    let images: Vec<_> = images
        .into_iter()
        .map(|i: SeedImage<i32, i32>| (i.what, i.image, i.glasses.len(), i.clip))
        .collect();
    assert_eq!(
        images,
        vec![
            (0, Some(0), 0, Some(undressed_clip)),
            (1, Some(1), 0, Some(frame_clip)),
        ],
        "the seed as it is through its client's box; the refused one through the frame's clip"
    );
}

/// UB4-2's rest (W8's M5): a declared crossfade's old contents of a rounded window are drawn
/// through its client's corners before a user's shader samples them: the masked image, its
/// clip spent; if the mask cannot be drawn (the pool refuses its layer), the snapshot as it is,
/// its clip kept (the built-in crossfade rounds it as it draws), with one DEBUG line.
#[test]
fn a_declared_crossfades_old_contents_are_drawn_through_the_clients_corners() {
    use super::masked_old_contents;
    use crate::elements::layer::ClientClip;

    let clip = ClientClip {
        rect: Rectangle::new((6, 3).into(), (84, 60).into()),
        radii: Radii([0.0, 0.0, 12.0, 12.0]),
    };
    let src = Rectangle::new((6.0, 3.0).into(), (84.0, 60.0).into());
    let old = masked_old_contents("snapshot", src, clip, |snapshot, by| {
        assert_eq!(
            (*snapshot, by),
            ("snapshot", clip),
            "the snapshot through its clip"
        );
        Ok::<_, &str>("masked")
    });
    assert_eq!(
        (old.image, old.clip),
        ("masked", None),
        "drawn through its corners"
    );

    let (old, log) = capture(|| {
        masked_old_contents("snapshot", src, clip, |_, _| {
            Err::<&str, _>("the pool refused the layer")
        })
    });
    assert_eq!(
        (old.image, old.clip),
        ("snapshot", Some(clip)),
        "as it is, its clip kept"
    );
    let lines = log.lines(
        "a crossfade's old contents cannot be drawn through the window's corners: as they are",
    );
    assert_eq!(lines.len(), 1, "one line: {lines:?}");
    assert_eq!(lines[0].level, tracing::Level::DEBUG);
}

/// W8-R3#6's second half: the old contents drawn through the client's corners are clear
/// outside its client box (whole px of the image), so the crossfade samples that box, not the
/// window's geometry where the image holds it (in fractional px: a geometry 4.5 logical px into
/// the image at 1.5 lies at 6.75, its box snapped to 7; or its far edge rounds down: 801
/// logical px at 1.25 end at 1001.25, the box at 1001), whose part of a pixel past the box
/// would fade in clear. The snapshot as it is (its mask refused) keeps the geometry's part,
/// which the built-in crossfade rounds.
#[test]
fn a_masked_old_image_is_sampled_over_its_client_box() {
    use super::{OldContents, masked_old_contents};
    use crate::elements::layer::ClientClip;

    let clip = ClientClip {
        rect: Rectangle::new((7, 3).into(), (84, 60).into()),
        radii: Radii([0.0, 0.0, 12.0, 12.0]),
    };
    let geometry = Rectangle::new((6.75, 3.0).into(), (84.0, 60.0).into());
    assert_eq!(
        masked_old_contents("snapshot", geometry, clip, |_, _| Ok::<_, &str>("masked")),
        OldContents {
            image: "masked",
            src: Rectangle::new((7.0, 3.0).into(), (84.0, 60.0).into()),
            clip: None,
        },
        "masked: its client box"
    );
    assert_eq!(
        masked_old_contents("snapshot", geometry, clip, |_, _| Err::<&str, _>("refused")),
        OldContents {
            image: "snapshot",
            src: geometry,
            clip: Some(clip),
        },
        "as it is: the geometry's part"
    );
    // HM-4 of chapter 151's CP3 review: at 1.25 a geometry 801 logical px wide ends at 1001.25
    // where its client box, snapped, ends at 1001 (a .25 edge rounds down): the size half.
    let wide = ClientClip {
        rect: Rectangle::new((0, 0).into(), (1001, 750).into()),
        radii: Radii([12.0; 4]),
    };
    let geometry = Rectangle::new((0.0, 0.0).into(), (1001.25, 750.0).into());
    assert_eq!(
        masked_old_contents("snapshot", geometry, wide, |_, _| Ok::<_, &str>("masked")).src,
        Rectangle::new((0.0, 0.0).into(), (1001.0, 750.0).into()),
        "masked: its client box, not the geometry's fractional size"
    );
}

/// W8-R3#12 (UB4-7's rest), the CPU form of the refused ghost's GPU test: a dressed ghost of a
/// rounded window whose composition the pool refuses keeps its copy and the frame's client box
/// (`seeds_imaged`), and the scene draws that copy as one plane of the box through its corners
/// (`ghost_elements`); a composed one is drawn whole, as a ghost's image. Pins the clip the
/// refusal carries (a refusal and a success look alike on the GPU).
#[test]
fn a_refused_ghost_seed_alone_draws_a_clipped_plane() {
    use crate::elements::color::SceneColor;
    use crate::elements::effect::SnapshotKey;
    use crate::elements::layer::ClientClip;
    use crate::elements::scene::ghost_elements;
    use crate::elements::scene::{EffectNamespace, OutputElement, SceneGhost, SceneSnapshot};
    use crate::input::OutputId;

    let radii = Radii([0.0, 0.0, 12.0, 12.0]);
    let tree = (ORIGIN.0 + INSETS.left as i32, ORIGIN.1 + INSETS.top as i32);
    let rounded = latest(false).with_client_clip(Some(ClientClip {
        rect: Rectangle::new(tree.into(), SIZE.into()),
        radii,
    }));
    let dressed = || {
        GhostDecoration::of::<RecordingRenderer>(
            window(),
            Some(&rounded),
            Scale120::ONE,
            surfaces(),
            true,
            geometry(),
        )
        .expect("dressed")
    };
    let frame_clip = dressed().client.expect("the frame's clip in its image");
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    let (copy, composed) = (SnapshotKey(9501), SnapshotKey(9502));
    let out = OutputFrame::new(
        koke_geom::Point::new(0, 0),
        Size::new(640, 480).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("an output");
    let drawn_of = |refused: bool| {
        let images = seeds_imaged(
            &mut (),
            vec![WaitingSeed {
                what: (),
                seed: SnapshotSeed::of_solids(&[(surfaces(), white)], 1.0).expect("a seed"),
                decoration: Some(dressed()),
                clip: None,
                masked: false,
            }],
            |_: &mut (), _: &(), _| Some(copy),
            |_: &mut (), _: &SnapshotKey, _| {
                if refused {
                    Err("the pool is over its budget")
                } else {
                    Ok(composed)
                }
            },
            |_: &mut (), _: &SnapshotKey, _| Vec::new(),
        );
        let [image] = images.as_slice() else {
            panic!("one image: {images:?}");
        };
        let key = image.image.expect("an image");
        let mut renderer = RecordingRenderer::new();
        renderer.add_snapshot(key, (200, 150).into());
        let scene = SceneSnapshot {
            ghosts: vec![SceneGhost {
                key,
                id: Id::new(),
                content: (200, 150).into(),
                drawn: Rect::new(
                    koke_geom::Point::new(100.0, 50.0),
                    koke_geom::Size::new(200.0, 150.0).expect("a size"),
                )
                .expect("a rectangle"),
                alpha: 1.0,
                decodes: Vec::new(),
                glass: Default::default(),
                clip: image.clip,
                look: None,
                hidden: None,
            }],
            effects: EffectNamespace::of(OutputId(3)),
            ..SceneSnapshot::default()
        };
        let elements = ghost_elements(&mut renderer, &scene, &out, &SceneColor::default()).elements;
        let drawn: Vec<_> = (elements.iter())
            .map(|e| match e {
                OutputElement::Picture(plane) => Some(plane.src()),
                OutputElement::Ghost(_) => None,
                other => panic!("a ghost's element: {other:?}"),
            })
            .collect();
        (key, drawn)
    };

    let (key, drawn) = drawn_of(true);
    let rect = frame_clip.rect;
    assert_eq!(
        (key, drawn),
        (
            copy,
            vec![Some(Rectangle::new(
                (f64::from(rect.loc.x), f64::from(rect.loc.y)).into(),
                (f64::from(rect.size.w), f64::from(rect.size.h)).into(),
            ))]
        ),
        "refused: its copy, one plane of the frame's client box"
    );
    assert_eq!(
        drawn_of(false),
        (composed, vec![None]),
        "composed: the image whole"
    );
}
