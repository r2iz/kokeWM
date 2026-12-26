// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 on the GPU (feature `gpu-tests`; run through `scripts/check-gpu.sh`): what the closing
//! commit freezes (m7-plan 4.4, CX1-13) holds through a hot reload of the policy during the
//! close: the declared effect the rule named, the fallback and the image, and the ghost runs
//! on as frozen.
//!
//! L3 (judgment-log 139): the ghost of a window kokeWM decorates keeps its decoration (its
//! frame and its shadow drawn with its surfaces in one image, mapped and faded with them) for
//! its whole close, against the last live frame and what the zoom means at a few pixels; a
//! window kokeWM does not decorate, one whose decoration draws nothing and one whose surfaces
//! need color adaptation keep the ghost of their surfaces alone, and no layer is leased for
//! it; a decorated ghost's images are let go of at its end.

use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_gpu::census_keys::{IMAGE_IMPORTED_DMABUF, IMAGE_LAYER, IMAGE_SNAPSHOT};
use koke_policy::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, Effect as Built, EffectId,
};
use koke_render::reference::{Image8, Tolerance};
use koke_time::{Clock as _, MonoTime};
use koke_ui::{Color, Fill, Shadow, Style};
use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use crate::app::census_keys::FENCE_WAITS;
use crate::app::clock::MonotonicClock;
use crate::app::gpu_tests::assert_matches;
use crate::app::policy::bridge::Effect;
use crate::app::policy::declarations::effects::EffectSet;
use crate::app::policy::declarations::effects::tests::effect;
use crate::app::runtime::queue_snapshots;
use crate::app::transitions::{Animation, AnimationEffect, TransitionChoice};
use crate::app::trial::{TrialPlace, Trials};
use crate::app::ui::paint::decorations::UiShows;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::window_layers::bent::testing::{framed_casting, framed_looking};
use crate::app::windows::closing::decorated::Undressed;
use crate::app::windows::fx_gpu_tests::Frames;
use crate::fx::{EffectKind, EffectParams, TransitionDefaults, TransitionSpec, Trigger};
use crate::testkit::cases::every_case;
use crate::testkit::client::{
    ClientBuffer, ClientToplevel, DecorationMode, DmabufCreate, DmabufSpec, DmabufSpecPlane,
    ParamsRequest, ShmContents, TestClient,
};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::log_capture::capture;
use crate::vk_smithay::cache::DMABUF_CACHE;
use crate::vk_smithay::renderer::snapshots::NoSeed;
use crate::vk_smithay::testing;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The window: white, 64x48.
const WINDOW: (i32, i32) = (64, 48);

/// The fixture with the heavy effects let through and the renderer's textures read by seeds.
fn fixture(test: &str) -> GpuFixture {
    let mut gpu = GpuFixture::new(test);
    let context = gpu.renderer().borrow().seed_context();
    let state = gpu.fixture().state_mut();
    state.set_seed_context(context);
    state.start_effects(Trials::open(TrialPlace {
        state: None,
        bypass: true,
        build: None,
    }));
    gpu
}

/// Maps a white `WINDOW` window of `client`; its id and where its frame is.
fn map_white(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
) -> (ClientToplevel, WindowId, Rect<f64, GlobalLogical>) {
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let (width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state();
    let id = state.windows().focus().expect("the new window");
    let rect = state.windows().rect(id).expect("its frame");
    (toplevel, id, rect)
}

/// The close rule for every window: `effect` over `ms`, naming `declared`.
fn close_rule(effect: Built, ms: u32, declared: Option<EffectId>) -> AnimationRule {
    AnimationRule {
        trigger: AnimationTrigger::Close,
        window_match: None,
        spec: AnimationSpec {
            effect,
            duration_ms: ms,
            curve: None,
            params: None,
            user_effect: declared,
        },
    }
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// CX1-13: a close whose rule fades over 300 ms naming declared effect 7 (of the set) freezes that at its
/// commit; new rules (a zap of 50 ms) and then a reset of the rules during the close change
/// nothing of the freeze, and 200 ms in the ghost still fades as frozen (the new rule's zap
/// would have ended, the reset's configured close here is at once).
#[test]
fn a_close_keeps_what_its_commit_froze_through_a_policy_hot_reload_on_the_gpu() {
    let mut gpu =
        fixture("a_close_keeps_what_its_commit_froze_through_a_policy_hot_reload_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id, _) = map_white(&mut gpu, &mut client);
    // The renderer imports the window's buffer with its first frame: the seed reads it.
    assert!(gpu.present_at(MonotonicClock.now()), "a first frame");
    let state = gpu.fixture().state_mut();
    // The rule names effect 7 of the policy's set (E5's choice holds only those: J-5950).
    state
        .policy
        .declarations_mut()
        .declare_effects(EffectSet::of([effect(7, 1.0)]));
    state.declare_animation_rules(vec![close_rule(Built::Fade, 300, Some(EffectId(7)))]);

    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let frozen = state
        .window_closing_freeze(id)
        .cloned()
        .expect("the commit froze the close");
    assert_eq!(frozen.declared, Some(EffectId(7)));
    assert!(
        matches!(
            &frozen.fallback,
            TransitionChoice::Declared(Animation {
                effect: AnimationEffect::Fade,
                duration,
                ..
            }) if *duration == Duration::from_millis(300)
        ),
        "{frozen:?}"
    );
    let (width, height) = WINDOW;
    assert_eq!(
        (frozen.image.width(), frozen.image.height()),
        (f64::from(width), f64::from(height)),
        "the snapshot's area"
    );

    state.declare_animation_rules(vec![close_rule(Built::Zap, 50, None)]);
    state.declare_animation_rules(Vec::new());
    assert_eq!(state.window_closing_freeze(id), Some(&frozen));

    {
        let vk = gpu.renderer();
        let mut vk = vk.borrow_mut();
        queue_snapshots(gpu.fixture().state_mut(), &mut vk);
    }
    let output = gpu.fixture().output_id();
    let area = Rect::new(
        Point::new(0.0, 0.0),
        Size::new(4096.0, 4096.0).expect("a size"),
    )
    .expect("an area holding the output");
    let target = after(start, 200);
    let fx = gpu.fixture().state_mut().fx_mut();
    fx.begin_frame(output, target);
    let alphas: Vec<f64> = fx
        .ghosts(output, &area, target)
        .iter()
        .map(|g| g.alpha)
        .collect();
    assert!(
        matches!(alphas[..], [a] if a > 0.0 && a < 1.0),
        "the ghost fades on as frozen: {alphas:?}"
    );
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// The SDK's effect samples (zoom 1, fade 2, zap 3, squeezimize 4: the wire fixture
/// `effects-sdk`).
fn sdk_samples() -> Vec<koke_policy::contract::DeclareEffect> {
    use koke_policy::contract::{Command, FromPolicy};
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proto/kokewm/policy/v1/testdata/tier4/effects-sdk.frames"
    );
    let mut decoder = koke_policy::wire::Decoder::default();
    decoder.push(&std::fs::read(fixture).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    commands
        .into_iter()
        .map(|command| match command {
            Command::DeclareEffect(declare) => *declare,
            other => panic!("not a declaration: {other:?}"),
        })
        .collect()
}

/// E4 (J-6195, J-6134): a close whose rule (a fade of 300 ms) names a declared close effect fx
/// has (the SDK's zap, 3) runs it on the ghost from its commit; the commit froze its id and
/// the revision kokeWM counted. A hot reload (new rules, the effects reset) and a GiveUp
/// during the close change nothing of it: 150 ms in, the ghost is squashed as zap draws it,
/// not as wide and high as the fade the rule says beside it.
#[test]
fn a_declared_close_runs_on_the_ghost_through_a_hot_reload_and_a_give_up_on_the_gpu() {
    let mut gpu =
        fixture("a_declared_close_runs_on_the_ghost_through_a_hot_reload_and_a_give_up_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id, _) = map_white(&mut gpu, &mut client);
    assert!(gpu.present_at(MonotonicClock.now()), "a first frame");
    let state = gpu.fixture().state_mut();
    state
        .policy
        .declarations_mut()
        .declare_effects(EffectSet::of(sdk_samples()));
    state.follow_declared_effects();
    state.declare_animation_rules(vec![close_rule(Built::Fade, 300, Some(EffectId(3)))]);
    let revision = state.fx_mut().declared_revision(3).expect("fx has the zap");

    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let frozen = state
        .window_closing_freeze(id)
        .cloned()
        .expect("the commit froze the close");
    assert_eq!(
        (frozen.declared, frozen.revision),
        (Some(EffectId(3)), Some(revision))
    );

    state.declare_animation_rules(vec![close_rule(Built::Zap, 50, None)]);
    state
        .policy
        .declarations_mut()
        .declare_effects(EffectSet::default());
    state.follow_declared_effects();
    assert!(
        state.fx_mut().declared_ids().is_empty(),
        "the reset reached fx"
    );
    state.policy_given_up();

    {
        let vk = gpu.renderer();
        let mut vk = vk.borrow_mut();
        queue_snapshots(gpu.fixture().state_mut(), &mut vk);
    }
    let output = gpu.fixture().output_id();
    let area = Rect::new(
        Point::new(0.0, 0.0),
        Size::new(4096.0, 4096.0).expect("a size"),
    )
    .expect("an area holding the output");
    let target = after(start, 150);
    let fx = gpu.fixture().state_mut().fx_mut();
    fx.begin_frame(output, target);
    let drawn: Vec<(Rect<f64, GlobalLogical>, f64)> = fx
        .ghosts(output, &area, target)
        .iter()
        .map(|g| (g.drawn, g.alpha))
        .collect();
    let (_, height) = WINDOW;
    assert!(
        matches!(drawn[..], [(at, alpha)] if at.height() < f64::from(height) / 2.0 && alpha > 0.0),
        "the ghost zaps on as its commit started it: {drawn:?}"
    );
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// The decorated ghost's desk: 256 × 160 logical px.
const DESK: (i32, i32) = (256, 160);
/// The window behind: light grey (its B, G, R and A bytes, and its value in each channel).
const LIGHT: [u8; 4] = [0xC0, 0xC0, 0xC0, 0xFF];
const LIGHT_VALUE: f64 = 192.0;
/// Where the decorated window's frame rests: its client's corner (3 px right of the frame
/// and 28 px below it, the theme's insets) lies on whole physical px at the scales 1 and 1.5.
const AT: (f64, f64) = (61.0, 24.0);
/// Where a decorated window's frame rests so that, at the scale 1.5, its client's corner lies
/// half way between two physical px on both axes (the tree's origin at 94.5, 49.5) and its
/// ghost's image crosses the output's top edge (judgment-log 139.5).
const AT_HALF: (f64, f64) = (60.0, 5.0);

/// The fixture on a desk of [`DESK`] at `scale`, windows closing with a zoom to half their
/// size, fading out, linear over 400 ms.
fn desk(test: &str, scale: Scale120) -> GpuFixture {
    let mut gpu = fixture(test);
    let k = scale.as_f64();
    let (w, h) = (f64::from(DESK.0) * k, f64::from(DESK.1) * k);
    gpu.set_output(w as i32, h as i32, scale);
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::Close,
        Some(TransitionSpec {
            effect: EffectKind::Zoom,
            duration: Duration::from_millis(400),
            curve: koke_anim::Curve::Linear,
            params: Some(EffectParams::Zoom { from_scale: 0.5 }),
        }),
    );
    gpu.fixture().state_mut().set_transition_defaults(defaults);
    gpu
}

/// Maps a light window of `client` over the whole desk (kokeWM does not decorate it).
fn map_light(gpu: &mut GpuFixture, client: &mut TestClient) -> ClientToplevel {
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let (width, height) = DESK;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("mapped");
    client
        .fill(toplevel, LIGHT, [0, 0, 4096, 4096])
        .expect("filled");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let id = state.windows().focus().expect("the new window");
    let desk = Rect::new(
        Point::new(0.0, 0.0),
        Size::new(f64::from(width), f64::from(height)).expect("a size"),
    )
    .expect("the desk");
    state.apply_effect(Effect::Wm(WmOp::Place(id, desk)));
    toplevel
}

/// The decoration of a `WINDOW` window inside the theme's insets: an opaque red frame
/// (`bent::testing::framed`) casting a dark drop shadow 8 px down (black at ¾, radius 4: it
/// reaches 13 px past the frame with the pixel the reach adds).
fn red_framed() -> UiSceneRevision {
    let shadow = Shadow {
        color: Color(0x0000_00C0),
        radius: 4.0,
        offset_x: 0.0,
        offset_y: 8.0,
        spread: 0.0,
        blend: None,
    };
    let (width, height) = WINDOW;
    framed_casting(
        (width as u32, height as u32),
        Color(0xFF00_00FF),
        None,
        vec![shadow],
    )
}

/// A decoration of a `WINDOW` window that draws nothing: no insets, nothing painted.
fn borderless() -> UiSceneRevision {
    use std::sync::Arc;

    use koke_ui::{
        Combination, Content, Decoration, Direction, FixedAdvance, Insets, LayoutInput, Node,
        PointerState, Selection, Style, Tree, WindowFacts, WindowSize, layout,
    };

    let area = Node::new(4, Content::ClientArea).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    let root = Node::boxed(1, vec![area]).with_style(Style {
        direction: Some(Direction::Column),
        ..Style::default()
    });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: Insets::default(),
            root,
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let facts = WindowFacts::default();
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let (width, height) = WINDOW;
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: width as u32,
            height: height as u32,
        },
        &FixedAdvance::default(),
    );
    let laid = layout(&input);
    UiSceneRevision::new(tree, selection, laid, &facts)
}

/// Maps a white `WINDOW` window of `client` that kokeWM decorates, its draw path showing
/// `decoration` (published as the UI drive would), its frame resting with its corner at
/// `at`; its toplevel and id.
fn map_decorated(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    decoration: UiSceneRevision,
    at: (f64, f64),
) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let (width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let id = state.windows().focus().expect("the new window");
    state
        .ui_paint
        .published(id, Some(UiShows::Decoration(decoration)));
    let size = state.windows().rect(id).expect("its frame").size();
    let frame = Rect::new(Point::new(at.0, at.1), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    (toplevel, id)
}

/// The pixel of `image` (an output of scale `k`) at logical (`x`, `y`): its R, G, B and A.
fn at(image: &Image8, k: f64, x: f64, y: f64) -> [u8; 4] {
    image.rgba((x * k) as u32, (y * k) as u32)
}

/// `color` (R, G, B) drawn at `alpha` over the light window, as the frame blends it.
fn over_light(color: [f64; 3], alpha: f64) -> [f64; 3] {
    color.map(|c| c * alpha + LIGHT_VALUE * (1.0 - alpha))
}

/// Whether `pixel`'s R, G and B are each within `by` of `want`.
fn near(pixel: [u8; 4], want: [f64; 3], by: f64) -> bool {
    pixel[..3]
        .iter()
        .zip(want)
        .all(|(&p, w)| (f64::from(p) - w).abs() <= by)
}

/// The images the device leases as layers and as snapshots, once what nothing uses went back
/// to the pool.
fn leased(gpu: &mut GpuFixture) -> (u64, u64) {
    gpu.settle();
    let census = gpu.env().census().snapshot();
    (census.count(IMAGE_LAYER), census.count(IMAGE_SNAPSHOT))
}

/// Presents the scene for `target` as the runtime makes it (the seeds' copies queued first,
/// the decorations' pieces made) and reads it back; the ghosts it drew: their images' keys,
/// sizes, where they were drawn and at what alpha.
fn drawn_at(
    gpu: &mut GpuFixture,
    frames: &mut Frames,
    target: MonoTime,
) -> (Image8, Vec<DrawnGhostAt>) {
    let scene = frames.decorated_scene_at(gpu, target);
    let ghosts = scene
        .ghosts
        .iter()
        .map(|g| DrawnGhostAt {
            key: g.key,
            content: (g.content.w, g.content.h),
            drawn: g.drawn,
            alpha: f64::from(g.alpha),
            glasses: g.glass.glasses.len(),
            clip: g.clip,
        })
        .collect();
    assert!(gpu.present_scene(&scene), "a frame");
    (gpu.read_output(), ghosts)
}

/// A ghost as a frame drew it.
#[derive(Debug)]
struct DrawnGhostAt {
    key: crate::elements::effect::SnapshotKey,
    content: (i32, i32),
    drawn: Rect<f64, GlobalLogical>,
    alpha: f64,
    glasses: usize,
    /// The client box its image shows alone (its surfaces as they are: W8-R3#12), if any.
    clip: Option<crate::elements::layer::ClientClip>,
}

/// Judgment-log 139 (S3's T3.1): the ghost of a window kokeWM decorates keeps its decoration
/// for its whole close, at the scales 1 and 1.5 (the user's DP-2). A white window framed in
/// opaque red casting a dark drop shadow, over a light window, closes with a zoom (to half
/// its size, fading, linear over 400 ms). Its ghost's image is the frame grown by the
/// decoration's reach; its first frame is the last live frame (the frame, the shadow and the
/// client: nothing vanishes); halfway (the frame scaled to ¾ about its middle, at an alpha of
/// ½) the red frame, the white client and the shadow below the frame are drawn mapped
/// together at the ghost's alpha over the light window, and the rest frame's border outside
/// the mapped box shows the light window; at its end nothing of the window is drawn. At 1.5
/// also with the client's corner half way between two pixels and the image crossing the
/// output's top edge: the first frame is still the last live one (judgment-log 139.5: the
/// image lies on the output's pixel grid, not stretched by a pixel).
#[test]
fn a_closing_decorated_windows_ghost_keeps_its_frame_and_shadow_on_the_gpu() {
    for (wire, at, case) in [
        (120, AT, String::new()),
        (180, AT, String::new()),
        (180, AT_HALF, "-half".to_owned()),
    ] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        keeps_its_frame_and_shadow_at(scale, &format!("{wire}{case}"), at);
    }
}

fn keeps_its_frame_and_shadow_at(scale: Scale120, wire: &str, at_rest: (f64, f64)) {
    let name =
        format!("a_closing_decorated_windows_ghost_keeps_its_frame_and_shadow_on_the_gpu_{wire}");
    let k = scale.as_f64();
    let mut gpu = desk(&name, scale);
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let light = map_light(&mut gpu, &mut client);
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, red_framed(), at_rest);
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    let (mid_x, mid_y) = (
        (frame.left() + frame.right()) / 2.0,
        (frame.top() + frame.bottom()) / 2.0,
    );
    // On the frame's left border, on its top band, in the client, and in the shadow below.
    let border = (frame.left() + 1.5, mid_y);
    let band = (mid_x, frame.top() + 14.0);
    let client_middle = (
        frame.left() + 3.0 + f64::from(WINDOW.0) / 2.0,
        frame.top() + 52.0,
    );
    let below = (mid_x, frame.bottom() + 4.0);
    let (live, none) = drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    assert!(none.is_empty(), "{wire}: no ghost yet");
    let what = |w: &str| format!("{wire}: {w}");
    assert!(
        near(at(&live, k, border.0, border.1), [255.0, 0.0, 0.0], 1.0),
        "{}",
        what("the red frame")
    );
    let shadow = at(&live, k, below.0, below.1);
    assert!(
        f64::from(shadow[0]) < LIGHT_VALUE - 100.0,
        "{}: {shadow:?}",
        what("the shadow darkens the light window below the frame")
    );

    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let image = gpu
        .fixture()
        .state()
        .window_closing_freeze(id)
        .expect("the commit froze the close")
        .image;
    // The decoration's reach: the shadow's radius, offset and the pixel the reach adds.
    let reach = 4.0 + 8.0 + 1.0;
    for (grown, edge) in [
        (frame.left() - image.left(), "left"),
        (frame.top() - image.top(), "top"),
        (image.right() - frame.right(), "right"),
        (image.bottom() - frame.bottom(), "bottom"),
    ] {
        assert!(
            grown >= reach && grown <= reach + 2.0 / k,
            "{}: {image:?} about {frame:?}",
            what(&format!(
                "its image is the frame grown by the reach on the {edge}"
            ))
        );
    }

    let (first, ghosts) = drawn_at(&mut gpu, &mut frames, start);
    assert_eq!(ghosts.len(), 1, "{}", what("its ghost"));
    assert!(ghosts[0].clip.is_none(), "{}", what("its image whole"));
    assert!(
        (ghosts[0].alpha - 1.0).abs() < 1e-6,
        "{}",
        what("its ghost at its start")
    );
    assert_matches(
        &mut gpu,
        &format!("closedeco-{wire}-t0"),
        &live,
        &first,
        Tolerance::FILTERED,
    );
    assert!(
        near(at(&first, k, border.0, border.1), [255.0, 0.0, 0.0], 1.0),
        "{}",
        what("the ghost's first frame keeps the red frame")
    );

    let (half, ghosts) = drawn_at(&mut gpu, &mut frames, after(start, 200));
    let ghost = ghosts.first().expect("its ghost halfway");
    let (sx, sy) = (
        ghost.drawn.width() / image.width(),
        ghost.drawn.height() / image.height(),
    );
    let alpha = ghost.alpha;
    assert!(
        (sx - 0.75).abs() < 0.02 && (sy - sx).abs() < 1e-9 && (alpha - 0.5).abs() < 0.04,
        "{}: {ghost:?}",
        what("halfway")
    );
    let map = |(x, y): (f64, f64)| {
        (
            ghost.drawn.left() + (x - image.left()) * sx,
            ghost.drawn.top() + (y - image.top()) * sy,
        )
    };
    let pixel = |p: (f64, f64)| {
        let (x, y) = map(p);
        at(&half, k, x, y)
    };
    let red = pixel(band);
    assert!(
        near(red, over_light([255.0, 0.0, 0.0], alpha), 3.0),
        "{}: {red:?} at {alpha}",
        what("the mapped frame is red at the ghost's alpha")
    );
    let white = pixel(client_middle);
    assert!(
        near(white, over_light([255.0; 3], alpha), 3.0),
        "{}: {white:?} at {alpha}",
        what("the mapped client is white at the ghost's alpha")
    );
    let shadow = pixel(below);
    assert!(
        f64::from(shadow[0]) < LIGHT_VALUE - 30.0 && shadow[0].abs_diff(shadow[1]) <= 2,
        "{}: {shadow:?}",
        what("the mapped shadow darkens the light window below the mapped frame")
    );
    let (left, _) = map((frame.left(), mid_y));
    assert!(left > border.0 + 6.0, "{}", what("the frame drawn smaller"));
    let outside = at(&half, k, border.0, border.1);
    assert!(
        near(outside, [LIGHT_VALUE; 3], 2.0),
        "{}: {outside:?}",
        what("the rest frame's border outside the mapped box shows the light window")
    );

    let (end, ghosts) = drawn_at(&mut gpu, &mut frames, after(start, 450));
    assert!(ghosts.is_empty(), "{}", what("the ghost ended"));
    for (x, y) in [border, band, client_middle, below] {
        assert!(
            near(at(&end, k, x, y), [LIGHT_VALUE; 3], 1.0),
            "{}",
            what(&format!("nothing of the window at its end at ({x}, {y})"))
        );
    }

    let state = gpu.fixture().state_mut();
    state.set_transition_defaults(TransitionDefaults::AT_ONCE);
    for toplevel in [toplevel, light] {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// UB4-7: the ghost of a window whose decoration rounds its client's corners keeps them for
/// its close. A white window framed in opaque red with corners of 16 (its client's lower ones
/// 13: the frame's less the insets of 3, about the same centres) closes with the zoom over the
/// light window. A point half way between the frame's arc and the client's (5.75 in from the
/// frame's lower-left corner on each axis) is the red frame in the last live frame and in the
/// ghost's first (not the white client square over it); halfway, at that point of the mapped
/// image, it is the red frame at the ghost's alpha over the light window, and the client's
/// middle the white client at that alpha (W7C-R3-10: the colours, not a bound). At the scale
/// 2: the red band between the arcs is 4.5 px wide halfway, so that the pixel the mapped point
/// falls in lies whole in it (at the scale 1 its 2.25 px leave that pixel on the arc's edge).
#[test]
fn a_rounded_windows_ghost_keeps_its_corners_on_the_gpu() {
    let scale = Scale120::from_wire(240).expect("a scale");
    let k = scale.as_f64();
    let mut gpu = desk(
        "a_rounded_windows_ghost_keeps_its_corners_on_the_gpu",
        scale,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let light = map_light(&mut gpu, &mut client);
    let (width, height) = WINDOW;
    let look = Style {
        fill: Some(Fill::Solid(Color(0xFF00_00FF))),
        corner_radius: Some(16.0),
        ..Style::default()
    };
    let rounded = framed_looking((width as u32, height as u32), look, None);
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, rounded, AT);
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    let corner = (frame.left() + 5.75, frame.bottom() - 5.75);
    let red = [255.0, 0.0, 0.0];
    let (live, _) = drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    let pixel = at(&live, k, corner.0, corner.1);
    assert!(
        near(pixel, red, 2.0),
        "the live frame cuts the client's corner: {pixel:?}"
    );

    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let image = gpu
        .fixture()
        .state()
        .window_closing_freeze(id)
        .expect("the commit froze the close")
        .image;
    let (first, ghosts) = drawn_at(&mut gpu, &mut frames, start);
    assert_eq!(ghosts.len(), 1, "its ghost");
    assert!(
        ghosts[0].clip.is_none(),
        "composed with its decoration: its image whole: {:?}",
        ghosts[0]
    );
    let pixel = at(&first, k, corner.0, corner.1);
    assert!(
        near(pixel, red, 2.0),
        "the ghost's first frame keeps the client's corner cut: {pixel:?}"
    );

    let (half, ghosts) = drawn_at(&mut gpu, &mut frames, after(start, 200));
    let ghost = ghosts.first().expect("its ghost halfway");
    let (sx, sy) = (
        ghost.drawn.width() / image.width(),
        ghost.drawn.height() / image.height(),
    );
    let (x, y) = (
        ghost.drawn.left() + (corner.0 - image.left()) * sx,
        ghost.drawn.top() + (corner.1 - image.top()) * sy,
    );
    let pixel = at(&half, k, x, y);
    let red_halfway = over_light(red, ghost.alpha);
    assert!(
        near(pixel, red_halfway, 3.0),
        "halfway the corner is the red frame at the ghost's alpha ({red_halfway:?}): {pixel:?}"
    );
    let middle = (
        (frame.left() + frame.right()) / 2.0,
        (frame.top() + frame.bottom()) / 2.0 + 14.0,
    );
    let (x, y) = (
        ghost.drawn.left() + (middle.0 - image.left()) * sx,
        ghost.drawn.top() + (middle.1 - image.top()) * sy,
    );
    let pixel = at(&half, k, x, y);
    let white = over_light([255.0; 3], ghost.alpha);
    assert!(
        near(pixel, white, 3.0),
        "halfway the client's middle is white at the ghost's alpha ({white:?}): {pixel:?}"
    );

    let state = gpu.fixture().state_mut();
    state.set_transition_defaults(TransitionDefaults::AT_ONCE);
    for toplevel in [toplevel, light] {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// UB4-7's rest (W8's M4): the ghost of a rounded window that cannot be dressed in its
/// decoration keeps its client's corners. A white window framed in opaque red with corners of
/// 16 (its client's lower ones 13) shrinks its geometry by a pixel on the right in a commit no
/// frame draws (`Undressed::Resized`), then closes with the zoom over the light window: its
/// ghost is its surfaces alone, and the client's lower-left pixel (outside its arc) shows the
/// light window in the ghost's first frame, not the white client square. Expected red before
/// W8 (not seen: no GPU run): that pixel is white.
#[test]
fn an_undressed_rounded_windows_ghost_keeps_its_clients_corners_on_the_gpu() {
    let mut gpu = desk(
        "an_undressed_rounded_windows_ghost_keeps_its_clients_corners_on_the_gpu",
        Scale120::ONE,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let light = map_light(&mut gpu, &mut client);
    let (width, height) = WINDOW;
    let look = Style {
        fill: Some(Fill::Solid(Color(0xFF00_00FF))),
        corner_radius: Some(16.0),
        ..Style::default()
    };
    let rounded = framed_looking((width as u32, height as u32), look, None);
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, rounded, AT);
    drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    // The client's lower-left pixel: 3 px in from the frame's left, 3 up from its bottom.
    let corner = (frame.left() + 3.5, frame.bottom() - 3.5);

    client
        .set_window_geometry(toplevel, [0, 0, width - 1, height])
        .expect("a geometry");
    client.commit(toplevel).expect("a commit no frame draws");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (first, ghosts) = drawn_at(&mut gpu, &mut frames, start);
    let ghost = ghosts.first().expect("its ghost");
    assert_eq!(
        ghost.content,
        (width, height),
        "the premise: its surfaces alone (not dressed): {ghost:?}"
    );
    let pixel = at(&first, 1.0, corner.0, corner.1);
    assert!(
        near(pixel, [LIGHT_VALUE; 3], 2.0),
        "the client's corner cut in the ghost's first frame: {pixel:?}"
    );
    let middle = (
        (frame.left() + frame.right()) / 2.0,
        (frame.top() + frame.bottom()) / 2.0 + 14.0,
    );
    let pixel = at(&first, 1.0, middle.0, middle.1);
    assert!(
        near(pixel, [255.0; 3], 2.0),
        "the client's middle: {pixel:?}"
    );

    let state = gpu.fixture().state_mut();
    state.set_transition_defaults(TransitionDefaults::AT_ONCE);
    for toplevel in [toplevel, light] {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// J-12055's known edge (W9's E1): the undressed ghost of a rounded window that its last frame
/// drew square keeps square corners. A white window of two surfaces (a 12x12 white subsurface
/// inside its client, so that its rounded client is drawn from a layer) framed in opaque red
/// with corners of 16 is drawn with no room in the pool: its client's layer is refused and the
/// frame draws its client square (UB4-1's fallback), the client's lower-left pixel white. It
/// shrinks its geometry by a pixel on the right in a commit no frame draws
/// (`Undressed::Resized`) and closes with the zoom over the light window, the pool's room back:
/// its ghost is its surfaces alone, and that pixel is still the white client in the ghost's
/// first frame, not cut to the light window. Expected red before W9 (not seen: no GPU run):
/// the light window there (the ghost cut by the draw path's radius now). If the live frame's
/// pixel is not white, read the premise first: the pool let the client's layer in.
#[test]
fn an_undressed_ghost_of_a_window_drawn_square_keeps_square_corners_on_the_gpu() {
    let mut gpu = desk(
        "an_undressed_ghost_of_a_window_drawn_square_keeps_square_corners_on_the_gpu",
        Scale120::ONE,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let light = map_light(&mut gpu, &mut client);
    let (width, height) = WINDOW;
    let look = Style {
        fill: Some(Fill::Solid(Color(0xFF00_00FF))),
        corner_radius: Some(16.0),
        ..Style::default()
    };
    let rounded = framed_looking((width as u32, height as u32), look, None);
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, rounded, AT);
    let child = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(
            child,
            ShmContents::White {
                width: 12,
                height: 12,
            },
        )
        .expect("its buffer");
    client.commit(toplevel).expect("a commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    // The client's lower-left pixel: 3 px in from the frame's left, 3 up from its bottom.
    let corner = (frame.left() + 3.5, frame.bottom() - 3.5);

    let renderer = gpu.renderer();
    renderer.borrow_mut().set_offscreen_budget(0);
    let (live, _) = drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    renderer
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    drop(renderer);
    let pixel = at(&live, 1.0, corner.0, corner.1);
    assert!(
        near(pixel, [255.0; 3], 2.0),
        "the premise: the frame without the client's layer draws its client square: {pixel:?}"
    );

    client
        .set_window_geometry(toplevel, [0, 0, width - 1, height])
        .expect("a geometry");
    client.commit(toplevel).expect("a commit no frame draws");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (first, ghosts) = drawn_at(&mut gpu, &mut frames, start);
    let ghost = ghosts.first().expect("its ghost");
    assert_eq!(
        ghost.content,
        (width, height),
        "the premise: its surfaces alone (not dressed): {ghost:?}"
    );
    let pixel = at(&first, 1.0, corner.0, corner.1);
    assert!(
        near(pixel, [255.0; 3], 2.0),
        "the client's corner square in the ghost's first frame, as its last frame drew it: \
         {pixel:?}"
    );

    let state = gpu.fixture().state_mut();
    state.set_transition_defaults(TransitionDefaults::AT_ONCE);
    for toplevel in [toplevel, light] {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// UB4-7's rest (W8's M4): a rounded window's dressed ghost whose composition the pool refuses
/// (room for the seed's copy and no more) keeps its surfaces alone, through its client's
/// corners as its last frame clipped them: the client's lower-left pixel (outside its arc)
/// shows the light window in the ghost's first frame, not the white client square. Expected
/// red before W8 (not seen): that pixel is white. The ghost's clip tells the refusal from a
/// composition (W8-R3#12; a composed ghost of the frame cut at its radius looks alike there);
/// if it has none, read the premise first: the budget let the composition's layer in.
#[test]
fn a_refused_rounded_ghosts_surfaces_keep_their_corners_on_the_gpu() {
    use crate::vk_smithay::VkSmithayError;

    let mut gpu = desk(
        "a_refused_rounded_ghosts_surfaces_keep_their_corners_on_the_gpu",
        Scale120::ONE,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let light = map_light(&mut gpu, &mut client);
    let (width, height) = WINDOW;
    let look = Style {
        fill: Some(Fill::Solid(Color(0xFF00_00FF))),
        corner_radius: Some(16.0),
        ..Style::default()
    };
    let rounded = framed_looking((width as u32, height as u32), look, None);
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, rounded, AT);
    drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    let corner = (frame.left() + 3.5, frame.bottom() - 3.5);

    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let size = {
        let seeds = &gpu.fixture().state().closing.seeds;
        let [seed] = seeds.as_slice() else {
            panic!("one seed: {seeds:?}");
        };
        assert!(seed.decoration.is_some(), "the premise: dressed");
        let size = seed.seed.size();
        smithay::utils::Size::<i32, smithay::utils::Buffer>::from((size.w, size.h))
    };
    let renderer = gpu.renderer();
    let budget = {
        let mut vk = renderer.borrow_mut();
        vk.sweep_caches();
        vk.set_offscreen_budget(0);
        let probe =
            |vk: &mut crate::vk_smithay::VkRenderer, kind| match vk.create_offscreen(kind, size) {
                Err(VkSmithayError::Render(koke_render::RenderError::OverBudget {
                    needed,
                    in_use,
                    ..
                })) => (needed, in_use),
                other => panic!("the budget refuses the probe: {other:?}"),
            };
        let (copy, in_use) = probe(&mut vk, koke_render::OffscreenKind::Snapshot);
        let (layer, _) = probe(&mut vk, koke_render::OffscreenKind::Layer);
        assert!(
            layer >= copy,
            "the premise: the composition needs the copy's room"
        );
        in_use + copy
    };
    renderer.borrow_mut().set_offscreen_budget(budget);
    let (first, ghosts) = drawn_at(&mut gpu, &mut frames, start);
    renderer
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    drop(renderer);
    let ghost = ghosts.first().expect("its ghost");
    assert_eq!(ghost.glasses, 0, "its surfaces alone: {ghost:?}");
    assert!(
        ghost.clip.is_some(),
        "refused: its copy through the frame's client box, not a composed image: {ghost:?}"
    );
    let pixel = at(&first, 1.0, corner.0, corner.1);
    assert!(
        near(pixel, [LIGHT_VALUE; 3], 2.0),
        "the client's corner cut in the ghost's first frame: {pixel:?}"
    );

    let state = gpu.fixture().state_mut();
    state.set_transition_defaults(TransitionDefaults::AT_ONCE);
    for toplevel in [toplevel, light] {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// Judgment-log 139 (S3's T3.2; a pin of D4 and D18): a window kokeWM does not decorate (CSD)
/// and one whose decoration draws nothing in an image (a borderless tree: no insets, nothing
/// painted), its client asking for no blur (ADR-040), close as before: their ghost's image is
/// the snapshot of their surfaces alone, its area theirs, it carries no glass, and no layer is
/// leased for it while it lasts; at its end its snapshot goes back to the pool.
#[test]
fn a_csd_windows_ghost_is_its_surfaces_alone_on_the_gpu() {
    // A fixture each: fx's clock follows the frames' targets, which run ahead of the time.
    for decorated in [false, true] {
        surfaces_alone(decorated);
    }
}

fn surfaces_alone(decorated: bool) {
    let what = if decorated { "borderless" } else { "csd" };
    let mut gpu = desk(
        &format!("a_csd_windows_ghost_is_its_surfaces_alone_on_the_gpu_{what}"),
        Scale120::ONE,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (width, height) = WINDOW;
    let (toplevel, id) = if decorated {
        map_decorated(&mut gpu, &mut client, borderless(), AT)
    } else {
        let (toplevel, id, _) = map_white(&mut gpu, &mut client);
        (toplevel, id)
    };
    drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    let before = leased(&mut gpu);

    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let image = gpu
        .fixture()
        .state()
        .window_closing_freeze(id)
        .expect("the commit froze the close")
        .image;
    assert_eq!(
        (image.width(), image.height()),
        (f64::from(width), f64::from(height)),
        "{what}: the surfaces' area"
    );
    let (_, ghosts) = drawn_at(&mut gpu, &mut frames, start);
    let [ghost] = &ghosts[..] else {
        panic!("{what}: its ghost: {ghosts:?}");
    };
    assert_eq!(ghost.content, WINDOW, "{what}: its surfaces' image");
    assert_eq!(ghost.glasses, 0, "{what}: no glass");
    assert_eq!(
        leased(&mut gpu),
        (before.0, before.1 + 1),
        "{what}: its snapshot alone (layers, snapshots)"
    );

    let (_, ghosts) = drawn_at(&mut gpu, &mut frames, after(start, 450));
    assert!(ghosts.is_empty(), "{what}: the ghost ended: {ghosts:?}");
    assert_eq!(leased(&mut gpu), before, "{what}: its snapshot went back");
    gpu.fixture()
        .state_mut()
        .set_transition_defaults(TransitionDefaults::AT_ONCE);
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// Judgment-log 139 (S3's T3.4; D2, D12): a decorated ghost's images are let go of at its
/// end. While the ghost lasts, its image is a layer of the decorated box (the frame grown by
/// the decoration's reach) that resolves, and its grown snapshot went back to the pool once
/// the submission that composed the layer completed; once the ghost ended, a frame and the
/// pool's maintenance later, its image resolves no more, no layer or snapshot is leased for
/// it, and both images are back in the pool.
#[test]
fn a_decorated_ghosts_images_are_let_go_at_its_end_on_the_gpu() {
    let mut gpu = desk(
        "a_decorated_ghosts_images_are_let_go_at_its_end_on_the_gpu",
        Scale120::ONE,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, red_framed(), AT);
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    let before = leased(&mut gpu);
    let pooled = |gpu: &mut GpuFixture| {
        let stats = gpu.renderer().borrow().offscreen_stats();
        stats.returning + stats.idle
    };
    let pooled_before = pooled(&mut gpu);

    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let image = gpu
        .fixture()
        .state()
        .window_closing_freeze(id)
        .expect("the commit froze the close")
        .image;
    let (_, ghosts) = drawn_at(&mut gpu, &mut frames, start);
    let [ghost] = &ghosts[..] else {
        panic!("its ghost: {ghosts:?}");
    };
    assert_eq!(
        ghost.content,
        (image.width() as i32, image.height() as i32),
        "its image is its area"
    );
    assert!(
        image.width() > frame.width() && image.height() > frame.height(),
        "the decorated box grown by the reach: {image:?} about {frame:?}"
    );
    assert!(
        gpu.renderer()
            .borrow()
            .snapshot_texture(ghost.key)
            .is_some(),
        "its image resolves"
    );
    assert_eq!(
        leased(&mut gpu),
        (before.0 + 1, before.1),
        "a layer of the decorated box, its snapshot back in the pool (layers, snapshots)"
    );

    let key = ghost.key;
    let (_, ghosts) = drawn_at(&mut gpu, &mut frames, after(start, 450));
    assert!(ghosts.is_empty(), "the ghost ended");
    assert_eq!(leased(&mut gpu), before, "nothing leased for it");
    assert!(
        gpu.renderer().borrow().snapshot_texture(key).is_none(),
        "its image resolves no more"
    );
    assert!(
        pooled(&mut gpu) >= pooled_before + 2,
        "both its images are back in the pool"
    );

    gpu.fixture()
        .state_mut()
        .set_transition_defaults(TransitionDefaults::AT_ONCE);
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// Judgment-log 139 (S3's T3.5; D4, D11): a decorated window whose surface needs color
/// adaptation (tagged PQ on BT.2020: a managed decode) closes with the ghost of before: its
/// surfaces alone, as the snapshot holds them for each output to adapt (one image cannot be
/// adapted for its surfaces and not for its decoration), and no layer is leased for it. Its
/// client destroys its toplevel: a close by a null buffer's commit applies the surface's new
/// color plan (no buffer: no decode) before the closing commit is seen, so its seed holds no
/// decode, as before this chapter (judgment-log 139.4).
#[test]
fn a_color_managed_windows_ghost_is_its_surfaces_alone_on_the_gpu() {
    let mut gpu = desk(
        "a_color_managed_windows_ghost_is_its_surfaces_alone_on_the_gpu",
        Scale120::ONE,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, red_framed(), AT);
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let pq = client.create_from_params(creator).expect("a create");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client
        .set_image_description(manager, toplevel, pq)
        .expect("tagged");
    client.commit(toplevel).expect("the description");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (live, _) = drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    let mid_y = (frame.top() + frame.bottom()) / 2.0;
    assert!(
        near(
            at(&live, 1.0, frame.left() + 1.5, mid_y),
            [255.0, 0.0, 0.0],
            1.0
        ),
        "its decoration drawn live"
    );
    let before = leased(&mut gpu);

    let start = MonotonicClock.now();
    client
        .destroy_toplevel(toplevel)
        .expect("the toplevel goes");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let image = gpu
        .fixture()
        .state()
        .window_closing_freeze(id)
        .expect("the commit froze the close")
        .image;
    let (width, height) = WINDOW;
    assert_eq!(
        (image.width(), image.height()),
        (f64::from(width), f64::from(height)),
        "the surfaces' area"
    );
    let scene = frames.decorated_scene_at(&mut gpu, start);
    let [ghost] = &scene.ghosts[..] else {
        panic!("its ghost: {:?}", scene.ghosts.len());
    };
    assert!(
        ghost.decodes.iter().any(|d| !d.is_identity()) && ghost.glass.glasses.is_empty(),
        "its snapshot with its surface's managed decode, no glass"
    );
    assert!(gpu.present_scene(&scene), "a frame");
    gpu.read_output();
    drop(scene);
    assert_eq!(
        leased(&mut gpu),
        (before.0, before.1 + 1),
        "its snapshot alone (layers, snapshots)"
    );

    let (_, ghosts) = drawn_at(&mut gpu, &mut frames, after(start, 450));
    assert!(ghosts.is_empty(), "the ghost ended");
    gpu.fixture()
        .state_mut()
        .set_transition_defaults(TransitionDefaults::AT_ONCE);
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// A client dmabuf of `size` painted all `rgb`, made a wl_buffer of `client` (its import check
/// runs at the next pump); the buffer object stays the test's.
fn painted(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    size: (i32, i32),
    rgb: [u8; 3],
) -> (ClientBuffer, koke_gpu::testing::TestBuffer) {
    let bo = testing::painted_buffer(gpu.env(), (size.0 as u32, size.1 as u32), |_, _| rgb);
    let planes = bo.planes();
    let spec = DmabufSpec {
        width: size.0,
        height: size.1,
        fourcc: DrmFourcc::Xrgb8888 as u32,
        modifier: u64::from(DrmModifier::Linear),
        planes: planes
            .iter()
            .map(|p| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: p.stride,
            })
            .collect(),
    };
    drop(planes);
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    (buffer, bo)
}

/// Pumps until `client`'s requests are applied, its dmabufs' commits too (their fences
/// waited for).
fn applied(gpu: &mut GpuFixture, client: &mut TestClient) {
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    gpu.fixture()
        .pump_until(&mut [client], |f, _| f.census().count(FENCE_WAITS) == 0)
        .expect("the commit applies");
}

/// Whether a frame of the fixture's renderer imported the latest commit of window `id`'s
/// surface.
fn latest_drawn(gpu: &mut GpuFixture, id: WindowId) -> bool {
    let surface = gpu
        .fixture()
        .state()
        .windows()
        .get(id)
        .and_then(|record| Some(record.window().toplevel()?.wl_surface().clone()))
        .expect("the window's surface");
    gpu.renderer().borrow().holds_latest(&surface)
}

/// The renderer's cached client textures and the device's imported dmabufs.
fn imports(gpu: &mut GpuFixture) -> (u64, u64) {
    let census = gpu.env().census().snapshot();
    (
        census.count(DMABUF_CACHE),
        census.count(IMAGE_IMPORTED_DMABUF),
    )
}

/// How the dmabuf window of [`a_ghost_after_a_dmabuf_commit_no_frame_drew_shows_it_on_the_gpu`]
/// goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DmabufClose {
    /// Its toplevel goes.
    Destroyed,
    /// Its toplevel goes, and the latest buffer's wl_buffer with it, before the copy.
    BufferDestroyed,
    /// Its client disconnects.
    ClientGone,
    /// A window kokeWM decorates, its toplevel gone after a commit of its size.
    Decorated,
    /// A window kokeWM decorates, its toplevel gone after a commit of another size.
    DecoratedResized,
}

/// Judgment-log 141 (T-W5): a window whose client committed a dmabuf (blue) after the last
/// frame drew its first one (red) closes on a ghost of the latest buffer: its first frame
/// shows blue where the window was, though no frame imported it. The copy finds the buffer's
/// import in the renderer's cache; if its wl_buffer went before the copy (destroyed with the
/// close, or its client gone), it imports the buffer for the copy alone, which no cache
/// keeps (the destroyed buffer's import stays dropped) and which goes once the ghost ended.
/// A window kokeWM decorates keeps its decoration when the latest buffer is of its size
/// (the ghost's image is larger than the window); after a commit of another size it closes
/// on its surfaces alone (`Undressed::Resized`, said at DEBUG). Each case runs to its end
/// though another fails.
#[test]
fn a_ghost_after_a_dmabuf_commit_no_frame_drew_shows_it_on_the_gpu() {
    every_case(
        &[
            DmabufClose::Destroyed,
            DmabufClose::BufferDestroyed,
            DmabufClose::ClientGone,
            DmabufClose::Decorated,
            DmabufClose::DecoratedResized,
        ],
        latest_dmabuf,
    );
}

fn latest_dmabuf(how: DmabufClose) {
    let mut gpu = desk(
        &format!("a_ghost_after_a_dmabuf_commit_no_frame_drew_shows_it_on_the_gpu_{how:?}"),
        Scale120::ONE,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let decorated = matches!(how, DmabufClose::Decorated | DmabufClose::DecoratedResized);
    let (toplevel, id) = if decorated {
        map_decorated(&mut gpu, &mut client, red_framed(), AT)
    } else {
        let (toplevel, id, _) = map_white(&mut gpu, &mut client);
        (toplevel, id)
    };
    let (red, _red_bo) = painted(&mut gpu, &mut client, WINDOW, [255, 0, 0]);
    client.attach_buffer(toplevel, red).expect("a red buffer");
    applied(&mut gpu, &mut client);
    drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
    assert!(
        latest_drawn(&mut gpu, id),
        "{how:?}: a frame drew the red buffer"
    );
    let size = match how {
        DmabufClose::DecoratedResized => (WINDOW.0 + 16, WINDOW.1 + 12),
        _ => WINDOW,
    };
    let (blue, _blue_bo) = painted(&mut gpu, &mut client, size, [0, 0, 255]);
    client.attach_buffer(toplevel, blue).expect("a blue buffer");
    applied(&mut gpu, &mut client);
    assert!(
        !latest_drawn(&mut gpu, id),
        "{how:?}: no frame drew the blue buffer"
    );
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    let before = imports(&mut gpu);

    let start = MonotonicClock.now();
    let ((), log) = capture(|| match how {
        DmabufClose::ClientGone => {
            drop(client);
            gpu.fixture()
                .pump_until(&mut [], |f, _| f.state().windows().get(id).is_none())
                .expect("the client's end");
        }
        _ => {
            client
                .destroy_toplevel(toplevel)
                .expect("the toplevel goes");
            if how == DmabufClose::BufferDestroyed {
                client.destroy_dmabuf(blue).expect("the blue buffer goes");
            }
            gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        }
    });
    assert_eq!(
        gpu.fixture().state().fx().ghost_count(),
        1,
        "{how:?}: its ghost"
    );
    // The client buffers that went with the close: the blue one, and the red one with its
    // client.
    let went = match how {
        DmabufClose::BufferDestroyed => 1,
        DmabufClose::ClientGone => 2,
        _ => 0,
    };
    let gone = went > 0;
    if gone {
        assert_eq!(
            imports(&mut gpu).0,
            before.0 - went,
            "{how:?}: the destroyed buffers' imports are dropped: {before:?}"
        );
    }
    let cached = imports(&mut gpu).0;
    let (first, ghosts) = drawn_at(&mut gpu, &mut frames, start);
    let [ghost] = &ghosts[..] else {
        panic!("{how:?}: its ghost drawn: {ghosts:?}");
    };
    assert_eq!(
        imports(&mut gpu).0,
        cached,
        "{how:?}: the copy adds no import to the cache"
    );
    let middle = (
        frame.left() + f64::from(WINDOW.0) / 2.0,
        frame.top() + f64::from(WINDOW.1) / 2.0,
    );
    let middle = if decorated {
        (middle.0 + 3.0, middle.1 + 28.0)
    } else {
        middle
    };
    assert!(
        near(at(&first, 1.0, middle.0, middle.1), [0.0, 0.0, 255.0], 2.0),
        "{how:?}: the ghost shows the latest buffer: {:?}",
        at(&first, 1.0, middle.0, middle.1)
    );
    let resized = log
        .lines("a closing window's ghost goes without its decoration")
        .iter()
        .any(|line| line.field("why") == Some(&Undressed::Resized.to_string()));
    match how {
        DmabufClose::Decorated => assert!(
            ghost.content.0 > WINDOW.0 + 6 && !resized,
            "{how:?}: dressed: {ghost:?} {log:?}"
        ),
        DmabufClose::DecoratedResized => assert!(
            ghost.content == size && resized,
            "{how:?}: its surfaces alone, as the latest frame's decoration does not fit: \
             {ghost:?} {log:?}"
        ),
        _ => assert_eq!(ghost.content, WINDOW, "{how:?}: its surfaces"),
    }

    let (_, ghosts) = drawn_at(&mut gpu, &mut frames, after(start, 450));
    assert!(ghosts.is_empty(), "{how:?}: the ghost ended");
    gpu.settle();
    gpu.renderer().borrow_mut().sweep_caches();
    gpu.settle();
    if gone {
        assert_eq!(
            imports(&mut gpu).1,
            before.1 - went,
            "{how:?}: the copy's own import went with the ghost, and so did the destroyed \
             buffers': {before:?}"
        );
    }
    gpu.fixture()
        .state_mut()
        .set_transition_defaults(TransitionDefaults::AT_ONCE);
    drop(frames);
    gpu.settle();
    gpu.finish();
}

/// How a window of
/// [`a_window_with_nothing_to_show_closes_without_a_ghost_and_says_why_on_the_gpu`] closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NothingToShow {
    /// A white shm window a frame drew, closed as it is: a ghost, and nothing said.
    Ordinary,
    /// A dmabuf window that no frame drew yet.
    NeverDrawn,
    /// A window a frame drew whose client then committed an shm buffer of another size.
    ShmResized,
    /// A window a frame drew whose client then committed its shm buffer again: its seed
    /// holds the persistent texture, which goes before the copy (the renderer's caches
    /// dropped).
    LostBeforeTheCopy,
    /// A window a frame drew, unmapped by a null buffer (its ghost ends), then mapped again
    /// by a buffer of the same size and format that no frame drew: its new mapping was not
    /// drawn yet.
    Remapped,
    /// [`NothingToShow::Remapped`] with a subsurface of a buffer of its own, which keeps its
    /// buffer and texture through the root's unmap: its new mapping was not drawn yet either.
    RemappedWithSubsurface,
    /// [`NothingToShow::RemappedWithSubsurface`], a frame drawing the new mapping before the
    /// close: a ghost, and nothing said (what the ghost shows is not read back).
    RemappedWithSubsurfaceDrawn,
}

impl NothingToShow {
    /// Whether its window closes with a ghost.
    fn has_ghost(self) -> bool {
        matches!(self, Self::Ordinary | Self::RemappedWithSubsurfaceDrawn)
    }
}

/// Judgment-log 141 (T-W10 and the log of W-i): a dmabuf window that no frame drew yet closes
/// without a ghost (J-987: nothing of it was shown), said once at DEBUG; a window a frame drew
/// whose last contents cannot be had (an shm commit of another size no frame drew) closes
/// without a ghost, said once at INFO; so does one whose kept texture went before its copy,
/// said once at INFO when the copy is queued; an ordinary close says nothing at INFO. A
/// window mapped again after a null buffer, closed before any frame drew its new mapping,
/// closes without a ghost (the previous mapping's contents were not this one's), said at
/// DEBUG (F3 of the fixup's review), and so does one whose subsurface kept its buffer and
/// texture through the unmap (judgment-log 145, C8-2 of the M8 review: no ghost of the old
/// subsurface alone); once a frame drew the new mapping, it closes on a ghost. Each case runs
/// to its end though another fails.
#[test]
fn a_window_with_nothing_to_show_closes_without_a_ghost_and_says_why_on_the_gpu() {
    every_case(
        &[
            NothingToShow::Ordinary,
            NothingToShow::NeverDrawn,
            NothingToShow::ShmResized,
            NothingToShow::LostBeforeTheCopy,
            NothingToShow::Remapped,
            NothingToShow::RemappedWithSubsurface,
            NothingToShow::RemappedWithSubsurfaceDrawn,
        ],
        nothing_to_show,
    );
}

fn nothing_to_show(how: NothingToShow) {
    use tracing::Level;

    let mut gpu = desk(
        &format!("a_window_with_nothing_to_show_closes_without_a_ghost_{how:?}"),
        Scale120::ONE,
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    // How far the frames ahead of the clock moved the simulation's time: a change takes effect
    // there or at the clock, whichever is later.
    let mut sim = MonotonicClock.now();
    let _bo;
    let (toplevel, id) = if how == NothingToShow::NeverDrawn {
        let (buffer, bo) = painted(&mut gpu, &mut client, WINDOW, [0, 0, 255]);
        _bo = Some(bo);
        let toplevel = client.create_toplevel().expect("a toplevel");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("mapped");
        applied(&mut gpu, &mut client);
        let id = gpu.fixture().state().windows().focus().expect("the window");
        (toplevel, id)
    } else {
        _bo = None;
        let (toplevel, id, _) = map_white(&mut gpu, &mut client);
        if matches!(
            how,
            NothingToShow::RemappedWithSubsurface | NothingToShow::RemappedWithSubsurfaceDrawn
        ) {
            let sub = client
                .create_subsurface(toplevel, (16, 12))
                .expect("a subsurface");
            client
                .attach_subsurface_shm(
                    sub,
                    ShmContents::PatternIn(wayland_client::protocol::wl_shm::Format::Xrgb8888),
                )
                .expect("the subsurface's buffer");
            client.commit(toplevel).expect("the tree applies");
            applied(&mut gpu, &mut client);
        }
        drawn_at(&mut gpu, &mut frames, MonotonicClock.now());
        (toplevel, id)
    };
    match how {
        NothingToShow::ShmResized => {
            let (width, height) = (WINDOW.0 + 16, WINDOW.1 + 12);
            client
                .attach_shm(toplevel, ShmContents::White { width, height })
                .expect("a larger buffer");
        }
        NothingToShow::LostBeforeTheCopy => {
            let (width, height) = WINDOW;
            client
                .rewrite(toplevel, [0, 0, width, height])
                .expect("the same buffer again");
        }
        NothingToShow::Remapped
        | NothingToShow::RemappedWithSubsurface
        | NothingToShow::RemappedWithSubsurfaceDrawn => {
            client.unmap(toplevel).expect("the window unmaps");
            gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
            sim = after(MonotonicClock.now(), 450);
            let scene = frames.decorated_scene_at(&mut gpu, sim);
            assert!(
                gpu.present_scene(&scene),
                "{how:?}: a frame past the ghost's end"
            );
            gpu.read_output();
            assert_eq!(
                gpu.fixture().state().fx().ghost_count(),
                0,
                "{how:?}: the unmap's ghost ended"
            );
            assert!(client.is_configured(toplevel), "{how:?}: configured again");
            let (width, height) = WINDOW;
            client
                .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
                .expect("mapped again");
        }
        NothingToShow::Ordinary | NothingToShow::NeverDrawn => {}
    }
    applied(&mut gpu, &mut client);
    if how == NothingToShow::RemappedWithSubsurfaceDrawn {
        sim = sim.max(MonotonicClock.now());
        drawn_at(&mut gpu, &mut frames, sim);
    }
    assert_eq!(
        latest_drawn(&mut gpu, id),
        how.has_ghost(),
        "{how:?}: whether a frame drew the latest commit"
    );

    // A close told behind the simulation's time takes effect there (ADR-006 decision 8).
    let start = sim.max(MonotonicClock.now());
    let ((), mut log) = capture(|| {
        client
            .destroy_toplevel(toplevel)
            .expect("the toplevel goes");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    });
    let ghosts = gpu.fixture().state().fx().ghost_count();
    if how == NothingToShow::LostBeforeTheCopy {
        assert_eq!(ghosts, 1, "{how:?}: its ghost starts from the kept texture");
        gpu.renderer().borrow_mut().invalidate_caches();
        let (scene, queued) = capture(|| frames.decorated_scene_at(&mut gpu, start));
        assert!(scene.ghosts.is_empty(), "{how:?}: no ghost drawn");
        log = queued;
        assert_eq!(
            gpu.fixture().state().fx().ghost_count(),
            0,
            "{how:?}: its ghost ends with the copy"
        );
    } else {
        assert_eq!(
            ghosts,
            usize::from(how.has_ghost()),
            "{how:?}: its ghost or none"
        );
    }
    let said: Vec<_> = log
        .lines("a closing window has no ghost")
        .into_iter()
        .map(|line| (line.level, line.field("why").map(str::to_owned)))
        .collect();
    let want = match how {
        NothingToShow::Ordinary | NothingToShow::RemappedWithSubsurfaceDrawn => vec![],
        NothingToShow::NeverDrawn
        | NothingToShow::Remapped
        | NothingToShow::RemappedWithSubsurface => {
            vec![(Level::DEBUG, Some(NoSeed::NothingDrawn.to_string()))]
        }
        NothingToShow::ShmResized | NothingToShow::LostBeforeTheCopy => {
            vec![(Level::INFO, Some(NoSeed::NothingLeft.to_string()))]
        }
    };
    assert_eq!(said, want, "{how:?}: {log:?}");
    if how.has_ghost() {
        assert!(
            log.at_or_above(Level::INFO).is_empty(),
            "{how:?}: nothing said at INFO: {log:?}"
        );
    }
    let scene = frames.decorated_scene_at(&mut gpu, after(start, 450));
    let left: Vec<_> = scene.ghosts.iter().map(|g| (g.alpha, g.drawn)).collect();
    assert!(left.is_empty(), "{how:?}: no ghost at the end: {left:?}");
    gpu.fixture()
        .state_mut()
        .set_transition_defaults(TransitionDefaults::AT_ONCE);
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// How the window of
/// [`a_window_closed_mid_open_closes_from_the_opens_look_whatever_it_committed_on_the_gpu`]
/// closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MidOpen {
    /// Its toplevel goes, no commit since the last frame (its seed: the frame's import).
    Drawn,
    /// Its toplevel goes right after a commit that no frame drew (the persistent texture).
    Committed,
    /// Its client unmaps it (a null buffer) right after a commit that no frame drew.
    CommittedThenUnmapped,
    /// A window kokeWM decorates: its toplevel goes right after a commit no frame drew.
    DecoratedCommitted,
}

/// The rule of `trigger` for every window: the SDK's zoom (declared effect 1) from 0.93 of
/// the window's size, fading, linear over `ms`.
fn zoom_rule(trigger: AnimationTrigger, ms: u32) -> AnimationRule {
    AnimationRule {
        trigger,
        window_match: None,
        spec: AnimationSpec {
            effect: Built::Zoom,
            duration_ms: ms,
            curve: None,
            params: Some(koke_policy::contract::EffectParams::Zoom(
                koke_policy::contract::ZoomParams { from_scale: 0.93 },
            )),
            user_effect: Some(EffectId(1)),
        },
    }
}

/// A window's look as a frame drew it: where its frame is drawn, where it rests, its alpha.
type Look = (Rect<f64, GlobalLogical>, Rect<f64, GlobalLogical>, f64);

/// Judgment-log 141 (T-W6, T-W7, T-W9): a window closed 100 ms into its open (the SDK's zoom
/// from 0.93 over 260 ms; the close the same zoom over 220 ms) closes on a ghost that starts
/// from the open's look, whatever its client committed since the last frame: with no commit
/// (its seed the frame's import; the guard, as before this chapter), and right after a commit
/// no frame drew, its toplevel gone or unmapped by a null buffer (its seed the persistent
/// texture). The ghost's first frame (at the last frame's target, where the close takes
/// effect) is the open's last look (the same alpha and scale about the same middle); the
/// ghosts of the three cases are the same at +100 and +125 ms; nothing is drawn of them past
/// the close's end. A window kokeWM decorates closes the same way, dressed.
///
/// The timeline is the simulation's, ahead of the time: a lead frame 2 s ahead makes the
/// simulation jump there, the map and the close take effect at the simulation's time (fx's
/// rule), so that each step is exact on a slow gate.
///
/// Each case after the guard runs to its end though another fails.
#[test]
fn a_window_closed_mid_open_closes_from_the_opens_look_whatever_it_committed_on_the_gpu() {
    let drawn = mid_open(MidOpen::Drawn);
    every_case(
        &[
            MidOpen::Committed,
            MidOpen::CommittedThenUnmapped,
            MidOpen::DecoratedCommitted,
        ],
        move |case| {
            let ghost = mid_open(case);
            if case == MidOpen::DecoratedCommitted {
                return;
            }
            for ((a, alpha_a), (b, alpha_b)) in drawn.iter().zip(&ghost) {
                let same = [
                    (a.left(), b.left()),
                    (a.top(), b.top()),
                    (a.width(), b.width()),
                    (a.height(), b.height()),
                    (*alpha_a, *alpha_b),
                ]
                .iter()
                .all(|(x, y)| (x - y).abs() < 1e-6);
                assert!(
                    same,
                    "{case:?}: the same ghost as with no commit: {drawn:?} {ghost:?}"
                );
            }
        },
    );
}

/// Closes a window 100 ms into its open (see the test); the ghost's drawn rect and alpha at
/// +100 and +125 ms.
fn mid_open(case: MidOpen) -> [(Rect<f64, GlobalLogical>, f64); 2] {
    let mut gpu = fixture(&format!(
        "a_window_closed_mid_open_closes_from_the_opens_look_{case:?}"
    ));
    let state = gpu.fixture().state_mut();
    state
        .policy
        .declarations_mut()
        .declare_effects(EffectSet::of(sdk_samples()));
    state.follow_declared_effects();
    state.declare_animation_rules(vec![
        zoom_rule(AnimationTrigger::Open, 260),
        zoom_rule(AnimationTrigger::Close, 220),
    ]);
    let mut frames = Frames::default();
    let t0 = after(MonotonicClock.now(), 2000);
    drawn_at(&mut gpu, &mut frames, t0);
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = if case == MidOpen::DecoratedCommitted {
        map_decorated(&mut gpu, &mut client, red_framed(), AT)
    } else {
        let (toplevel, id, _) = map_white(&mut gpu, &mut client);
        (toplevel, id)
    };
    let mut open: Option<Look> = None;
    for ms in [25, 50, 75, 100] {
        let scene = frames.decorated_scene_at(&mut gpu, after(t0, ms));
        open = scene
            .windows
            .iter()
            .find_map(|w| w.visual.as_ref().map(|v| (v.drawn, v.rest, v.alpha)));
        assert!(gpu.present_scene(&scene), "{case:?}: a frame at +{ms} ms");
        gpu.read_output();
    }
    let (open_drawn, open_rest, open_alpha) = open.expect("the window drawn as it opens");
    assert!(
        open_alpha > 0.1 && open_alpha < 0.9 && open_drawn.width() < open_rest.width(),
        "{case:?}: the open is under way at +100 ms: {open:?}"
    );
    if case != MidOpen::Drawn {
        let (width, height) = WINDOW;
        client
            .rewrite(toplevel, [0, 0, width, height])
            .expect("a new commit");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        assert!(
            !latest_drawn(&mut gpu, id),
            "{case:?}: no frame drew the commit"
        );
    }
    if case == MidOpen::CommittedThenUnmapped {
        client.unmap(toplevel).expect("the window unmaps");
    } else {
        client
            .destroy_toplevel(toplevel)
            .expect("the toplevel goes");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(
        MonotonicClock.now() < after(t0, 100),
        "{case:?}: the close takes effect at the last frame's target"
    );
    assert_eq!(
        gpu.fixture().state().fx().ghost_count(),
        1,
        "{case:?}: its ghost"
    );
    let image = gpu
        .fixture()
        .state()
        .window_closing_freeze(id)
        .expect("the commit froze the close")
        .image;
    let mut looks = Vec::new();
    for ms in [100, 125] {
        let (_, ghosts) = drawn_at(&mut gpu, &mut frames, after(t0, ms));
        let [ghost] = &ghosts[..] else {
            panic!("{case:?}: its ghost at +{ms} ms: {ghosts:?}");
        };
        if ms == 100 {
            let scale = ghost.drawn.width() / image.width();
            let middle = |r: &Rect<f64, GlobalLogical>| {
                ((r.left() + r.right()) / 2.0, (r.top() + r.bottom()) / 2.0)
            };
            let (gx, gy) = middle(&ghost.drawn);
            let (ox, oy) = middle(&open_drawn);
            // A decorated ghost's image is its frame grown by the reach, its corner on whole px.
            let within = if case == MidOpen::DecoratedCommitted {
                1.0
            } else {
                1e-6
            };
            assert!(
                (ghost.alpha - open_alpha).abs() < 1e-6
                    && (scale - open_drawn.width() / open_rest.width()).abs() < 1e-6
                    && (gx - ox).abs() < within
                    && (gy - oy).abs() < within,
                "{case:?}: the ghost starts from the open's last look: {ghost:?} {open:?}"
            );
            if case == MidOpen::DecoratedCommitted {
                assert!(
                    ghost.content.0 > WINDOW.0 + 6,
                    "{case:?}: dressed: {ghost:?}"
                );
            }
        }
        looks.push((ghost.drawn, ghost.alpha));
    }
    let (_, ghosts) = drawn_at(&mut gpu, &mut frames, after(t0, 340));
    assert!(ghosts.is_empty(), "{case:?}: nothing past the close's end");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
    [looks[0], looks[1]]
}
