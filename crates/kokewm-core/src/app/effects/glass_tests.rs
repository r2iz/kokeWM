// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U8 and its notes; 4.3a "ガラスと中身" and "ぼかしの落とし", 4.11's blur row;
//! C-45): the decorations' glasses through the app's draw path, with real clients' surfaces:
//! the output frame's [`AeroFrame`] (`State::glass_frame`), each window's cover from its own
//! surfaces as the scene has them, the area taken from the frontmost window down, the
//! glasses past it kept to draw their kept blur and told (judgment-log 131, 134), a stale one
//! let blur again in turn ahead of those in front of it, none kept while the blur falls back,
//! the root's fill around the client for `under_client: false`, and after the frame the
//! glasses of a closed window forgotten, the counts told (kept apart from tint alone), a redraw
//! asked while a glass is stale, and a failed allocation of the blur's images falling back to
//! the tint.

use std::sync::Arc;

use koke_geom::{GlobalLogical, Point, Rect};
use koke_gpu::{GpuError, MemoryCategory};
use koke_render::ops::GlassId;
use koke_render::{GlassStats, RenderError};
use koke_resource::census::Census;
use koke_ui::{
    Backdrop, Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, Insets,
    LayoutInput, Length, Node, PointerState, Selection, Sides, Style, Tree, WindowFacts,
    WindowSize, layout,
};
use smithay::backend::renderer::damage::Error as DamageError;
use smithay::utils::{Physical, Rectangle, Scale};
use wayland_client::protocol::wl_shm;

use super::{BlurState, FallbackReason, PastAreaCounts, SceneGlasses};
use crate::app::policy::bridge::Effect;
use crate::app::policy::images::{ImageBudget, ImageStore};
use crate::app::presentation::{FrameId, Redraw};
use crate::app::ui::paint::decorations::{UiPaint, UiShows};
use crate::app::ui::paint::frames::{AtRest, attach};
use crate::app::ui::paint::images::ImageCopy;
use crate::app::ui::paint::testing::RecordingStore;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::testing::library;
use crate::elements::effect::SdfShape;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneSnapshot};
use crate::elements::ui::UiPiece;
use crate::elements::ui::aero::{ClientCover, GlassArea, GlassDrawn, GlassRights, KeptReport};
use crate::output::PresentError;
use crate::output::render_state::FrameError;
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};
use crate::vk_smithay::error::VkSmithayError;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The decoration's insets: a bar of 24 above the client, a frame of 6 around the rest.
const INSETS: Insets = Insets {
    top: 24,
    right: 6,
    bottom: 6,
    left: 6,
};

/// A glass decoration for a client of `size`: its root a backdrop of `radius` (tinted, leaving
/// the client out if `under_client` is false) and a fill of `fill` if any, around a bar and
/// the client area.
pub(crate) fn glass_decoration(
    size: (u32, u32),
    radius: f32,
    under_client: Option<bool>,
    fill: Option<Color>,
) -> UiSceneRevision {
    tinted_glass_decoration(size, radius, Color(0x3040_6080), under_client, fill)
}

/// [`glass_decoration`] with a backdrop's tint of `tint` (`Color(0)`: a clear glass, its blur
/// alone).
pub(crate) fn tinted_glass_decoration(
    size: (u32, u32),
    radius: f32,
    tint: Color,
    under_client: Option<bool>,
    fill: Option<Color>,
) -> UiSceneRevision {
    glass_decoration_of(size, radius, tint, under_client, fill, None)
}

/// [`tinted_glass_decoration`] (its glass around and under the client) whose top bar is
/// filled with `bar` over the glass: something besides the glass that an image holds (a
/// closing window's ghost's: judgment-log 139).
#[cfg(feature = "gpu-tests")]
pub(crate) fn barred_glass_decoration(
    size: (u32, u32),
    radius: f32,
    tint: Color,
    bar: Color,
) -> UiSceneRevision {
    glass_decoration_of(size, radius, tint, None, None, Some(bar))
}

/// The glass decorations' tree: a root of the backdrop over the client, its top bar filled
/// with `bar` if any.
fn glass_decoration_of(
    (width, height): (u32, u32),
    radius: f32,
    tint: Color,
    under_client: Option<bool>,
    fill: Option<Color>,
    bar: Option<Color>,
) -> UiSceneRevision {
    let bar = Node::new(2, Content::Box).with_style(Style {
        height: Some(Length::Px(24.0)),
        fill: bar.map(Fill::Solid),
        ..Style::default()
    });
    let area = Node::new(3, Content::ClientArea).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    let root = Node::boxed(1, vec![bar, area]).with_style(Style {
        direction: Some(Direction::Column),
        padding: Some(Sides {
            top: 0.0,
            right: 6.0,
            bottom: 6.0,
            left: 6.0,
        }),
        backdrop: Some(Backdrop {
            blur_radius: radius,
            saturation: None,
            tint,
            under_client,
        }),
        fill: fill.map(Fill::Solid),
        ..Style::default()
    });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: INSETS,
            root,
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let facts = WindowFacts::default();
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize { width, height },
        &FixedAdvance::default(),
    );
    let laid = layout(&input);
    UiSceneRevision::new(tree, selection, laid, &facts)
}

/// A toplevel kokeWM decorates, mapped with `contents` at (`x`, `y`) (its geometry's
/// corner); its window.
fn map(
    fixture: &mut Fixture,
    client: &mut TestClient,
    contents: ShmContents,
    at: (f64, f64),
) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, contents)
        .expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    let id = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("a window");
    place(fixture, id, at);
    (toplevel, id)
}

/// Moves window `id`'s frame to `at`, at its size, as a policy's place command does.
fn place(fixture: &mut Fixture, id: WindowId, at: (f64, f64)) {
    let state = fixture.state_mut();
    let rect = state.windows().rect(id).expect("a frame");
    let to = Rect::new(Point::new(at.0, at.1), rect.size()).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, to)));
}

/// The size of window `id`'s geometry.
fn size_of(fixture: &Fixture, id: WindowId) -> (u32, u32) {
    let size = fixture
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .geometry()
        .size;
    (size.w as u32, size.h as u32)
}

/// The draw path of a test, of the recording renderer's textures.
struct Draw {
    paint: UiPaint<RecordingTexture>,
    images: ImageStore<ImageCopy<RecordingTexture>>,
    store: RecordingStore,
    /// Its latest scene's frame: each window's area of the glasses that blurred, and the
    /// glasses made and admitted.
    areas: Vec<(WindowId, GlassArea)>,
    made: KeptReport,
}

impl Draw {
    fn new() -> Self {
        let census = Census::default();
        Self {
            paint: UiPaint::new(&census, library()),
            images: ImageStore::new(&census, ImageBudget::PLAN),
            store: RecordingStore::default(),
            areas: Vec::new(),
            made: KeptReport::default(),
        }
    }

    /// Shows `revision` on `window`, as the app publishes it (to its draw path, whose scene
    /// then carries the window's UI decoration, and to the test's).
    fn show(&mut self, fixture: &mut Fixture, window: WindowId, revision: UiSceneRevision) {
        fixture
            .state_mut()
            .ui_paint
            .published(window, Some(UiShows::Decoration(revision.clone())));
        self.paint
            .published(window, Some(UiShows::Decoration(revision)));
    }

    /// The fixture's output scene, its decorations' pieces made as the runtime makes them:
    /// with the frame the state gives the output (`State::glass_frame`), whose glasses that
    /// blurred go to the effects.
    fn scene(&mut self, fixture: &mut Fixture) -> SceneSnapshot {
        self.scene_drawn(fixture, |_| {})
    }

    /// [`Self::scene`], with what fx does to its windows set by `look` first.
    fn scene_drawn(
        &mut self,
        fixture: &mut Fixture,
        look: impl FnOnce(&mut SceneSnapshot),
    ) -> SceneSnapshot {
        let id = fixture.output_id();
        let out = fixture.state().output_frame(id).expect("the output");
        let mut scene = fixture.state_mut().scene_for(id);
        look(&mut scene);
        let size = out.physical_size();
        let mut frame = fixture.state_mut().glass_frame(
            id,
            (size.w(), size.h()).into(),
            crate::elements::ui::aero::BackdropTable::default(),
        );
        attach(
            &mut self.paint,
            &mut self.images,
            &self.store,
            id,
            &out,
            &mut scene,
            &AtRest,
            Some(&mut frame),
        );
        self.areas = frame.areas();
        self.made = frame.kept_report();
        fixture.state_mut().effects.glasses_made(id, frame);
        scene
    }
}

/// The pieces of `window`'s decoration in `scene`.
fn pieces_of(scene: &SceneSnapshot, window: WindowId) -> &[UiPiece<RecordingTexture>] {
    scene
        .windows
        .iter()
        .filter_map(|w| w.decoration.as_ref().map(|d| &d.ui))
        .find(|ui| ui.window == window)
        .and_then(|ui| ui.pieces.as_ref())
        .and_then(|p| p.downcast_ref::<Vec<UiPiece<RecordingTexture>>>())
        .expect("the window's pieces")
}

/// The regions `window`'s glass blurs in `scene`, if it may blur anew.
fn glass_regions(scene: &SceneSnapshot, window: WindowId) -> Option<Vec<Rectangle<i32, Physical>>> {
    pieces_of(scene, window).iter().find_map(|p| match p {
        UiPiece::Glass(g) if g.blurs_anew() => Some(g.blurs().iter().map(|b| b.region).collect()),
        _ => None,
    })
}

/// What `window`'s glass may do in `scene` (judgment-log 134), if it has one.
fn glass_rights(scene: &SceneSnapshot, window: WindowId) -> Option<GlassRights> {
    pieces_of(scene, window).iter().find_map(|p| match p {
        UiPiece::Glass(g) => Some(g.rights()),
        _ => None,
    })
}

/// The glass ids of `window`'s glass in `scene` (whatever it may do).
fn glass_ids(scene: &SceneSnapshot, window: WindowId) -> Vec<u64> {
    pieces_of(scene, window)
        .iter()
        .filter_map(|p| match p {
            UiPiece::Glass(g) => Some(g.glass_ids().collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// A glass that draws the blur it kept (past the output's blur area).
const KEPT: GlassRights = GlassRights::KeptOnly { draws_stale: true };

/// Where `window`'s client surface lies on the fixture's output (its main surface's element).
fn client_rect(
    fixture: &mut Fixture,
    scene: &SceneSnapshot,
    window: WindowId,
) -> Rectangle<i32, Physical> {
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let w = scene
        .windows
        .iter()
        .find(|w| w.decoration.as_ref().map(|d| &d.ui).map(|u| u.window) == Some(window))
        .expect("the window");
    let loc = w.tree_origin(&out).expect("placed");
    let size = w.window.geometry().size;
    Rectangle::new(loc, (size.w, size.h).into())
}

/// The windows' decorated box at `client` (the insets around it).
fn box_around(client: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
    Rectangle::new(
        (client.loc.x - 6, client.loc.y - 24).into(),
        (client.size.w + 12, client.size.h + 30).into(),
    )
}

/// What a glass made mapped with its window blurs where fx draws the window where it rests (the
/// identity map): its decorated box `rect` and a pixel around it, as its tint's element covers
/// it (judgment-log 136: the whole piece of a mapped glass).
fn mapped_at_rest(rect: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
    Rectangle::new(
        (rect.loc.x - 1, rect.loc.y - 1).into(),
        (rect.size.w + 2, rect.size.h + 2).into(),
    )
}

/// C-45: a translucent client (an ARGB buffer without an opaque region) leaves nothing out:
/// the glass blurs its whole box, under the client too (the user's default).
#[test]
fn a_translucent_window_s_glass_blurs_under_all_of_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_t, window) = map(&mut fixture, &mut client, ShmContents::Zero, (100.0, 100.0));
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    let scene = draw.scene(&mut fixture);
    let client = client_rect(&mut fixture, &scene, window);
    let regions = glass_regions(&scene, window).expect("the glass blurs");
    assert_eq!(regions, [box_around(client)], "{client:?}");
}

/// C-45 through the app: over a buffer without alpha (XRGB) the glass is the frame alone;
/// its pieces leave the client's surface out.
#[test]
fn over_an_alpha_less_window_the_glass_is_the_frame_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_t, window) = map(
        &mut fixture,
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
        (100.0, 100.0),
    );
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    let scene = draw.scene(&mut fixture);
    let client = client_rect(&mut fixture, &scene, window);
    let regions = glass_regions(&scene, window).expect("the glass blurs");
    assert_frame_alone(&regions, client);
}

/// C-45's `glass_is_painted_under_an_alpha_modified_xrgb_window` through the app
/// (wp_alpha_modifier_v1): the same XRGB window at half its alpha covers nothing, so the glass
/// blurs under all of it; at an alpha of 1 again it is the frame alone.
#[test]
fn glass_is_painted_under_an_alpha_modified_xrgb_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (toplevel, window) = map(
        &mut fixture,
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
        (100.0, 100.0),
    );
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    let mut fade = |fixture: &mut Fixture, factor: u32| {
        client
            .set_alpha_multiplier(toplevel, factor)
            .expect("the alpha modifier");
        client.commit(toplevel).expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
    };
    fade(&mut fixture, u32::MAX / 2);
    let faded = draw.scene(&mut fixture);
    let client_at = client_rect(&mut fixture, &faded, window);
    assert_eq!(
        glass_regions(&faded, window).expect("the glass blurs"),
        [box_around(client_at)],
        "under all of the faded window"
    );
    fade(&mut fixture, u32::MAX);
    let whole = draw.scene(&mut fixture);
    assert_frame_alone(
        &glass_regions(&whole, window).expect("the glass blurs"),
        client_at,
    );
}

/// C-45's CP-M6-0 cases (J-4919's appendix-C gap): over an opaque window (an XRGB buffer)
/// that fx draws faded (a fade's opacity) or bent (squeezed half way), nothing of the client
/// surely covers the glass, which blurs under all of it (faded, as a glass made mapped with
/// the window: its tint's reach; judgment-log 136); drawn as it is again, the frame alone.
#[test]
fn glass_is_painted_under_a_fading_window_and_a_bent_window() {
    use crate::fx::{Squeeze, VisualState};
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_t, window) = map(
        &mut fixture,
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
        (100.0, 100.0),
    );
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    let as_it_is = draw.scene(&mut fixture);
    let client_at = client_rect(&mut fixture, &as_it_is, window);
    assert_frame_alone(
        &glass_regions(&as_it_is, window).expect("the glass blurs"),
        client_at,
    );
    type Look = fn(VisualState) -> VisualState;
    let looks: [(&str, Look, i32); 2] = [
        ("fading", |v| VisualState { alpha: 0.5, ..v }, 1),
        (
            "bent",
            |v| VisualState {
                squeeze: Some(Squeeze {
                    into: v.rest,
                    t: 0.5,
                }),
                ..v
            },
            // The cells of the mesh its edges touch.
            6,
        ),
    ];
    for (what, look, past) in looks {
        let drawn = draw.scene_drawn(&mut fixture, |scene| {
            for w in &mut scene.windows {
                let size = w.window.geometry().size;
                let size =
                    koke_geom::Size::new(f64::from(size.w), f64::from(size.h)).expect("a size");
                let rest = Rect::new(w.loc, size).expect("a frame");
                w.visual = Some(look(VisualState::identity(rest)));
            }
        });
        let under = box_around(client_at);
        let most = Rectangle::new(
            (under.loc.x - past, under.loc.y - past).into(),
            (under.size.w + 2 * past, under.size.h + 2 * past).into(),
        );
        let made = glass_regions(&drawn, window).expect("the glass blurs");
        let [region] = made[..] else {
            panic!("the {what} window's glass is one: {made:?}");
        };
        assert!(
            region.contains_rect(under) && most.contains_rect(region),
            "under all of the {what} window: {region:?}, {under:?}"
        );
    }
    let again = draw.scene(&mut fixture);
    assert_frame_alone(
        &glass_regions(&again, window).expect("the glass blurs"),
        client_at,
    );
}

/// C-45 through the app: an opaque region over the whole surface (an ARGB buffer) leaves the
/// client out the same way; one over a part of it leaves that part out only.
#[test]
fn over_an_opaque_region_the_glass_is_the_frame_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (toplevel, window) = map(
        &mut fixture,
        &mut client,
        ShmContents::White {
            width: 120,
            height: 80,
        },
        (100.0, 100.0),
    );
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    let unsure = draw.scene(&mut fixture);
    let client_at = client_rect(&mut fixture, &unsure, window);
    assert_eq!(
        glass_regions(&unsure, window).expect("the glass blurs"),
        [box_around(client_at)],
        "an alpha channel and no opaque region: not sure"
    );

    // Smithay takes a surface's opaque region in with a new buffer (or view) only, so that
    // the cover is what its elements report.
    let white = ShmContents::White {
        width: 120,
        height: 80,
    };
    client
        .set_opaque_region(toplevel, [0, 0, 120, 80], &[])
        .expect("an opaque region");
    client.attach_shm(toplevel, white).expect("a buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let opaque = draw.scene(&mut fixture);
    assert_frame_alone(
        &glass_regions(&opaque, window).expect("the glass blurs"),
        client_at,
    );

    client
        .set_opaque_region(toplevel, [0, 0, 120, 40], &[])
        .expect("an opaque region");
    client.attach_shm(toplevel, white).expect("a buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let half = draw.scene(&mut fixture);
    let regions = glass_regions(&half, window).expect("the glass blurs");
    let top = Rectangle::new(client_at.loc, (120, 40).into());
    let bottom = Rectangle::new(
        (client_at.loc.x, client_at.loc.y + 40).into(),
        (120, 40).into(),
    );
    assert!(regions.iter().all(|r| !r.overlaps(top)), "{regions:?}");
    assert!(regions.iter().any(|r| r.overlaps(bottom)), "{regions:?}");
}

/// `regions` cover the box around `client` but the client itself.
fn assert_frame_alone(regions: &[Rectangle<i32, Physical>], client: Rectangle<i32, Physical>) {
    assert!(regions.len() > 1, "{regions:?}");
    assert!(
        regions.iter().all(|r| !r.overlaps(client)),
        "{regions:?} over {client:?}"
    );
    let left = Rectangle::subtract_rects_many([box_around(client)], regions.iter().copied());
    assert_eq!(left, [client], "{regions:?}");
}

/// The cover is taken where the scene is made, from the window's surfaces' state; it is what
/// the frame's elements of those surfaces report opaque, at a fractional scale and with a
/// subsurface (an alpha-less one) and an opaque region (pinning m6-plan U8F's choice: the
/// scene's cover, J-4433).
#[test]
fn the_scene_s_cover_is_what_the_frame_s_surfaces_report() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (toplevel, window) = map(
        &mut fixture,
        &mut client,
        ShmContents::White {
            width: 120,
            height: 80,
        },
        (101.0, 67.0),
    );
    client
        .set_opaque_region(toplevel, [3, 5, 70, 41], &[[10, 10, 7, 7]])
        .expect("an opaque region");
    client
        .attach_shm(
            toplevel,
            ShmContents::White {
                width: 120,
                height: 80,
            },
        )
        .expect("a buffer");
    let sub = client
        .create_subsurface(toplevel, (37, 23))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(sub, ShmContents::PatternIn(wl_shm::Format::Xrgb8888))
        .expect("the subsurface's buffer");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    assert_eq!(out.scale().as_f64(), 1.5, "the fractional output");
    let scene = fixture.state_mut().scene_for(id);
    let w = scene
        .windows
        .iter()
        .find(|w| w.window.toplevel().is_some())
        .expect("the window");
    let scene_cover = ClientCover::of_rects(w.surely_covered(&out));
    assert!(!scene_cover.rects().is_empty());

    let drawn = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &out,
        &mut OverlayCache::new(),
    )
    .expect("the elements");
    let surfaces: Vec<_> = drawn
        .elements
        .iter()
        .filter(|e| {
            matches!(
                e,
                OutputElement::Surface(_) | OutputElement::ColorSurface(_)
            )
        })
        .collect();
    assert_eq!(
        surfaces.len(),
        2,
        "the toplevel's surface and its subsurface"
    );
    let frame_cover = ClientCover::of_elements(surfaces, Scale::from(1.5));
    let area = |c: &ClientCover| -> Vec<Rectangle<i32, Physical>> {
        let mut rects = c.rects().to_vec();
        rects.sort_by_key(|r| (r.loc.y, r.loc.x, r.size.w, r.size.h));
        rects
    };
    assert_eq!(area(&scene_cover), area(&frame_cover));
    let _ = window;
}

/// Judgment-log 131 (m6-plan 4.11's note of 2026-11-24): the output's blur area (twice its
/// pixels) goes to the frontmost glasses first, the order the pieces are made in (front to
/// back, for the draw operations): of three large windows, the frontmost keeps its blur and
/// the lowest's glass draws only the blur it kept (judgment-log 134).
#[test]
fn the_frontmost_window_s_glass_takes_the_area_first() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (scene, order) = three_large_glasses(&mut fixture, &mut client, &mut Draw::new());
    let rights: Vec<Option<GlassRights>> = order.iter().map(|&w| glass_rights(&scene, w)).collect();
    assert_eq!(
        rights,
        [
            Some(GlassRights::Blurs),
            Some(GlassRights::Blurs),
            Some(KEPT)
        ],
        "front to back: {order:?}"
    );
    // Its tint is drawn all the same.
    assert!(
        pieces_of(&scene, order[2])
            .iter()
            .any(|p| matches!(p, UiPiece::Shape { .. }))
    );
}

/// Judgment-log 131 (J-9087, the review's M2), 136 (J-10228, J-10239): the glasses the frame
/// draws take the area before those it does not. While fx bends the frontmost window at an alpha
/// of 0, nothing of it is seen: its glass goes last (past the area: it draws only the blur it
/// kept, judgment-log 134), and the two windows under it keep their blur. Faded where it rests
/// (as the opacity's wheel leaves it), its glass is drawn with it at its alpha and goes first,
/// as at rest; so does it turned (wrot's turn), and bent on a mesh, under its bent layer,
/// whether a user's shader draws the mesh or not.
#[test]
fn a_glass_the_frame_does_not_draw_takes_the_area_last() {
    use crate::fx::{ShaderDrawn, ShaderLook, Squeeze, VisualState};
    use koke_render::{UserDrawKey, UserVertex, ops::UserValues};
    fn users_mesh_shader() -> ShaderLook {
        ShaderLook {
            key: [9; 32],
            effect: 1,
            values: Vec::new(),
            time: 0.25,
            second: None,
            drawn: Some(ShaderDrawn {
                pipeline: UserDrawKey {
                    shader: [9; 32],
                    vertex: UserVertex::Mesh,
                },
                values: UserValues::packed(&[], &[], UserVertex::Mesh).expect("no values"),
            }),
        }
    }
    type Look = fn(VisualState) -> VisualState;
    const BLURS: GlassRights = GlassRights::Blurs;
    let looks: [(&str, Look, [GlassRights; 3]); 5] = [
        (
            "faded",
            |v| VisualState { alpha: 0.5, ..v },
            [BLURS, BLURS, KEPT],
        ),
        (
            "turned",
            |v| VisualState { rotation: 0.4, ..v },
            [BLURS, BLURS, KEPT],
        ),
        (
            "unseen",
            |v| VisualState {
                squeeze: Some(Squeeze {
                    into: v.rest,
                    t: 0.5,
                }),
                alpha: 0.0,
                ..v
            },
            [KEPT, BLURS, BLURS],
        ),
        (
            "bent",
            |v| VisualState {
                squeeze: Some(Squeeze {
                    into: v.rest,
                    t: 0.5,
                }),
                ..v
            },
            [BLURS, BLURS, KEPT],
        ),
        (
            "shaded",
            |v| VisualState {
                squeeze: Some(Squeeze {
                    into: v.rest,
                    t: 0.5,
                }),
                shader: Some(users_mesh_shader()),
                ..v
            },
            [BLURS, BLURS, KEPT],
        ),
    ];
    for (what, look, expected) in looks {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let mut draw = Draw::new();
        let (_, order) = three_large_glasses(&mut fixture, &mut client, &mut draw);
        let front = order[0];
        let scene = draw.scene_drawn(&mut fixture, |scene| {
            for w in &mut scene.windows {
                if w.decoration.as_ref().map(|d| d.ui.window) != Some(front) {
                    continue;
                }
                let size = w.window.geometry().size;
                let size =
                    koke_geom::Size::new(f64::from(size.w), f64::from(size.h)).expect("a size");
                let rest = Rect::new(w.loc, size).expect("a frame");
                w.visual = Some(look(VisualState::identity(rest)));
            }
        });
        let rights: Vec<Option<GlassRights>> =
            order.iter().map(|&w| glass_rights(&scene, w)).collect();
        assert_eq!(
            rights,
            expected.map(Some),
            "the {what} front window: {order:?}"
        );
        let tinted = order[expected
            .iter()
            .position(|r| *r == KEPT)
            .expect("one past the area")];
        assert!(
            pieces_of(&scene, tinted)
                .iter()
                .any(|p| matches!(p, UiPiece::Shape { .. })),
            "the {what} front window: the tint drawn all the same"
        );
    }
}

/// Where window `w` of a scene rests: its geometry at its place.
fn rest_of(w: &crate::elements::scene::SceneWindow) -> Rect<f64, GlobalLogical> {
    let size = w.window.geometry().size;
    let size = koke_geom::Size::new(f64::from(size.w), f64::from(size.h)).expect("a size");
    Rect::new(w.loc, size).expect("a frame")
}

/// `rest` scaled by `k` about its middle, then moved by (`dx`, `dy`): where fx draws a frame
/// it zooms and moves.
fn zoomed_rect(
    rest: Rect<f64, GlobalLogical>,
    k: f64,
    dx: f64,
    dy: f64,
) -> Rect<f64, GlobalLogical> {
    let (w, h) = (rest.width() * k, rest.height() * k);
    let (mx, my) = (
        rest.left() + rest.width() / 2.0 + dx,
        rest.top() + rest.height() / 2.0 + dy,
    );
    Rect::from_edges(mx - w / 2.0, my - h / 2.0, mx + w / 2.0, my + h / 2.0).expect("a frame")
}

/// Where `rect` is drawn while fx draws the frame resting at `rest` at `drawn` (scaled about
/// the rest's middle and moved, not turned).
fn mapped_rect(
    rect: Rect<f64, GlobalLogical>,
    rest: Rect<f64, GlobalLogical>,
    drawn: Rect<f64, GlobalLogical>,
) -> Rect<f64, GlobalLogical> {
    let (kx, ky) = (drawn.width() / rest.width(), drawn.height() / rest.height());
    let at = |x: f64, y: f64| {
        (
            drawn.left() + drawn.width() / 2.0 + kx * (x - rest.left() - rest.width() / 2.0),
            drawn.top() + drawn.height() / 2.0 + ky * (y - rest.top() - rest.height() / 2.0),
        )
    };
    let (l, t) = at(rect.left(), rect.top());
    let (r, b) = at(rect.right(), rect.bottom());
    Rect::from_edges(l, t, r, b).expect("a mapped box")
}

/// The decorated box around a frame at `rest` (the insets around it).
fn decorated(rest: Rect<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(
        rest.left() - f64::from(INSETS.left),
        rest.top() - f64::from(INSETS.top),
        rest.right() + f64::from(INSETS.right),
        rest.bottom() + f64::from(INSETS.bottom),
    )
    .expect("a box")
}

/// `regions` (the fixture's output's physical px, at scale 1 at the origin) cover `mapped` and
/// reach at most 3 px past it (its shape's reach, a pixel around it before and after the map,
/// in whole px): what a glass blurs where fx draws its box, at a scale of 1 or less.
fn assert_over(regions: &[Rectangle<i32, Physical>], mapped: Rect<f64, GlobalLogical>) {
    let [region] = regions else {
        panic!("one whole piece: {regions:?}");
    };
    let (l, t) = (f64::from(region.loc.x), f64::from(region.loc.y));
    let (r, b) = (l + f64::from(region.size.w), t + f64::from(region.size.h));
    assert!(
        l <= mapped.left() && t <= mapped.top() && r >= mapped.right() && b >= mapped.bottom(),
        "{region:?} covers {mapped:?}"
    );
    assert!(
        l >= mapped.left() - 3.0
            && t >= mapped.top() - 3.0
            && r <= mapped.right() + 3.0
            && b <= mapped.bottom() + 3.0,
        "{region:?} lies at {mapped:?}"
    );
}

/// Judgment-log 136 (J-10228, J-10230, J-10231; J-9087): while fx draws the frontmost window
/// mapped, scaled to 0.85 and moved, opaque (an opening window's zoom, a minimize's flight),
/// its glass is drawn with it and takes the area in its window's place, first: the lowest
/// window's glass goes past the area. It is made where fx draws the window (its decorated box
/// mapped) and the output keeps it as a glass the scene draws. So does the front window's glass
/// turned (wrot), or where a user's shader draws the window's client on its plane.
#[test]
fn a_glass_fx_draws_mapped_takes_the_area_in_its_windows_place() {
    use crate::fx::{ShaderDrawn, ShaderLook, VisualState};
    use koke_render::{UserDrawKey, UserVertex, ops::UserValues};
    fn users_plane_shader() -> ShaderLook {
        ShaderLook {
            key: [7; 32],
            effect: 1,
            values: Vec::new(),
            time: 0.25,
            second: None,
            drawn: Some(ShaderDrawn {
                pipeline: UserDrawKey {
                    shader: [7; 32],
                    vertex: UserVertex::Plane,
                },
                values: UserValues::packed(&[], &[], UserVertex::Plane).expect("no values"),
            }),
        }
    }
    fn zoomed(v: VisualState) -> VisualState {
        VisualState {
            drawn: zoomed_rect(v.rest, 0.85, -20.0, 10.0),
            ..v
        }
    }
    type Look = fn(VisualState) -> VisualState;
    const BLURS: GlassRights = GlassRights::Blurs;
    let looks: [(&str, Look, [GlassRights; 3]); 3] = [
        ("scaled", zoomed, [BLURS, BLURS, KEPT]),
        (
            "turned",
            |v| VisualState { rotation: 0.4, ..v },
            [BLURS, BLURS, KEPT],
        ),
        (
            "plane-shaded",
            |v| VisualState {
                shader: Some(users_plane_shader()),
                ..zoomed(v)
            },
            [BLURS, BLURS, KEPT],
        ),
    ];
    for (what, look, expected) in looks {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let mut draw = Draw::new();
        let (_, order) = three_large_glasses(&mut fixture, &mut client, &mut draw);
        let front = order[0];
        let mut rest = None;
        let scene = draw.scene_drawn(&mut fixture, |scene| {
            for w in &mut scene.windows {
                if w.decoration.as_ref().map(|d| d.ui.window) == Some(front) {
                    rest = Some(rest_of(w));
                    w.visual = Some(look(VisualState::identity(rest_of(w))));
                }
            }
        });
        let rights: Vec<Option<GlassRights>> =
            order.iter().map(|&w| glass_rights(&scene, w)).collect();
        assert_eq!(
            rights,
            expected.map(Some),
            "the {what} front window: {order:?}"
        );
        if what == "turned" {
            continue;
        }
        let rest = rest.expect("the front window");
        let drawn = zoomed_rect(rest, 0.85, -20.0, 10.0);
        assert_over(
            &glass_regions(&scene, front).expect("it blurs"),
            mapped_rect(decorated(rest), rest, drawn),
        );
        let ids = glass_ids(&scene, front);
        let made = draw
            .made
            .glasses
            .iter()
            .find(|g| g.ids == ids)
            .expect("the output keeps it");
        assert!(made.drawn, "a glass the scene draws: {made:?}");
    }
}

/// Judgment-log 136 (J-10236): the area of the glass of a window fx draws mapped (a minimize's
/// flight: halved and moved far) counts what the glass blurs where fx draws it, and its client
/// area mapped likewise, all of which the glass lies over: the S11 log reads the glass over its
/// own client as at rest.
#[test]
fn a_mapped_windows_glass_area_counts_its_mapped_client() {
    use crate::fx::VisualState;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let sparse = ShmContents::Sparse {
        width: 400,
        height: 300,
        stride: 400 * 4,
    };
    let (_t, window) = map(&mut fixture, &mut client, sparse, (100.0, 100.0));
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    let flight = |rest| zoomed_rect(rest, 0.5, 500.0, 350.0);
    let mut rest = None;
    let scene = draw.scene_drawn(&mut fixture, |scene| {
        for w in &mut scene.windows {
            if w.decoration.as_ref().map(|d| d.ui.window) == Some(window) {
                let at = rest_of(w);
                rest = Some(at);
                w.visual = Some(VisualState {
                    drawn: flight(at),
                    ..VisualState::identity(at)
                });
            }
        }
    });
    let rest = rest.expect("the window");
    let drawn = flight(rest);
    let regions = glass_regions(&scene, window).expect("it blurs");
    assert_over(&regions, mapped_rect(decorated(rest), rest, drawn));
    let counted = draw
        .areas
        .iter()
        .find(|(w, _)| *w == window)
        .map(|(_, a)| *a)
        .expect("its glass blurred");
    let px = |v: f64| v.round() as i32;
    let client = Rectangle::<i32, Physical>::new(
        (px(drawn.left()), px(drawn.top())).into(),
        (px(drawn.width()), px(drawn.height())).into(),
    );
    let area = |r: Rectangle<i32, Physical>| {
        u64::from(r.size.w.unsigned_abs()) * u64::from(r.size.h.unsigned_abs())
    };
    assert_eq!(
        counted.glass,
        regions.iter().copied().map(area).sum::<u64>()
    );
    assert_eq!(counted.client, area(client), "its client where fx draws it");
    assert_eq!(counted.covered, 0, "nothing sure under a visual");
    assert_eq!(
        counted.under, counted.client,
        "the glass over all of its client"
    );
}

/// `from` moved `t` of the way to `to`, each edge.
fn between(
    from: Rect<f64, GlobalLogical>,
    to: Rect<f64, GlobalLogical>,
    t: f64,
) -> Rect<f64, GlobalLogical> {
    let at = |a: f64, b: f64| a + (b - a) * t;
    Rect::from_edges(
        at(from.left(), to.left()),
        at(from.top(), to.top()),
        at(from.right(), to.right()),
        at(from.bottom(), to.bottom()),
    )
    .expect("a frame")
}

/// Judgment-log 136 (J-10234): while grid's crossfade runs, fx draws the window's frame on its
/// way from its old rectangle to where it rests now (`drawn`, between them), its decoration
/// mapped likewise: its glass is made where fx draws the frame and moves with it, and the
/// scene draws it in both of the crossfade's paths: the old and new contents mixed on one
/// plane, and the window drawn moving as it is while its raw layer is not drawn for the frame
/// (`new` `None`).
#[test]
fn a_crossfading_windows_glass_follows_its_rect() {
    use crate::elements::effect::SnapshotKey;
    use crate::elements::scene::{SceneCrossfade, SceneSample};
    use crate::elements::ui::UiElement;
    use crate::elements::ui::aero::AeroElement;
    use crate::fx::VisualState;
    use smithay::backend::renderer::element::Id;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let sparse = ShmContents::Sparse {
        width: 300,
        height: 200,
        stride: 300 * 4,
    };
    let (_t, window) = map(&mut fixture, &mut client, sparse, (400.0, 300.0));
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    let mut renderer = RecordingRenderer::new();
    let (old, new) = (SnapshotKey(9101), SnapshotKey(9102));
    renderer.add_snapshot(old, (32, 24).into());
    renderer.add_snapshot(new, (32, 24).into());
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    // Where the frame was before the change: smaller, up and to the left.
    let before = |rest: Rect<f64, GlobalLogical>| {
        Rect::from_edges(
            150.0,
            100.0,
            150.0 + rest.width() * 0.6,
            100.0 + rest.height() * 0.5,
        )
        .expect("a frame")
    };
    for (path, layered) in [
        ("mixed on one plane", true),
        ("drawn moving as it is", false),
    ] {
        let mut regions = Vec::new();
        for t in [0.25, 0.75] {
            let mut rest = None;
            let scene = draw.scene_drawn(&mut fixture, |scene| {
                for w in &mut scene.windows {
                    if w.decoration.as_ref().map(|d| d.ui.window) != Some(window) {
                        continue;
                    }
                    let at = rest_of(w);
                    rest = Some(at);
                    w.visual = Some(VisualState {
                        drawn: between(before(at), at, t),
                        crossfade: Some(t),
                        ..VisualState::identity(at)
                    });
                    let sample = |key| SceneSample {
                        key,
                        src: Rectangle::from_size((32.0, 24.0).into()),
                        revision: 1,
                        decodes: Vec::new(),
                    };
                    w.crossfade = Some(SceneCrossfade {
                        old: sample(old),
                        new: layered.then(|| sample(new)),
                        id: Id::new(),
                        t,
                        old_clip: None,
                    });
                }
            });
            let rest = rest.expect("the window");
            let drawn = between(before(rest), rest, t);
            let region = glass_regions(&scene, window).expect("it blurs");
            assert_over(&region, mapped_rect(decorated(rest), rest, drawn));
            let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
                .expect("the elements")
                .elements;
            let mixed = elements
                .iter()
                .filter(|e| matches!(e, OutputElement::Picture(_)))
                .count();
            assert_eq!(mixed, usize::from(layered), "{path} at {t}: {elements:?}");
            let glasses: Vec<Vec<Rectangle<i32, Physical>>> = elements
                .iter()
                .filter_map(|e| match e {
                    OutputElement::Ui(UiElement::Aero(a)) => Some(&**a),
                    _ => None,
                })
                .filter_map(|a| match a {
                    AeroElement::Glass(g) => Some(g.blurs()),
                    _ => None,
                })
                .map(|blurs| blurs.iter().map(|b| b.region).collect())
                .collect();
            assert_eq!(glasses.len(), 1, "{path} at {t}: its glass drawn");
            assert_eq!(glasses[0], region, "{path} at {t}: as it was made");
            regions.push(region);
        }
        assert_ne!(
            regions[0], regions[1],
            "{path}: it moves on to where it rests"
        );
    }
}

/// Judgment-log 136 (J-10235; m4-plan E15): while the fast switcher shows one window whole and
/// dims the others (to 0.7), the dimmed windows' glasses are made under fx's map of a window it
/// draws where it rests and blur at that alpha (their color's multiply is the chosen window's
/// times 0.7, the same decoration's), and the chosen window's glass lies as at rest.
#[test]
fn the_switchers_dimmed_windows_blur_at_its_alpha() {
    use crate::fx::InPlace;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let sparse = ShmContents::Sparse {
        width: 200,
        height: 150,
        stride: 200 * 4,
    };
    let windows: Vec<WindowId> = [(50.0, 60.0), (400.0, 80.0), (750.0, 100.0)]
        .into_iter()
        .map(|at| map(&mut fixture, &mut client, sparse, at).1)
        .collect();
    let mut draw = Draw::new();
    for &w in &windows {
        let revision = glass_decoration(size_of(&fixture, w), 8.0, None, None);
        draw.show(&mut fixture, w, revision);
    }
    let chosen = windows[1];
    fixture.state_mut().fx_mut().set_in_place(Some(InPlace {
        alphas: (windows.iter().copied())
            .filter(|&w| w != chosen)
            .map(|w| (w, 0.7))
            .collect(),
        front: Some(chosen),
    }));
    let scene = draw.scene(&mut fixture);
    let glass = |w: WindowId| {
        pieces_of(&scene, w)
            .iter()
            .find_map(|p| match p {
                UiPiece::Glass(g) => Some((**g).clone()),
                _ => None,
            })
            .expect("its glass")
    };
    let whole = glass(chosen);
    assert!(
        *whole.drawn() == GlassDrawn::Lying,
        "the chosen window's glass lies where it rests"
    );
    let multiply = whole.blurs()[0].multiply;
    for &w in windows.iter().filter(|&&w| w != chosen) {
        let dimmed = glass(w);
        assert!(
            dimmed.drawn().mapped().is_some(),
            "{w}: made under fx's map, dimmed"
        );
        assert_eq!(dimmed.rights(), GlassRights::Blurs, "{w}");
        for (got, whole) in dimmed.blurs()[0].multiply.iter().zip(multiply) {
            assert!(
                (got - whole * 0.7).abs() < 1e-5,
                "{w}: {got}, not {whole} × 0.7"
            );
        }
        let client = client_rect(&mut fixture, &scene, w);
        assert_eq!(
            glass_regions(&scene, w).expect("it blurs"),
            [mapped_at_rest(box_around(client))],
            "{w}: where it rests, its whole box"
        );
    }
}

/// Judgment-log 136 (the review's m3): on an output at the fractional scale of 1.5 (the user's
/// DP-2's), from a fractional place, the glass of a window fx draws zoomed and moved is drawn
/// by the scene (made under the map the scene draws the window's elements under): its element
/// is there as it was made, drawn where its tint's element is drawn (the same place), and
/// blurs what that element covers.
#[test]
fn at_a_scale_of_one_and_a_half_a_zoomed_windows_glass_is_drawn_where_its_tint_is() {
    use crate::elements::ui::UiElement;
    use crate::elements::ui::aero::AeroElement;
    use crate::fx::VisualState;
    use smithay::backend::renderer::element::Element;
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let sparse = ShmContents::Sparse {
        width: 300,
        height: 200,
        stride: 300 * 4,
    };
    let (_t, window) = map(&mut fixture, &mut client, sparse, (100.3, 80.7));
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    assert_eq!(out.scale().as_f64(), 1.5, "the fixture's first output");
    let scene = draw.scene_drawn(&mut fixture, |scene| {
        for w in &mut scene.windows {
            if w.decoration.as_ref().map(|d| d.ui.window) == Some(window) {
                let rest = rest_of(w);
                w.visual = Some(VisualState {
                    drawn: zoomed_rect(rest, 0.85, -20.3, 10.6),
                    ..VisualState::identity(rest)
                });
            }
        }
    });
    let made = glass_regions(&scene, window).expect("it blurs");
    let mut renderer = RecordingRenderer::new();
    let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    let glasses: Vec<&crate::elements::ui::aero::GlassElement> = elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Ui(UiElement::Aero(a)) => match &**a {
                AeroElement::Glass(g) => Some(g),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let [glass] = glasses[..] else {
        panic!("its glass drawn: {elements:?}");
    };
    let regions: Vec<Rectangle<i32, Physical>> = glass.blurs().iter().map(|b| b.region).collect();
    assert_eq!(regions, made, "as it was made");
    let tint = elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Ui(UiElement::Shape(s)) => Some(s),
            _ => None,
        })
        .find(|s| s.place() == glass.place())
        .unwrap_or_else(|| panic!("a tint drawn where its glass is: {elements:?}"));
    assert_eq!(
        made,
        [tint.geometry(Scale::from(1.0))],
        "it blurs what its tint covers"
    );
}

/// Three windows mapped with large glass decorations shown by `draw`, each glass about 1,130
/// × 770 px of the 1280 × 800 output (2,048,000 px of area: two windows' and not three); the
/// output's scene made once, and its decorated windows front to back.
fn three_large_glasses(
    fixture: &mut Fixture,
    client: &mut TestClient,
    draw: &mut Draw,
) -> (SceneSnapshot, Vec<WindowId>) {
    let sparse = ShmContents::Sparse {
        width: 1100,
        height: 700,
        stride: 1100 * 4,
    };
    let windows: Vec<WindowId> = [(10.0, 30.0), (100.0, 40.0), (150.0, 60.0)]
        .into_iter()
        .map(|at| map(fixture, client, sparse, at).1)
        .collect();
    for &w in &windows {
        let revision = glass_decoration(size_of(fixture, w), 8.0, None, None);
        draw.show(fixture, w, revision);
    }
    let scene = draw.scene(fixture);
    let order: Vec<WindowId> = scene
        .windows
        .iter()
        .filter_map(|w| w.decoration.as_ref().map(|d| d.ui.window))
        .collect();
    assert_eq!(order.len(), 3);
    (scene, order)
}

/// Judgment-log 131, 134: a glass past the output's blur area is told: its window's first drop
/// on the output is logged once, as it draws the blur it kept, with what it reads, the area
/// left and the output's whole area, and `kokectl effects status` counts the glasses past the
/// area that draw their tint alone in the output's latest frame and in the session (none
/// here) and those that draw the blur it kept in its latest frame (the lowest's).
#[test]
fn the_glasses_past_the_area_are_logged_once_and_counted() {
    use crate::testkit::log_capture::capture;
    const PAST: &str = "a window's glass draws its tint alone: past the output's blur area";
    const KEPT_LINE: &str =
        "a window's glass draws the blur it kept, refreshed in turn: past the output's blur area";
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let mut draw = Draw::new();
    let ((scene, order), log) =
        capture(|| three_large_glasses(&mut fixture, &mut client, &mut draw));
    let (_again, again) = capture(|| draw.scene(&mut fixture));
    let [line] = log.lines(KEPT_LINE)[..] else {
        panic!("one line: {log:?}");
    };
    assert!(log.lines(PAST).is_empty(), "no tint alone: {log:?}");
    assert!(again.lines(KEPT_LINE).is_empty(), "once: {again:?}");
    let lowest = order[2].to_string();
    assert_eq!(line.field("window"), Some(lowest.as_str()), "{line:?}");
    let number = |name: &str| -> u64 {
        line.field(name)
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("no number {name} in {line:?}"))
    };
    let size = fixture
        .state()
        .output_frame(fixture.output_id())
        .expect("the output")
        .physical_size();
    let pixels = u64::from(size.w().unsigned_abs()) * u64::from(size.h().unsigned_abs());
    assert_eq!(number("cap"), 2 * pixels, "{line:?}");
    assert!(number("read") > number("left"), "{line:?}");
    assert_eq!(glass_rights(&scene, order[2]), Some(KEPT));
    let told = fixture.state().blur_status();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0].1.past_area,
        PastAreaCounts {
            latest: 0,
            session: 0,
            kept: 1,
        },
        "two frames, no tint alone, the lowest's kept blur"
    );
}

/// The commit of `window`'s glass in `scene`, if it has one.
fn glass_commit(
    scene: &SceneSnapshot,
    window: WindowId,
) -> Option<smithay::backend::renderer::utils::CommitCounter> {
    use smithay::backend::renderer::element::Element;
    pieces_of(scene, window).iter().find_map(|p| match p {
        UiPiece::Glass(g) => Some(g.current_commit()),
        _ => None,
    })
}

/// `glasses` stale as the lowest window's glass of `scene` is (each piece marked `marks`).
fn stale_as(glasses: &mut Glasses, scene: &SceneSnapshot, window: WindowId, marks: u64) {
    glasses.stale = glass_ids(scene, window)
        .into_iter()
        .map(|id| (id, marks))
        .collect();
}

/// Judgment-log 134 (J-10046, J-10048; the design's G1 test): of three large windows, the
/// lowest's glass past the area draws its kept blur; once the output's scene tells it stale
/// and K attempts of the output went by, the next frame lets it blur ahead of the middle
/// one (which then draws the blur it kept), its commit moved on (Smithay asks it to capture)
/// and the middle one's the same (its rights are not in it). Before that the order stays.
#[test]
fn the_lowest_stale_window_is_admitted_next_frame_ahead_of_the_middle_one_with_a_commit_bump() {
    use super::kept::REFRESH_AFTER_FRAMES;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let mut draw = Draw::new();
    let (scene, order) = three_large_glasses(&mut fixture, &mut client, &mut draw);
    let output = fixture.output_id();
    let mut glasses = Glasses::default();
    stale_as(&mut glasses, &scene, order[2], 1);
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    let rights = |scene: &SceneSnapshot| -> Vec<Option<GlassRights>> {
        order.iter().map(|&w| glass_rights(scene, w)).collect()
    };
    let waiting = draw.scene(&mut fixture);
    let r = rights(&waiting);
    assert_eq!(r[..2], [Some(GlassRights::Blurs); 2], "not due yet");
    assert!(
        matches!(r[2], Some(GlassRights::KeptOnly { .. })),
        "not due yet: {r:?}"
    );
    for _ in 0..REFRESH_AFTER_FRAMES {
        fixture
            .state_mut()
            .aero_frame_done(output, &mut glasses, None);
    }
    let due = draw.scene(&mut fixture);
    let r = rights(&due);
    assert_eq!(r[0], Some(GlassRights::Blurs), "the front window's first");
    assert!(
        matches!(r[1], Some(GlassRights::KeptOnly { .. })),
        "the middle one draws its kept blur: {r:?}"
    );
    assert_eq!(
        r[2],
        Some(GlassRights::Blurs),
        "the lowest blurs again: {r:?}"
    );
    assert_ne!(
        glass_commit(&due, order[2]),
        glass_commit(&waiting, order[2]),
        "the lowest's commit moved on"
    );
    assert_eq!(
        glass_commit(&due, order[1]),
        glass_commit(&waiting, order[1]),
        "the middle one's did not"
    );
}

/// Judgment-log 136 (the review's M2): a glass fx draws mapped that moves (its look changes
/// from frame to frame, and no blur was kept of any of its looks) goes ahead of the stale
/// glasses whose wait is over, after the frontmost window's: of three large windows, the
/// middle one moving blurs in the frame the lowest's stale glass is due (which then draws the
/// blur it kept), and still where it moved to (its look the frame before's) it waits in its
/// place again as a resting one does: the lowest's due glass blurs ahead of it.
#[test]
fn a_moving_glass_behind_the_front_one_goes_ahead_of_the_due_stale_ones() {
    use super::kept::REFRESH_AFTER_FRAMES;
    use crate::fx::VisualState;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let mut draw = Draw::new();
    let (scene, order) = three_large_glasses(&mut fixture, &mut client, &mut draw);
    let output = fixture.output_id();
    let mut glasses = Glasses::default();
    stale_as(&mut glasses, &scene, order[2], 1);
    for _ in 0..=REFRESH_AFTER_FRAMES {
        fixture
            .state_mut()
            .aero_frame_done(output, &mut glasses, None);
    }
    let middle = order[1];
    let moved = |scene: &mut SceneSnapshot| {
        for w in &mut scene.windows {
            if w.decoration.as_ref().map(|d| d.ui.window) == Some(middle) {
                let rest = rest_of(w);
                w.visual = Some(VisualState {
                    drawn: zoomed_rect(rest, 1.0, -8.0, 0.0),
                    ..VisualState::identity(rest)
                });
            }
        }
    };
    let rights = |scene: &SceneSnapshot| -> Vec<Option<GlassRights>> {
        order.iter().map(|&w| glass_rights(scene, w)).collect()
    };
    let moving = draw.scene_drawn(&mut fixture, moved);
    let r = rights(&moving);
    assert_eq!(
        r[..2],
        [Some(GlassRights::Blurs); 2],
        "the moving one after the front one's: {r:?}"
    );
    assert!(
        matches!(r[2], Some(GlassRights::KeptOnly { .. })),
        "the due one draws the blur it kept: {r:?}"
    );
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    let still = draw.scene_drawn(&mut fixture, moved);
    let r = rights(&still);
    assert_eq!(r[0], Some(GlassRights::Blurs), "the front window's first");
    assert!(
        matches!(r[1], Some(GlassRights::KeptOnly { .. })),
        "still, it waits in its place: {r:?}"
    );
    assert_eq!(
        r[2],
        Some(GlassRights::Blurs),
        "the due one blurs again: {r:?}"
    );
}

/// One attempt of `output` as the backends end it: its glasses told (`State::aero_frame_done`),
/// then its redraw (`redraw`, `State::output_redrawn`); the redraws it asked.
fn attempt(
    fixture: &mut Fixture,
    glasses: &mut Glasses,
    redraw: Redraw,
) -> crate::app::redraw::RedrawRequests {
    let output = fixture.output_id();
    let state = fixture.state_mut();
    state.take_redraw();
    state.aero_frame_done(output, glasses, None);
    state.output_redrawn(output, redraw);
    state.take_redraw()
}

/// Judgment-log 134 (J-10050, J-10051, J-10094): after each attempt of the output that
/// submitted a frame while a glass its scene draws is stale (and can blur after the front
/// window's glasses), the output asks for its next frame at the clock's next chance (as a
/// window in motion does), not once it blurred again.
#[test]
fn a_redraw_is_asked_while_a_glass_is_stale_and_not_after_its_refresh() {
    use super::kept::REFRESH_AFTER_FRAMES;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let mut draw = Draw::new();
    let (scene, order) = three_large_glasses(&mut fixture, &mut client, &mut draw);
    let output = fixture.output_id();
    let mut glasses = Glasses::default();
    let mut frame = 0u64;
    let mut submitted = |fixture: &mut Fixture, glasses: &mut Glasses| {
        frame += 1;
        attempt(fixture, glasses, Redraw::Submitted(FrameId(frame)))
    };
    assert!(
        !submitted(&mut fixture, &mut glasses)
            .animating
            .contains(&output),
        "none stale"
    );
    stale_as(&mut glasses, &scene, order[2], 1);
    for n in 0..=REFRESH_AFTER_FRAMES {
        assert!(
            submitted(&mut fixture, &mut glasses)
                .animating
                .contains(&output),
            "attempt {n}: stale"
        );
    }
    let refreshed = draw.scene(&mut fixture);
    assert_eq!(glass_rights(&refreshed, order[2]), Some(GlassRights::Blurs));
    glasses.stale.clear();
    assert!(
        !submitted(&mut fixture, &mut glasses)
            .animating
            .contains(&output),
        "it blurred again"
    );
}

/// Judgment-log 134 (J-10094; the J-865 pattern J-1010 settled for windows in motion): an
/// attempt that showed nothing new (`Redraw::Unchanged`: on a static desktop, the attempts a
/// stale glass waits) while a glass is stale asks for the next frame at the output's next
/// refresh, as a frame callback waits for it, and not at once for the same target (a vblank
/// clock with no flip pending would draw again at once, and K would pass in one refresh).
#[test]
fn an_attempt_that_shows_nothing_new_while_a_glass_is_stale_asks_the_next_refresh_not_at_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let mut draw = Draw::new();
    let (scene, order) = three_large_glasses(&mut fixture, &mut client, &mut draw);
    let output = fixture.output_id();
    let mut glasses = Glasses::default();
    stale_as(&mut glasses, &scene, order[2], 1);
    let requests = attempt(&mut fixture, &mut glasses, Redraw::Unchanged);
    assert!(
        !requests.animating.contains(&output),
        "not at once: {requests:?}"
    );
    assert!(
        requests.frame_callbacks.contains(&output),
        "at the next refresh: {requests:?}"
    );
}

/// Judgment-log 134 (J-10057): `kokectl effects status` counts the glasses past the area that
/// drew the blur the output kept of them (in its latest frame) apart from those that drew
/// their tint alone (in its latest frame and the session): once the lowest window's kept blur
/// has been stale for KEPT_FOR, it draws its tint alone (logged once as such).
#[test]
fn the_glasses_past_the_area_are_counted_as_kept_or_tint() {
    use super::kept::KEPT_FOR;
    use crate::testkit::log_capture::capture;
    const PAST: &str = "a window's glass draws its tint alone: past the output's blur area";
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let mut draw = Draw::new();
    let (scene, order) = three_large_glasses(&mut fixture, &mut client, &mut draw);
    let output = fixture.output_id();
    let counts = |fixture: &Fixture| {
        let told = fixture.state().blur_status();
        assert_eq!(told.len(), 1, "{told:?}");
        told[0].1.past_area
    };
    assert_eq!(
        counts(&fixture),
        PastAreaCounts {
            latest: 0,
            session: 0,
            kept: 1,
        },
        "the lowest draws its kept blur"
    );
    let mut glasses = Glasses::default();
    stale_as(&mut glasses, &scene, order[2], 1);
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    std::thread::sleep(KEPT_FOR + std::time::Duration::from_millis(10));
    let (late, log) = capture(|| draw.scene(&mut fixture));
    assert_eq!(
        glass_rights(&late, order[2]),
        Some(GlassRights::KeptOnly { draws_stale: false }),
        "stale for KEPT_FOR, not due: its tints alone"
    );
    assert_eq!(
        counts(&fixture),
        PastAreaCounts {
            latest: 1,
            session: 1,
            kept: 0,
        }
    );
    assert_eq!(log.lines(PAST).len(), 1, "{log:?}");
}

/// Judgment-log 134 (J-10054): the glass a window keeps past the output's blur area is the
/// output's to forget too: once the window goes, its output's next frame forgets its kept
/// blurs (and stale marks), not only the cache's bound.
#[test]
fn a_kept_glass_of_a_window_that_goes_is_forgotten() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (scene, order) = three_large_glasses(&mut fixture, &mut client, &mut Draw::new());
    assert_eq!(glass_rights(&scene, order[2]), Some(KEPT));
    let mut kept = glass_ids(&scene, order[2]);
    assert!(!kept.is_empty(), "the lowest window's glass");
    let output = fixture.output_id();
    let mut glasses = Glasses::default();
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    assert!(glasses.forgotten.is_empty(), "the windows are there");
    // The lowest window went: the windows there are now, once a loop before the frames
    // (`State::run_ui_paint`).
    fixture
        .state_mut()
        .effects
        .follow_windows(&[order[0], order[1]]);
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    let mut forgotten = glasses.forgotten.clone();
    forgotten.sort_unstable();
    kept.sort_unstable();
    assert_eq!(forgotten, kept);
}

/// Judgment-log 134 (J-10039): while an output's blur falls back to the tint (its
/// `BlurGuard`), no glass is kept to draw a kept blur, past the area or not: every window's
/// glass is left out and its tint drawn alone.
#[test]
fn while_the_blur_falls_back_no_glass_is_kept() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let mut draw = Draw::new();
    let (scene, order) = three_large_glasses(&mut fixture, &mut client, &mut draw);
    assert_eq!(glass_rights(&scene, order[2]), Some(KEPT));
    let output = fixture.output_id();
    let oom = FrameError {
        error: PresentError::Render(Box::new(DamageError::Rendering(VkSmithayError::Render(
            RenderError::BlurImages(GpuError::OutOfMemory {
                category: MemoryCategory::EffectCache,
            }),
        )))),
        client_buffers: Vec::new(),
    };
    fixture
        .state_mut()
        .aero_frame_done(output, &mut Glasses::default(), Some(&oom));
    let fallen = draw.scene(&mut fixture);
    for &w in &order {
        assert_eq!(glass_rights(&fallen, w), None, "{w}: no glass");
        assert!(
            pieces_of(&fallen, w)
                .iter()
                .any(|p| matches!(p, UiPiece::Shape { .. })),
            "{w}: its tint"
        );
    }
}

/// A bent window's glass is drawn on its mesh from its mask (none here: its layer is stood in
/// for), a user's shader drawing it or not, and never where it lies: beside such a window, a
/// window at rest keeps its glass where it lies.
#[test]
fn a_window_at_rest_keeps_its_glass_beside_a_mesh_a_users_shader_draws() {
    use crate::elements::scene::{SceneWindow, SceneWindowLayer};
    use crate::elements::ui::UiElement;
    use crate::elements::ui::aero::AeroElement;
    use crate::fx::{ShaderDrawn, ShaderLook, Squeeze, VisualState};
    use koke_render::{UserDrawKey, UserVertex, ops::UserValues};
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::ImportMem as _;
    use smithay::backend::renderer::element::Id;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_r, resting) = map(&mut fixture, &mut client, ShmContents::Zero, (100.0, 100.0));
    let (_s, shaded) = map(&mut fixture, &mut client, ShmContents::Zero, (500.0, 300.0));
    let mut draw = Draw::new();
    for w in [resting, shaded] {
        let revision = glass_decoration(size_of(&fixture, w), 8.0, None, None);
        draw.show(&mut fixture, w, revision);
    }
    let look = ShaderLook {
        key: [9; 32],
        effect: 1,
        values: Vec::new(),
        time: 0.25,
        second: None,
        drawn: Some(ShaderDrawn {
            pipeline: UserDrawKey {
                shader: [9; 32],
                vertex: UserVertex::Mesh,
            },
            values: UserValues::packed(&[], &[], UserVertex::Mesh).expect("no values"),
        }),
    };
    let is_shaded = |w: &SceneWindow| w.decoration.as_ref().map(|d| d.ui.window) == Some(shaded);
    let mut scene = draw.scene_drawn(&mut fixture, |scene| {
        for w in scene.windows.iter_mut().filter(|w| is_shaded(w)) {
            let size = w.window.geometry().size;
            let size = koke_geom::Size::new(f64::from(size.w), f64::from(size.h)).expect("a size");
            let rest = Rect::new(w.loc, size).expect("a frame");
            w.visual = Some(VisualState {
                squeeze: Some(Squeeze {
                    into: rest,
                    t: 0.25,
                }),
                shader: Some(look.clone()),
                ..VisualState::identity(rest)
            });
        }
    });
    // Its bent layer, as `WindowLayers::attach_bent` gives it (the decorated box), stood in for.
    let mut renderer = RecordingRenderer::new();
    let (w, h) = size_of(&fixture, shaded);
    let (w, h) = (w as i32 + 12, h as i32 + 30);
    let texture = renderer
        .import_memory(
            &vec![255; usize::try_from(4 * w * h).expect("a size")],
            Fourcc::Argb8888,
            (w, h).into(),
            false,
        )
        .expect("a texture");
    let ui = scene
        .windows
        .iter_mut()
        .find(|w| is_shaded(w))
        .and_then(|w| w.decoration.as_mut())
        .map(|d| &mut d.ui)
        .expect("its UI decoration");
    ui.bent = Some(SceneWindowLayer {
        id: Id::new(),
        texture: std::rc::Rc::new(texture),
        rect: Rectangle::new((-6, -24).into(), (w, h).into()),
        scale: koke_geom::Scale120::ONE,
        revision: 1,
    });

    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    assert!(
        elements.iter().any(|e| matches!(e, OutputElement::Mesh(_))),
        "the shader's window on its mesh: {elements:?}"
    );
    let lying = elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Ui(UiElement::Aero(a)) => Some(&**a),
            _ => None,
        })
        .filter(|a| matches!(a, AeroElement::Glass(_)))
        .count();
    assert_eq!(lying, 1, "the resting window's glass: {elements:?}");
}

/// m6-plan 4.3a: the root's fill goes around the client area for `under_client: false`, as its
/// glass does, opaque nowhere; by default it is one piece under the client too.
#[test]
fn the_root_s_fill_goes_around_the_client_for_under_client_false() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_t, window) = map(&mut fixture, &mut client, ShmContents::Zero, (100.0, 100.0));
    let size = size_of(&fixture, window);
    let fill = Color(0x2040_80FF);
    let fills =
        |scene: &SceneSnapshot| -> Vec<(Option<Rect<f64, koke_geom::OutputPhysical>>, bool)> {
            pieces_of(scene, window)
                .iter()
                .filter_map(|p| match p {
                    UiPiece::Shape {
                        shape: SdfShape::Fill { color, .. },
                        clip,
                        opaque,
                        ..
                    } if color.a() >= 1.0 => {
                        Some((clip.as_deref().map(|clip| clip.rect()), *opaque))
                    }
                    _ => None,
                })
                .collect()
        };
    let mut draw = Draw::new();
    draw.show(
        &mut fixture,
        window,
        glass_decoration(size, 8.0, None, Some(fill)),
    );
    let whole = draw.scene(&mut fixture);
    assert_eq!(fills(&whole), [(None, true)], "one opaque piece");

    draw.show(
        &mut fixture,
        window,
        glass_decoration(size, 8.0, Some(false), Some(fill)),
    );
    let around = draw.scene(&mut fixture);
    let client = client_rect(&mut fixture, &around, window);
    let pieces = fills(&around);
    assert!(pieces.len() > 1, "{pieces:?}");
    let clips: Vec<Rectangle<i32, Physical>> = pieces
        .iter()
        .map(|(clip, opaque)| {
            assert!(!opaque, "a cut fill is opaque nowhere");
            let clip = clip.expect("a clip").round_out().expect("whole px");
            crate::geom_bridge::rect_to_smithay(clip)
        })
        .collect();
    assert!(clips.iter().all(|c| !c.overlaps(client)), "{clips:?}");
    assert_frame_alone(
        &glass_regions(&around, window).expect("the glass blurs"),
        client,
    );
}

/// An output's glasses as a test keeps them: their counts, the stale ones (glass id, marks),
/// and what was forgotten. It keeps no blur: a stale glass its output's latest frame did not
/// make leaves the list as koke-render's would ([`SceneGlasses::retain_stale`]).
#[derive(Default)]
struct Glasses {
    stats: GlassStats,
    stale: Vec<(u64, u64)>,
    forgotten: Vec<u64>,
}

impl SceneGlasses for Glasses {
    fn backdrop_table(&self) -> crate::elements::ui::aero::BackdropTable {
        crate::elements::ui::aero::BackdropTable::default()
    }

    fn glass_stats(&self) -> GlassStats {
        self.stats
    }

    fn stale_glasses(&self) -> Vec<(GlassId, u64)> {
        self.stale
            .iter()
            .map(|(id, marks)| (GlassId(*id), *marks))
            .collect()
    }

    fn retain_stale(&mut self, made: &dyn Fn(GlassId) -> bool) {
        self.stale.retain(|(id, _)| made(GlassId(*id)));
    }

    fn forget_glass(&mut self, glass: GlassId) {
        self.forgotten.push(glass.0);
    }
}

/// Judgment-log 145 (C5-2 of the M8 review): a window's glass whose pieces' ids keep changing
/// (each frame's piece a new id, past the area with no kept blur, so that the output's scene
/// marks it stale) leaves no stale mark behind: after each attempt of the output the scene's
/// stale glasses and the output's kept blurs' stale pieces are the latest frame's glass alone,
/// whatever the frames before made.
#[test]
fn the_stale_glasses_come_back_to_those_the_latest_frame_made() {
    use smithay::backend::renderer::utils::CommitCounter;

    use crate::elements::ui::aero::{AeroFrame, MadeGlass};
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let window = WindowId::from_parts(1, 1);
    let mut glasses = Glasses::default();
    for n in 0..300 {
        let id = 1_000 + n;
        let mut frame = AeroFrame::new((640, 480).into(), true);
        frame.made(MadeGlass {
            key: id,
            ids: vec![id],
            drawn: true,
            admissible: true,
            generation: 0,
            refreshed: false,
            look: CommitCounter::default(),
        });
        frame.blurred(window, [id]);
        fixture.state_mut().effects.glasses_made(output, frame);
        glasses.stale.push((id, 1));
        fixture
            .state_mut()
            .aero_frame_done(output, &mut glasses, None);
        assert_eq!(glasses.stale, [(id, 1)], "the scene's, after attempt {n}");
        assert_eq!(
            fixture.state().effects.kept.stale_pieces(output),
            1,
            "the kept blurs', after attempt {n}"
        );
    }
}

/// A closed window's glasses are forgotten at its output's next frame (not only once 256
/// others were drawn: the cache's bound), those of the windows still there are not.
#[test]
fn a_closed_window_s_glasses_are_forgotten_at_the_next_frame() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (closing, gone) = map(&mut fixture, &mut client, ShmContents::Zero, (100.0, 100.0));
    let (_t, stays) = map(&mut fixture, &mut client, ShmContents::Zero, (400.0, 300.0));
    let mut draw = Draw::new();
    for w in [gone, stays] {
        let revision = glass_decoration(size_of(&fixture, w), 8.0, None, None);
        draw.show(&mut fixture, w, revision);
    }
    let scene = draw.scene(&mut fixture);
    let ids_of = |w| -> Vec<u64> {
        pieces_of(&scene, w)
            .iter()
            .filter_map(|p| match p {
                UiPiece::Glass(g) => Some(g.blurs().iter().map(|b| b.id).collect::<Vec<_>>()),
                _ => None,
            })
            .flatten()
            .collect()
    };
    let (gone_ids, stays_ids) = (ids_of(gone), ids_of(stays));
    assert!(!gone_ids.is_empty() && !stays_ids.is_empty());
    let output = fixture.output_id();
    let mut glasses = Glasses::default();
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    assert!(glasses.forgotten.is_empty(), "both windows are there");

    client.destroy_toplevel(closing).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let windows: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    // Once a loop before the frames (`State::run_ui_paint`).
    fixture.state_mut().effects.follow_windows(&windows);
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    let mut forgotten = glasses.forgotten.clone();
    forgotten.sort_unstable();
    let mut expected = gone_ids.clone();
    expected.sort_unstable();
    assert_eq!(forgotten, expected);
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    assert_eq!(glasses.forgotten.len(), gone_ids.len(), "once");
}

/// The glasses' counts are told for `kokectl effects status` once a frame blurred any (an
/// output without a glass is not listed for them).
#[test]
fn the_glasses_counts_are_told_after_a_frame() {
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let mut glasses = Glasses::default();
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    assert!(fixture.state().blur_status().is_empty(), "no glass yet");
    glasses.stats = GlassStats {
        runs: 3,
        reuses: 5,
        batches: 2,
        kept: 0,
    };
    fixture
        .state_mut()
        .aero_frame_done(output, &mut glasses, None);
    let told = fixture.state().blur_status();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].1.glass, glasses.stats);
}

/// A frame whose blur images could not be allocated (koke-render's `RenderError::BlurImages`
/// in the damage tracker's error, as the presenters box it) falls the output's blur back to
/// the tint, which `kokectl effects status` tells as an allocation's; the next frame's glass is
/// its tint alone. Another failure is not it.
#[test]
fn an_allocation_failure_falls_back_to_the_tint_and_is_told() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_t, window) = map(&mut fixture, &mut client, ShmContents::Zero, (100.0, 100.0));
    let mut draw = Draw::new();
    let revision = glass_decoration(size_of(&fixture, window), 8.0, None, None);
    draw.show(&mut fixture, window, revision);
    assert!(glass_regions(&draw.scene(&mut fixture), window).is_some());
    let output = fixture.output_id();
    let failure = |e: VkSmithayError| FrameError {
        error: PresentError::Render(Box::new(DamageError::Rendering(e))),
        client_buffers: Vec::new(),
    };
    let lost = failure(VkSmithayError::Render(RenderError::Gpu(
        GpuError::DeviceLost,
    )));
    fixture
        .state_mut()
        .aero_frame_done(output, &mut Glasses::default(), Some(&lost));
    assert!(
        glass_regions(&draw.scene(&mut fixture), window).is_some(),
        "a loss is not the blur's"
    );

    let oom = failure(VkSmithayError::Render(RenderError::BlurImages(
        GpuError::OutOfMemory {
            category: MemoryCategory::EffectCache,
        },
    )));
    fixture
        .state_mut()
        .aero_frame_done(output, &mut Glasses::default(), Some(&oom));
    let told = fixture.state().blur_status();
    assert!(
        matches!(
            told[0].1.state,
            BlurState::Fallback {
                reason: FallbackReason::Allocation,
                ..
            }
        ),
        "{told:?}"
    );
    let scene = draw.scene(&mut fixture);
    assert!(glass_regions(&scene, window).is_none(), "the tint alone");
    assert!(
        pieces_of(&scene, window)
            .iter()
            .any(|p| matches!(p, UiPiece::Shape { .. })),
        "its tint"
    );
}

/// S11's s11-glass reads each window's glass in kokewm's log (m6-s11 2.1; J-4358, J-4435):
/// its blurred px, its client area's, how much of that its content surely covers, and how
/// much of the glass lies under the client. A translucent window's glass is under all of its
/// client; over an opaque window (no alpha) the glass is the frame alone, none of it under the
/// client its content covers whole. A window is logged as its glass starts and again only when
/// what it is changes (another frame of the same is not logged).
#[test]
fn each_window_s_glass_is_logged_as_it_starts_and_changes() {
    use crate::testkit::log_capture::capture;
    const GLASS: &str = "a window's glass blurs on an output";
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_t, translucent) = map(&mut fixture, &mut client, ShmContents::Zero, (100.0, 100.0));
    let (_t, opaque) = map(
        &mut fixture,
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
        (400.0, 300.0),
    );
    let mut draw = Draw::new();
    for w in [translucent, opaque] {
        let revision = glass_decoration(size_of(&fixture, w), 8.0, None, None);
        draw.show(&mut fixture, w, revision);
    }
    let (scene, log) = capture(|| {
        let scene = draw.scene(&mut fixture);
        let _again = draw.scene(&mut fixture);
        scene
    });
    let lines = log.lines(GLASS);
    assert_eq!(lines.len(), 2, "one a window: {log:?}");
    let number = |event: &crate::testkit::log_capture::LoggedEvent, name: &str| -> u64 {
        event
            .field(name)
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("no number {name} in {event:?}"))
    };
    let area = |r: Rectangle<i32, Physical>| (r.size.w * r.size.h) as u64;
    for (window, line) in [(translucent, lines[0]), (opaque, lines[1])] {
        let at = client_rect(&mut fixture, &scene, window);
        assert_eq!(number(line, "client"), area(at), "{line:?}");
        if window == translucent {
            assert_eq!(number(line, "covered"), 0, "{line:?}");
            assert_eq!(number(line, "under"), area(at), "{line:?}");
            assert_eq!(number(line, "glass"), area(box_around(at)), "{line:?}");
        } else {
            assert_eq!(number(line, "covered"), area(at), "{line:?}");
            assert_eq!(number(line, "under"), 0, "{line:?}");
            assert_eq!(
                number(line, "glass"),
                area(box_around(at)) - area(at),
                "the frame alone: {line:?}"
            );
        }
    }
    assert_ne!(
        lines[0].field("window"),
        lines[1].field("window"),
        "{log:?}"
    );
    // The opaque window's line, as S11's report reads it.
    crate::testkit::pinned_log::assert_pinned(lines[1], &[]);
}
