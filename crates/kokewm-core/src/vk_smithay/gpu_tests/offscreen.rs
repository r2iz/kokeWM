// SPDX-License-Identifier: GPL-3.0-or-later
//! The offscreen images of the renderer's generation (M4 G5; ADR-003's and ADR-005's M4
//! addenda) through the adapter: a layer's contents drawn by Smithay's elements through the
//! layer view; the client buffers the draw reads held from its queueing until the
//! submission that records it completes, or let go when it is cancelled; the images,
//! handles of the renderer's table, belonging to the renderer: dropping it leaves no device
//! though a handle and an unrecorded draw outlive it; and a small layer's thumbnail keeping its
//! edges.

use std::time::Duration;

use koke_gpu::census_keys::DEVICES;
use koke_gpu::testing::GpuTestEnv;
use koke_render::OffscreenKind;
use koke_resource::census::Census;
use koke_resource::pool::TrimReason;
use koke_time::MonoTime;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Id, Kind, RenderElement};
use smithay::backend::renderer::utils::Buffer as ClientBuffer;
use smithay::backend::renderer::{Bind, Color32F, Frame, ImportMem, Renderer, Texture as _};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Rectangle, Scale, Transform};

use super::generations::own_device;
use super::{buffer, linear_dmabuf, renderer, scene_of, toplevel_surface};
use crate::app::in_flight::ClientBuffersInFlight;
use crate::output::{OutputViewSource, PresentRenderer as _};
use crate::testkit::client::ShmContents;
use crate::testkit::fixture::Fixture;
use crate::vk_smithay::frame::VkFrame;
use crate::vk_smithay::renderer::generation::{OFFSCREEN_PENDING, OffscreenImage};
use crate::vk_smithay::renderer::layers::{LayerRenderer, LayerTarget};
use crate::vk_smithay::testing::read_back;
use crate::vk_smithay::view::OutputRenderer;
use crate::vk_smithay::{ModifierPolicy, VkRenderer, VkSmithayError};

/// The size of the test client's toplevel buffers.
const WINDOW: (i32, i32) = (64, 48);

fn scale1() -> Scale<f64> {
    Scale::from(1.0)
}

/// Draws `elements` (front to back, in the layer's own coordinates) whole into `target`
/// with `lr`, each element's `draw` called directly with its whole geometry as damage, back
/// to front; the draw is queued for the next submission.
fn draw_layer<'a, E>(lr: &mut LayerRenderer<'a>, target: LayerTarget, elements: &[E])
where
    E: RenderElement<LayerRenderer<'a>>,
{
    let mut target = target;
    let size = (target.width() as i32, target.height() as i32);
    let mut frame = lr
        .render(&mut target, size.into(), Transform::Normal)
        .expect("a layer frame");
    for element in elements.iter().rev() {
        let geometry = element.geometry(scale1());
        let damage = [Rectangle::from_size(geometry.size)];
        element
            .draw(&mut frame, element.src(), geometry, &damage, &[], None)
            .expect("an element draws into the layer");
    }
    let _ = frame.finish().expect("the layer's draw is queued");
}

/// Queues the layer `image` of `surface`'s tree, the client buffers its elements read held.
fn queue_tree(vk: &mut VkRenderer, image: &OffscreenImage, surface: &WlSurface) {
    let mut lr = vk.layer_view();
    let elements = render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<_>>(
        &mut lr,
        surface,
        (0, 0),
        scale1(),
        1.0,
        Kind::Unspecified,
    );
    let buffers: Vec<ClientBuffer> = elements.iter().map(|e| e.buffer().clone()).collect();
    draw_layer(&mut lr, LayerTarget::new(image.clone(), buffers), &elements);
}

/// The blue, green and red bytes of `pixels` (4 bytes each).
fn bgr(pixels: &[u8]) -> Vec<[u8; 3]> {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[b, g, r, _]| [*b, *g, *r])
        .collect()
}

/// A frame of `vk` on a `w`x`h` XRGB8888 output that draws `draw` after clearing to
/// transparent black; returns what the output shows once it is done.
fn frame(
    env: &GpuTestEnv,
    second: &koke_gpu::testing::SecondDevice,
    vk: &mut VkRenderer,
    (w, h): (i32, i32),
    draw: impl FnOnce(&mut VkFrame<'_, '_>),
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
        frame
            .clear(
                Color32F::new(0.0, 0.0, 0.0, 0.0),
                &[Rectangle::from_size((w, h).into())],
            )
            .expect("clear");
        draw(&mut frame);
        frame.finish().expect("a frame").wait().expect("done");
    }
    bgr(&read_back(second, &target))
}

/// Pixels of `got` and `want` that differ by more than one code in a channel.
fn off_by_more_than_one(got: &[[u8; 3]], want: &[[u8; 3]]) -> usize {
    assert_eq!(got.len(), want.len());
    got.iter()
        .zip(want)
        .filter(|(g, w)| g.iter().zip(w.iter()).any(|(a, b)| a.abs_diff(*b) > 1))
        .count()
}

/// A layer of a window's surface tree, drawn through the layer view and recorded by the
/// next submission (here, the frame that shows it), shows what the tree drawn on an output
/// shows; the rest of its size class is transparent. A snapshot's image draws no layer.
#[test]
fn a_layer_drawn_through_the_layer_view_shows_its_window() {
    let env = GpuTestEnv::new("a_layer_drawn_through_the_layer_view_shows_its_window");
    let second = env.second_device();
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let _toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a toplevel");
    let surface = toplevel_surface(&fixture);
    let mut vk = renderer(&env);

    let reference = {
        let mut output = scene_of(&mut vk, WINDOW.0, WINDOW.1);
        let bo = buffer(&env, WINDOW.0 as u32, WINDOW.1 as u32, DrmFourcc::Xrgb8888);
        let mut target = linear_dmabuf(&bo, WINDOW.0, WINDOW.1, DrmFourcc::Xrgb8888);
        {
            let mut view = vk.view(&mut output);
            let elements = render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<_>>(
                &mut view,
                &surface,
                (0, 0),
                scale1(),
                1.0,
                Kind::Unspecified,
            );
            let mut fb = view.bind(&mut target).expect("bind");
            let mut tracker = OutputDamageTracker::new(WINDOW, 1.0, Transform::Normal);
            let result = tracker
                .render_output(&mut view, &mut fb, 0, &elements, Color32F::TRANSPARENT)
                .expect("the reference frame");
            result.sync.wait().expect("done");
        }
        bgr(&read_back(&second, &target))
    };

    let image = vk
        .create_offscreen(OffscreenKind::Layer, WINDOW.into())
        .expect("a layer");
    assert_eq!(image.size(), WINDOW.into());
    assert_eq!(
        (image.texture().width(), image.texture().height()),
        (64, 64),
        "the image of its size class"
    );
    queue_tree(&mut vk, &image, &surface);
    let shown = frame(&env, &second, &mut vk, (64, 64), |frame| {
        frame
            .render_texture_from_to(
                image.texture(),
                Rectangle::from_size((64.0, 64.0).into()),
                Rectangle::from_size((64, 64).into()),
                &[Rectangle::from_size((64, 64).into())],
                &[],
                Transform::Normal,
                1.0,
            )
            .expect("draw the layer");
    });
    let (w, h) = (WINDOW.0 as usize, WINDOW.1 as usize);
    let window: Vec<[u8; 3]> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| shown[y * 64 + x])
        .collect();
    assert_eq!(off_by_more_than_one(&window, &reference), 0, "the window");
    assert!(
        shown[h * 64..].iter().all(|p| *p == [0, 0, 0]),
        "below the window, the size class is transparent"
    );

    let snapshot = vk
        .create_offscreen(OffscreenKind::Snapshot, WINDOW.into())
        .expect("a snapshot");
    let mut lr = vk.layer_view();
    let mut target = LayerTarget::new(snapshot, Vec::new());
    assert!(matches!(
        lr.render(&mut target, WINDOW.into(), Transform::Normal),
        Err(VkSmithayError::NotALayer)
    ));
    drop((target, image, vk, surface, client, fixture, second));
    env.finish();
}

/// F2b-a-5 of the m8 R2 review (its CPU half, on the renderer's reference:
/// `vk_smithay::renderer::thumbnails::tests::a_small_layer_copied_into_its_thumbnail_keeps_its_edges`):
/// a window's 16 × 16 opaque white layer, cleared past it in its 64 × 64 size class, is
/// magnified 4:1 into its thumbnail's 64 × 64 image, and the copy keeps its edges: the
/// thumbnail drawn 1:1 (its first level) is white over the whole image, its last row and column
/// too, within a code. A copy that sampled past the layer's contents would fade its last two
/// rows and columns toward the cleared margin.
#[test]
fn a_small_layer_keeps_its_edges_in_its_thumbnail() {
    let env = GpuTestEnv::new("a_small_layer_keeps_its_edges_in_its_thumbnail");
    let second = env.second_device();
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let white = ShmContents::White {
        width: 16,
        height: 16,
    };
    let _toplevel = fixture
        .map_toplevel_with(&mut client, white, |_, _| Ok(()))
        .expect("a toplevel");
    let surface = toplevel_surface(&fixture);
    let mut vk = renderer(&env);

    let content = smithay::utils::Size::from((16, 16));
    let image = vk
        .create_offscreen(OffscreenKind::Layer, content)
        .expect("a layer");
    queue_tree(&mut vk, &image, &surface);
    let target = vk
        .thumbnail_target(content, None)
        .expect("its thumbnail's image");
    let (thumbnail, _draw) = vk
        .queue_thumbnail(&image, content, target)
        .expect("the copy queued");
    let texture = vk
        .thumbnail_texture(thumbnail.key())
        .expect("the thumbnail's texture");
    assert_eq!(
        (texture.width(), texture.height()),
        (64, 64),
        "the image of its size class"
    );
    let shown = frame(&env, &second, &mut vk, (64, 64), |frame| {
        frame
            .render_texture_from_to(
                &texture,
                Rectangle::from_size((64.0, 64.0).into()),
                Rectangle::from_size((64, 64).into()),
                &[Rectangle::from_size((64, 64).into())],
                &[],
                Transform::Normal,
                1.0,
            )
            .expect("draw the thumbnail");
    });
    let off: Vec<(usize, usize, [u8; 3])> = (shown.iter().enumerate())
        .filter(|(_, p)| p.iter().any(|&c| c < 254))
        .map(|(i, p)| (i % 64, i / 64, *p))
        .collect();
    assert!(
        off.is_empty(),
        "{} px of the thumbnail are not white, the first (x, y, bgr): {:?}",
        off.len(),
        &off[..off.len().min(6)]
    );
    drop((
        texture, thumbnail, image, vk, surface, client, fixture, second,
    ));
    env.finish();
}

/// Runs the hold of a layer's inputs: A's layer is queued with A's buffer, the client
/// attaches another buffer before any submission (so that only the pending draw keeps the
/// first), then a slow frame (30 ms of GPU delay) records the draw. With `hold`, its inputs
/// go to the frames' holds (`ClientBuffersInFlight`) with the frame's point; without, they
/// are dropped. Returns whether the first buffer was released while the frame still ran,
/// and checks that it was not released before the frame and is released once it completed.
fn released_while_running(hold: bool) -> bool {
    let env = GpuTestEnv::new("offscreen_inputs_held");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a toplevel");
    let first = client.shm_buffer(toplevel).expect("its buffer");
    let surface = toplevel_surface(&fixture);
    let mut vk = renderer(&env);
    let census = Census::default();
    let mut in_flight = ClientBuffersInFlight::new(&census);
    let image = vk
        .create_offscreen(OffscreenKind::Layer, WINDOW.into())
        .expect("a layer");
    queue_tree(&mut vk, &image, &surface);
    assert_eq!(env.census().snapshot().count(OFFSCREEN_PENDING), 1);

    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("another buffer");
    fixture.roundtrip(&mut client).expect("the commit applies");
    assert!(
        !client.is_released(first),
        "the pending draw holds its input"
    );
    assert!(vk.take_submitted_inputs().is_empty(), "nothing recorded it");

    // Faster discrete GPUs (e.g. RTX 5070 Ti) run the calibrated delay loop much faster
    // than Arc A770; use the full MAX_DELAY_ITERATIONS (40 ms) budget on NVIDIA.
    let delay_ms = if vk.gpu().cache_identity().vendor_id == 0x10de {
        40
    } else {
        30
    };
    vk.set_gpu_delay(Duration::from_millis(delay_ms))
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
    assert_eq!(submitted.len(), 1, "the frame recorded the layer");
    let (at, buffers) = submitted.pop().expect("one");
    assert_eq!(at, point, "held until the recording submission");
    assert_eq!(buffers.len(), 1);
    assert_eq!(env.census().snapshot().count(OFFSCREEN_PENDING), 0);
    if hold {
        in_flight.hold(at, buffers);
    } else {
        drop(buffers);
    }
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(
        vk.gpu().completed().expect("the timeline") < point,
        "the {delay_ms} ms frame is still running"
    );
    let early = client.is_released(first);
    sync.wait().expect("the frame completes");
    in_flight.release_completed(vk.gpu().completed().expect("the timeline"));
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(
        client.is_released(first),
        "released once the frame completed"
    );
    drop((output, target, bo, image, in_flight, vk));
    drop((surface, client, fixture));
    env.finish();
    early
}

/// ADR-003's M4 addendum, 5: the client buffers a layer's draw reads are held from its
/// queueing until the submission that records it completes: not released while the draw
/// waits, nor while the GPU may read them. Dropped at the submission instead (the red
/// side), the buffer is released while the frame still runs.
#[test]
fn offscreen_inputs_are_held_until_their_recording_submission_completes() {
    assert!(!released_while_running(true), "held");
    assert!(released_while_running(false), "red: without the hold");
}

/// A cancelled draw is recorded by no submission, and lets go of its inputs at once.
#[test]
fn a_cancelled_layer_draw_lets_go_of_its_inputs() {
    let env = GpuTestEnv::new("a_cancelled_layer_draw_lets_go_of_its_inputs");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a toplevel");
    let first = client.shm_buffer(toplevel).expect("its buffer");
    let surface = toplevel_surface(&fixture);
    let mut vk = renderer(&env);
    let image = vk
        .create_offscreen(OffscreenKind::Layer, WINDOW.into())
        .expect("a layer");
    queue_tree(&mut vk, &image, &surface);
    assert!(vk.cancel_offscreen(&image));
    assert!(!vk.cancel_offscreen(&image), "nothing left to cancel");
    assert_eq!(env.census().snapshot().count(OFFSCREEN_PENDING), 0);

    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("another buffer");
    fixture.roundtrip(&mut client).expect("the commit applies");
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(client.is_released(first), "nothing holds it");
    vk.flush_uploads().expect("the upload of the import");
    assert!(vk.take_submitted_inputs().is_empty(), "nothing recorded it");
    drop((image, vk, surface, client, fixture));
    env.finish();
}

/// ADR-005's M4 addendum, 3 and 5: the offscreen images belong to the renderer. A dropped
/// handle's image goes back to the pool at the next sweep, idle once its last use is done
/// (and a trim lets go of it);
/// once the renderer is retired, with a handle kept and a draw no submission recorded, the
/// device can be destroyed and none is left, and the handle resolves in no other renderer.
/// A koke-render texture of the image kept outside the renderer keeps the device (the red
/// side).
#[test]
fn offscreen_images_belong_to_the_renderer_generation() {
    let env = GpuTestEnv::new("offscreen_images_belong_to_the_renderer_generation");
    for leak in [false, true] {
        let census = Census::default();
        let device = own_device(&env, &census);
        let render = koke_render::Renderer::new(&device).expect("koke-render");
        let policy = if env
            .device()
            .formats()
            .render_modifiers(koke_gpu::Fourcc::XRGB8888)
            .iter()
            .any(|m| m.modifier == koke_gpu::Modifier::LINEAR)
        {
            ModifierPolicy::Linear
        } else {
            ModifierPolicy::Tiled
        };
        let mut vk = VkRenderer::new(render, policy);
        let kept = vk
            .create_offscreen(OffscreenKind::Layer, (32, 16).into())
            .expect("a layer");
        let pooled = vk
            .create_offscreen(OffscreenKind::Snapshot, (32, 16).into())
            .expect("a snapshot");
        {
            let pixels = [0x80u8; 8 * 8 * 4];
            let mut lr = vk.layer_view();
            let tex = lr
                .import_memory(&pixels, DrmFourcc::Argb8888, (8, 8).into(), false)
                .expect("a texture");
            let element = TextureRenderElement::from_static_texture(
                Id::new(),
                lr.context_id(),
                (0.0, 0.0),
                tex,
                1,
                Transform::Normal,
                None,
                None,
                None,
                None,
                Kind::Unspecified,
            );
            draw_layer(
                &mut lr,
                LayerTarget::new(kept.clone(), Vec::new()),
                std::slice::from_ref(&element),
            );
        }
        drop(pooled);
        vk.sweep_caches();
        assert_eq!(vk.offscreen_stats().returning, 1, "given back at the sweep");
        let one_second = MonoTime::ORIGIN.checked_add(Duration::from_secs(1));
        vk.maintain_offscreen(one_second.expect("a time"))
            .expect("maintain");
        assert_eq!(vk.offscreen_stats().idle, 1, "never used: idle at once");
        vk.trim_offscreen(TrimReason::MemoryPressure);
        assert_eq!(vk.offscreen_stats().idle, 0, "trimmed");
        assert!(vk.resolve(kept.texture()).is_ok());
        let leaked = leak.then(|| vk.resolve(kept.texture()).expect("resolves").clone());
        vk.retire();
        let destroyed = device.destroy();
        if leak {
            let device = destroyed.expect_err("red: an image kept outside keeps the device");
            drop(leaked);
            let _ = device.destroy();
        } else {
            assert!(destroyed.is_ok(), "the handle keeps no device");
            assert_eq!(census.snapshot().count(DEVICES), 0);
            let other = renderer(&env);
            assert!(matches!(
                other.resolve(kept.texture()),
                Err(VkSmithayError::StaleTexture { .. })
            ));
        }
        drop(kept);
    }
    env.finish();
}

/// A pending layer draw replaced by a new draw of the same layer is recorded by no
/// submission: its client buffers are let go at once (m4-plan G6). The first draw read A's
/// buffer; the client then commits B, and the layer is drawn again from B: A is released
/// before any submission, and only B's buffer is handed over with the recording one.
#[test]
fn a_replaced_layer_draw_lets_go_of_its_inputs() {
    let env = GpuTestEnv::new("a_replaced_layer_draw_lets_go_of_its_inputs");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a toplevel");
    let first = client.shm_buffer(toplevel).expect("its buffer");
    let surface = toplevel_surface(&fixture);
    let mut vk = renderer(&env);
    let image = vk
        .create_offscreen(OffscreenKind::Layer, WINDOW.into())
        .expect("a layer");
    queue_tree(&mut vk, &image, &surface);

    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("another buffer");
    fixture.roundtrip(&mut client).expect("the commit applies");
    assert!(!client.is_released(first), "the pending draw holds it");
    queue_tree(&mut vk, &image, &surface);
    assert_eq!(env.census().snapshot().count(OFFSCREEN_PENDING), 1);
    fixture.roundtrip(&mut client).expect("roundtrip");
    assert!(
        client.is_released(first),
        "the replaced draw let go of its input"
    );
    vk.flush_uploads().expect("the flush");
    let recorded = vk.take_submitted_inputs();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].1.len(), 1, "the new draw's buffer only");
    drop((recorded, image, vk, surface, client, fixture));
    env.finish();
}

/// The snapshot path for N4 (ADR-003's M4 addendum, 4): a snapshot's draw of a surface's
/// texture, already imported (never a new import), queued through the adapter with the
/// client buffer it reads, is recorded by the next submission, which hands the buffer over
/// with its point. A layer's image draws no snapshot.
#[test]
fn a_snapshot_queued_through_the_adapter_holds_its_inputs() {
    use koke_render::ops::{DrawOp, Filter, TextureDraw};
    use smithay::backend::renderer::utils::with_renderer_surface_state;

    let env = GpuTestEnv::new("a_snapshot_queued_through_the_adapter_holds_its_inputs");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let _toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a toplevel");
    let surface = toplevel_surface(&fixture);
    let mut vk = renderer(&env);
    let layer = vk
        .create_offscreen(OffscreenKind::Layer, WINDOW.into())
        .expect("a layer");
    // A frame imports the surface (here, the layer's draw), and the submission uploads it.
    queue_tree(&mut vk, &layer, &surface);
    vk.flush_uploads().expect("the flush");
    drop(vk.take_submitted_inputs());

    let context = vk.context_id();
    let (texture, buffer) = with_renderer_surface_state(&surface, |state| {
        (
            state.texture(context.clone()).cloned(),
            state.buffer().cloned(),
        )
    })
    .expect("a surface state");
    let texture = vk
        .resolve(&texture.expect("the imported texture"))
        .expect("of this renderer")
        .clone();
    assert!(texture.has_contents());
    let (w, h) = WINDOW;
    let full = koke_geom::Rect::from_edges(0, 0, w, h).expect("a rect");
    let ops = vec![DrawOp::Texture {
        tex: texture,
        draw: TextureDraw {
            src: koke_geom::Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a rect"),
            dst: full,
            uv_transform: koke_geom::Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Nearest,
            color: Default::default(),
            added_rows: 0,
        },
        damage: vec![full],
        blend: false,
    }];
    let buffers: Vec<ClientBuffer> = buffer.into_iter().collect();
    assert!(matches!(
        vk.queue_snapshot_draw(&layer, ops.clone(), buffers.clone()),
        Err(VkSmithayError::NotASnapshot)
    ));
    let snapshot = vk
        .create_offscreen(OffscreenKind::Snapshot, WINDOW.into())
        .expect("a snapshot");
    vk.queue_snapshot_draw(&snapshot, ops, buffers)
        .expect("queued");
    assert_eq!(env.census().snapshot().count(OFFSCREEN_PENDING), 1);
    vk.flush_uploads().expect("the flush records it");
    let recorded = vk.take_submitted_inputs();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].1.len(), 1);
    assert_eq!(env.census().snapshot().count(OFFSCREEN_PENDING), 0);
    drop((recorded, snapshot, layer, vk, surface, client, fixture));
    env.finish();
}

/// The tight rows (4 bytes a pixel, `width` pixels) of `rows` rows of `bytes`, `stride` bytes
/// apart.
fn tight_rows(bytes: &[u8], stride: usize, width: usize, rows: usize) -> Vec<u8> {
    (0..rows)
        .flat_map(|y| bytes[y * stride..][..width * 4].iter().copied())
        .collect()
}

/// A forced capture into the compositor's memory in `format` (of a layer, as
/// `VkRenderer::capture_layer` encodes it): its encode, its receipt and where its pixels
/// come.
fn layer_host_capture(
    format: crate::output::capture::HostFormat,
) -> (
    crate::output::capture::CaptureEncode,
    crate::output::capture::CaptureReceipt,
    crate::output::capture::HostPixels,
) {
    use crate::output::capture::{
        CaptureDest, CaptureEncode, CaptureImageKey, HostPixels, capture_ticket,
    };
    let (ticket, receipt) = capture_ticket();
    let pixels = HostPixels::new();
    let encode = CaptureEncode {
        dest: CaptureDest::Host {
            image: CaptureImageKey::new(),
            pixels: pixels.clone(),
            format,
            crop: None,
        },
        damage: Vec::new(),
        cursor: false,
        since: None,
        force: true,
        news_since: None,
        tone: Default::default(),
        ticket,
    };
    (encode, receipt, pixels)
}

/// Waits for the GPU and completes the drawn capture of `receipt` (`what` names it).
fn complete(
    env: &mut GpuTestEnv,
    receipt: &mut crate::output::capture::CaptureReceipt,
    what: &str,
) {
    use std::task::Poll;

    use crate::output::capture::{CaptureOutcome, Receipt};
    let Receipt::Answered(CaptureOutcome::Drawn(mut drawn)) = receipt.take() else {
        panic!("{what}: the capture was not drawn");
    };
    for _ in 0..50 {
        env.settle();
        match drawn.delivery.poll() {
            Poll::Ready(Ok(())) => return,
            Poll::Ready(Err(e)) => panic!("{what}: the capture's delivery failed: {e}"),
            Poll::Pending => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    panic!("{what}: the capture's delivery did not complete once the GPU settled");
}

/// Judgment-log 149 (the window shot's S1, its premise; ADR-010's addendum on the window
/// shot): a capture of a window's layer into the compositor's memory in
/// `HostFormat::Alpha` reads the layer back with its alpha. A 64x48 layer shows a translucent
/// block (premultiplied (0.5, 0.25, 0, 0.5)) at (8, 8, 16, 16), an opaque white one at
/// (40, 8, 16, 16), and its clear elsewhere; one encode of it into three captures: the
/// alpha host capture's bytes are, row by row, the memfd ABGR8888 capture's (the other
/// read-back arm of the same encode, and the fallback of `app::screenshot`'s layer readback;
/// the cursor metadata casts' L3 pin its delivery from a scene), the opaque host capture's
/// are the same in red, green and blue with every alpha 255. Coarse values
/// only: the first block's alpha near half, red over green over no blue; the second block
/// white; nothing else drawn. A capture of 16x16 from (8, 8) is the first block alone.
#[test]
fn a_host_capture_of_a_layer_reads_back_its_alpha() {
    use rustix::fs::{MemfdFlags, ftruncate, memfd_create};

    use crate::capture::CaptureHistory;
    use crate::output::capture::{CaptureDest, CaptureImageKey, HostFormat, MemfdDest};
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::utils::CommitCounter;

    let mut env = GpuTestEnv::new("a_host_capture_of_a_layer_reads_back_its_alpha");
    let mut vk = renderer(&env);
    let (w, h) = WINDOW;
    let size = koke_geom::Size::new(w, h).expect("a size");
    let image = vk
        .create_offscreen(OffscreenKind::Layer, WINDOW.into())
        .expect("a layer");
    let solid = |x: i32, color: Color32F| {
        SolidColorRenderElement::new(
            Id::new(),
            Rectangle::new((x, 8).into(), (16, 16).into()),
            CommitCounter::default(),
            color,
            Kind::Unspecified,
        )
    };
    let blocks = [
        solid(8, Color32F::new(0.5, 0.25, 0.0, 0.5)),
        solid(40, Color32F::new(1.0, 1.0, 1.0, 1.0)),
    ];
    {
        let mut lr = vk.layer_view();
        draw_layer(
            &mut lr,
            LayerTarget::new(image.clone(), Vec::new()),
            &blocks,
        );
    }

    let row = w as usize * 4;
    let memfd = memfd_create("kokewm-layer-alpha", MemfdFlags::CLOEXEC).expect("a memfd");
    ftruncate(&memfd, (row * h as usize) as u64).expect("the memfd's size");
    let memfd = std::rc::Rc::new(memfd);
    let (ticket, mut memfd_receipt) = crate::output::capture::capture_ticket();
    let memfd_capture = crate::output::capture::CaptureEncode {
        dest: CaptureDest::Memfd(MemfdDest {
            fd: memfd.clone(),
            size,
            format: DrmFourcc::Abgr8888,
            stride: row as u32,
            image: CaptureImageKey::new(),
        }),
        damage: Vec::new(),
        cursor: false,
        since: None,
        force: true,
        news_since: None,
        tone: Default::default(),
        ticket,
    };
    let (alpha, mut alpha_receipt, alpha_pixels) = layer_host_capture(HostFormat::Alpha);
    let (opaque, mut opaque_receipt, opaque_pixels) = layer_host_capture(HostFormat::Opaque);
    let point = vk
        .capture_layer(
            &image,
            koke_geom::Point::new(0, 0),
            size,
            &CaptureHistory::new(),
            vec![alpha, opaque, memfd_capture],
        )
        .expect("the captures are encoded");
    assert!(point.is_some(), "a submission");
    complete(&mut env, &mut alpha_receipt, "the alpha host capture");
    complete(&mut env, &mut opaque_receipt, "the opaque host capture");
    complete(&mut env, &mut memfd_receipt, "the memfd capture");

    let alpha = alpha_pixels.take().expect("the alpha capture's pixels");
    let opaque = opaque_pixels.take().expect("the opaque capture's pixels");
    assert_eq!((alpha.size, opaque.size), (size, size));
    let alpha = tight_rows(&alpha.bytes, alpha.stride, w as usize, h as usize);
    let opaque = tight_rows(&opaque.bytes, opaque.stride, w as usize, h as usize);
    let mut from_memfd = vec![0; row * h as usize];
    let mut read = 0;
    while read < from_memfd.len() {
        let n = rustix::io::pread(&*memfd, &mut from_memfd[read..], read as u64)
            .expect("the memfd reads");
        assert!(n > 0, "the memfd holds the whole capture");
        read += n;
    }
    let first_off = (alpha.as_chunks::<4>().0.iter())
        .zip(from_memfd.as_chunks::<4>().0)
        .position(|(a, m)| a != m);
    assert_eq!(
        first_off.map(|i| {
            let (a, m) = (&alpha[i * 4..][..4], &from_memfd[i * 4..][..4]);
            format!("pixel {i}: the alpha host capture's {a:?}, the memfd's {m:?}")
        }),
        None,
        "the alpha host capture's bytes are the memfd's ABGR8888 bytes"
    );
    for (i, (a, o)) in alpha
        .as_chunks::<4>()
        .0
        .iter()
        .zip(opaque.as_chunks::<4>().0)
        .enumerate()
    {
        assert_eq!(
            [o[0], o[1], o[2], o[3]],
            [a[0], a[1], a[2], 255],
            "pixel {i}: the opaque capture is the alpha one's colour, opaque"
        );
    }
    let pixel = |x: i32, y: i32| {
        let at = (y * w + x) as usize * 4;
        [alpha[at], alpha[at + 1], alpha[at + 2], alpha[at + 3]]
    };
    for y in 0..h {
        for x in 0..w {
            let [r, g, b, a] = pixel(x, y);
            let inside = |left: i32| (left..left + 16).contains(&x) && (8..24).contains(&y);
            if inside(8) {
                assert!(
                    (120..=136).contains(&a) && r > g && g > b && b == 0,
                    "({x}, {y}): the translucent block, not {:?}",
                    [r, g, b, a]
                );
            } else if inside(40) {
                assert!(
                    [r, g, b, a].iter().all(|c| *c >= 250),
                    "({x}, {y}): the white block, not {:?}",
                    [r, g, b, a]
                );
            } else {
                assert_eq!([r, g, b, a], [0; 4], "({x}, {y}): nothing drawn");
            }
        }
    }

    let part_size = koke_geom::Size::new(16, 16).expect("a size");
    let (part, mut part_receipt, part_pixels) = layer_host_capture(HostFormat::Alpha);
    vk.capture_layer(
        &image,
        koke_geom::Point::new(8, 8),
        part_size,
        &CaptureHistory::new(),
        vec![part],
    )
    .expect("the capture is encoded")
    .expect("a submission");
    complete(&mut env, &mut part_receipt, "the capture from (8, 8)");
    let part = part_pixels.take().expect("its pixels");
    assert_eq!(part.size, part_size);
    let part = tight_rows(&part.bytes, part.stride, 16, 16);
    for (i, p) in part.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i as i32 % 16, i as i32 / 16);
        assert_eq!(
            *p,
            pixel(8 + x, 8 + y),
            "({x}, {y}) of the capture from (8, 8)"
        );
    }
    drop((blocks, image, vk, memfd));
    env.finish();
}
