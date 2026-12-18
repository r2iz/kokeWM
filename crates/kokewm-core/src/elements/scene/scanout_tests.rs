// SPDX-License-Identifier: GPL-3.0-or-later
//! The primary candidate of an output's frame (m5a-plan D3, m5a-tables 1.1 and 1.3): what the
//! scene tells the plane policy of the front-most fullscreen window (or the lock surface),
//! and which element the policy's verdict offers to the planes.

use std::os::fd::OwnedFd;

use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_time::MonoTime;
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::element::{Element, Kind};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::dmabuf::get_dmabuf;

use super::{ScanoutTarget, SceneOverlay, SceneSnapshot};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, OverlayKey, PostWarp, SceneBackdrop, ScenePost};
use koke_color::{ScanoutBlock, ScanoutEligibility};

use crate::app::color::scanout_eligibility;
use crate::output::planes::{CursorFacts, SourceBuffer, SourceFacts};
use crate::testkit::client::{
    ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::RecordingRenderer;

/// The time the frames are for (no animation runs in these scenes).
fn now() -> MonoTime {
    MonoTime::from_since_origin(std::time::Duration::from_secs(1))
}

/// A dmabuf plane whose implicit fence has signaled: a pipe with a byte to read.
fn signaled_plane() -> OwnedFd {
    let (read, write): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");
    rustix::io::write(&write, b"x").expect("the fence signals");
    read
}

/// A 64x48 dmabuf of `fourcc` (LINEAR) on `client`.
fn dmabuf(client: &mut TestClient, fourcc: Fourcc) -> crate::testkit::client::ClientBuffer {
    client
        .create_dmabuf_with(
            DmabufSpec {
                width: 64,
                height: 48,
                fourcc: fourcc as u32,
                modifier: 0,
                planes: vec![DmabufSpecPlane {
                    fd: signaled_plane(),
                    offset: 0,
                    stride: 64 * 4,
                }],
            },
            DmabufCreate::Immediate,
        )
        .expect("a dmabuf")
}

/// A fixture whose dmabuf global also takes `NV12` and `XRGB2101010`.
fn fixture() -> Fixture {
    let mut fixture = Fixture::new().expect("a fixture");
    let main_device = fixture.dmabuf_main_device();
    let formats = FormatSet::from_iter(
        [
            Fourcc::Xrgb8888,
            Fourcc::Argb8888,
            Fourcc::Xrgb2101010,
            Fourcc::Nv12,
        ]
        .map(|code| Format {
            code,
            modifier: Modifier::Linear,
        }),
    );
    fixture
        .state_mut()
        .advertise_dmabuf(main_device, &formats)
        .expect("the dmabuf global");
    fixture
}

/// Maps a toplevel showing a dmabuf of `fourcc`, opaque all over, fullscreen if
/// `fullscreen`.
fn map_dmabuf(
    fixture: &mut Fixture,
    client: &mut TestClient,
    fourcc: Fourcc,
    fullscreen: bool,
) -> ClientToplevel {
    let toplevel = client.create_toplevel().expect("a toplevel");
    if fullscreen {
        client.set_fullscreen(toplevel).expect("fullscreen");
    }
    fixture.roundtrip(client).expect("a roundtrip");
    let buffer = dmabuf(client, fourcc);
    client
        .set_opaque_region(toplevel, [0, 0, 64, 48], &[])
        .expect("an opaque region");
    client
        .ack_configure_and_attach_buffer(toplevel, buffer)
        .expect("the buffer commit");
    fixture.roundtrip(client).expect("a roundtrip");
    fixture.settle(&mut [client]).expect("settled");
    toplevel
}

/// The part of the fixture's output a fullscreen window's 64x48 buffer covers, as an output
/// of its own: the frames the facts are for.
fn window_frame() -> OutputFrame {
    frame_of(64, 48)
}

/// An output of `w`x`h` at the origin, at scale 1.
fn frame_of(w: i32, h: i32) -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(w, h).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("an output frame")
}

fn scene(fixture: &mut Fixture) -> SceneSnapshot {
    let id = fixture.output_id();
    fixture.state_mut().scene_at(id, now())
}

/// The surface elements of `scene` (windows, lock), front to back, with their kinds.
fn surface_kinds(scene: &SceneSnapshot) -> Vec<Kind> {
    // The fixture's output (`Fixture::new`).
    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1280, 800).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("an output frame");
    let placed = output_elements(
        &mut RecordingRenderer::new(),
        scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .expect("the elements");
    placed
        .elements
        .iter()
        .filter(|e| matches!(e, OutputElement::Surface(_)))
        .map(Element::kind)
        .collect()
}

/// A buffer that may bypass composition.
const ELIGIBLE: ScanoutEligibility = ScanoutEligibility::Eligible;
/// A buffer of a format no plane shows as composition would.
const NOT_RGB8: ScanoutEligibility = ScanoutEligibility::Ineligible(ScanoutBlock::Format);

const PLAIN_RGB8: SourceFacts = SourceFacts {
    buffer: SourceBuffer::Dmabuf(ELIGIBLE),
    visual_identity: true,
    uses_layer: false,
    lock_surface: false,
};

/// m5a-tables 1.3 row 5: the front-most fullscreen window's top surface is the primary
/// candidate, with the facts of its buffer (rows 1 and 4); a window that is not fullscreen
/// is none (the policy then has nothing to try).
#[test]
fn the_front_most_fullscreen_window_is_the_primary_candidate() {
    for (fourcc, buffer) in [
        (Fourcc::Xrgb8888, SourceBuffer::Dmabuf(ELIGIBLE)),
        (Fourcc::Argb8888, SourceBuffer::Dmabuf(ELIGIBLE)),
        (Fourcc::Xrgb2101010, SourceBuffer::Dmabuf(NOT_RGB8)),
        (Fourcc::Nv12, SourceBuffer::Dmabuf(NOT_RGB8)),
    ] {
        let mut fixture = fixture();
        let mut client = fixture.connect().expect("a client");
        map_dmabuf(&mut fixture, &mut client, fourcc, true);

        let scene = scene(&mut fixture);
        let facts = scene.scanout_facts(
            &window_frame(),
            CursorFacts::Hidden,
            &|_| false,
            &scanout_eligibility,
        );

        assert_eq!(scene.fullscreen, 1, "{fourcc}");
        assert_eq!(
            facts.frame.primary_candidate,
            Some(SourceFacts {
                buffer,
                ..PLAIN_RGB8
            }),
            "{fourcc}"
        );
        let (_, record) = fixture.state().windows().iter().next().expect("one");
        let root = record
            .window()
            .toplevel()
            .expect("a toplevel")
            .wl_surface()
            .clone();
        assert_eq!(facts.primary, Some(root), "{fourcc}");
        assert_eq!(facts.primary_block, None, "{fourcc}");
        assert_eq!(facts.frame.overlay_candidates, []);
    }

    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, false);
    let facts = scene(&mut fixture).scanout_facts(
        &window_frame(),
        CursorFacts::Hidden,
        &|_| false,
        &scanout_eligibility,
    );
    assert_eq!(facts.frame.primary_candidate, None, "not fullscreen");
    assert_eq!(facts.primary, None);
    assert_eq!(facts.primary_block, Some("no_fullscreen"));
}

#[test]
fn a_fullscreen_buffers_placement_explains_why_it_cannot_cover_the_output() {
    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);
    let mut scene = scene(&mut fixture);
    for (x, reason) in [
        (f64::NAN, "invalid_origin"),
        (64.0, "no_visible_buffer"),
        (1.0, "geometry"),
    ] {
        scene.windows[0].loc = Point::new(x, 0.0);
        let facts =
            scene.primary_scanout_facts(&window_frame(), CursorFacts::Hidden, &scanout_eligibility);
        assert_eq!(facts.primary, None, "{x}");
        assert_eq!(facts.frame.primary_candidate, None, "{x}");
        assert_eq!(facts.primary_block, Some(reason), "{x}");
    }
}

#[test]
fn a_lock_without_a_surface_reports_the_missing_surface() {
    use super::{SceneCover, SceneLock};
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::Id;

    let scene = SceneSnapshot {
        lock: Some(SceneLock {
            surface: None,
            cover: SceneCover {
                id: Id::new(),
                color: Color32F::new(0.0, 0.0, 0.0, 1.0),
            },
        }),
        ..SceneSnapshot::default()
    };
    let facts =
        scene.primary_scanout_facts(&window_frame(), CursorFacts::Hidden, &scanout_eligibility);
    assert_eq!(facts.primary, None);
    assert_eq!(facts.primary_block, Some("missing_surface"));
}

#[test]
fn a_fullscreen_windows_popup_blocks_the_primary_candidate() {
    use crate::testkit::client::{PopupParent, PopupSpec, ShmContents};

    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    let top = map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);
    let popup = client
        .create_popup(PopupParent::Toplevel(top), PopupSpec::at((1, 1), (64, 48)))
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_popup_and_attach(popup, ShmContents::Pattern)
        .expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let facts = scene(&mut fixture).primary_scanout_facts(
        &window_frame(),
        CursorFacts::Hidden,
        &scanout_eligibility,
    );
    assert_eq!(facts.primary, None);
    assert_eq!(facts.primary_block, Some("popup"));
}

#[test]
fn a_rounded_client_tree_is_excluded_from_both_scanout_planes() {
    use super::{SceneDecoration, SceneUi};
    use crate::elements::effect::Radii;

    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);
    let mut scene = scene(&mut fixture);
    let (id, _) = fixture.state().windows().iter().next().expect("one window");
    let mut ui = SceneUi::of(id);
    let facts = |scene: &super::SceneSnapshot| {
        scene.scanout_facts(
            &window_frame(),
            CursorFacts::Hidden,
            &|_| true,
            &scanout_eligibility,
        )
    };
    assert!(facts(&scene).primary.is_some());
    assert_eq!(facts(&scene).overlays.len(), 0);
    scene.fullscreen = 0;
    assert_eq!(facts(&scene).overlays.len(), 1);
    scene.fullscreen = 1;
    ui.client_radii = Radii([0.0, 0.0, 7.0, 7.0]);
    scene.windows[0].decoration = Some(SceneDecoration { ui });
    let rounded = facts(&scene);
    assert!(rounded.primary.is_none());
    assert_eq!(rounded.primary_block, Some("rounded_corners"));
    assert!(rounded.overlays.is_empty());
}

/// UB4-10: a rounded window whose only surface that looks like video is a subsurface (a video
/// player's layout) offers no overlay candidate, as a square one does: an overlay would show
/// the video past the window's rounded corner.
#[test]
fn a_rounded_windows_video_subsurface_is_no_overlay_candidate() {
    use super::{SceneDecoration, SceneUi};
    use crate::elements::effect::Radii;

    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_dmabuf(&mut fixture, &mut client, Fourcc::Argb8888, false);
    let video = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client.commit(toplevel).expect("the parent's commit");
    let buffer = dmabuf(&mut client, Fourcc::Xrgb8888);
    client
        .attach_subsurface_buffer(video, buffer)
        .expect("the video's buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.settle(&mut [&mut client]).expect("settled");
    let mut scene = scene(&mut fixture);
    let root = scene.windows[0]
        .window
        .toplevel()
        .expect("a toplevel")
        .wl_surface()
        .clone();
    let looks_like_video = |surface: &WlSurface| *surface != root;
    let overlays = |scene: &SceneSnapshot| {
        scene
            .scanout_facts(
                &frame_of(1280, 800),
                CursorFacts::Hidden,
                &looks_like_video,
                &scanout_eligibility,
            )
            .overlays
    };
    let square = overlays(&scene);
    assert_eq!(square.len(), 1, "the square window's video: {square:?}");
    assert_ne!(square[0].surface, root);
    let (id, _) = fixture.state().windows().iter().next().expect("one window");
    let mut ui = SceneUi::of(id);
    ui.client_radii = Radii([0.0, 0.0, 7.0, 7.0]);
    scene.windows[0].decoration = Some(SceneDecoration { ui });

    assert_eq!(overlays(&scene), [], "rounded: none");
}

/// UB4-10: a window whose decoration's corners are square again (a radius back at 0, the
/// decoration still there) offers its candidates again: its fullscreen surface for the primary
/// plane, and as a window not fullscreen, its surface for an overlay.
#[test]
fn a_window_whose_corners_are_square_again_offers_its_candidates_again() {
    use super::{SceneDecoration, SceneUi};
    use crate::elements::effect::Radii;

    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);
    let mut scene = scene(&mut fixture);
    let (id, _) = fixture.state().windows().iter().next().expect("one window");
    let facts = |scene: &SceneSnapshot| {
        scene.scanout_facts(
            &window_frame(),
            CursorFacts::Hidden,
            &|_| true,
            &scanout_eligibility,
        )
    };
    let radii = |scene: &mut SceneSnapshot, radii: Radii| {
        let mut ui = SceneUi::of(id);
        ui.client_radii = radii;
        scene.windows[0].decoration = Some(SceneDecoration { ui });
    };
    radii(&mut scene, Radii([0.0, 0.0, 7.0, 7.0]));
    assert!(facts(&scene).primary.is_none(), "rounded");
    scene.fullscreen = 0;
    assert!(facts(&scene).overlays.is_empty(), "rounded");

    radii(&mut scene, Radii::SQUARE);

    assert_eq!(facts(&scene).overlays.len(), 1, "square again: an overlay");
    scene.fullscreen = 1;
    assert!(
        facts(&scene).primary.is_some(),
        "square again: the primary candidate"
    );
}

/// J-6773: a declared mode of the windows in place alone (no node, no background: fx draws
/// its emphasis) draws nothing in front of a fullscreen window, which stays the primary
/// candidate; one with a background, or a node, does draw in front.
#[test]
fn a_declared_mode_drawing_nothing_in_front_keeps_the_primary_candidate() {
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::Id;

    use crate::elements::declared::SceneDeclared;
    use crate::elements::scene::SceneCover;

    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);
    let candidate = |scene: &SceneSnapshot| {
        scene
            .scanout_facts(
                &window_frame(),
                CursorFacts::Hidden,
                &|_| false,
                &scanout_eligibility,
            )
            .frame
            .primary_candidate
    };
    let mut in_place = scene(&mut fixture);
    in_place.declared = Some(SceneDeclared {
        background: None,
        nodes: Vec::new(),
    });
    assert!(candidate(&in_place).is_some(), "nothing drawn in front");
    let mut covered = scene(&mut fixture);
    covered.declared = Some(SceneDeclared {
        background: Some(SceneCover {
            id: Id::new(),
            color: Color32F::new(0.1, 0.1, 0.1, 1.0),
        }),
        nodes: Vec::new(),
    });
    assert_eq!(candidate(&covered), None, "its background in front");
}

/// Row 1: a fullscreen window of an opaque shm buffer is a candidate whose buffer is no
/// dmabuf (the policy keeps it off the planes, `NotDmabuf`).
#[test]
fn an_shm_fullscreen_window_is_a_candidate_without_a_dmabuf() {
    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel_with(
            &mut client,
            crate::testkit::client::ShmContents::Zero,
            |client, toplevel| {
                client.set_fullscreen(toplevel)?;
                client.set_opaque_region(toplevel, [0, 0, 64, 48], &[])
            },
        )
        .expect("a toplevel");
    fixture.settle(&mut [&mut client]).expect("settled");

    let facts = scene(&mut fixture).scanout_facts(
        &window_frame(),
        CursorFacts::Hidden,
        &|_| false,
        &scanout_eligibility,
    );

    assert_eq!(
        facts.frame.primary_candidate.map(|c| c.buffer),
        Some(SourceBuffer::NotDmabuf)
    );
}

/// The frame facts of m5a-tables 1.1 the scene carries: a backdrop reads the framebuffer, a
/// warp is a post pass (a post that ended is none), and the cursor is the caller's.
#[test]
fn backdrops_and_warps_are_frame_facts() {
    let backdrop = SceneSnapshot {
        overlays: vec![SceneOverlay::Backdrop(SceneBackdrop {
            key: OverlayKey(1),
            rect: koke_geom::Rect::new(
                koke_geom::Point::new(0.0, 0.0),
                koke_geom::Size::new(8.0, 8.0).expect("a size"),
            )
            .expect("a rect"),
            effect: crate::elements::effect::BackdropEffect::Invert,
        })],
        ..SceneSnapshot::default()
    };
    let ended = SceneSnapshot {
        post: Some(ScenePost {
            warp: None,
            marker: smithay::backend::renderer::element::Id::new(),
            commit: Default::default(),
        }),
        ..SceneSnapshot::default()
    };
    let warped = SceneSnapshot {
        post: Some(ScenePost {
            warp: Some(PostWarp::Zoom {
                center: koke_geom::Point::new(0.0, 0.0),
                factor: 2.0,
                nearest: false,
            }),
            marker: smithay::backend::renderer::element::Id::new(),
            commit: Default::default(),
        }),
        ..SceneSnapshot::default()
    };
    let cursor = CursorFacts::Theme {
        size: koke_geom::Size::new(24, 24).expect("a size"),
        binary_alpha: true,
    };

    let plain = SceneSnapshot::default()
        .scanout_facts(&window_frame(), cursor, &|_| false, &scanout_eligibility)
        .frame;
    assert!(!plain.framebuffer_effect && !plain.post_pass);
    assert_eq!(plain.cursor, cursor);
    let covered = backdrop.scanout_facts(&window_frame(), cursor, &|_| false, &scanout_eligibility);
    assert!(covered.frame.framebuffer_effect);
    assert_eq!(covered.primary_block, Some("obscured"));
    assert!(
        !ended
            .scanout_facts(&window_frame(), cursor, &|_| false, &scanout_eligibility)
            .frame
            .post_pass
    );
    assert!(
        warped
            .scanout_facts(&window_frame(), cursor, &|_| false, &scanout_eligibility)
            .frame
            .post_pass
    );
}

/// m5a-tables 1.3: only the scene's scanout target is a `Kind::ScanoutCandidate`; without
/// one every surface is unspecified (bdf5e81 made every plain surface a candidate).
#[test]
fn only_the_scanout_target_is_a_scanout_candidate() {
    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, false);
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);

    let mut scene = scene(&mut fixture);
    assert_eq!(
        surface_kinds(&scene),
        [Kind::Unspecified, Kind::Unspecified],
        "no target"
    );
    let facts = scene.scanout_facts(
        &window_frame(),
        CursorFacts::Hidden,
        &|_| false,
        &scanout_eligibility,
    );
    scene.scanout = facts.primary.map(ScanoutTarget::new);

    assert_eq!(
        surface_kinds(&scene),
        [Kind::ScanoutCandidate, Kind::Unspecified],
        "the fullscreen window's surface only"
    );
}

/// m5a-tables 1.3 row 6 (m5a-plan D5): the surfaces of the windows that look like video are
/// the overlay candidates, each with its own buffer's facts; the primary candidate is not one
/// of them, nor a surface that does not look like video. The primary candidate and an
/// overlay candidate offered together are both scanout candidates.
#[test]
fn the_surfaces_that_look_like_video_are_overlay_candidates() {
    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb2101010, false);
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, false);
    map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);
    let mut scene = scene(&mut fixture);
    assert_eq!(scene.fullscreen, 1);
    let roots: Vec<WlSurface> = scene
        .windows
        .iter()
        .map(|w| {
            w.window
                .toplevel()
                .expect("a toplevel")
                .wl_surface()
                .clone()
        })
        .collect();
    let front = roots[0].clone();
    let ten_bit = |surface: &WlSurface| {
        with_renderer_surface_state(surface, |state| {
            state
                .buffer()
                .and_then(|buffer| get_dmabuf(buffer).ok().map(|d| d.format().code))
        })
        .flatten()
            == Some(Fourcc::Xrgb2101010)
    };
    let video = |surface: &WlSurface| *surface == front || ten_bit(surface);

    let facts = scene.scanout_facts(
        &frame_of(1280, 800),
        CursorFacts::Hidden,
        &video,
        &scanout_eligibility,
    );
    assert_eq!(
        facts.primary, None,
        "a 64x48 buffer does not cover the output"
    );
    let mut classes: Vec<SourceBuffer> = facts
        .frame
        .overlay_candidates
        .iter()
        .map(|c| c.buffer)
        .collect();
    classes.sort_by_key(|b| format!("{b:?}"));
    assert_eq!(
        classes,
        [
            SourceBuffer::Dmabuf(ELIGIBLE),
            SourceBuffer::Dmabuf(NOT_RGB8),
        ],
        "the 10-bit window and the fullscreen one, not the still one"
    );
    assert_eq!(facts.overlays.len(), 2);

    let facts = scene.scanout_facts(
        &window_frame(),
        CursorFacts::Hidden,
        &video,
        &scanout_eligibility,
    );
    assert_eq!(
        facts.primary.as_ref(),
        Some(&front),
        "the fullscreen window"
    );
    assert!(
        facts.overlays.iter().all(|o| o.surface != front),
        "the primary candidate is no overlay candidate"
    );

    scene.scanout = ScanoutTarget::of([roots[0].clone(), roots[1].clone()]);
    let kinds = surface_kinds(&scene);
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == Kind::ScanoutCandidate)
            .count(),
        2,
        "{kinds:?}"
    );
}

/// J-1894: the places the scanout facts give a window's surfaces are those of Smithay's
/// elements of them, at a fractional scale too: the same geometry and opaque regions (on the
/// output) for the window's surface and a subsurface at an odd place, front to back.
#[test]
fn the_surfaces_are_placed_where_their_elements_are() {
    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);
    let sub = client
        .create_subsurface(toplevel, (7, 5))
        .expect("a subsurface");
    client.commit(toplevel).expect("the parent's commit");
    let buffer = dmabuf(&mut client, Fourcc::Argb8888);
    client
        .attach_subsurface_buffer(sub, buffer)
        .expect("the subsurface's buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.settle(&mut [&mut client]).expect("settled");
    let scene = scene(&mut fixture);
    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1280, 800).expect("a size"),
        Scale120::from_wire(180).expect("a scale"),
        Transform::Normal,
    )
    .expect("an output frame");
    let scale = crate::geom_bridge::render_scale_to_smithay(frame.scale());

    let placed = super::PlacedSurface::of_tree(
        scene.windows[0]
            .window
            .toplevel()
            .expect("a toplevel")
            .wl_surface(),
        scene.windows[0].tree_origin(&frame).expect("on the output"),
        scale,
        &scanout_eligibility,
    );
    let elements = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .expect("the elements");
    let surfaces: Vec<_> = elements
        .elements
        .iter()
        .filter(|e| matches!(e, OutputElement::Surface(_)))
        .collect();

    assert_eq!(placed.len(), 2, "the subsurface and the window's surface");
    assert_eq!(surfaces.len(), placed.len());
    for (element, place) in surfaces.iter().zip(&placed) {
        let geometry = element.geometry(scale);
        assert_eq!(geometry, place.geometry);
        let opaque: Vec<_> = element
            .opaque_regions(scale)
            .into_iter()
            .map(|r| smithay::utils::Rectangle::new(r.loc + geometry.loc, r.size))
            .collect();
        assert_eq!(opaque, place.opaque);
    }
    assert!(placed[1].opaque.len() == 1, "the window's buffer is opaque");
    assert!(placed[0].opaque.is_empty(), "the subsurface's has alpha");
}

/// wp_alpha_modifier_v1 (m6-plan C-45's CP-M6-0 row, J-4444): a surface drawn at an alpha
/// under 1 covers nothing and goes on no plane: the fullscreen window of an XRGB dmabuf
/// at half its alpha is no primary candidate, nor an overlay candidate when it looks like
/// video; at an alpha of 1 again it is the primary candidate.
#[test]
fn a_faded_surface_is_no_plane_candidate() {
    let mut fixture = fixture();
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_dmabuf(&mut fixture, &mut client, Fourcc::Xrgb8888, true);
    let fade = |fixture: &mut Fixture, client: &mut TestClient, factor: u32| {
        client
            .set_alpha_multiplier(toplevel, factor)
            .expect("the alpha modifier");
        client.commit(toplevel).expect("a commit");
        fixture.roundtrip(client).expect("a roundtrip");
    };
    fade(&mut fixture, &mut client, u32::MAX / 2);
    let faded = scene(&mut fixture);
    let facts = faded.scanout_facts(
        &window_frame(),
        CursorFacts::Hidden,
        &|_| true,
        &scanout_eligibility,
    );
    assert_eq!(facts.primary, None, "it covers nothing");
    assert_eq!(facts.primary_block, Some("nonopaque"));
    assert_eq!(facts.frame.overlay_candidates, [], "no overlay either");
    fade(&mut fixture, &mut client, u32::MAX);
    let whole = scene(&mut fixture);
    let facts = whole.scanout_facts(
        &window_frame(),
        CursorFacts::Hidden,
        &|_| false,
        &scanout_eligibility,
    );
    assert!(facts.primary.is_some(), "whole again, it is the candidate");
    assert_eq!(facts.primary_block, None);
}
