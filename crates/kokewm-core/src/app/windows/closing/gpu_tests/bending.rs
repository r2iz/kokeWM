// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 of a window a policy's own close effect bends (the user's decision of 2026-12-26): its
//! ghost is bent as the live window is by the same effect, its frame, corners, shadow and glass
//! with it, by a user's shader too; where the pool refuses its images it keeps its bend and
//! loses its glass's blur, or its decoration; a color-managed window keeps its color.

use koke_geom::{OutputFrame, Transform};
use koke_policy::contract::Curve;

use super::*;
use crate::app::effects::Effect as Heavy;
use crate::app::effects::glass_tests::{
    barred_glass_decoration, glass_decoration, tinted_glass_decoration,
};
use crate::app::trial::BuildId;
use crate::app::windows::closing::testing::{BEND, close_bent};
use crate::fx::{DeclaredChoice, ShaderLook, Tilt};
use crate::output::configure::HeadId;
use crate::testkit::user_shaders::{cutting, install};

mod clients;
mod turned;

/// How far a window of [`WINDOW`] is squeezed toward the middle of the desk's bottom edge in
/// the tests that compare it: its lower half well below its rest.
const FAR: f32 = 0.35;
/// The right half of what lies behind: blue, its left edge under the window's middle.
const BLUE: [u8; 4] = [0xE0, 0x60, 0x10, 0xFF];
const EDGE: i32 = 96;

/// Squeezes the live window `id` by the policy's own bend ([`BEND`]) by `t` from `now`, as a minimize would.
fn bend_live(gpu: &mut GpuFixture, id: WindowId, t: f32, now: MonoTime) {
    let state = gpu.fixture().state_mut();
    let t = f64::from(t);
    let choice = crate::fx::TransitionChoice::Declared(DeclaredChoice {
        effect: BEND.0,
        otherwise: Box::new(crate::fx::TransitionChoice::AtOnce),
        timing: Some(TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_secs(5),
            curve: koke_anim::Curve::Lut(koke_anim::Lut::new(&[t, t]).expect("a curve")),
            params: None,
        }),
        context: None,
    });
    let choice = state.with_start_context(id, Trigger::Minimize, false, choice);
    assert!(
        matches!(choice, crate::fx::TransitionChoice::Declared(_)),
        "{choice:?}"
    );
    state.fx_mut().hide(id, &choice, now);
}

/// The scene for `target` as the runtime makes it, the windows and the ghosts drawn by the
/// user's shader of `shade` if any (set where the app resolves it, the ghosts' glasses told
/// after it as the app tells them).
fn scene_of(gpu: &mut GpuFixture, target: MonoTime, shade: Option<&ShaderLook>) -> Scene {
    let vk = gpu.renderer();
    queue_snapshots(gpu.fixture().state_mut(), &mut vk.borrow_mut());
    drop(vk);
    let out = gpu.frame();
    gpu.prepared_scene_with(target, |scene| {
        let windows = scene.windows.iter_mut().filter_map(|w| w.visual.as_mut());
        let ghosts = scene.ghosts.iter_mut().filter_map(|g| g.look.as_mut());
        for visual in windows.chain(ghosts.map(|look| &mut look.visual)) {
            if shade.is_some() {
                visual.shader = shade.cloned();
            }
        }
        for ghost in &mut scene.ghosts {
            let glass = ghost.glass.clone();
            *ghost = (ghost.clone()).with_glasses(glass.glasses, glass.masks, &out);
        }
    })
}

type Scene = crate::elements::scene::SceneSnapshot;

/// Presents `scene` and reads the output back (a scene that changes nothing draws no frame: the
/// output keeps its last).
fn shown(gpu: &mut GpuFixture, scene: &Scene) -> Image8 {
    gpu.present_scene(scene);
    gpu.read_output()
}

/// Asserts that `ghost` shows what `live` does. The two images differ in size (a ghost's holds
/// its decoration's whole reach), so that their meshes split elsewhere and an edge lies a
/// fraction of a px aside: each pixel is among the other image's around it, and none is far off
/// the one in its place, but for the few of the squeeze's tip, a px or two wide, where it shows
/// one px of many of the window's; a blur's grain differs with where its image begins. (Moved by
/// a px, or without its corners, shadow or blur, the ghost differs in hundreds.)
fn assert_lies_as(gpu: &mut GpuFixture, name: &str, live: &Image8, ghost: &Image8) {
    const FAR_OFF: u8 = 64;
    const GRAIN: u8 = 16;
    const TIP: usize = 32;
    let (width, height) = (live.width, live.height);
    let among = |image: &Image8, around: &Image8, (x, y): (u32, u32)| {
        let near: Vec<[u8; 4]> = (y.saturating_sub(1)..(y + 2).min(height))
            .flat_map(|y| (x.saturating_sub(1)..(x + 2).min(width)).map(move |x| (x, y)))
            .map(|(x, y)| around.rgba(x, y))
            .collect();
        let pixel = image.rgba(x, y);
        (0..3).all(|c| {
            let values = near.iter().map(|p| p[c]);
            let (low, high) = (values.clone().min(), values.max());
            let (low, high) = (low.expect("a pixel"), high.expect("a pixel"));
            (low.saturating_sub(GRAIN)..=high.saturating_add(GRAIN)).contains(&pixel[c])
        })
    };
    let pixels = || (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let off = pixels()
        .filter(|&(x, y)| {
            let (a, b) = (live.rgba(x, y), ghost.rgba(x, y));
            let far_off = (0..3).any(|c| a[c].abs_diff(b[c]) > FAR_OFF);
            far_off || !among(live, ghost, (x, y)) || !among(ghost, live, (x, y))
        })
        .count();
    eprintln!("{name}: {off} px off");
    if off > TIP {
        assert_matches(gpu, name, live, ghost, Tolerance::FILTERED);
        panic!("{name}: {off} px off");
    }
}

/// What lies behind the window on its desk: light on the left of [`EDGE`], blue on its right.
fn map_behind(gpu: &mut GpuFixture, client: &mut TestClient) -> [ClientToplevel; 2] {
    let light = map_light(gpu, client);
    let blue = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let (width, height) = (DESK.0 - EDGE, DESK.1);
    client
        .ack_configure_and_attach_shm(blue, ShmContents::White { width, height })
        .expect("mapped");
    client.fill(blue, BLUE, [0, 0, 4096, 4096]).expect("filled");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let id = state.windows().focus().expect("the new window");
    let size = Size::new(f64::from(width), f64::from(height)).expect("a size");
    let half = Rect::new(Point::new(f64::from(EDGE), 0.0), size).expect("the right half");
    state.apply_effect(Effect::Wm(WmOp::Place(id, half)));
    [light, blue]
}

/// An opaque red frame with corners of 16 casting a dark drop shadow.
fn rounded_frame() -> UiSceneRevision {
    let shadow = Shadow {
        color: Color(0x0000_00C0),
        radius: 4.0,
        offset_x: 0.0,
        offset_y: 8.0,
        spread: 0.0,
        blend: None,
    };
    let look = Style {
        fill: Some(Fill::Solid(Color(0xFF00_00FF))),
        corner_radius: Some(16.0),
        shadows: Some(vec![shadow]),
        ..Style::default()
    };
    framed_looking((WINDOW.0 as u32, WINDOW.1 as u32), look, None)
}

/// A clear glass (its blur alone) around the client, its bar a translucent red over it.
fn glass_frame() -> UiSceneRevision {
    let size = (WINDOW.0 as u32, WINDOW.1 as u32);
    barred_glass_decoration(size, 6.0, Color(0), Color(0xFF00_0040))
}

/// Closes `toplevel` with its client's unmap; a time its ghost runs at from then on (its close
/// may write a trial's marker first, however long the disk takes).
fn close(gpu: &mut GpuFixture, client: &mut TestClient, toplevel: ClientToplevel) -> MonoTime {
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    MonotonicClock.now()
}

/// Ends a test: what is still open goes at once.
fn finish(mut gpu: GpuFixture, mut client: TestClient, open: &[ClientToplevel]) {
    let state = gpu.fixture().state_mut();
    state.declare_animation_rules(Vec::new());
    state.set_transition_defaults(TransitionDefaults::AT_ONCE);
    for &toplevel in open {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    gpu.fixture().state_mut().end_ghosts();
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// A policy's own close effect bends its ghost as the same effect bends the live window: the
/// ghost's frame is the live window's at the same squeeze, of a rounded frame with a shadow and
/// of a clear glass whose blur is all there is of it around the client but for its bar, at the
/// scales 1 and 1.5, and of one without a bar; the ghost's glass blurs through its mask on the
/// mesh. A user's shader that clears the window's dark parts and thins the rest does so with its
/// ghost and the ghost's glass. Each ghost goes through an output's LUT (ADR-048) once.
#[test]
fn a_policys_own_close_bends_the_ghost_as_it_bends_the_live_window_on_the_gpu() {
    for (wire, decoration) in [
        (120, "frame"),
        (180, "frame"),
        (120, "glass"),
        (180, "glass"),
        (120, "bare-glass"),
    ] {
        bends_as_the_live_window(wire, decoration, None);
    }
}

/// The user's turn of a window: its name, in its plane, and in depth.
type Turn = (&'static str, f64, Tilt);

/// The same of a window at rest or `turned` by the user. In depth the window keeps its plane as
/// it is squeezed: no mesh's shader draws it then.
fn bends_as_the_live_window(wire: u32, decoration: &str, turned: Option<Turn>) {
    let (name, rotation, tilt) = turned.unwrap_or(("upright", 0.0, Tilt::default()));
    let what = format!("closing-bend-{decoration}-{wire}-{name}");
    let mut gpu = desk(&what, Scale120::from_wire(wire).expect("a scale"));
    install(&mut gpu);
    let mut client = gpu.fixture().connect().expect("a client");
    let behind = map_behind(&mut gpu, &mut client);
    let glass = decoration != "frame";
    let size = (WINDOW.0 as u32, WINDOW.1 as u32);
    let revision = match decoration {
        "glass" => glass_frame(),
        "bare-glass" => tinted_glass_decoration(size, 6.0, Color(0), None, None),
        _ => rounded_frame(),
    };
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, revision, AT);
    let state = gpu.fixture().state_mut();
    state.fx_mut().set_rotation(id, rotation);
    state.fx_mut().set_tilt(id, tilt);
    close_bent(state, Some(FAR));
    let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
    let rest = shown(&mut gpu, &scene);

    // By the window's color: a place would lie elsewhere in the ghost's image, which is larger.
    let mut shades = vec![None, Some(cutting(1.0, 0.8, 0.1))];
    shades.truncate(if tilt.is_flat() { 2 } else { 1 });
    let now = MonotonicClock.now();
    bend_live(&mut gpu, id, FAR, now);
    let live: Vec<Image8> = (shades.iter())
        .map(|shade| {
            let scene = scene_of(&mut gpu, after(now, 20), shade.as_ref());
            assert!(scene.ghosts.is_empty(), "{what}: the live window");
            shown(&mut gpu, &scene)
        })
        .collect();
    assert!(live[0].bytes != rest.bytes, "{what}: the live window bent");
    if let [bent, cut] = &live[..] {
        assert!(bent.bytes != cut.bytes, "{what}: and cut");
    }
    let back = crate::fx::TransitionChoice::AtOnce;
    let state = gpu.fixture().state_mut();
    state.fx_mut().show(id, &back, after(now, 20));

    let start = close(&mut gpu, &mut client, toplevel);
    for (shade, live) in shades.iter().zip(&live) {
        let name = if shade.is_some() { "-shaded" } else { "" };
        let scene = scene_of(&mut gpu, after(start, 40), shade.as_ref());
        let [ghost] = &scene.ghosts[..] else {
            panic!("{what}: its ghost: {}", scene.ghosts.len());
        };
        let masks = usize::from(glass && tilt.is_flat());
        assert_eq!(masks_drawn(ghost), masks, "{what}: its glass's masks");
        let ghost = shown(&mut gpu, &scene);
        assert_lies_as(&mut gpu, &format!("{what}{name}"), live, &ghost);
        gpu.assert_corrected_once(&scene, &format!("{what}{name}-corrected"));
    }
    finish(gpu, client, &[toplevel, behind[1], behind[0]]);
}

/// A low window that rests between two rows of pixels, on its way to a target far aside: each of
/// its rows is as far on its way as the ghost's as it was as the window's, though a fraction of a
/// px of the window's height is many across. So it is in a plain frame, in one that rounds its
/// client, and where its client draws its own shadow around it.
#[test]
fn a_window_between_two_rows_of_pixels_closes_bent_as_it_was_on_the_gpu() {
    let red = |corner_radius| {
        let look = Style {
            fill: Some(Fill::Solid(Color(0xFF00_00FF))),
            corner_radius,
            ..Style::default()
        };
        framed_looking((LOW.0 as u32, LOW.1 as u32), look, None)
    };
    for (what, wire, top, decoration) in [
        ("plain", 120, 20.49, Some(red(None))),
        ("plain", 180, 20.3, Some(red(None))),
        ("rounded", 180, 20.3, Some(red(Some(16.0)))),
        ("its-own", 120, 20.49, None),
        ("its-own", 180, 20.3, None),
    ] {
        let what = format!("closing-bend-between-pixels-{what}-{wire}");
        closes_bent_as_it_was(
            &what,
            Scale120::from_wire(wire).expect("a scale"),
            top,
            decoration,
        );
    }
}

/// The client area of a low window.
const LOW: (i32, i32) = (120, 12);

/// Maps a window of [`LOW`] at `at` whose client draws a shadow of 5 px around it.
fn map_with_its_own_shadow(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    at: (f64, f64),
) -> (ClientToplevel, WindowId) {
    const SHADOW: i32 = 5;
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let (width, height) = (LOW.0 + 2 * SHADOW, LOW.1 + 2 * SHADOW);
    client
        .set_window_geometry(toplevel, [SHADOW, SHADOW, LOW.0, LOW.1])
        .expect("a geometry");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("mapped");
    client
        .fill(toplevel, BLUE, [0, 0, 4096, 4096])
        .expect("filled");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    let id = state.windows().focus().expect("the new window");
    let size = Size::new(f64::from(LOW.0), f64::from(LOW.1)).expect("a size");
    let frame = Rect::new(Point::new(at.0, at.1), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    (toplevel, id)
}

fn closes_bent_as_it_was(
    what: &str,
    scale: Scale120,
    top: f64,
    decoration: Option<UiSceneRevision>,
) {
    const T: f32 = 0.15;
    let mut gpu = desk(what, scale);
    let k = scale.as_f64();
    gpu.set_output((640.0 * k) as i32, (200.0 * k) as i32, scale);
    let mut client = gpu.fixture().connect().expect("a client");
    let light = map_light(&mut gpu, &mut client);
    let at = (12.0, top);
    let (toplevel, id) = match decoration {
        Some(decoration) => map_decorated_of(&mut gpu, &mut client, LOW, decoration, at),
        None => map_with_its_own_shadow(&mut gpu, &mut client, at),
    };
    close_bent(gpu.fixture().state_mut(), Some(T));
    let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
    let rest = shown(&mut gpu, &scene);
    let now = MonotonicClock.now();
    bend_live(&mut gpu, id, T, now);
    let scene = scene_of(&mut gpu, after(now, 20), None);
    assert!(scene.ghosts.is_empty(), "{what}: the live window");
    let live = shown(&mut gpu, &scene);
    assert!(live.bytes != rest.bytes, "{what}: the live window bent");
    let state = gpu.fixture().state_mut();
    let back = crate::fx::TransitionChoice::AtOnce;
    state.fx_mut().show(id, &back, after(now, 20));

    let start = close(&mut gpu, &mut client, toplevel);
    let scene = scene_of(&mut gpu, after(start, 40), None);
    assert_eq!(scene.ghosts.len(), 1, "{what}: its ghost");
    let ghost = shown(&mut gpu, &scene);
    assert_lies_as(&mut gpu, what, &live, &ghost);
    finish(gpu, client, &[toplevel, light]);
}

/// How many of the glasses of `ghost` have their masks.
fn masks_drawn(ghost: &crate::elements::scene::SceneGhost) -> usize {
    let masks = ghost.glass.masks.iter();
    masks.filter(|mask| mask.image.is_some()).count()
}

/// The room the offscreen pool gives the dressed ghosts of the seeds that wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Room {
    /// For their copies alone: their compositions are refused.
    Copy,
    /// For their copies and their compositions: the masks of their glasses are refused.
    Composition,
    /// For their copies, their compositions and the largest of their masks.
    OneMask,
}

/// Limits the pool to `room`.
fn limit(gpu: &mut GpuFixture, room: Room) {
    use crate::vk_smithay::VkSmithayError;
    use koke_render::OffscreenKind::{Layer, Snapshot};
    let seeds = gpu.fixture().state().closing.seeds.iter();
    let sizes: Vec<_> = seeds.map(|waiting| waiting.seed.size()).collect();
    let renderer = gpu.renderer();
    let mut vk = renderer.borrow_mut();
    vk.sweep_caches();
    vk.set_offscreen_budget(0);
    let (mut held, mut needed) = (0, Vec::new());
    for kind in [Snapshot, Layer] {
        let sizes = sizes.iter().map(|size| (size.w, size.h).into());
        let images = sizes.map(|size| match vk.create_offscreen(kind, size) {
            Err(VkSmithayError::Render(koke_render::RenderError::OverBudget {
                needed,
                in_use,
                ..
            })) => {
                held = in_use;
                needed
            }
            other => panic!("the budget refuses the probe: {other:?}"),
        });
        needed.push(images.collect::<Vec<u64>>());
    }
    let [copies, layers] = &needed[..] else {
        unreachable!("two kinds");
    };
    let all = |images: &[u64]| images.iter().sum::<u64>();
    let past_the_copies = match room {
        Room::Copy => 0,
        Room::Composition => all(layers),
        Room::OneMask => all(layers) + layers.iter().max().expect("a seed"),
    };
    vk.set_offscreen_budget(held + all(copies) + past_the_copies);
}

/// How many pixels of `image` below row `y` are the white client's.
fn white_below(image: &Image8, y: u32) -> usize {
    let (width, height) = (image.width, image.height);
    (y..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| near(image.rgba(x, y), [255.0; 3], 2.0))
        .count()
}

/// Where the pool has no room for a bent ghost's images, it is bent all the same: without its
/// glass's mask (refused, or its draw dropped by koke-render) nothing blurs around it, its tint
/// in its image; without its composition its surfaces alone go down on the mesh.
#[test]
fn a_bent_ghost_the_pool_refuses_images_keeps_its_bend_on_the_gpu() {
    for room in [Some(Room::Copy), Some(Room::Composition), None] {
        let what = format!("{room:?}");
        let mut gpu = desk(
            &format!("a_bent_ghost_the_pool_refuses_images_{what}"),
            Scale120::ONE,
        );
        let mut client = gpu.fixture().connect().expect("a client");
        let behind = map_behind(&mut gpu, &mut client);
        let (toplevel, _) = map_decorated(&mut gpu, &mut client, glass_frame(), AT);
        close_bent(gpu.fixture().state_mut(), Some(FAR));
        let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
        let rest = shown(&mut gpu, &scene);
        assert_eq!(white_below(&rest, 112), 0, "{what}: the premise");

        let start = close(&mut gpu, &mut client, toplevel);
        if let Some(room) = room {
            limit(&mut gpu, room);
        }
        let mut scene = scene_of(&mut gpu, after(start, 40), None);
        gpu.renderer()
            .borrow_mut()
            .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
        let counts = |scene: &Scene| {
            let [ghost] = &scene.ghosts[..] else {
                panic!("{what}: its ghost: {}", scene.ghosts.len());
            };
            (ghost.glass.masks.len(), masks_drawn(ghost))
        };
        let images = gpu.fixture().state().fx().ghost_images();
        let dressed: Vec<_> = images.map(|image| image.glasses.len()).collect();
        let glasses = usize::from(room != Some(Room::Copy));
        assert_eq!(
            dressed,
            [glasses],
            "{what}: its image, its frame's tint in it"
        );
        match room {
            Some(Room::Copy) => assert_eq!(counts(&scene), (0, 0), "its surfaces alone"),
            Some(_) => assert_eq!(counts(&scene), (1, 0), "no mask, no blur"),
            None => {
                assert_eq!(counts(&scene), (1, 1), "its mask");
                let state = gpu.fixture().state_mut();
                let draws: Vec<_> = (state.fx().ghost_images())
                    .flat_map(|image| image.masks.iter())
                    .filter_map(|mask| mask.image.as_ref()?.draw())
                    .collect();
                assert_eq!(draws.len(), 1, "the mask's draw");
                state.offscreen_dropped(&draws);
                scene = scene_of(&mut gpu, after(start, 45), None);
                assert_eq!(counts(&scene), (1, 0), "dropped");
            }
        }
        let bent = shown(&mut gpu, &scene);
        assert!(
            white_below(&bent, 112) > 20,
            "{what}: its client goes down on the mesh: {}",
            white_below(&bent, 112)
        );
        finish(gpu, client, &[toplevel, behind[1], behind[0]]);
    }
}

/// A color-managed window's ghost is its surfaces alone, in its color on the mesh: squeezed by
/// next to nothing it shows what the live window did, a user's shader (which would read its
/// values without the conversion) left out.
#[test]
fn a_color_managed_windows_bent_ghost_keeps_its_color_on_the_gpu() {
    let mut gpu = desk(
        "a_color_managed_windows_bent_ghost_keeps_its_color_on_the_gpu",
        Scale120::ONE,
    );
    install(&mut gpu);
    let mut client = gpu.fixture().connect().expect("a client");
    let light = map_light(&mut gpu, &mut client);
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
    // A PQ value whose pixels differ from their color on the output.
    client
        .fill(toplevel, [0x60, 0x80, 0xA0, 0xFF], [0, 0, 4096, 4096])
        .expect("filled");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    close_bent(gpu.fixture().state_mut(), Some(1e-6));
    let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
    let live = shown(&mut gpu, &scene);
    let frame = gpu.fixture().state().windows().rect(id).expect("its frame");
    let middle = (
        frame.left() + 3.0 + f64::from(WINDOW.0) / 2.0,
        frame.top() + 28.0 + f64::from(WINDOW.1) / 2.0,
    );
    let color = at(&live, 1.0, middle.0, middle.1);
    let raw = [0xA0_u8, 0x80, 0x60];
    assert!(
        !near(color, raw.map(f64::from), 8.0),
        "the premise: converted: {color:?}"
    );

    let start = MonotonicClock.now();
    client
        .destroy_toplevel(toplevel)
        .expect("the toplevel goes");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    for shade in [None, Some(cutting(0.1, 1.0, 0.0))] {
        let scene = scene_of(&mut gpu, after(start, 40), shade.as_ref());
        let [ghost] = &scene.ghosts[..] else {
            panic!("its ghost: {}", scene.ghosts.len());
        };
        assert!(ghost.look.is_some(), "bent");
        assert!(ghost.decodes.iter().any(|d| !d.is_identity()), "managed");
        let bent = shown(&mut gpu, &scene);
        let kept = at(&bent, 1.0, middle.0, middle.1);
        assert!(
            near(kept, [color[0], color[1], color[2]].map(f64::from), 1.0),
            "its color, shaded {}: {kept:?}, not {color:?}",
            shade.is_some()
        );
    }
    finish(gpu, client, &[light]);
}

/// Which gate of a bend is closed as the window closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    /// None: it runs its bend.
    Open,
    /// Squeezimize's, whose mesh the bend is drawn on, before the close.
    BeforeTheClose,
    /// The same, once the ghost runs.
    AfterTheClose,
}

/// The gate holds squeezimize back from now on (its markers in `markers`), and a zap not.
fn hold_back(gpu: &mut GpuFixture, markers: &std::path::Path) {
    let state = gpu.fixture().state_mut();
    state.start_effects(Trials::open(TrialPlace {
        state: Some(markers),
        bypass: false,
        build: BuildId::of("a1b2c3d4e5f6-000000000000-111111111111", || {
            Err(std::io::ErrorKind::NotFound.into())
        }),
    }));
    let now = MonotonicClock.now();
    assert!(state.admit_heavy(Heavy::Squeezimize, now));
    state.effects_mut().device_lost();
    assert!(!state.effects().may_run(Heavy::Squeezimize));
    assert!(state.effects().may_run(Heavy::Zap));
}

/// A bend is drawn on squeezimize's mesh: where the gate holds that back, the close runs what
/// the rule says beside its effect (a fade here), frozen as such; held back while the ghost
/// runs, the ghost goes on without its bend.
#[test]
fn a_bend_the_gate_holds_back_closes_as_the_rule_says_beside_it_on_the_gpu() {
    for gate in [Gate::Open, Gate::BeforeTheClose, Gate::AfterTheClose] {
        let mut gpu = desk(
            &format!("a_bend_the_gate_holds_back_closes_as_the_rule_says_{gate:?}"),
            Scale120::ONE,
        );
        let markers = tempfile::tempdir().expect("a directory");
        let mut client = gpu.fixture().connect().expect("a client");
        let light = map_light(&mut gpu, &mut client);
        let (toplevel, id) = map_decorated(&mut gpu, &mut client, red_framed(), AT);
        close_bent(gpu.fixture().state_mut(), Some(FAR));
        let state = gpu.fixture().state_mut();
        let mut rule = close_rule(Built::Fade, 5000, Some(BEND));
        rule.spec.curve = Some(Curve::Lut(vec![FAR, FAR]));
        state.declare_animation_rules(vec![rule]);
        let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
        shown(&mut gpu, &scene);
        if gate == Gate::BeforeTheClose {
            hold_back(&mut gpu, markers.path());
        }
        let start = close(&mut gpu, &mut client, toplevel);
        let state = gpu.fixture().state();
        let frozen = state.window_closing_freeze(id).expect("the close froze");
        assert_eq!(frozen.declared, Some(BEND), "{gate:?}");
        let runs_it = gate != Gate::BeforeTheClose;
        assert_eq!(frozen.revision.is_some(), runs_it, "{gate:?}: {frozen:?}");
        if gate == Gate::AfterTheClose {
            hold_back(&mut gpu, markers.path());
        }
        let scene = scene_of(&mut gpu, after(start, 40), None);
        let [ghost] = &scene.ghosts[..] else {
            panic!("{gate:?}: its ghost: {}", scene.ghosts.len());
        };
        let squeezed = ghost
            .look
            .as_ref()
            .is_some_and(|l| l.visual.squeeze.is_some());
        assert_eq!(squeezed, gate == Gate::Open, "{gate:?}");
        // The rule's fade is held at 1 − FAR; the bend never fades.
        let alpha = if runs_it { 1.0 } else { 1.0 - FAR };
        assert!(
            (ghost.alpha - alpha).abs() < 1e-3,
            "{gate:?}: {}",
            ghost.alpha
        );
        finish(gpu, client, &[toplevel, light]);
    }
}

/// A window closes while all of it is in a taskbar on the next output, and the gate holds its
/// bend back while its ghost is still there: the ghost is drawn without the bend, on the output
/// its window rested on, and the other shows none of it.
#[test]
fn a_ghost_whose_bend_is_held_back_is_drawn_on_the_output_it_rests_on_on_the_gpu() {
    let mut gpu = desk(
        "a_ghost_whose_bend_is_held_back_is_drawn_on_the_output_it_rests_on",
        Scale120::ONE,
    );
    let markers = tempfile::tempdir().expect("a directory");
    let mut client = gpu.fixture().connect().expect("a client");
    let light = map_light(&mut gpu, &mut client);
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, red_framed(), AT);
    let left = gpu.fixture().output_id();
    let size = Size::new(DESK.0, DESK.1).expect("a size");
    let corner = Point::new(DESK.0, 0);
    let beside = OutputFrame::new(corner, size, Scale120::ONE, Transform::Normal);
    let beside = beside.expect("an output");
    let right = (gpu.fixture()).plug_output("beside", beside, HeadId(7));
    let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
    shown(&mut gpu, &scene);
    let over_5_s = |effect, params, curve| TransitionSpec {
        effect,
        duration: Duration::from_secs(5),
        curve,
        params,
    };
    let fade = over_5_s(EffectKind::Fade, None, koke_anim::Curve::Linear);
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(Trigger::Close, Some(fade));
    let state = gpu.fixture().state_mut();
    state.set_transition_defaults(defaults);
    let button = Size::new(40.0, 10.0).expect("a size");
    let target = Rect::new(Point::new(400.0, 150.0), button).ok();
    let held = koke_anim::Curve::Lut(koke_anim::Lut::new(&[0.97, 0.97]).expect("a curve"));
    let minimize = crate::fx::TransitionChoice::Animate(over_5_s(
        EffectKind::Squeezimize,
        Some(EffectParams::Squeezimize { target }),
        held,
    ));
    state.fx_mut().hide(id, &minimize, MonotonicClock.now());

    let start = close(&mut gpu, &mut client, toplevel);
    let vk = gpu.renderer();
    queue_snapshots(gpu.fixture().state_mut(), &mut vk.borrow_mut());
    drop(vk);
    // Whether each output draws the ghost, and if so whether bent.
    let drawn = |gpu: &mut GpuFixture, ms| {
        [left, right].map(|output| {
            let scene = (gpu.fixture().state_mut()).scene_at(output, after(start, ms));
            let looks = scene.ghosts.iter().map(|ghost| ghost.look.as_ref());
            let bent = looks.map(|look| look.is_some_and(|look| look.visual.squeeze.is_some()));
            bent.collect::<Vec<_>>()
        })
    };
    assert_eq!(drawn(&mut gpu, 40), [vec![], vec![true]], "in the taskbar");
    hold_back(&mut gpu, markers.path());
    assert_eq!(drawn(&mut gpu, 60), [vec![false], vec![]], "held back");
    finish(gpu, client, &[toplevel, light]);
}

/// What a frame of a bent close costs on the GPU beside one of the same window closing with a
/// zoom, and one a user's shader draws too, its glass's mask with it (drawn whole each time: a
/// glass window of 1600 × 1000 on 2560 × 1440), written to the test's artifacts: the first
/// frame, which composes the ghost's image and its glass's mask, and the median of those after
/// it, which draw them.
#[test]
fn what_a_bent_close_costs_on_the_gpu() {
    const SIZE: (i32, i32) = (1600, 1000);
    let mut record = String::new();
    let mut artifacts = None;
    for what in ["zoomed", "bent", "shaded"] {
        let shade = (what == "shaded").then(|| cutting(1.0, 0.9, 0.0));
        let mut gpu = ready(GpuFixture::for_timing(&format!(
            "what_a_{what}_close_costs"
        )));
        gpu.set_output(2560, 1440, Scale120::ONE);
        install(&mut gpu);
        let mut client = gpu.fixture().connect().expect("a client");
        let glass = glass_decoration((SIZE.0 as u32, SIZE.1 as u32), 12.0, None, None);
        let (toplevel, _) = map_decorated_of(&mut gpu, &mut client, SIZE, glass, (400.0, 150.0));
        let state = gpu.fixture().state_mut();
        if what == "zoomed" {
            state.declare_animation_rules(vec![close_rule(Built::Zoom, 5000, None)]);
        } else {
            close_bent(state, None);
        }
        let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
        shown(&mut gpu, &scene);
        let start = close(&mut gpu, &mut client, toplevel);
        let mut frames = (0..32).map(|n| {
            let scene = scene_of(&mut gpu, after(start, 100 + 50 * n), shade.as_ref());
            assert_eq!(scene.ghosts.len(), 1, "{what}: its ghost");
            gpu.present_measured(&scene)
        });
        let first = frames.next().expect("a frame");
        let mut later: Vec<_> = frames.collect();
        assert!(later.iter().all(|t| t.blur.is_some()), "{what}: its blur");
        later.sort_by_key(koke_render::PassTimes::total);
        let median = later[later.len() / 2];
        record += &format!(
            "{what}: first frame {:?} (snapshot {:?}, layer {:?}), then a median of {:?} \
             (blur {:?}, scene {:?}, the shader's {:?})\n",
            first.total(),
            first.snapshot,
            first.layer,
            median.total(),
            median.blur,
            median.scene,
            median.user,
        );
        artifacts = Some(gpu.env().artifact_dir());
        finish(gpu, client, &[toplevel]);
    }
    eprint!("{record}");
    let dir = artifacts.expect("the tests' artifacts");
    let _ = std::fs::write(dir.join("bent-close-times.txt"), record);
}
