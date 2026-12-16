// SPDX-License-Identifier: GPL-3.0-or-later
//! Snapshots of windows' surface trees through the adapter (M4 N4; ADR-003's M4 addendum, 4
//! and 5): a seed taken from what the renderer last imported of a tree, without importing
//! anything; its copy queued on the renderer and recorded before the uploads of the next
//! submission, so that it keeps what the window showed though the same submission uploads
//! a newer commit into the same persistent texture; the client buffers it reads held until
//! that submission completes; and the snapshot belonging to its renderer.

use std::time::Duration;

use koke_gpu::testing::{GpuTestEnv, SecondDevice, TestBuffer};
use koke_resource::census::Census;
use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::{Bind, Color32F, Frame, ImportAll, Renderer, RendererSuper};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Rectangle, Scale, Transform};

use super::{buffer, linear_dmabuf, renderer, scene_of, toplevel_surface};
use crate::app::census_keys::FENCE_WAITS;
use crate::app::in_flight::ClientBuffersInFlight;
use crate::elements::color::SceneColor;
use crate::output::{OutputViewSource, PresentRenderer as _};
use crate::testkit::cases::every_case;
use crate::testkit::client::{
    ClientBuffer, ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane, PATTERN_OFFSET,
    PATTERN_STRIDE, ShmContents, TestClient, pattern_byte,
};
use crate::testkit::fixture::Fixture;
use crate::vk_smithay::VkRenderer;
use crate::vk_smithay::cache::{DMABUF_CACHE, SURFACE_TEXTURES};
use crate::vk_smithay::renderer::generation::OFFSCREEN_PENDING;
use crate::vk_smithay::renderer::snapshots::{NoSeed, SnapshotSeed};
use crate::vk_smithay::testing::{painted_buffer, read_back};
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::view::OutputRenderer;

/// The size of the test client's toplevel buffers.
const WINDOW: (i32, i32) = (64, 48);
/// Where the subsurface sits on the toplevel's surface: it sticks out right and below.
const SUBSURFACE_AT: (i32, i32) = (48, 32);
/// The surface tree's bounds: the toplevel and the subsurface.
const TREE: (i32, i32) = (SUBSURFACE_AT.0 + WINDOW.0, SUBSURFACE_AT.1 + WINDOW.1);

/// The blue, green and red bytes of `pixels` (4 bytes each).
fn bgr(pixels: &[u8]) -> Vec<[u8; 3]> {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[b, g, r, _]| [*b, *g, *r])
        .collect()
}

/// Pixels of `got` and `want` that differ by more than one code in a channel.
fn off_by_more_than_one(got: &[[u8; 3]], want: &[[u8; 3]]) -> usize {
    assert_eq!(got.len(), want.len());
    got.iter()
        .zip(want)
        .filter(|(g, w)| g.iter().zip(w.iter()).any(|(a, b)| a.abs_diff(*b) > 1))
        .count()
}

/// The blue, green and red bytes of the pool of a [`ShmContents::Pattern`] buffer at pixel
/// (x, y), inverted `generation` times.
fn pool_bgr(x: usize, y: usize, generation: u8) -> [u8; 3] {
    let at = PATTERN_OFFSET as usize + y * PATTERN_STRIDE as usize + x * 4;
    [0, 1, 2].map(|i| {
        let b = pattern_byte(at + i);
        if generation.is_multiple_of(2) { b } else { !b }
    })
}

/// The pattern of a [`WINDOW`] buffer, inverted `generation` times.
fn pattern(generation: u8) -> Vec<[u8; 3]> {
    let (w, h) = (WINDOW.0 as usize, WINDOW.1 as usize);
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| pool_bgr(x, y, generation))
        .collect()
}

/// The left or the right [`WINDOW`] of `pixels`, an output twice as wide.
fn half(pixels: &[[u8; 3]], left: bool) -> Vec<[u8; 3]> {
    let (w, h) = (WINDOW.0 as usize, WINDOW.1 as usize);
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| pixels[y * 2 * w + x + if left { 0 } else { w }])
        .collect()
}

/// A client whose toplevel shows the pattern, with a patterned subsurface sticking out of
/// it when `subsurface`.
fn window(subsurface: bool) -> (Fixture, TestClient, ClientToplevel, WlSurface) {
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a toplevel");
    if subsurface {
        let sub = client
            .create_subsurface(toplevel, SUBSURFACE_AT)
            .expect("a subsurface");
        client
            .attach_subsurface_shm(
                sub,
                ShmContents::PatternIn(wayland_client::protocol::wl_shm::Format::Xrgb8888),
            )
            .expect("the subsurface's buffer");
        client.commit(toplevel).expect("the tree applies");
        fixture.roundtrip(&mut client).expect("the tree is applied");
    }
    let surface = toplevel_surface(&fixture);
    (fixture, client, toplevel, surface)
}

/// Draws `surface`'s tree at the origin of a `w`x`h` output of scale 1 through a damage
/// tracker (which imports it), with `extra` drawn 1:1 next to it; returns what the output
/// shows.
fn draw_tree(
    env: &GpuTestEnv,
    second: &SecondDevice,
    vk: &mut VkRenderer,
    surface: &WlSurface,
    size: (i32, i32),
    extra: Option<Copied<'_>>,
) -> Vec<[u8; 3]> {
    draw_tree_at(env, second, vk, surface, size, 1.0, extra)
}

/// [`draw_tree`] on an output of `scale`.
fn draw_tree_at(
    env: &GpuTestEnv,
    second: &SecondDevice,
    vk: &mut VkRenderer,
    surface: &WlSurface,
    (w, h): (i32, i32),
    scale: f64,
    extra: Option<Copied<'_>>,
) -> Vec<[u8; 3]> {
    let mut output = scene_of(vk, w, h);
    let bo = buffer(env, w as u32, h as u32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&bo, w, h, DrmFourcc::Xrgb8888);
    {
        let mut view = vk.view(&mut output);
        let context = view.context_id();
        let mut elements: Vec<TreeOrCopy<_>> =
            render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<_>>(
                &mut view,
                surface,
                (0, 0),
                Scale::from(scale),
                1.0,
                Kind::Unspecified,
            )
            .into_iter()
            .map(TreeOrCopy::Tree)
            .collect();
        if let Some(Copied {
            texture,
            at,
            size: (cw, ch),
        }) = extra
        {
            elements.push(TreeOrCopy::Copy(TextureRenderElement::from_static_texture(
                Id::new(),
                context,
                (f64::from(at.0), f64::from(at.1)),
                texture.clone(),
                1,
                Transform::Normal,
                None,
                Some(Rectangle::from_size((f64::from(cw), f64::from(ch)).into())),
                Some((cw, ch).into()),
                None,
                Kind::Unspecified,
            )));
        }
        let mut fb = view.bind(&mut target).expect("bind");
        let mut tracker = OutputDamageTracker::new((w, h), scale, Transform::Normal);
        let result = tracker
            .render_output(&mut view, &mut fb, 0, &elements, Color32F::TRANSPARENT)
            .expect("a frame");
        result.sync.wait().expect("done");
    }
    bgr(&read_back(second, &target))
}

/// A texture drawn 1:1 next to a tree: `size` of it with its corner at `at`.
struct Copied<'a> {
    texture: &'a VkTexture,
    at: (i32, i32),
    size: (i32, i32),
}

smithay::backend::renderer::element::render_elements! {
    TreeOrCopy<R> where R: ImportAll;
    Tree = WaylandSurfaceRenderElement<R>,
    Copy = TextureRenderElement<<R as RendererSuper>::TextureId>,
}

/// Draws `w`x`h` of `texture` 1:1 over transparent black into a `w`x`h` XRGB8888 target in a
/// frame of its own; returns what the target shows.
fn shown(
    env: &GpuTestEnv,
    second: &SecondDevice,
    vk: &mut VkRenderer,
    texture: &VkTexture,
    (w, h): (i32, i32),
) -> Vec<[u8; 3]> {
    let mut output = scene_of(vk, w, h);
    let bo = buffer(env, w as u32, h as u32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&bo, w, h, DrmFourcc::Xrgb8888);
    {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = view
            .render(&mut fb, (w, h).into(), Transform::Normal)
            .expect("a frame");
        let whole = Rectangle::from_size((w, h).into());
        frame
            .clear(Color32F::new(0.0, 0.0, 0.0, 0.0), &[whole])
            .expect("clear");
        frame
            .render_texture_from_to(
                texture,
                Rectangle::from_size((f64::from(w), f64::from(h)).into()),
                whole,
                &[whole],
                &[],
                Transform::Normal,
                1.0,
            )
            .expect("draw the texture");
        frame.finish().expect("a frame").wait().expect("done");
    }
    bgr(&read_back(second, &target))
}

/// A snapshot of a window's tree (a toplevel and a subsurface sticking out of it), taken from
/// what the renderer last imported and recorded by the next submission, shows the tree as
/// the tree drawn on an output does; its seed covers the tree's bounds, from the tree's
/// origin.
#[test]
fn a_snapshot_shows_the_window_tree_as_drawn() {
    let env = GpuTestEnv::new("a_snapshot_shows_the_window_tree_as_drawn");
    let second = env.second_device();
    let (fixture, client, _toplevel, surface) = window(true);
    let mut vk = renderer(&env);
    let reference = draw_tree(&env, &second, &mut vk, &surface, TREE, None);
    let lit = reference.iter().filter(|p| **p != [0, 0, 0]).count();
    assert!(lit > (WINDOW.0 * WINDOW.1) as usize, "both surfaces show");

    let seed = SnapshotSeed::take(&vk.seed_context(), &surface, 1.0, &SceneColor::default())
        .expect("a seed");
    assert_eq!(seed.size(), TREE.into());
    assert_eq!(seed.origin(), (0.0, 0.0).into());
    assert_eq!(seed.buffers(), 2, "the toplevel's and the subsurface's");
    let snapshot = vk
        .queue_snapshot(seed)
        .expect("queued")
        .expect("something to copy");
    assert_eq!(snapshot.content(), TREE.into());
    assert!(vk.snapshot_texture(snapshot.key()).is_some());
    let copied = shown(&env, &second, &mut vk, snapshot.texture(), TREE);
    assert_eq!(off_by_more_than_one(&copied, &reference), 0, "the tree");
    drop((snapshot, vk, surface, client, fixture, second));
    env.finish();
}

/// At a fractional scale (1.5), the snapshot is the tree's bounds in physical pixels, each
/// surface placed and sized as an output of that scale draws it.
#[test]
fn a_snapshot_at_a_fractional_scale_shows_the_tree_as_drawn_at_it() {
    let env = GpuTestEnv::new("a_snapshot_at_a_fractional_scale");
    let second = env.second_device();
    let (fixture, client, _toplevel, surface) = window(true);
    let mut vk = renderer(&env);
    let scaled = (TREE.0 * 3 / 2, TREE.1 * 3 / 2);
    let reference = draw_tree_at(&env, &second, &mut vk, &surface, scaled, 1.5, None);

    let seed = SnapshotSeed::take(&vk.seed_context(), &surface, 1.5, &SceneColor::default())
        .expect("a seed");
    assert_eq!(seed.size(), scaled.into());
    assert_eq!(
        seed.logical_size(),
        (f64::from(TREE.0), f64::from(TREE.1)).into()
    );
    let snapshot = vk
        .queue_snapshot(seed)
        .expect("queued")
        .expect("something to copy");
    let copied = shown(&env, &second, &mut vk, snapshot.texture(), scaled);
    assert_eq!(
        off_by_more_than_one(&copied, &reference),
        0,
        "the tree at 1.5"
    );
    drop((snapshot, vk, surface, client, fixture, second));
    env.finish();
}

/// A seed reads what the renderer imported only: a tree never drawn gives none, and taking
/// it imports nothing (an import would stage an upload that the same submission records
/// after the snapshot, which would then copy undefined pixels).
#[test]
fn a_seed_imports_nothing() {
    let env = GpuTestEnv::new("a_seed_imports_nothing");
    let second = env.second_device();
    let (fixture, client, _toplevel, surface) = window(false);
    let mut vk = renderer(&env);
    let context = vk.seed_context();
    assert_eq!(
        SnapshotSeed::take(&context, &surface, 1.0, &SceneColor::default()).err(),
        Some(NoSeed::NothingDrawn),
        "nothing imported, nothing to copy"
    );
    assert!(
        !vk.holds_latest(&surface),
        "taking the seed imported nothing"
    );
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    assert!(vk.holds_latest(&surface));
    assert!(SnapshotSeed::take(&context, &surface, 1.0, &SceneColor::default()).is_ok());
    drop((vk, surface, client, fixture, second));
    env.finish();
}

/// ADR-003's M4 addendum, 4: a snapshot is recorded before the uploads of its submission.
/// The client commits new contents into the same shm buffer (the same persistent texture)
/// after the seed was taken; the next frame draws the window (its import stages the
/// upload) and the snapshot: the window shows the new contents, the snapshot the old ones.
#[test]
fn a_snapshot_keeps_the_contents_of_before_the_commit() {
    let env = GpuTestEnv::new("a_snapshot_keeps_the_contents_of_before_the_commit");
    let second = env.second_device();
    let (mut fixture, mut client, toplevel, surface) = window(false);
    let mut vk = renderer(&env);
    let (w, h) = WINDOW;
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    let seed = SnapshotSeed::take(&vk.seed_context(), &surface, 1.0, &SceneColor::default())
        .expect("a seed");
    let snapshot = vk
        .queue_snapshot(seed)
        .expect("queued")
        .expect("something to copy");
    client
        .rewrite(toplevel, [0, 0, w, h])
        .expect("the client inverts its pool");
    fixture.roundtrip(&mut client).expect("the commit applies");
    let pixels = draw_tree(
        &env,
        &second,
        &mut vk,
        &surface,
        (2 * w, h),
        Some(Copied {
            texture: snapshot.texture(),
            at: (w, 0),
            size: WINDOW,
        }),
    );
    assert_eq!(
        off_by_more_than_one(&half(&pixels, true), &pattern(1)),
        0,
        "the window shows its new commit"
    );
    assert_eq!(
        off_by_more_than_one(&half(&pixels, false), &pattern(0)),
        0,
        "the snapshot keeps the old contents"
    );
    drop((snapshot, vk, surface, client, fixture, second));
    env.finish();
}

/// Judgment-log 141 (T-W3): a seed taken after an shm commit that no frame drew (the client
/// inverted its pool and committed the same buffer, so the renderer holds no texture of it)
/// shows the contents last drawn, from the surface's persistent texture, and imports nothing;
/// the next frame draws the window (its import stages the upload of the new commit into that
/// same texture) and records the copy before that upload: the window shows the new contents,
/// the snapshot the old ones. With `gone`, the client disconnects and the surface's last
/// handle goes before the copy, and the renderer's sweep runs: the seed still holds the
/// persistent texture (`SurfaceTextureToken::held`), and its copy is the same. Each case runs
/// to its end though the other fails.
#[test]
fn a_seed_taken_after_an_shm_commit_no_frame_drew_shows_the_last_drawn_contents() {
    every_case(&[false, true], last_drawn_contents);
}

fn last_drawn_contents(gone: bool) {
    let env = GpuTestEnv::new(&format!(
        "a_seed_taken_after_an_shm_commit_no_frame_drew_{gone}"
    ));
    let second = env.second_device();
    let (mut fixture, mut client, toplevel, surface) = window(false);
    let mut vk = renderer(&env);
    let (w, h) = WINDOW;
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    client
        .rewrite(toplevel, [0, 0, w, h])
        .expect("the client inverts its pool");
    fixture.roundtrip(&mut client).expect("the commit applies");
    assert!(
        !vk.holds_latest(&surface),
        "{gone}: no frame drew the new commit"
    );
    let seed = SnapshotSeed::take(&vk.seed_context(), &surface, 1.0, &SceneColor::default())
        .expect("a seed of the persistent texture");
    assert!(
        !vk.holds_latest(&surface),
        "{gone}: taking the seed imported nothing"
    );
    let pixels = if gone {
        drop(client);
        fixture
            .pump_until(&mut [], |f, _| f.state().windows().iter().next().is_none())
            .expect("the client's end");
        drop(surface);
        vk.sweep_caches();
        assert_eq!(
            env.census().snapshot().count(SURFACE_TEXTURES),
            1,
            "the seed holds the persistent texture"
        );
        let snapshot = vk
            .queue_snapshot(seed)
            .expect("queued")
            .expect("something to copy");
        let copied = shown(&env, &second, &mut vk, snapshot.texture(), WINDOW);
        drop(snapshot);
        vk.sweep_caches();
        assert_eq!(
            env.census().snapshot().count(SURFACE_TEXTURES),
            0,
            "the persistent texture goes with the seed"
        );
        drop((vk, fixture, second));
        env.finish();
        assert_eq!(
            off_by_more_than_one(&copied, &pattern(0)),
            0,
            "the snapshot shows the contents last drawn"
        );
        return;
    } else {
        let snapshot = vk
            .queue_snapshot(seed)
            .expect("queued")
            .expect("something to copy");
        let pixels = draw_tree(
            &env,
            &second,
            &mut vk,
            &surface,
            (2 * w, h),
            Some(Copied {
                texture: snapshot.texture(),
                at: (w, 0),
                size: WINDOW,
            }),
        );
        drop(snapshot);
        pixels
    };
    assert_eq!(
        off_by_more_than_one(&half(&pixels, true), &pattern(1)),
        0,
        "the window shows its new commit"
    );
    assert_eq!(
        off_by_more_than_one(&half(&pixels, false), &pattern(0)),
        0,
        "the snapshot shows the contents last drawn"
    );
    drop((vk, surface, client, fixture, second));
    env.finish();
}

/// Judgment-log 141 (T-W4): after an shm commit of another size that no frame drew, the
/// persistent texture holds a commit of the old size, which the latest commit's view cannot
/// draw: the surface is left out, and since a frame drew it, the tree has no seed because its
/// last contents could not be had.
#[test]
fn an_shm_commit_of_another_size_leaves_the_surface_out() {
    let env = GpuTestEnv::new("an_shm_commit_of_another_size_leaves_the_surface_out");
    let second = env.second_device();
    let (mut fixture, mut client, toplevel, surface) = window(false);
    let mut vk = renderer(&env);
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    let (width, height) = (WINDOW.0 + 16, WINDOW.1 + 12);
    client
        .attach_shm(toplevel, ShmContents::White { width, height })
        .expect("a larger buffer");
    fixture.roundtrip(&mut client).expect("the commit applies");
    assert!(
        !vk.holds_latest(&surface),
        "no frame drew the larger commit"
    );
    assert_eq!(
        SnapshotSeed::take(&vk.seed_context(), &surface, 1.0, &SceneColor::default()).err(),
        Some(NoSeed::NothingLeft),
        "nothing of the larger commit can be had"
    );
    drop((vk, surface, client, fixture, second));
    env.finish();
}

/// Judgment-log 141 (F4 of the fixup's review): a seed of the persistent texture holds a commit
/// of the size and format last drawn; if a frame made that texture again before the copy (a
/// crossfade's window still drawn: here a commit of the same size in another format), the copy
/// finds a texture of another format, which is not what the seed showed: the surface is left
/// out, and the snapshot is none.
#[test]
fn a_kept_texture_made_again_in_another_format_before_the_copy_is_left_out() {
    let env = GpuTestEnv::new("a_kept_texture_made_again_in_another_format_before_the_copy");
    let second = env.second_device();
    let (mut fixture, mut client, toplevel, surface) = window(false);
    let mut vk = renderer(&env);
    let (w, h) = WINDOW;
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    client
        .rewrite(toplevel, [0, 0, w, h])
        .expect("the client inverts its pool");
    fixture.roundtrip(&mut client).expect("the commit applies");
    let seed = SnapshotSeed::take(&vk.seed_context(), &surface, 1.0, &SceneColor::default())
        .expect("a seed of the persistent texture");
    client
        .attach_shm(
            toplevel,
            ShmContents::PatternIn(wayland_client::protocol::wl_shm::Format::Xrgb8888),
        )
        .expect("a buffer of the same size in another format");
    fixture.roundtrip(&mut client).expect("the commit applies");
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    assert!(vk.holds_latest(&surface), "a frame drew the new format");
    assert!(
        vk.queue_snapshot(seed).expect("queued").is_none(),
        "the texture made again is left out"
    );
    drop((vk, surface, client, fixture, second));
    env.finish();
}

/// Runs the hold of a snapshot's inputs: the seed holds the window's buffer; the client
/// attaches another before any submission, then a slow frame (30 ms of GPU delay) records
/// the snapshot. With `hold`, its inputs go to the frames' holds with the frame's point;
/// without, they are dropped. Returns whether the first buffer was released while the frame
/// still ran, and checks that it was not released before and is once the frame completed.
fn released_while_running(hold: bool) -> bool {
    let env = GpuTestEnv::new("snapshot_inputs_held");
    let second = env.second_device();
    let (mut fixture, mut client, toplevel, surface) = window(false);
    let first = client.shm_buffer(toplevel).expect("its buffer");
    let mut vk = renderer(&env);
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    let census = Census::default();
    let mut in_flight = ClientBuffersInFlight::new(&census);
    let seed = SnapshotSeed::take(&vk.seed_context(), &surface, 1.0, &SceneColor::default())
        .expect("a seed");
    let snapshot = vk
        .queue_snapshot(seed)
        .expect("queued")
        .expect("something to copy");
    assert_eq!(env.census().snapshot().count(OFFSCREEN_PENDING), 1);
    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("another buffer");
    fixture.roundtrip(&mut client).expect("the commit applies");
    assert!(!client.is_released(first), "the pending snapshot holds it");

    vk.set_gpu_delay(Duration::from_millis(30))
        .expect("a delay");
    let mut output = scene_of(&mut vk, 16, 16);
    let bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&bo, 16, 16, DrmFourcc::Xrgb8888);
    let sync = {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind");
        let mut frame = view
            .render(&mut fb, (16, 16).into(), Transform::Normal)
            .expect("a frame");
        frame
            .clear(Color32F::BLACK, &[Rectangle::from_size((16, 16).into())])
            .expect("clear");
        frame.finish().expect("a slow frame")
    };
    let point = OutputRenderer::completion_point(&sync).expect("the frame's point");
    let mut submitted = vk.take_submitted_inputs();
    assert_eq!(submitted.len(), 1, "the frame recorded the snapshot");
    let (at, buffers) = submitted.pop().expect("one");
    assert_eq!(at, point);
    assert_eq!(buffers.len(), 1);
    if hold {
        in_flight.hold(at, buffers);
    } else {
        drop(buffers);
    }
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(
        vk.gpu().completed().expect("the timeline") < point,
        "the 30 ms frame is still running"
    );
    let early = client.is_released(first);
    sync.wait().expect("the frame completes");
    in_flight.release_completed(vk.gpu().completed().expect("the timeline"));
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(client.is_released(first), "released once it completed");
    drop((output, target, bo, snapshot, in_flight, vk));
    drop((surface, client, fixture, second));
    env.finish();
    early
}

/// ADR-003's M4 addendum, 5: the client buffers a snapshot reads are held from its seed
/// until the submission that records it completes (the red side drops them at once).
#[test]
fn a_snapshots_inputs_are_held_until_its_recording_submission_completes() {
    assert!(!released_while_running(true), "held");
    assert!(released_while_running(false), "red: without the hold");
}

/// A dmabuf of `size` painted `rgb` that `client` creates at once (its buffer object stays the
/// test's).
fn client_dmabuf(
    env: &GpuTestEnv,
    client: &mut TestClient,
    (w, h): (i32, i32),
    rgb: [u8; 3],
) -> (ClientBuffer, TestBuffer) {
    let bo = painted_buffer(env, (w as u32, h as u32), |_, _| rgb);
    let planes = bo.planes();
    let spec = DmabufSpec {
        width: w,
        height: h,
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

/// Runs the hold of a copy of a dmabuf no frame drew (judgment-log 145): a frame draws the
/// window's red dmabuf; the client commits a blue one, which no frame draws and so no cache
/// keeps; the seed holds it (a dmabuf piece) and the client unmaps the window (a null buffer,
/// as a close); the copy, queued, imports the blue buffer for itself, and a slow frame (30 ms
/// of GPU delay) records it. With `hold`, the copy's inputs go to the frames' holds with the
/// frame's point; without, they are dropped. Returns whether the blue buffer was released
/// while the frame still ran, and checks that it was not while the seed held it or the copy
/// was pending, and is once the frame completed.
fn undrawn_dmabuf_released_while_running(hold: bool) -> bool {
    let env = GpuTestEnv::new("undrawn_dmabuf_copy_inputs_held");
    let second = env.second_device();
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    fixture.roundtrip(&mut client).expect("configured");
    let applied = |fixture: &mut Fixture, client: &mut TestClient| {
        fixture.roundtrip(client).expect("a roundtrip");
        fixture
            .pump_until(&mut [client], |f, _| f.census().count(FENCE_WAITS) == 0)
            .expect("the commit applies");
    };
    let (red, red_bo) = client_dmabuf(&env, &mut client, WINDOW, [255, 0, 0]);
    client
        .ack_configure_and_attach_buffer(toplevel, red)
        .expect("mapped red");
    applied(&mut fixture, &mut client);
    let surface = toplevel_surface(&fixture);
    let mut vk = renderer(&env);
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    assert!(vk.holds_latest(&surface), "a frame drew the red buffer");
    let (blue, blue_bo) = client_dmabuf(&env, &mut client, WINDOW, [0, 0, 255]);
    client.attach_buffer(toplevel, blue).expect("a blue buffer");
    applied(&mut fixture, &mut client);
    assert!(!vk.holds_latest(&surface), "no frame drew the blue buffer");

    let census = Census::default();
    let mut in_flight = ClientBuffersInFlight::new(&census);
    let seed = SnapshotSeed::take(&vk.seed_context(), &surface, 1.0, &SceneColor::default())
        .expect("a seed of the blue buffer");
    assert_eq!(seed.buffers(), 1);
    client.unmap(toplevel).expect("a null buffer");
    fixture.roundtrip(&mut client).expect("the unmap applies");
    assert!(!client.is_dmabuf_released(blue), "the seed holds it");
    let cached = env.census().snapshot().count(DMABUF_CACHE);
    let snapshot = vk
        .queue_snapshot(seed)
        .expect("queued")
        .expect("something to copy");
    assert_eq!(
        env.census().snapshot().count(DMABUF_CACHE),
        cached,
        "the copy imports the blue buffer for itself: no cache keeps it"
    );
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(
        !client.is_dmabuf_released(blue),
        "the pending copy holds it"
    );

    vk.set_gpu_delay(Duration::from_millis(30))
        .expect("a delay");
    let mut output = scene_of(&mut vk, 16, 16);
    let bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&bo, 16, 16, DrmFourcc::Xrgb8888);
    let sync = {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind");
        let mut frame = view
            .render(&mut fb, (16, 16).into(), Transform::Normal)
            .expect("a frame");
        frame
            .clear(Color32F::BLACK, &[Rectangle::from_size((16, 16).into())])
            .expect("clear");
        frame.finish().expect("a slow frame")
    };
    let point = OutputRenderer::completion_point(&sync).expect("the frame's point");
    let mut submitted = vk.take_submitted_inputs();
    assert_eq!(submitted.len(), 1, "the frame recorded the copy");
    let (at, buffers) = submitted.pop().expect("one");
    assert_eq!(at, point);
    assert_eq!(buffers.len(), 1, "the blue buffer");
    if hold {
        in_flight.hold(at, buffers);
    } else {
        drop(buffers);
    }
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(
        vk.gpu().completed().expect("the timeline") < point,
        "the 30 ms frame is still running"
    );
    let early = client.is_dmabuf_released(blue);
    sync.wait().expect("the frame completes");
    in_flight.release_completed(vk.gpu().completed().expect("the timeline"));
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(
        client.is_dmabuf_released(blue),
        "released once it completed"
    );
    drop((output, target, bo, snapshot, in_flight, vk));
    drop((surface, client, fixture, red_bo, blue_bo, second));
    env.finish();
    early
}

/// Judgment-log 145 (C8-5 of the M8 review; ADR-003's M4 addendum, 5): a closing window's
/// dmabuf that no frame drew, which the copy imports for itself (no cache keeps it), is held
/// from its seed until the submission that records the copy completes, as an shm buffer is
/// (the red side drops the copy's inputs at once: the pixels would still come out right
/// unless the client wrote the buffer again).
#[test]
fn an_undrawn_dmabufs_own_copy_holds_it_until_its_recording_submission_completes() {
    assert!(!undrawn_dmabuf_released_while_running(true), "held");
    assert!(
        undrawn_dmabuf_released_while_running(false),
        "red: without the hold"
    );
}

/// A snapshot is its renderer's: it resolves there and in no other renderer; cancelled
/// before any submission records it, it lets go of its inputs and resolves no more (its
/// image holds no contents); dropped, its image goes back to the pool at the next sweep.
#[test]
fn a_snapshot_belongs_to_its_renderer() {
    let env = GpuTestEnv::new("a_snapshot_belongs_to_its_renderer");
    let second = env.second_device();
    let (fixture, client, _toplevel, surface) = window(false);
    let mut vk = renderer(&env);
    let _ = draw_tree(&env, &second, &mut vk, &surface, WINDOW, None);
    let take = |vk: &mut VkRenderer| {
        let seed = SnapshotSeed::take(&vk.seed_context(), &surface, 1.0, &SceneColor::default())
            .expect("a seed");
        vk.queue_snapshot(seed)
            .expect("queued")
            .expect("something to copy")
    };
    let cancelled = take(&mut vk);
    assert!(
        vk.snapshot_texture(cancelled.key()).is_some(),
        "its copy is pending"
    );
    assert_eq!(vk.cancel_snapshots(), 1);
    assert!(
        vk.snapshot_texture(cancelled.key()).is_none(),
        "no contents and no pending draw: nothing to show (J-1037)"
    );
    assert_eq!(env.census().snapshot().count(OFFSCREEN_PENDING), 0);
    assert_eq!(vk.cancel_snapshots(), 0, "nothing left to cancel");
    drop(cancelled);

    let kept = take(&mut vk);
    vk.flush_uploads().expect("the snapshot's submission");
    let _ = vk.take_submitted_inputs();
    assert!(vk.snapshot_texture(kept.key()).is_some());
    let other = renderer(&env);
    assert!(
        other.snapshot_texture(kept.key()).is_none(),
        "not another's"
    );
    drop(other);
    let key = kept.key();
    drop(kept);
    vk.sweep_caches();
    assert!(vk.snapshot_texture(key).is_none(), "gone with its handle");
    assert!(
        vk.offscreen_stats().returning >= 1,
        "given back to the pool: {:?}",
        vk.offscreen_stats()
    );
    drop((vk, surface, client, fixture, second));
    env.finish();
}
