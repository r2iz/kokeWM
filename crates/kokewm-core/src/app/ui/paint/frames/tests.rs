// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U4 → U5, 4.2 step 4) of the decorations in an output's frame: a window the
//! draw path draws a UI decoration for (the emergency frame's at first, without a host)
//! carries it in the state's scene; its pieces, made as the runtime makes them, are the
//! frame's elements around the window; nothing is drawn before they are made; under an effect
//! they move and fade with the window, named apart. A closed window's ghost's glasses are made
//! under the ghost's map and admitted after the windows'.

use std::time::Duration;

use koke_geom::Point;
use koke_resource::census::Census;
use smithay::backend::renderer::element::Element;
use smithay::utils::{Physical, Rectangle};

use super::{AtRest, attach};
use crate::app::policy::images::{ImageBudget, ImageStore};
use crate::app::ui::paint::decorations::{UiPaint, UiShows};
use crate::app::ui::paint::images::ImageCopy;
use crate::app::ui::paint::testing::{RecordingStore, decoration_for, ghost_glass, glassy};
use crate::app::ui::text_cache::testing::library;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneSnapshot, SceneUi};
use crate::fx::VisualState;
use crate::testkit::client::{ClientToplevel, DecorationMode, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};
use crate::wm::WindowId;

/// A toplevel kokeWM decorates (server-side), mapped.
fn ssd(fixture: &mut Fixture, client: &mut TestClient) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    let id = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("a window");
    (toplevel, id)
}

/// The test's decoration for `window` at its size.
fn decoration_of(fixture: &Fixture, window: WindowId) -> crate::app::ui::revision::UiSceneRevision {
    let size = fixture
        .state()
        .windows()
        .get(window)
        .expect("the window")
        .window()
        .geometry()
        .size;
    decoration_for("kokeWM", None, (size.w as u32, size.h as u32))
}

/// The draw path of a test, of the recording renderer's textures.
struct Draw {
    paint: UiPaint<RecordingTexture>,
    images: ImageStore<ImageCopy<RecordingTexture>>,
    store: RecordingStore,
}

impl Draw {
    fn new() -> Self {
        let census = Census::default();
        Self {
            paint: UiPaint::new(&census, library()),
            images: ImageStore::new(&census, ImageBudget::PLAN),
            store: RecordingStore::default(),
        }
    }

    /// Makes `scene`'s pieces as the runtime does, looping until the texts are up (10 s).
    fn attach(&mut self, fixture: &Fixture, scene: &mut SceneSnapshot) {
        let id = fixture.output_id();
        let out = fixture.state().output_frame(id).expect("the output");
        for _ in 0..10_000 {
            attach(
                &mut self.paint,
                &mut self.images,
                &self.store,
                id,
                &out,
                scene,
                &AtRest,
                None,
            );
            let ran = self.paint.run(&mut self.store, &mut self.images);
            if !ran.drawn && ran.asked == 0 && self.paint.texts().usage().holders > 0 {
                let accounts = self.paint.service().accounts();
                if accounts.is_some_and(|a| a.requests.count == 0 && a.results.count == 0)
                    && self.paint.texts().usage().uploading == 0
                {
                    attach(
                        &mut self.paint,
                        &mut self.images,
                        &self.store,
                        id,
                        &out,
                        scene,
                        &AtRest,
                        None,
                    );
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the texts did not come");
    }
}

fn kinds(elements: &[OutputElement<RecordingRenderer>]) -> Vec<&'static str> {
    elements
        .iter()
        .map(|e| match e {
            OutputElement::Ui(_) => "ui",
            OutputElement::Surface(_) | OutputElement::ColorSurface(_) => "surface",
            OutputElement::Solid(_) | OutputElement::Shape(_) => "shape",
            _ => "other",
        })
        .collect()
}

fn geometry(e: &OutputElement<RecordingRenderer>) -> Rectangle<i32, Physical> {
    e.geometry(1.0.into())
}

#[test]
fn a_published_window_draws_its_ui_decoration() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");

    let emergency = fixture.state_mut().scene_for(id);
    let decoration_in = |scene: &SceneSnapshot| scene.windows[0].decoration.clone();
    assert!(
        decoration_in(&emergency).is_some_and(|d| d.ui.window == window && d.ui.pieces.is_none()),
        "no host: the emergency frame's, its pieces not made"
    );
    let mut renderer = RecordingRenderer::new();
    let drawn = output_elements(&mut renderer, &emergency, &out, &mut OverlayCache::new())
        .expect("elements");
    assert_eq!(kinds(&drawn.elements), ["surface"], "no theme");

    let revision = decoration_of(&fixture, window);
    fixture
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(revision.clone())));
    let mut scene = fixture.state_mut().scene_for(id);
    let ui = decoration_in(&scene).expect("the UI decoration").ui;
    assert_eq!(ui.window, window);
    assert!(ui.pieces.is_none(), "not made yet");

    let mut draw = Draw::new();
    draw.paint
        .published(window, Some(UiShows::Decoration(revision)));
    draw.attach(&fixture, &mut scene);
    let drawn =
        output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new()).expect("elements");
    let kinds = kinds(&drawn.elements);
    // Front to back: the surface, then the bar's title band and fill.
    assert_eq!(kinds, ["surface", "ui", "ui"]);
    let surface = geometry(&drawn.elements[0]);
    let bar = geometry(&drawn.elements[2]);
    // The fill's geometry has a pixel around it; the bar is the 28 px top inset.
    assert_eq!(bar.loc.x + 1, surface.loc.x, "{bar:?} {surface:?}");
    assert_eq!(bar.loc.y + 1 + 28, surface.loc.y, "{bar:?} {surface:?}");
    assert_eq!(bar.size.w - 2, surface.size.w);

    fixture.state_mut().ui_paint.forget_window(window);
    let scene = fixture.state_mut().scene_for(id);
    assert!(decoration_in(&scene).is_none(), "forgotten: nothing");
}

/// UB4-10: a decoration whose root's corners round the client area gives the scene's window
/// its radii as its pieces are made (`Runtime::scene_at` paints them before the plane
/// policy's wish reads the scene), and the scanout facts then offer no plane the window's
/// surface, which they offered before.
#[test]
fn a_rounded_decoration_gives_the_scene_its_radii_and_keeps_the_window_off_the_planes() {
    use crate::app::color::scanout_eligibility;
    use crate::app::ui::paint::testing::decoration_rounded;
    use crate::elements::effect::Radii;
    use crate::output::planes::CursorFacts;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let size = fixture
        .state()
        .windows()
        .get(window)
        .expect("the window")
        .window()
        .geometry()
        .size;
    let revision = decoration_rounded("kokeWM", (size.w as u32, size.h as u32), 12.0);
    fixture
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(revision.clone())));
    let mut scene = fixture.state_mut().scene_for(id);
    let overlays = |scene: &SceneSnapshot| {
        scene
            .scanout_facts(&out, CursorFacts::Hidden, &|_| true, &scanout_eligibility)
            .overlays
            .len()
    };
    assert_eq!(scene.windows[0].client_radii(), Radii::SQUARE, "not made");
    assert_eq!(overlays(&scene), 1, "square: an overlay candidate");

    let mut draw = Draw::new();
    draw.paint
        .published(window, Some(UiShows::Decoration(revision)));
    draw.attach(&fixture, &mut scene);

    assert_ne!(scene.windows[0].client_radii(), Radii::SQUARE);
    assert_eq!(overlays(&scene), 0, "rounded: none");
}

/// A UI decoration whose pieces were not made draws nothing.
#[test]
fn a_ui_decoration_draws_nothing_before_its_pieces_are_made() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let mut scene = fixture.state_mut().scene_for(id);
    if let Some(d) = scene.windows[0].decoration.as_mut() {
        d.ui = SceneUi::of(window);
    }
    let drawn = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &out,
        &mut OverlayCache::new(),
    )
    .expect("elements");
    assert_eq!(kinds(&drawn.elements), ["surface"]);
}

/// While an effect draws the window (moved and fading), its UI decoration moves and fades
/// with it, its elements named apart from the plain ones.
#[test]
fn under_an_effect_the_ui_decoration_moves_and_fades_with_its_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let revision = decoration_of(&fixture, window);
    fixture
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(revision.clone())));
    let mut scene = fixture.state_mut().scene_for(id);
    let mut draw = Draw::new();
    draw.paint
        .published(window, Some(UiShows::Decoration(revision)));
    draw.attach(&fixture, &mut scene);
    let mut renderer = RecordingRenderer::new();
    let plain = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("elements")
        .elements;

    let rest = fixture.state().windows().rect(window).expect("a frame");
    let mut visual = VisualState::identity(rest);
    visual.drawn = koke_geom::Rect::new(Point::new(rest.left() + 40.0, rest.top()), rest.size())
        .expect("a rect");
    visual.alpha = 0.5;
    scene.windows[0].visual = Some(visual);
    let moved = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("elements")
        .elements;
    let ui = |elements: &[OutputElement<RecordingRenderer>]| -> Vec<_> {
        elements
            .iter()
            .filter(|e| matches!(e, OutputElement::Ui(_)))
            .map(|e| (e.id().clone(), geometry(e)))
            .collect()
    };
    let (plain, moved) = (ui(&plain), ui(&moved));
    assert_eq!(plain.len(), 2);
    assert_eq!(moved.len(), 2);
    for ((plain_id, plain_at), (moved_id, moved_at)) in plain.iter().zip(&moved) {
        assert_ne!(plain_id, moved_id, "named apart");
        let dx = moved_at.loc.x - plain_at.loc.x;
        assert!((39..=41).contains(&dx), "{plain_at:?} → {moved_at:?}");
        let dy = moved_at.loc.y - plain_at.loc.y;
        assert!(
            dy.abs() <= 1,
            "the mapped reach's pixel: {plain_at:?} → {moved_at:?}"
        );
    }
}

/// Judgment-log 139 (D1, D3): each output's latest frame keeps what it made of each window's
/// decoration: the scene's own pieces, where the window's surface tree's origin lay on the
/// output, the output's scale, and the box the pieces may draw in (the decorated box grown by
/// its shadow's reach, out to whole px and one more, from the tree's origin); a frame of the
/// output that does not draw the window lets it go, and so does the window's unmap.
#[test]
fn each_outputs_latest_frame_keeps_the_pieces_it_made_of_a_window() {
    use std::rc::Rc;

    use koke_ui::{Color, Shadow, Style};

    use crate::app::window_layers::bent::testing::{INSETS, framed, ssd};

    let size = (64, 48);
    let shadowed = || {
        framed(
            (size.0 as u32, size.1 as u32),
            Color(0xFF00_00FF),
            Some(Style {
                shadows: Some(vec![Shadow {
                    color: Color(0x0000_0080),
                    radius: 8.0,
                    offset_x: 0.0,
                    offset_y: 4.0,
                    spread: 2.0,
                    blend: None,
                }]),
                ..Style::default()
            }),
        )
    };
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client, size);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    fixture
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(shadowed())));
    let mut draw = Draw::new();
    draw.paint
        .published(window, Some(UiShows::Decoration(shadowed())));
    // Made once, as the runtime makes them (no text: nothing waits for the worker).
    let frame = |draw: &mut Draw, scene: &mut SceneSnapshot| {
        attach(
            &mut draw.paint,
            &mut draw.images,
            &draw.store,
            id,
            &out,
            scene,
            &AtRest,
            None,
        );
    };
    let mut scene = fixture.state_mut().scene_for(id);
    frame(&mut draw, &mut scene);

    let latest = draw
        .paint
        .latest_pieces(window, id)
        .expect("the frame's pieces of the window kept");
    let in_scene = scene.windows[0]
        .decoration
        .as_ref()
        .and_then(|d| d.ui.pieces.clone())
        .expect("the scene's pieces");
    assert_eq!(
        Rc::as_ptr(latest.pieces()).cast::<()>(),
        Rc::as_ptr(&in_scene).cast::<()>(),
        "the scene's own"
    );
    assert_eq!(
        latest.tree(),
        scene.windows[0].tree_origin(&out).expect("a tree origin"),
        "where the window's surface tree started"
    );
    assert_eq!(latest.scale(), out.scale());
    let reach = 8 + 2 + 4 + 1;
    let grow = reach + 1;
    let (l, t, r, b) = (
        INSETS.left as i32,
        INSETS.top as i32,
        INSETS.right as i32,
        INSETS.bottom as i32,
    );
    assert_eq!(
        latest.covers(),
        Rectangle::new(
            (-l - grow, -t - grow).into(),
            (size.0 + l + r + 2 * grow, size.1 + t + b + 2 * grow).into()
        ),
        "the decorated box grown by the shadow's reach and a pixel"
    );
    assert!(draw.paint.latest_pieces(window, id).is_some());

    // A frame of the output without the window.
    let mut without = fixture.state_mut().scene_for(id);
    without.windows.clear();
    frame(&mut draw, &mut without);
    assert!(
        draw.paint.latest_pieces(window, id).is_none(),
        "a frame that did not draw it"
    );

    frame(&mut draw, &mut scene);
    assert!(
        draw.paint.latest_pieces(window, id).is_some(),
        "drawn again"
    );
    draw.paint.forget_window(window);
    assert!(
        draw.paint.latest_pieces(window, id).is_none(),
        "the window's unmap"
    );
}

// ---- a closed window's ghost's glasses (judgment-log 139) ----

/// A ghost of an image of `content` px (snapshot `key`), drawn over `drawn` at `alpha` on
/// `out`, holding `glasses`, as `State::scene_ghosts` makes it.
fn ghost_of(
    key: u64,
    out: &koke_geom::OutputFrame,
    glasses: Vec<crate::elements::ghost::GhostGlass>,
    content: (i32, i32),
    drawn: koke_geom::Rect<f64, koke_geom::GlobalLogical>,
    alpha: f32,
) -> crate::elements::scene::SceneGhost {
    crate::elements::scene::SceneGhost {
        key: crate::elements::effect::SnapshotKey(key),
        id: smithay::backend::renderer::element::Id::new(),
        content: content.into(),
        drawn,
        alpha,
        decodes: Vec::new(),
        glass: Default::default(),
        clip: None,
        look: None,
        hidden: None,
    }
    .with_glasses(glasses.into(), Vec::new(), out)
}

/// The glasses of `pieces` (a scene's `Vec<UiPiece<T>>`), front to back.
fn glasses_in(
    pieces: Option<&std::rc::Rc<dyn std::any::Any>>,
) -> Vec<crate::elements::ui::aero::GlassElement> {
    use crate::elements::ui::UiPiece;

    pieces
        .and_then(|p| p.downcast_ref::<Vec<UiPiece<RecordingTexture>>>())
        .map(|pieces| {
            pieces
                .iter()
                .filter_map(|p| match p {
                    UiPiece::Glass(glass) => Some((**glass).clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Judgment-log 139 (D14, D15, D16): a closed window's ghost's glass is made where the ghost is
/// drawn (under the map its scene holds, at its alpha), its blur's radius at the output's
/// scale (an image taken at 1.5, drawn on an output of 1: two thirds of the lie's), and
/// admitted after the windows' glasses: with the blur area for both, both blur and the frame
/// counts the ghost's among the glasses that blur mapped; with the area for either alone, the
/// window's blurs and the ghost's is past the area (it never blurs anew), counted there and
/// not as mapped.
#[test]
fn a_ghosts_glass_is_made_under_its_map_and_admitted_after_the_windows() {
    use crate::elements::ui::UiPiece;
    use crate::elements::ui::aero::{AeroFrame, GlassDrawn, GlassRights};

    let size = (64, 48);
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) =
        crate::app::window_layers::bent::testing::ssd(&mut fixture, &mut client, size);
    fixture
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(glassy(size))));
    let mut draw = Draw::new();
    draw.paint
        .published(window, Some(UiShows::Decoration(glassy(size))));
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let at = koke_geom::Scale120::from_wire(180).expect("a scale");
    let closed = WindowId::from_parts(77, 1);
    // Its decorated box at 1.5 (70 × 79 logical), drawn at 0.8 of it on the output of 1.
    let content = (105, 119);
    let drawn = crate::app::window_layers::bent::testing::rect(600.0, 100.0, 56.0, 63.0);
    let made = |draw: &mut Draw, fixture: &mut Fixture, area: Option<u64>| {
        let mut scene = fixture.state_mut().scene_for(id);
        scene.ghosts = vec![ghost_of(
            9101,
            &out,
            vec![ghost_glass(closed, size, at)],
            content,
            drawn,
            0.8,
        )];
        let physical = out.physical_size();
        let mut frame = AeroFrame::new((physical.w(), physical.h()).into(), true);
        if let Some(area) = area {
            frame = frame.with_blur_area(area);
        }
        attach(
            &mut draw.paint,
            &mut draw.images,
            &draw.store,
            id,
            &out,
            &mut scene,
            &AtRest,
            Some(&mut frame),
        );
        let windows = glasses_in(
            scene.windows[0]
                .decoration
                .as_ref()
                .and_then(|d| d.ui.pieces.as_ref()),
        );
        let ghosts = glasses_in(scene.ghosts[0].glass.pieces.as_ref());
        (scene, frame, windows, ghosts)
    };

    let (scene, frame, windows, ghosts) = made(&mut draw, &mut fixture, None);
    let [lying] = &windows[..] else {
        panic!("the window's glass: {windows:?}");
    };
    let [glass] = &ghosts[..] else {
        panic!("the ghost's glass: {ghosts:?}");
    };
    let map = *(scene.ghosts[0].glass.drawn.as_ref())
        .and_then(GlassDrawn::mapped)
        .expect("the ghost's map");
    assert_eq!(map.alpha, 0.8, "at the ghost's alpha");
    assert_eq!(
        glass.drawn(),
        &GlassDrawn::Mapped(map),
        "made under the ghost's map"
    );
    assert_eq!(lying.rights(), GlassRights::Blurs);
    assert_eq!(glass.rights(), GlassRights::Blurs, "the ghost's blurs too");
    assert_eq!(frame.mapped_blurs(), 1, "the ghost's, made mapped");
    // 12 logical px: 18 physical px in the image taken at 1.5, 12 on the output of 1.
    let radius = glass.blurs()[0].radius;
    assert!(
        (radius - 18.0 / 1.5).abs() < 1e-9,
        "at the output's scale: {radius}"
    );
    assert!(
        matches!(
            scene.ghosts[0].glass.pieces.as_ref().and_then(|p| p.downcast_ref::<Vec<UiPiece<RecordingTexture>>>()),
            Some(pieces) if pieces.len() == 1
        ),
        "its glass alone"
    );
    // What the output forgets the ghost's blurs by once it no longer draws it (judgment-log
    // 145, C8-4): the ids of the glass the frame admitted for it.
    assert_eq!(
        scene.ghosts[0].glass.admitted_ids::<RecordingTexture>(),
        glass.glass_ids().collect::<Vec<_>>(),
        "the ghost's admitted ids"
    );
    assert!(!glass.glass_ids().collect::<Vec<_>>().is_empty());

    // An area for either alone: the one asked first blurs, the other is past it.
    let either = lying.read_area().max(glass.read_area());
    let (_, frame, windows, ghosts) = made(&mut draw, &mut fixture, Some(either));
    let ([lying], [glass]) = (&windows[..], &ghosts[..]) else {
        panic!("both glasses: {windows:?} {ghosts:?}");
    };
    assert_eq!(lying.rights(), GlassRights::Blurs, "the window's first");
    assert!(
        matches!(glass.rights(), GlassRights::KeptOnly { .. }),
        "the ghost's past the area: {:?}",
        glass.rights()
    );
    assert_eq!(frame.mapped_blurs(), 0, "none blurs mapped");
    assert_eq!(
        frame
            .past_area()
            .iter()
            .map(|p| p.window)
            .collect::<Vec<_>>(),
        [closed],
        "the ghost's window's glass past the area"
    );
}

/// The frame is told what a window's content surely covers only for a decoration with a
/// backdrop, whose glass and tints alone are cut around it.
#[test]
fn a_decoration_without_a_backdrop_is_told_no_cover() {
    use koke_ui::Color;

    use crate::app::window_layers::bent::testing::{framed, ssd};
    use crate::elements::ui::aero::AeroFrame;
    use crate::testkit::client::ShmContents;

    let size = (64, 48);
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (toplevel, window) = ssd(&mut fixture, &mut client, size);
    client
        .set_opaque_region(toplevel, [0, 0, size.0, size.1], &[])
        .expect("an opaque region");
    client
        .attach_shm(
            toplevel,
            ShmContents::White {
                width: size.0,
                height: size.1,
            },
        )
        .expect("a buffer");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let plain = framed((size.0 as u32, size.1 as u32), Color(0xFF00_00FF), None);
    for (revision, told) in [(plain, false), (glassy(size), true)] {
        fixture
            .state_mut()
            .ui_paint
            .published(window, Some(UiShows::Decoration(revision.clone())));
        let mut draw = Draw::new();
        draw.paint
            .published(window, Some(UiShows::Decoration(revision)));
        let mut scene = fixture.state_mut().scene_for(id);
        assert!(
            !scene.windows[0].surely_covered(&out).is_empty(),
            "opaque content"
        );
        let physical = out.physical_size();
        let mut frame = AeroFrame::new((physical.w(), physical.h()).into(), true);
        attach(
            &mut draw.paint,
            &mut draw.images,
            &draw.store,
            id,
            &out,
            &mut scene,
            &AtRest,
            Some(&mut frame),
        );
        assert_eq!(!frame.cover(window).rects().is_empty(), told);
    }
}
