// SPDX-License-Identifier: GPL-3.0-or-later
//! Textures across renderer generations (ADR-021, the rebuild plan's 4.2): what Smithay's
//! per-surface maps keep of a renderer is a handle, which keeps no device alive and resolves
//! in no other renderer.

use std::num::NonZeroU32;
use std::sync::Arc;

use koke_gpu::census_keys::DEVICES;
use koke_gpu::testing::GpuTestEnv;
use koke_gpu::{DeviceEpoch, DeviceOptions, GpuDevice, Validation};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::utils::{import_surface_tree, with_renderer_surface_state};
use smithay::backend::renderer::{Bind, Color32F, Frame, ImportDma, ImportMem, Renderer};
use smithay::utils::{Rectangle, Transform};

use super::{buffer, linear_dmabuf, phys, renderer, scene, scene_of, toplevel_surface};
use crate::elements::effect::{BackdropEffect, EffectOps};
use crate::output::OutputViewSource;
use crate::testkit::fixture::Fixture;
use crate::vk_smithay::testing::read_back;
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{ModifierPolicy, VkRenderer, VkSmithayError};

/// A device of its own on the test device's node, counted in `census`, whose validation
/// messages go to the test device's diagnostics (so `GpuTestEnv::finish` checks them).
pub(super) fn own_device(env: &GpuTestEnv, census: &Census) -> GpuDevice {
    GpuDevice::open_with_diagnostics(
        DeviceOptions {
            node: env.device().info().render_node,
            census: census.clone(),
            validation: Validation::CoreAndSync,
            max_in_flight: NonZeroU32::new(4).expect("4"),
            epoch: DeviceEpoch::FIRST,
            timeline_from: GpuPoint::ZERO,
        },
        Arc::clone(&env.device().diagnostics()),
    )
    .expect("a device of the test's own")
}

/// A6, the F1 red test: the textures that a surface's map (Smithay's
/// `RendererSurfaceState`) and a caller keep of a renderer, an shm upload and a dmabuf
/// import, do not keep its device: once the renderer and its scene are gone, the device
/// can be destroyed and the census counts no device.
#[test]
fn a_texture_kept_by_a_surface_map_does_not_keep_the_device() {
    let env = GpuTestEnv::new("a_texture_kept_by_a_surface_map_does_not_keep_the_device");
    let census = Census::default();
    let device = own_device(&env, &census);
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a toplevel with an shm buffer");
    let surface = toplevel_surface(&fixture);
    let client_bo = buffer(&env, 16, 16, DrmFourcc::Argb8888);
    let client_dmabuf = linear_dmabuf(&client_bo, 16, 16, DrmFourcc::Argb8888);
    let render = koke_render::Renderer::new(&device).expect("koke-render on the device");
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
    let mut output = scene(&mut vk);

    let (context, kept) = {
        let mut view = vk.view(&mut output);
        import_surface_tree(&mut view, &surface).expect("import the shm surface");
        let kept = view
            .import_dmabuf(&client_dmabuf, None)
            .expect("import the dmabuf");
        (view.context_id(), kept)
    };
    vk.flush_uploads().expect("the shm upload is submitted");
    let in_map = with_renderer_surface_state(&surface, |s| {
        s.texture::<VkTexture>(context.clone()).is_some()
    });
    assert_eq!(in_map, Some(true), "the surface's map keeps its texture");
    drop((output, vk));

    let destroyed = device.destroy();
    assert!(
        destroyed.is_ok(),
        "a texture kept by the surface's map or the caller keeps the device"
    );
    assert_eq!(census.snapshot().count(DEVICES), 0, "no device is left");

    drop((kept, context, client_dmabuf, client_bo));
    client
        .destroy_toplevel(toplevel)
        .expect("destroy the toplevel");
    fixture
        .roundtrip(&mut client)
        .expect("the surface is destroyed");
    drop((surface, client, fixture));
    env.finish();
}

/// A7 (the rebuild plan's R8d and R9): what an earlier renderer handed out, kept by Smithay's
/// maps or by an effect's cache, reaches a later renderer's frame harmlessly. Its texture,
/// whose id is the id of the later renderer's own first texture, is refused with
/// `StaleTexture` by a draw and by a memory update; its backdrop, a key of the earlier
/// scene, draws nothing. No validation message (`GpuTestEnv::finish`).
#[test]
fn stale_objects_of_an_earlier_renderer_are_refused_or_draw_nothing() {
    let env = GpuTestEnv::new("stale_objects_of_an_earlier_renderer_are_refused_or_draw_nothing");
    let second = env.second_device();
    let (whole, region) = (phys(0, 0, 16, 16), phys(4, 4, 8, 8));
    let background = Color32F::new(0.25, 0.75, 0.125, 1.0);
    let square = Color32F::new(0.875, 0.375, 0.625, 1.0);
    let pixels = [0x80; 2 * 2 * 4];
    let size = (2, 2).into();

    let mut earlier = renderer(&env);
    let mut earlier_output = scene_of(&mut earlier, 16, 16);
    let earlier_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut earlier_target = linear_dmabuf(&earlier_bo, 16, 16, DrmFourcc::Xrgb8888);
    let (texture, backdrop) = {
        let mut view = earlier.view(&mut earlier_output);
        let texture = view
            .import_memory(&pixels, DrmFourcc::Argb8888, size, false)
            .expect("the earlier renderer's first texture");
        let mut fb = view.bind(&mut earlier_target).expect("bind the target");
        let mut frame = view
            .render(&mut fb, (16, 16).into(), Transform::Normal)
            .expect("a frame");
        frame.clear(background, &[whole]).expect("clear");
        let backdrop = (&mut frame)
            .capture_backdrop(region, BackdropEffect::Invert)
            .expect("a capture");
        frame.finish().expect("a frame").wait().expect("done");
        (texture, backdrop)
    };

    let mut next = renderer(&env);
    let mut next_output = scene_of(&mut next, 16, 16);
    let next_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut next_target = linear_dmabuf(&next_bo, 16, 16, DrmFourcc::Xrgb8888);
    {
        let mut view = next.view(&mut next_output);
        let own = view
            .import_memory(&pixels, DrmFourcc::Argb8888, size, false)
            .expect("the next renderer's first texture");
        let updated = view.update_memory(&texture, &pixels, Rectangle::from_size(size));
        assert!(
            matches!(updated, Err(VkSmithayError::StaleTexture { .. })),
            "{updated:?}"
        );
        let mut fb = view.bind(&mut next_target).expect("bind the target");
        let mut frame = view
            .render(&mut fb, (16, 16).into(), Transform::Normal)
            .expect("a frame");
        frame.clear(square, &[whole]).expect("clear");
        let drawn = frame.render_texture_from_to(
            &texture,
            Rectangle::from_size(size.to_f64()),
            region,
            &[region],
            &[],
            Transform::Normal,
            1.0,
        );
        assert!(
            matches!(drawn, Err(VkSmithayError::StaleTexture { .. })),
            "{drawn:?}"
        );
        (&mut frame)
            .draw_backdrop(&backdrop, region, &[Rectangle::from_size(region.size)])
            .expect("an earlier backdrop draws nothing, without an error");
        frame.finish().expect("a frame").wait().expect("done");
        drop(own);
    }

    let shown = read_back(&second, &next_target);
    // XRGB8888 in memory: blue, green, red, then the undefined X byte.
    let expected = [0.625f32, 0.375, 0.875].map(|c| (c * 255.0).round() as u8);
    assert!(
        shown
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| px[..3] == expected),
        "the next frame shows only its clear"
    );
    drop((texture, backdrop, earlier_output, earlier, earlier_target));
    drop((next_output, next, next_target, second));
    env.finish();
}
