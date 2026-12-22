// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU tests of the adapter (feature `gpu-tests`). Run through `scripts/check-gpu.sh`; each
//! test ends with `GpuTestEnv::finish`, which requires zero validation messages.
//!
//! The pure cache tests (`cache.rs`) cover the containers only; these check the renderer's
//! caches with real imports (T13b, a CP2 completion condition), the views' shared state,
//! frames drawn through Smithay's damage tracker against the CPU reference, the read-back
//! of `vk_smithay::testing` and the churn of every adapter resource back to the census and
//! fd baselines (T-5); `effects` checks the framebuffer effects (M1b G3). The renderer
//! counts its cache entries in the census of its device (the census of `GpuTestEnv`).

use std::os::fd::OwnedFd;

use koke_gpu::census_keys::{IMAGE_FOREIGN_TARGET, IMAGE_IMPORTED_DMABUF, IMAGE_SHM};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice, TestBuffer};
use koke_gpu::{PxRect, SyncFile};
use koke_render::EncodeDamage;
use koke_render::history::SceneContents;
use koke_render::reference::{Image8, RefFrame, RefTexture, Tolerance, compare, write_ppm};
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Format, Fourcc as DrmFourcc, Modifier as DrmModifier};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};
use smithay::backend::renderer::sync::{Fence, Interrupted, SyncPoint};
use smithay::backend::renderer::utils::import_surface_tree;
use smithay::backend::renderer::{
    Bind, Color32F, ExportMem, Frame, ImportDma, ImportDmaWl, ImportMem, ImportMemWl, Renderer,
    Texture,
};
use smithay::utils::{Physical, Rectangle, Transform};
use smithay::wayland::compositor::with_states;

use super::cache::{DMABUF_CACHE, SURFACE_TEXTURES, TARGET_CACHE};
use super::coverage::check;
use super::formats::{fourcc_to_gpu, modifier_from_gpu, modifier_to_gpu};
use super::frame_ops::{TextureFilters, drawn_rects, replay};
use super::testing::read_back;
use super::{ModifierPolicy, OutputScene, VkRenderer, VkSmithayError};
use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC};
use crate::output::OutputViewSource;
use crate::testkit::client::{DmabufCreate, ShmContents};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordedFrame, RecordingFramebuffer, RecordingRenderer};

mod aero;
mod effects;
mod generations;
mod offscreen;
mod planes;
mod shm_upload;
mod snapshots;
mod ui;

/// The census counts of the three caches: dmabuf textures, render targets, shm textures.
fn cache_counts(env: &GpuTestEnv) -> [u64; 3] {
    let census = env.census().snapshot();
    [DMABUF_CACHE, TARGET_CACHE, SURFACE_TEXTURES].map(|key| census.count(key))
}

/// A GBM buffer of `format` and `modifier` on the test device.
fn buffer_with(
    env: &GpuTestEnv,
    w: u32,
    h: u32,
    format: DrmFourcc,
    modifier: DrmModifier,
) -> TestBuffer {
    env.buffers().allocate(
        w,
        h,
        fourcc_to_gpu(format),
        modifier_to_gpu(modifier),
        GbmUsage::Rendering,
    )
}

/// A GBM buffer of `format` on the test device (preferring LINEAR when renderable).
fn buffer(env: &GpuTestEnv, w: u32, h: u32, format: DrmFourcc) -> TestBuffer {
    env.buffers().allocate_default(
        env.device(),
        w,
        h,
        fourcc_to_gpu(format),
        GbmUsage::Rendering,
    )
}

/// `b` as a Smithay dmabuf, as a client or an allocator hands it over (its own fds).
fn dmabuf(b: &TestBuffer, w: i32, h: i32, format: DrmFourcc, modifier: DrmModifier) -> Dmabuf {
    let mut builder = Dmabuf::builder((w, h), format, modifier, DmabufFlags::empty());
    for plane in b.planes() {
        let fd = plane.fd.try_clone_to_owned().expect("dup a dmabuf fd");
        assert!(builder.add_plane(fd, plane.offset, plane.stride));
    }
    builder.build().expect("a dmabuf with planes")
}

fn linear_dmabuf(b: &TestBuffer, w: i32, h: i32, format: DrmFourcc) -> Dmabuf {
    dmabuf(b, w, h, format, modifier_from_gpu(b.modifier()))
}

fn renderer(env: &GpuTestEnv) -> VkRenderer {
    let render = koke_render::Renderer::new(env.device()).expect("koke-render on the test device");
    let has_linear = env
        .device()
        .formats()
        .render_modifiers(koke_gpu::Fourcc::XRGB8888)
        .iter()
        .any(|m| m.modifier == koke_gpu::Modifier::LINEAR);
    let policy = if has_linear {
        ModifierPolicy::Linear
    } else {
        ModifierPolicy::Tiled
    };
    VkRenderer::new(render, policy)
}

fn scene_of(renderer: &mut VkRenderer, w: i32, h: i32) -> OutputScene {
    renderer
        .create_output_scene(koke_geom::Size::new(w, h).expect("a valid size"))
        .expect("a scene")
}

fn scene(renderer: &mut VkRenderer) -> OutputScene {
    scene_of(renderer, 64, 64)
}

fn phys(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// Waits for a frame's sync point (tests only).
fn wait(sync: &SyncPoint) {
    sync.wait().expect("the frame completes");
}

#[test]
fn bind_same_dmabuf_twice_imports_once_and_drops_to_zero() {
    let mut env = GpuTestEnv::new("bind_same_dmabuf_twice_imports_once_and_drops_to_zero");
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let target_bo = buffer(&env, 64, 64, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 64, 64, DrmFourcc::Xrgb8888);
    let mut clone = target.clone();

    {
        let mut view = vk.view(&mut output);
        let first = view.bind(&mut target).expect("bind the target");
        assert_eq!((first.width(), first.height()), (64, 64));
        drop(first);
        view.bind(&mut target).expect("bind it again");
        view.bind(&mut clone).expect("bind a clone of it");
    }
    let foreign_targets = |env: &GpuTestEnv| env.census().snapshot().count(IMAGE_FOREIGN_TARGET);
    assert_eq!(cache_counts(&env), [0, 1, 0], "one cached target");
    assert_eq!(foreign_targets(&env), 1, "imported once");

    drop((target, clone));
    vk.sweep_caches();
    env.settle();

    assert_eq!(cache_counts(&env), [0, 0, 0]);
    assert_eq!(foreign_targets(&env), 0, "the import is destroyed");
    drop((output, vk));
    env.finish();
}

#[test]
fn views_share_context_id_and_textures() {
    let env = GpuTestEnv::new("views_share_context_id_and_textures");
    let mut vk = renderer(&env);
    let mut first_output = scene(&mut vk);
    let mut second_output = scene_of(&mut vk, 32, 32);
    let client_bo = buffer(&env, 16, 16, DrmFourcc::Argb8888);
    let client = linear_dmabuf(&client_bo, 16, 16, DrmFourcc::Argb8888);

    let (first_context, first_texture) = {
        let mut view = vk.view(&mut first_output);
        let texture = view
            .import_dmabuf(&client, None)
            .expect("import on the first");
        (view.context_id(), texture)
    };
    let (second_context, second_texture) = {
        let mut view = vk.view(&mut second_output);
        let texture = view
            .import_dmabuf(&client, None)
            .expect("import on the second");
        (view.context_id(), texture)
    };

    assert_eq!(first_context, second_context);
    assert_eq!(
        (second_texture.width(), second_texture.format()),
        (16, Some(DrmFourcc::Argb8888))
    );
    assert_eq!(cache_counts(&env), [1, 0, 0], "one cached texture");
    assert_eq!(
        env.census().snapshot().count(IMAGE_IMPORTED_DMABUF),
        1,
        "the second view reuses the first view's import"
    );
    drop((first_texture, second_texture, client));
    drop((first_output, second_output, vk));
    env.finish();
}

/// A client dmabuf is sampled only once its commit's wait (`app::implicit_sync`: the
/// implicit write fence, or the acquire point) is over, so its import leaves the writers to
/// that wait and frames do not wait for them on the GPU: whether it was imported by the
/// deferred import check or first by a frame.
#[test]
fn client_dmabufs_are_imported_with_their_writers_awaited() {
    let env = GpuTestEnv::new("client_dmabufs_are_imported_with_their_writers_awaited");
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let (checked_bo, drawn_bo) = (
        buffer(&env, 16, 16, DrmFourcc::Argb8888),
        buffer(&env, 16, 16, DrmFourcc::Argb8888),
    );
    let checked = linear_dmabuf(&checked_bo, 16, 16, DrmFourcc::Argb8888);
    let drawn = linear_dmabuf(&drawn_bo, 16, 16, DrmFourcc::Argb8888);

    vk.import_dmabuf(&checked)
        .expect("the deferred import check");
    let textures: Vec<_> = {
        let mut view = vk.view(&mut output);
        [&checked, &drawn]
            .map(|client| view.import_dmabuf(client, None).expect("a client texture"))
            .into()
    };
    for texture in &textures {
        let texture = vk.resolve(texture).expect("a texture of this renderer");
        assert!(texture.writers_awaited());
    }
    drop(textures);
    drop((checked, drawn, output, vk));
    env.finish();
}

/// The cached import of a client dmabuf and the cached render target keep only weak
/// references: once the caller drops its `Dmabuf`s they are gone while both entries are
/// still cached, and the next sweep drops the entries.
#[test]
fn cache_values_hold_no_strong_dmabuf() {
    let env = GpuTestEnv::new("cache_values_hold_no_strong_dmabuf");
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let client_bo = buffer(&env, 16, 16, DrmFourcc::Argb8888);
    let target_bo = buffer(&env, 64, 64, DrmFourcc::Xrgb8888);
    let client = linear_dmabuf(&client_bo, 16, 16, DrmFourcc::Argb8888);
    let mut target = linear_dmabuf(&target_bo, 64, 64, DrmFourcc::Xrgb8888);
    let (client_weak, target_weak) = (client.weak(), target.weak());

    {
        let mut view = vk.view(&mut output);
        view.import_dmabuf(&client, None)
            .expect("import the client buffer");
        view.bind(&mut target).expect("bind the target");
    }
    drop(client);
    drop(target);

    assert!(
        client_weak.is_gone(),
        "a cached texture keeps the client dmabuf"
    );
    assert!(
        target_weak.is_gone(),
        "a cached target keeps the target dmabuf"
    );
    assert_eq!(
        cache_counts(&env),
        [1, 1, 0],
        "the entries are cached until a sweep"
    );

    vk.sweep_caches();

    assert_eq!(cache_counts(&env), [0, 0, 0]);
    drop((output, vk));
    env.finish();
}

/// `cleanup_texture_cache` keeps entries whose buffers are alive; `invalidate_caches`
/// empties all three caches although every buffer is still alive.
#[test]
fn invalidate_caches_empties_all_three_caches() {
    let env = GpuTestEnv::new("invalidate_caches_empties_all_three_caches");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a toplevel with an shm buffer");
    let surface = toplevel_surface(&fixture);
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let client_bo = buffer(&env, 16, 16, DrmFourcc::Argb8888);
    let target_bo = buffer(&env, 64, 64, DrmFourcc::Xrgb8888);
    let client_dmabuf = linear_dmabuf(&client_bo, 16, 16, DrmFourcc::Argb8888);
    let mut target = linear_dmabuf(&target_bo, 64, 64, DrmFourcc::Xrgb8888);

    let after_cleanup = {
        let mut view = vk.view(&mut output);
        view.import_dmabuf(&client_dmabuf, None)
            .expect("import the client buffer");
        view.bind(&mut target).expect("bind the target");
        import_surface_tree(&mut view, &surface).expect("import the shm surface");
        view.cleanup_texture_cache().expect("sweep the caches");
        let after_cleanup = cache_counts(&env);
        view.invalidate_caches().expect("invalidate the caches");
        after_cleanup
    };

    assert_eq!(
        after_cleanup,
        [1, 1, 1],
        "live entries survive cleanup_texture_cache"
    );
    assert_eq!(
        cache_counts(&env),
        [0, 0, 0],
        "invalidate_caches drops live entries"
    );
    vk.flush_uploads().expect("the shm upload is submitted");
    // The surface keeps its imported texture until it is destroyed.
    client
        .destroy_toplevel(toplevel)
        .expect("destroy the toplevel");
    fixture
        .roundtrip(&mut client)
        .expect("the surface is destroyed");
    drop((surface, client, fixture));
    drop((output, vk, client_dmabuf, target));
    env.finish();
}

/// The first toplevel's surface.
fn toplevel_surface(
    fixture: &Fixture,
) -> smithay::reexports::wayland_server::protocol::wl_surface::WlSurface {
    let (_, record) = fixture
        .state()
        .windows()
        .iter()
        .next()
        .expect("the toplevel");
    record
        .window()
        .toplevel()
        .expect("a Wayland toplevel")
        .wl_surface()
        .clone()
}

/// A surface's shm buffer is imported into one persistent texture: importing it again
/// with damage updates that texture instead of making another.
#[test]
fn shm_surface_texture_is_updated_in_place() {
    let env = GpuTestEnv::new("shm_surface_texture_is_updated_in_place");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a toplevel with an shm buffer");
    let surface = toplevel_surface(&fixture);
    let wl_buffer = smithay::backend::renderer::utils::with_renderer_surface_state(&surface, |s| {
        s.buffer().cloned()
    })
    .flatten()
    .expect("the committed buffer");
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let shm_images = |env: &GpuTestEnv| env.census().snapshot().count(IMAGE_SHM);

    let (first, second, once) = with_states(&surface, |states| {
        let mut view = vk.view(&mut output);
        let first = view
            .import_shm_buffer(
                &wl_buffer,
                Some(states),
                &[Rectangle::from_size((64, 48).into())],
            )
            .expect("the first import");
        let second = view
            .import_shm_buffer(
                &wl_buffer,
                Some(states),
                &[Rectangle::new((2, 3).into(), (4, 5).into())],
            )
            .expect("a damaged import");
        let once = view
            .import_shm_buffer(&wl_buffer, None, &[])
            .expect("an uncached import");
        (first, second, once)
    });

    assert_eq!((first.width(), first.height()), (64, 48));
    assert_eq!(first.format(), Some(DrmFourcc::Argb8888));
    assert_eq!(cache_counts(&env), [0, 0, 1], "one persistent texture");
    assert_eq!(
        shm_images(&env),
        2,
        "the surface's texture and the uncached one"
    );
    drop(once);
    vk.flush_uploads().expect("the uploads are submitted");
    drop((first, second, output, vk));
    drop((wl_buffer, surface, client, fixture));
    env.finish();
}

/// B2-01: an shm buffer wider than the device's largest texture is refused before its pool
/// is read. Its pool, truncated to nothing, faults on any read (its client is then told
/// `wl_shm.invalid_fd`); so the refusal alone keeps the client connected.
#[test]
fn an_shm_buffer_past_the_device_extent_is_refused_before_its_pool_is_read() {
    let env =
        GpuTestEnv::new("an_shm_buffer_past_the_device_extent_is_refused_before_its_pool_is_read");
    let mut vk = renderer(&env);
    let width = i32::try_from(vk.gpu().max_texture_size().0 + 1).expect("a width");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(
            &mut client,
            ShmContents::SizedPattern { width, height: 1 },
            |_, _| Ok(()),
        )
        .expect("a toplevel with a wide shm buffer");
    let wl_buffer = committed_buffer(&toplevel_surface(&fixture));
    client
        .truncate_shm_pool(toplevel, 0)
        .expect("the pool's file is truncated");
    let mut output = scene(&mut vk);

    let imported = vk
        .view(&mut output)
        .import_shm_buffer(&wl_buffer, None, &[]);

    assert!(
        matches!(imported, Err(VkSmithayError::ShmTooLarge { .. })),
        "{:?}",
        imported.as_ref().err()
    );
    fixture
        .roundtrip(&mut client)
        .expect("the client is not told its pool is bad");
    drop((imported, output, vk));
    drop((wl_buffer, client, fixture));
    env.finish();
}

/// A dmabuf commit on a surface forgets the surface's persistent shm texture: Smithay's
/// damage of a later shm commit is relative to the dmabuf, not to that texture.
#[test]
fn dmabuf_import_forgets_the_surface_shm_texture() {
    let env = GpuTestEnv::new("dmabuf_import_forgets_the_surface_shm_texture");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a toplevel with an shm buffer");
    let surface = toplevel_surface(&fixture);
    let committed = |surface| {
        smithay::backend::renderer::utils::with_renderer_surface_state(surface, |s| {
            s.buffer().cloned()
        })
        .flatten()
        .expect("the committed buffer")
    };
    let shm_buffer = committed(&surface);
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let shm = with_states(&surface, |states| {
        vk.view(&mut output)
            .import_shm_buffer(
                &shm_buffer,
                Some(states),
                &[Rectangle::from_size((64, 48).into())],
            )
            .expect("the shm import")
    });
    assert_eq!(cache_counts(&env), [0, 0, 1], "the surface's shm texture");

    let gbm = buffer(&env, 64, 48, DrmFourcc::Xrgb8888);
    let plane = gbm.fd().try_clone_to_owned().expect("dup the dmabuf fd");
    let created = client
        .create_dmabuf(plane, crate::testkit::client::DmabufCreate::Immediate)
        .expect("a client dmabuf");
    client
        .attach_buffer(toplevel, created)
        .expect("the dmabuf commit");
    fixture.roundtrip(&mut client).expect("the commit arrives");
    let dma_buffer = committed(&surface);
    let dma = with_states(&surface, |states| {
        vk.view(&mut output)
            .import_dma_buffer(&dma_buffer, Some(states), &[])
            .expect("the dmabuf import")
    });

    assert_eq!(
        cache_counts(&env),
        [1, 0, 0],
        "the dmabuf texture only; the shm texture is forgotten"
    );
    vk.flush_uploads().expect("the uploads are submitted");
    drop((shm, dma, output, vk, gbm));
    drop((shm_buffer, dma_buffer, surface, client, fixture));
    env.finish();
}

#[test]
fn formats_follow_the_device_and_the_policy() {
    let env = GpuTestEnv::new("formats_follow_the_device_and_the_policy");
    let mut vk = renderer(&env);
    let linear = |code| Format {
        code,
        modifier: DrmModifier::Linear,
    };

    let node = std::env::var_os("KOKE_GPU_NODE").unwrap_or("/dev/dri/renderD128".into());
    let node = rustix::fs::stat(std::path::Path::new(&node)).expect("stat the test node");
    assert_eq!(
        vk.main_device(),
        node.st_rdev,
        "the test device's render node"
    );
    let xrgb_mod = modifier_from_gpu(koke_gpu::testing::render_modifier(
        env.device(),
        koke_gpu::Fourcc::XRGB8888,
    ));
    let argb_mod = modifier_from_gpu(koke_gpu::testing::render_modifier(
        env.device(),
        koke_gpu::Fourcc::ARGB8888,
    ));
    let xr30_mod = modifier_from_gpu(koke_gpu::testing::render_modifier(
        env.device(),
        koke_gpu::Fourcc::XRGB2101010,
    ));
    assert!(vk.render_formats().contains(&Format {
        code: DrmFourcc::Xrgb8888,
        modifier: xrgb_mod,
    }));
    assert!(vk.dmabuf_formats().contains(&Format {
        code: DrmFourcc::Argb8888,
        modifier: argb_mod,
    }));
    // M1b: the HDR scanout renders to 10-bit buffers; clients are offered 8-bit only.
    assert!(vk.render_formats().contains(&Format {
        code: DrmFourcc::Xrgb2101010,
        modifier: xr30_mod,
    }));
    let ten_bit = [
        DrmFourcc::Argb2101010,
        DrmFourcc::Xrgb2101010,
        DrmFourcc::Abgr2101010,
        DrmFourcc::Xbgr2101010,
    ];
    assert!(
        vk.dmabuf_formats()
            .iter()
            .all(|f| !ten_bit.contains(&f.code)),
        "{:?}",
        vk.dmabuf_formats()
    );
    if xrgb_mod == DrmModifier::Linear {
        assert!(
            vk.render_formats()
                .iter()
                .chain(vk.dmabuf_formats().iter())
                .all(|f| f.modifier == DrmModifier::Linear),
            "the LINEAR policy allows nothing else"
        );
    }
    let (w, h) = env.device().max_render_size();
    let edge = vk.max_target_edge(DrmFourcc::Xrgb8888, &[xrgb_mod]);
    assert!(edge > 0 && edge <= w.min(h), "{edge} within {w}x{h}");

    if xrgb_mod == DrmModifier::Linear {
        let tiled_bo = buffer_with(&env, 16, 16, DrmFourcc::Xrgb8888, I915_4_TILED);
        let tiled = dmabuf(&tiled_bo, 16, 16, DrmFourcc::Xrgb8888, I915_4_TILED);
        assert!(matches!(
            vk.import_dmabuf(&tiled),
            Err(VkSmithayError::UnsupportedFormat { .. })
        ));
    } else {
        let linear_only = VkRenderer::new(
            koke_render::Renderer::new(env.device()).expect("koke-render on the test device"),
            ModifierPolicy::Linear,
        );
        assert!(linear_only.render_formats().iter().next().is_none());
        drop(linear_only);
    }
    let _ = linear;
    assert_eq!(cache_counts(&env), [0, 0, 0]);
    drop(vk);
    env.finish();
}

/// D4: the half-float pairs the start-up check supports are offered (dmabuf feedback) on
/// every DG2 modifier and import as client buffers; they are never render targets, and a
/// renderer without the check offers none and refuses one before koke-gpu sees it.
#[test]
fn half_float_client_buffers_are_offered_once_checked() {
    let env = GpuTestEnv::new("half_float_client_buffers_are_offered_once_checked");
    let policy = ModifierPolicy::CcsCc;
    let candidates = super::formats::client_format_candidates(env.device().formats(), policy);
    let client = env
        .device()
        .check_client_formats(&candidates, std::time::Duration::from_secs(2));
    let render = koke_render::Renderer::new(env.device()).expect("koke-render on the test device");
    let mut vk = VkRenderer::with_client_formats(render, policy, client);
    let half_float = [DrmFourcc::Abgr16161616f, DrmFourcc::Xbgr16161616f];
    for code in half_float {
        let supported_mods: Vec<DrmModifier> = env
            .device()
            .formats()
            .sample_modifiers(fourcc_to_gpu(code))
            .iter()
            .map(|m| modifier_from_gpu(m.modifier))
            .filter(|&m| policy.allows(m, super::formats::FormatUse::Sample))
            .collect();
        assert!(!supported_mods.is_empty(), "{code}: no sample modifiers");
        for modifier in supported_mods {
            assert!(
                vk.dmabuf_formats().contains(&Format { code, modifier }),
                "{code} {modifier:?}: {:?}",
                vk.client_formats().entries()
            );
        }
    }
    assert!(
        vk.render_formats()
            .iter()
            .all(|f| !half_float.contains(&f.code)),
        "{:?}",
        vk.render_formats()
    );
    let fp_mod = modifier_from_gpu(koke_gpu::testing::render_modifier(
        env.device(),
        koke_gpu::Fourcc::ABGR16161616F,
    ));
    let tiled_bo = buffer_with(&env, 16, 16, DrmFourcc::Abgr16161616f, fp_mod);
    let tiled = dmabuf(&tiled_bo, 16, 16, DrmFourcc::Abgr16161616f, fp_mod);
    vk.import_dmabuf(&tiled)
        .expect("a checked half-float import");
    assert_eq!(cache_counts(&env), [1, 0, 0]);

    let mut unchecked = renderer(&env);
    assert!(
        unchecked
            .dmabuf_formats()
            .iter()
            .all(|f| !half_float.contains(&f.code))
    );
    let linear_bo = buffer(&env, 16, 16, DrmFourcc::Xbgr16161616f);
    let linear = linear_dmabuf(&linear_bo, 16, 16, DrmFourcc::Xbgr16161616f);
    assert!(matches!(
        unchecked.import_dmabuf(&linear),
        Err(VkSmithayError::UnsupportedFormat {
            fourcc: DrmFourcc::Xbgr16161616f,
            ..
        })
    ));
    drop((unchecked, vk, tiled, tiled_bo, linear, linear_bo));
    env.finish();
}

/// A dmabuf of the YCbCr `format` (NV12, P010) of 16 x 16 with exactly `modifier`, exported
/// and filled with mid grey by the device (GBM makes no YCbCr buffer), as a client hands it
/// over: its own fd for each memory plane.
fn ycbcr_dmabuf(env: &GpuTestEnv, format: DrmFourcc, modifier: DrmModifier) -> Dmabuf {
    let (w, h) = (16, 16);
    let sample_bytes = if format == DrmFourcc::P010 { 2 } else { 1 };
    let luma = vec![0x80; w * h * sample_bytes];
    let chroma = vec![0x80; w * h / 2 * sample_bytes];
    let exported = env
        .device()
        .export_filled_ycbcr(
            fourcc_to_gpu(format),
            modifier_to_gpu(modifier),
            (16, 16),
            &[&luma, &chroma],
        )
        .expect("an exported YCbCr dmabuf");
    let mut builder = Dmabuf::builder((16, 16), format, modifier, DmabufFlags::empty());
    for plane in exported.planes() {
        let fd = plane.fd.try_clone_to_owned().expect("dup a dmabuf fd");
        assert!(builder.add_plane(fd, plane.offset, plane.stride));
    }
    builder.build().expect("a dmabuf with planes")
}

/// W4 (CP-M5b-1 (d), J-2534, ADR-029 decision 30): with the start-up check as kokeWM's
/// start runs it (koke-gpu's import, then koke-render's draws against the reference), the
/// YUV pairs of LINEAR, X_TILED and 4_TILED are offered (dmabuf feedback) and import as
/// client buffers; they are never render targets, no other modifier is offered for them,
/// and a renderer without the check offers none and refuses one before koke-gpu sees it.
#[test]
fn yuv_client_buffers_are_offered_once_checked() {
    let env = GpuTestEnv::new("yuv_client_buffers_are_offered_once_checked");
    let policy = ModifierPolicy::CcsCc;
    let candidates = super::formats::client_format_candidates(env.device().formats(), policy);
    let deadline = std::time::Duration::from_secs(2);
    let imported = env.device().check_client_formats(&candidates, deadline);
    let mut render =
        koke_render::Renderer::new(env.device()).expect("koke-render on the test device");
    let client = render.check_ycbcr_formats(&imported, deadline);
    let mut vk = VkRenderer::with_client_formats(render, policy, client);
    let yuv = [DrmFourcc::Nv12, DrmFourcc::P010];
    let offered: Vec<Format> = vk
        .dmabuf_formats()
        .into_iter()
        .filter(|f| yuv.contains(&f.code))
        .collect();
    let expected: Vec<Format> = vk
        .client_formats()
        .entries()
        .iter()
        .filter(|(f, o)| {
            *o == koke_gpu::CheckOutcome::Supported
                && yuv.iter().any(|&code| fourcc_to_gpu(code) == f.fourcc)
        })
        .map(|(f, _)| Format {
            code: super::formats::fourcc_from_gpu(f.fourcc).expect("YUV"),
            modifier: modifier_from_gpu(f.modifier),
        })
        .collect();
    assert_eq!(offered, expected, "{:?}", vk.client_formats().entries());
    assert!(offered.contains(&Format {
        code: DrmFourcc::Nv12,
        modifier: DrmModifier::Linear,
    }));
    assert!(offered.contains(&Format {
        code: DrmFourcc::P010,
        modifier: DrmModifier::Linear,
    }));
    assert!(
        vk.render_formats().iter().all(|f| !yuv.contains(&f.code)),
        "{:?}",
        vk.render_formats()
    );
    let nv12_mod = offered
        .iter()
        .find(|f| f.code == DrmFourcc::Nv12 && f.modifier == I915_4_TILED)
        .map_or(DrmModifier::Linear, |f| f.modifier);
    let nv12 = ycbcr_dmabuf(&env, DrmFourcc::Nv12, nv12_mod);
    let p010 = ycbcr_dmabuf(&env, DrmFourcc::P010, DrmModifier::Linear);
    vk.import_dmabuf(&nv12).expect("a checked NV12 import");
    vk.import_dmabuf(&p010).expect("a checked P010 import");
    assert_eq!(cache_counts(&env), [2, 0, 0]);

    let mut unchecked = renderer(&env);
    assert!(
        unchecked
            .dmabuf_formats()
            .iter()
            .all(|f| !yuv.contains(&f.code))
    );
    assert!(matches!(
        unchecked.import_dmabuf(&p010),
        Err(VkSmithayError::UnsupportedFormat {
            fourcc: DrmFourcc::P010,
            ..
        })
    ));
    assert_eq!(cache_counts(&env), [2, 0, 0]);
    drop((unchecked, vk, nv12, p010));
    env.finish();
}

#[test]
fn render_rejects_a_framebuffer_of_another_size() {
    let env = GpuTestEnv::new("render_rejects_a_framebuffer_of_another_size");
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let target_bo = buffer(&env, 32, 32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 32, 32, DrmFourcc::Xrgb8888);

    {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        assert!(
            matches!(
                view.render(&mut fb, (32, 32).into(), Transform::Normal),
                Err(VkSmithayError::TargetSizeMismatch)
            ),
            "the scene is 64x64"
        );
        assert!(
            matches!(
                view.render(&mut fb, (64, 64).into(), Transform::Normal),
                Err(VkSmithayError::TargetSizeMismatch)
            ),
            "the mode differs from the framebuffer"
        );
    }
    drop((output, vk, target));
    env.finish();
}

/// A frame that leaves an unknown scene unrepaired submits nothing and fails; a full
/// frame then succeeds, and a frame dropped before `finish` makes the scene unknown again.
#[test]
fn incomplete_scene_repair_submits_nothing_and_recovers() {
    let env = GpuTestEnv::new("incomplete_scene_repair_submits_nothing_and_recovers");
    let mut vk = renderer(&env);
    let mut output = scene_of(&mut vk, 16, 16);
    let target_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 16, 16, DrmFourcc::Xrgb8888);
    let submitted = |env: &GpuTestEnv| env.device().last_submitted();

    let mut view = vk.view(&mut output);
    let mut fb = view.bind(&mut target).expect("bind the target");
    let draw = |view: &mut super::view::OutputRenderer<'_>,
                fb: &mut super::texture::VkFramebuffer<'_>,
                at: Rectangle<i32, Physical>| {
        let mut frame = view
            .render(fb, (16, 16).into(), Transform::Normal)
            .expect("a frame");
        frame.clear(Color32F::BLACK, &[at]).expect("clear");
        frame.finish()
    };
    let before = submitted(&env);

    assert!(matches!(
        draw(&mut view, &mut fb, phys(0, 0, 8, 16)),
        Err(VkSmithayError::IncompleteSceneRepair)
    ));
    assert_eq!(submitted(&env), before, "nothing was submitted");
    wait(&draw(&mut view, &mut fb, phys(0, 0, 16, 16)).expect("a full frame"));
    wait(&draw(&mut view, &mut fb, phys(0, 0, 8, 16)).expect("a known scene"));
    drop(
        view.render(&mut fb, (16, 16).into(), Transform::Normal)
            .expect("a frame"),
    );
    assert!(
        matches!(
            draw(&mut view, &mut fb, phys(0, 0, 8, 16)),
            Err(VkSmithayError::IncompleteSceneRepair)
        ),
        "a dropped frame leaves the scene unknown"
    );
    drop((fb, view));
    drop((output, vk, target));
    env.finish();
}

/// A fence of another device, as a client's acquire fence would be.
#[derive(Debug)]
struct ForeignFence(OwnedFd);

impl Fence for ForeignFence {
    fn is_signaled(&self) -> bool {
        SyncFile::from_fd(self.0.try_clone().expect("dup")).is_signaled()
    }

    fn wait(&self) -> Result<(), Interrupted> {
        Err(Interrupted)
    }

    fn is_exportable(&self) -> bool {
        true
    }

    fn export(&self) -> Option<OwnedFd> {
        self.0.try_clone().ok()
    }
}

/// A fence that implicit sync does not cover (another device's pending read of a buffer
/// this renderer only reads) is waited for on the GPU: through `Renderer::wait`, by the
/// next submitted frame even if a frame fails first, and through `Frame::wait`. The client
/// buffer written by the other device shows its contents (implicit sync of the writer).
#[test]
fn foreign_fences_are_waited_for_on_the_gpu() {
    let env = GpuTestEnv::new("foreign_fences_are_waited_for_on_the_gpu");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let mut output = scene_of(&mut vk, 16, 16);
    let client_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let target_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let client = linear_dmabuf(&client_bo, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 16, 16, DrmFourcc::Xrgb8888);
    let rect = PxRect {
        x: 0,
        y: 0,
        width: 16,
        height: 16,
    };
    let produced = {
        let planes = client_bo.planes();
        let fence = second.produce_fast_cleared(&client_bo.desc(&planes), [0.0; 4], rect);
        SyncPoint::from(ForeignFence(fence.into_fd()))
    };
    let heavy_read = || {
        let planes = client_bo.planes();
        let read = second.begin_heavy_read(&client_bo.desc(&planes));
        let fence = SyncPoint::from(ForeignFence(
            read.fence().export().expect("the heavy read is pending"),
        ));
        assert!(!fence.is_reached(), "the heavy read takes about 20 ms");
        (read, fence)
    };

    let mut view = vk.view(&mut output);
    let texture = view
        .import_dmabuf(&client, None)
        .expect("import the client buffer");
    let mut fb = view.bind(&mut target).expect("bind the target");
    let draw_client = |frame: &mut super::frame::VkFrame<'_, '_>| {
        frame
            .render_texture_from_to(
                &texture,
                Rectangle::from_size((16.0, 16.0).into()),
                phys(0, 0, 16, 16),
                &[phys(0, 0, 16, 16)],
                &[],
                Transform::Normal,
                1.0,
            )
            .expect("draw the client buffer")
    };

    let (first_read, first_fence) = heavy_read();
    view.wait(&first_fence).expect("the renderer waits");
    let mut failing = view
        .render(&mut fb, (16, 16).into(), Transform::Normal)
        .expect("a frame");
    failing
        .clear(Color32F::BLACK, &[phys(0, 0, 8, 16)])
        .expect("clear");
    assert!(
        matches!(failing.finish(), Err(VkSmithayError::IncompleteSceneRepair)),
        "the new scene is unknown"
    );
    let mut frame = view
        .render(&mut fb, (16, 16).into(), Transform::Normal)
        .expect("a frame");
    frame.wait(&produced).expect("the frame waits");
    draw_client(&mut frame);
    wait(&frame.finish().expect("the frame"));
    assert!(
        first_fence.is_reached(),
        "the next submitted frame completed after the renderer's fence"
    );
    first_read.wait();

    let (second_read, second_fence) = heavy_read();
    let mut frame = view
        .render(&mut fb, (16, 16).into(), Transform::Normal)
        .expect("a frame");
    frame.wait(&second_fence).expect("the frame waits");
    draw_client(&mut frame);
    wait(&frame.finish().expect("the frame"));
    assert!(
        second_fence.is_reached(),
        "the frame completed after the fence it waited for"
    );
    second_read.wait();

    let pixels = view
        .copy_framebuffer(
            &fb,
            Rectangle::from_size((16, 16).into()),
            DrmFourcc::Xrgb8888,
        )
        .expect("read back");
    let pixels = view.map_texture(&pixels).expect("map").to_vec();
    let [b, g, r] = [
        koke_gpu::testing::SecondDevice::RECT_COLOR[2],
        koke_gpu::testing::SecondDevice::RECT_COLOR[1],
        koke_gpu::testing::SecondDevice::RECT_COLOR[0],
    ]
    .map(|c| (c * 255.0).round() as u8);
    assert!(
        pixels.chunks(4).all(|p| p[..3] == [b, g, r]),
        "the frame shows what the other device wrote: {:?}",
        &pixels[..4]
    );
    drop((fb, view, texture));
    drop((output, vk, client, target));
    env.finish();
}

/// M-FENCE-DEVICE: a frame of another device (a `VkFence` naming the second device, as a
/// second GPU's frame would) is waited for on the GPU like any foreign fence, through
/// `Renderer::wait` and through `Frame::wait`; only the renderer's own frames are left to
/// its queue's order (`fence::tests`).
#[test]
fn a_frame_of_another_device_is_waited_for_on_the_gpu() {
    let env = GpuTestEnv::new("a_frame_of_another_device_is_waited_for_on_the_gpu");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let mut output = scene_of(&mut vk, 16, 16);
    let read_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let target_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 16, 16, DrmFourcc::Xrgb8888);
    let heavy_read = || {
        let planes = read_bo.planes();
        let read = second.begin_heavy_read(&read_bo.desc(&planes));
        let frame = SyncPoint::from(super::fence::VkFence::from(read.fence().clone()));
        assert!(!frame.is_reached(), "the heavy read takes about 20 ms");
        (read, frame)
    };

    let mut view = vk.view(&mut output);
    let mut fb = view.bind(&mut target).expect("bind the target");
    let full = [phys(0, 0, 16, 16)];

    let (first_read, first_frame) = heavy_read();
    view.wait(&first_frame).expect("the renderer waits");
    let mut frame = view
        .render(&mut fb, (16, 16).into(), Transform::Normal)
        .expect("a frame");
    frame.clear(Color32F::BLACK, &full).expect("clear");
    wait(&frame.finish().expect("the frame"));
    assert!(
        first_frame.is_reached(),
        "the next frame completed after the other device's frame (Renderer::wait)"
    );
    first_read.wait();

    let (second_read, second_frame) = heavy_read();
    let mut frame = view
        .render(&mut fb, (16, 16).into(), Transform::Normal)
        .expect("a frame");
    frame.wait(&second_frame).expect("the frame waits");
    frame.clear(Color32F::BLACK, &full).expect("clear");
    wait(&frame.finish().expect("the frame"));
    assert!(
        second_frame.is_reached(),
        "the frame completed after the other device's frame (Frame::wait)"
    );
    second_read.wait();
    drop((fb, view));
    drop((output, vk, target));
    env.finish();
}

/// The texel of the 4x3 test texture at (x, y): exact 8-bit colors, in XRGB8888 memory
/// order (blue, green, red, x).
fn texel(x: u32, y: u32) -> [u8; 4] {
    [
        (40 * x + 10) as u8,
        (60 * y + 20) as u8,
        (20 * (x + y) + 100) as u8,
        255,
    ]
}

/// The texture and the moving square of [`damage_tracked_frames_match_the_reference`]:
/// pixels, size and buffer transform.
const TEXTURE: (u32, u32, Transform) = (4, 3, Transform::_90);
const SQUARE: [u8; 4] = [0, 255, 0, 255];

/// Two frames drawn through Smithay's damage tracker on a rotated output — a full one,
/// then a partial one that moves a square — show what the CPU reference draws for the same
/// element list recorded by the recording renderer and replayed as the adapter converts it
/// (acceptance 4 on the GPU).
#[test]
fn damage_tracked_frames_match_the_reference() {
    let env = GpuTestEnv::new("damage_tracked_frames_match_the_reference");
    let (fw, fh) = (12, 8);
    let (tw, th, texture_transform) = TEXTURE;
    let pixels: Vec<u8> = (0..th)
        .flat_map(|y| (0..tw).flat_map(move |x| texel(x, y)))
        .collect();
    let square: Vec<u8> = SQUARE.repeat(4);
    let moves = [phys(4, 7, 2, 2), phys(0, 0, 2, 2)];

    // The GPU frames.
    let mut vk = renderer(&env);
    let mut output = scene_of(&mut vk, fw, fh);
    let target_bo = buffer(&env, fw as u32, fh as u32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, fw, fh, DrmFourcc::Xrgb8888);
    let mut actual = Vec::new();
    {
        let mut view = vk.view(&mut output);
        let textures = [
            TextureBuffer::from_memory(
                &mut view,
                &pixels,
                DrmFourcc::Xrgb8888,
                (tw as i32, th as i32),
                false,
                1,
                texture_transform,
                None,
            )
            .expect("the texture"),
            TextureBuffer::from_memory(
                &mut view,
                &square,
                DrmFourcc::Xrgb8888,
                (2, 2),
                false,
                1,
                Transform::Normal,
                None,
            )
            .expect("the square"),
        ];
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut tracker = OutputDamageTracker::new((fw, fh), 1.0, Transform::_90);
        for (age, at) in moves.into_iter().enumerate() {
            let elements = elements(&textures, at);
            let result = tracker
                .render_output(&mut view, &mut fb, age, &elements, Color32F::BLACK)
                .expect("a frame");
            wait(&result.sync);
            let mapping = view
                .copy_framebuffer(
                    &fb,
                    Rectangle::from_size((fw, fh).into()),
                    DrmFourcc::Xrgb8888,
                )
                .expect("read back");
            actual.push(Image8 {
                width: fw as u32,
                height: fh as u32,
                stride: fw as u32 * 4,
                format: koke_gpu::Fourcc::XRGB8888,
                bytes: view.map_texture(&mapping).expect("map").to_vec(),
            });
        }
    }

    // The same element list, recorded and replayed on the CPU reference.
    let mut recording = RecordingRenderer::new();
    let textures = [
        TextureBuffer::from_memory(
            &mut recording,
            &pixels,
            DrmFourcc::Xrgb8888,
            (tw as i32, th as i32),
            false,
            1,
            texture_transform,
            None,
        )
        .expect("the texture"),
        TextureBuffer::from_memory(
            &mut recording,
            &square,
            DrmFourcc::Xrgb8888,
            (2, 2),
            false,
            1,
            Transform::Normal,
            None,
        )
        .expect("the square"),
    ];
    let ref_textures = [image(tw, th, &pixels), image(2, 2, &square)];
    let mut framebuffer = RecordingFramebuffer::new((fw, fh).into());
    let mut tracker = OutputDamageTracker::new((fw, fh), 1.0, Transform::_90);
    for (age, at) in moves.into_iter().enumerate() {
        tracker
            .render_output(
                &mut recording,
                &mut framebuffer,
                age,
                &elements(&textures, at),
                Color32F::BLACK,
            )
            .expect("the recording renderer does not fail");
    }
    let size = koke_geom::Size::new(fw, fh).expect("a valid size");
    let convert = |frame: &RecordedFrame| {
        replay(frame, TextureFilters::default(), |t| RefTexture {
            image: ref_textures[usize::try_from(t.id()).expect("an index")].clone(),
        })
    };
    let mut ops = Vec::new();
    let mut previous: Option<Image8> = None;
    for (index, frame) in recording.frames().iter().enumerate() {
        let frame_ops = convert(frame);
        let drawn: Vec<_> = frame_ops.iter().flat_map(drawn_rects).collect();
        let contents = if index == 0 {
            SceneContents::Unknown
        } else {
            SceneContents::Known
        };
        let encode = check(&drawn, size, contents).expect("the frame repairs the scene");
        assert_eq!(
            index == 0,
            encode == EncodeDamage::Full,
            "a full frame, then a partial one"
        );
        ops.extend(frame_ops);
        let mut scene = RefFrame::new(fw as u32, fh as u32, koke_gpu::Fourcc::XRGB8888);
        for op in ops.iter().cloned() {
            scene.record(op);
        }
        let expected = scene.finish(&encode, previous.as_ref());
        if let Err(diff) = compare(&expected, &actual[index], Tolerance::Exact) {
            let dir = env.artifact_dir();
            for (name, img) in [("expected", &expected), ("actual", &actual[index])] {
                let _ = write_ppm(&dir.join(format!("frame{index}-{name}.ppm")), img);
            }
            panic!("frame {index} differs from the reference: {diff:?}");
        }
        previous = Some(expected);
    }
    assert_eq!(actual.len(), 2);
    let squares = |img: &Image8| {
        img.bytes
            .chunks(4)
            .filter(|p| p[..3] == SQUARE[..3])
            .count()
    };
    assert_eq!(
        (squares(&actual[0]), squares(&actual[1])),
        (4, 4),
        "the square moved"
    );
    assert_ne!(actual[0].bytes, actual[1].bytes);

    // Placement computed with Smithay's own transforms, independently of frame_ops: a
    // Physical rectangle lands on the framebuffer through the render transform, the inverse
    // of the output's _90.
    let physical = Transform::_90.transform_size((fw, fh).into());
    let on_framebuffer =
        |r: Rectangle<i32, Physical>| Transform::_90.invert().transform_rect_in(r, &physical);
    let rgb = |img: &Image8, x: i32, y: i32| {
        let i = usize::try_from((y * fw + x) * 4).expect("inside the framebuffer");
        [img.bytes[i], img.bytes[i + 1], img.bytes[i + 2]]
    };
    for (img, at) in actual.iter().zip(moves) {
        let r = on_framebuffer(at);
        for y in r.loc.y..r.loc.y + r.size.h {
            for x in r.loc.x..r.loc.x + r.size.w {
                assert_eq!(
                    rgb(img, x, y),
                    SQUARE[..3],
                    "the square at {at:?}: ({x}, {y})"
                );
            }
        }
    }
    // Texel (0, 0) of the texture, whose buffer transform is _90, drawn at (1, 2). Smithay's
    // GLES texture matrix (`build_texture_mat`) samples buffer (v, w - u) at element pixel
    // (u, v) for _90: the texel lies at `_90.transform_rect_in(texel, buffer size)`, the
    // element's top-right pixel.
    let texel_in_element = texture_transform.transform_rect_in(
        Rectangle::<i32, Physical>::new((0, 0).into(), (1, 1).into()),
        &(tw as i32, th as i32).into(),
    );
    assert_eq!(texel_in_element.loc, (2, 0).into());
    let texel_on_output = phys(texel_in_element.loc.x + 1, texel_in_element.loc.y + 2, 1, 1);
    let at = on_framebuffer(texel_on_output);
    for img in &actual {
        assert_eq!(
            rgb(img, at.loc.x, at.loc.y),
            texel(0, 0)[..3],
            "texel (0, 0) at {at:?}"
        );
    }
    drop((output, vk, target));
    env.finish();
}

/// The texture element at (1, 2) and the square at `square_at`.
fn elements<T: Texture + Clone + 'static>(
    textures: &[TextureBuffer<T>; 2],
    square_at: Rectangle<i32, Physical>,
) -> [TextureRenderElement<T>; 2] {
    let at = |loc: smithay::utils::Point<i32, Physical>| (f64::from(loc.x), f64::from(loc.y));
    [
        TextureRenderElement::from_texture_buffer(
            at((1, 2).into()),
            &textures[0],
            None,
            None,
            None,
            Kind::Unspecified,
        ),
        TextureRenderElement::from_texture_buffer(
            at(square_at.loc),
            &textures[1],
            None,
            None,
            None,
            Kind::Unspecified,
        ),
    ]
}

/// An XRGB8888 reference image of `pixels` (tightly packed rows).
fn image(w: u32, h: u32, pixels: &[u8]) -> Image8 {
    Image8 {
        width: w,
        height: h,
        stride: w * 4,
        format: koke_gpu::Fourcc::XRGB8888,
        bytes: pixels.to_vec(),
    }
}

/// LINEAR, 4_TILED, 4_TILED_DG2_RC_CCS and 4_TILED_DG2_RC_CCS_CC (a main plane and a clear
/// color plane): the layouts that the read-back and the churn go through, where the device
/// supports them.
const DG2_MODIFIERS: [DrmModifier; 4] = [
    DrmModifier::Linear,
    I915_4_TILED,
    I915_4_TILED_DG2_RC_CCS,
    I915_4_TILED_DG2_RC_CCS_CC,
];

/// The blue, green and red bytes of each pixel of XRGB8888 `pixels` (tightly packed rows),
/// without the undefined X byte.
fn bgr(pixels: &[u8]) -> Vec<[u8; 3]> {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[b, g, r, _]| [*b, *g, *r])
        .collect()
}

/// The blue, green and red bytes of a `w`x`h` image of `background` with `rect` filled with
/// `inside` (colors as red, green and blue 8-bit codes).
fn rect_on_background(
    (w, h): (u32, u32),
    rect: PxRect,
    inside: [u8; 3],
    background: [u8; 3],
) -> Vec<[u8; 3]> {
    let (xs, ys) = (
        rect.x..rect.x + rect.width as i32,
        rect.y..rect.y + rect.height as i32,
    );
    (0..h as i32)
        .flat_map(|y| (0..w as i32).map(move |x| (x, y)))
        .map(|(x, y)| {
            let [r, g, b] = if xs.contains(&x) && ys.contains(&y) {
                inside
            } else {
                background
            };
            [b, g, r]
        })
        .collect()
}

/// The adapter's read-back by an independent device shows what another device wrote into
/// a dmabuf, LINEAR (also as the CPU reads it through GBM), tiled or compressed (RC_CCS_CC
/// with its clear color plane).
#[test]
fn read_back_shows_what_another_device_wrote() {
    let env = GpuTestEnv::new("read_back_shows_what_another_device_wrote");
    let second = env.second_device();
    let (w, h) = (32, 16);
    let rect = PxRect {
        x: 8,
        y: 4,
        width: 16,
        height: 8,
    };
    let [r, g, b, _] = SecondDevice::RECT_COLOR.map(|c| (c * 255.0).round() as u8);
    let expected = rect_on_background((w as u32, h as u32), rect, [r, g, b], [255, 0, 0]);
    let renderable = env
        .device()
        .formats()
        .render_modifiers(koke_gpu::Fourcc::XRGB8888);
    let modifiers: Vec<DrmModifier> = if renderable
        .iter()
        .any(|i| i.modifier == modifier_to_gpu(DrmModifier::Linear))
    {
        DG2_MODIFIERS
            .into_iter()
            .filter(|&m| renderable.iter().any(|i| i.modifier == modifier_to_gpu(m)))
            .collect()
    } else {
        renderable
            .iter()
            .map(|i| modifier_from_gpu(i.modifier))
            .collect()
    };
    assert!(!modifiers.is_empty(), "{modifiers:?}");

    for modifier in modifiers {
        let bo = buffer_with(&env, w as u32, h as u32, DrmFourcc::Xrgb8888, modifier);
        let planes = bo.planes();
        // The write fence is attached to the dmabuf; the read-back waits for it.
        drop(second.produce_fast_cleared(&bo.desc(&planes), [1.0, 0.0, 0.0, 1.0], rect));
        let d = dmabuf(&bo, w, h, DrmFourcc::Xrgb8888, modifier);

        let pixels = read_back(&second, &d);

        assert_eq!(bgr(&pixels), expected, "{modifier:?}");
        if modifier == DrmModifier::Linear {
            assert_eq!(bgr(&bo.cpu_read()), expected, "the CPU's view");
        }
    }
    drop(second);
    env.finish();
}

/// The read-back shows what the adapter itself drew into a target of each modifier it
/// renders to, as the nested output's GPU tests read its swapchain buffers.
#[test]
fn read_back_shows_what_the_adapter_drew() {
    let env = GpuTestEnv::new("read_back_shows_what_the_adapter_drew");
    let second = env.second_device();
    let render = koke_render::Renderer::new(env.device()).expect("koke-render on the test device");
    let mut vk = VkRenderer::new(render, ModifierPolicy::CcsCc);
    let (w, h) = (32, 16);
    let mut output = scene_of(&mut vk, w, h);
    let rect = PxRect {
        x: 4,
        y: 2,
        width: 12,
        height: 10,
    };
    let (inside, background) = ([204, 51, 102], [128, 64, 192]);
    let color = |[r, g, b]: [u8; 3]| {
        Color32F::new(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            1.0,
        )
    };
    let expected = rect_on_background((w as u32, h as u32), rect, inside, background);
    let render_mods = vk.render_formats();
    let modifiers: Vec<DrmModifier> = if render_mods.contains(&Format {
        code: DrmFourcc::Xrgb8888,
        modifier: DrmModifier::Linear,
    }) {
        DG2_MODIFIERS
            .into_iter()
            .filter(|&modifier| {
                render_mods.contains(&Format {
                    code: DrmFourcc::Xrgb8888,
                    modifier,
                })
            })
            .collect()
    } else {
        render_mods
            .iter()
            .filter(|f| f.code == DrmFourcc::Xrgb8888)
            .map(|f| f.modifier)
            .collect()
    };
    assert!(!modifiers.is_empty(), "{modifiers:?}");

    for modifier in modifiers {
        let bo = buffer_with(&env, w as u32, h as u32, DrmFourcc::Xrgb8888, modifier);
        let mut target = dmabuf(&bo, w, h, DrmFourcc::Xrgb8888, modifier);
        {
            let mut view = vk.view(&mut output);
            let mut fb = view.bind(&mut target).expect("bind the target");
            let mut frame = view
                .render(&mut fb, (w, h).into(), Transform::Normal)
                .expect("a frame");
            frame
                .clear(color(background), &[phys(0, 0, w, h)])
                .expect("clear");
            let at = phys(rect.x, rect.y, rect.width as i32, rect.height as i32);
            frame.clear(color(inside), &[at]).expect("clear a rect");
            wait(&frame.finish().expect("the frame"));
        }

        let pixels = read_back(&second, &target);

        assert_eq!(bgr(&pixels), expected, "{modifier:?}");
    }
    drop((output, vk, second));
    env.finish();
}

/// The size of the churn's scene, target and client buffers (the test client's buffer size).
const CHURN_SIZE: (i32, i32) = (64, 48);

/// T-5: cycles that import, bind, draw with and drop every kind of adapter resource return
/// the device's census (the three caches and koke-gpu's images) and this process's
/// sync_file, dmabuf and memfd fds to their baseline, and the compositor's census too. Each
/// cycle has a client whose surface commits an shm buffer (its persistent texture, updated
/// with damage) and then a dmabuf (which forgets that texture), a memory texture, a directly
/// imported dmabuf and a render target of the next modifier the device renders to. Half of
/// the cycles drop and sweep everything while the frame that uses it may still run, so the
/// device retires it later (when it is maintained).
#[test]
fn churn_imports_binds_and_drops_back_to_baseline() {
    const CYCLES: usize = 24;
    let mut env = GpuTestEnv::new("churn_imports_binds_and_drops_back_to_baseline");
    let render = koke_render::Renderer::new(env.device()).expect("koke-render on the test device");
    let mut vk = VkRenderer::new(render, ModifierPolicy::CcsCc);
    let mut output = scene_of(&mut vk, CHURN_SIZE.0, CHURN_SIZE.1);
    let mut fixture = Fixture::new().expect("the headless compositor");
    let render_mods = vk.render_formats();
    let modifiers: Vec<DrmModifier> = if render_mods.contains(&Format {
        code: DrmFourcc::Xrgb8888,
        modifier: DrmModifier::Linear,
    }) {
        DG2_MODIFIERS
            .into_iter()
            .filter(|&modifier| {
                render_mods.contains(&Format {
                    code: DrmFourcc::Xrgb8888,
                    modifier,
                })
            })
            .collect()
    } else {
        render_mods
            .iter()
            .filter(|f| f.code == DrmFourcc::Xrgb8888)
            .map(|f| f.modifier)
            .collect()
    };
    assert!(!modifiers.is_empty(), "{modifiers:?}");

    for drop_in_flight in [false, true] {
        let target = modifiers[0];
        churn_cycle(
            &env,
            &mut vk,
            &mut output,
            &mut fixture,
            target,
            drop_in_flight,
        );
    }
    let baseline = env.baseline();
    let compositor = fixture.census();
    for i in 0..CYCLES {
        // Every modifier in both kinds of cycles.
        let (target, drop_in_flight) =
            (modifiers[i % modifiers.len()], i / modifiers.len() % 2 == 1);
        churn_cycle(
            &env,
            &mut vk,
            &mut output,
            &mut fixture,
            target,
            drop_in_flight,
        );
    }

    env.assert_back_to(&baseline);
    assert_eq!(cache_counts(&env), [0, 0, 0]);
    let now = fixture.census();
    assert!(
        now == compositor,
        "the compositor's census: {}",
        compositor.diff(&now)
    );
    drop((fixture, output, vk));
    env.finish();
}

/// One cycle of [`churn_imports_binds_and_drops_back_to_baseline`], with a render target of
/// `target_modifier`. Everything it makes is gone once it returns, except the GPU objects
/// that wait for retirement until the device is maintained. With `drop_in_flight`, the
/// cycle drops its textures and target and sweeps the caches before its frame completes.
fn churn_cycle(
    env: &GpuTestEnv,
    vk: &mut VkRenderer,
    output: &mut OutputScene,
    fixture: &mut Fixture,
    target_modifier: DrmModifier,
    drop_in_flight: bool,
) {
    let (w, h) = CHURN_SIZE;
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a toplevel with an shm buffer");
    let surface = toplevel_surface(fixture);
    let shm_buffer = committed_buffer(&surface);
    let pixels: Vec<u8> = (0..4 * 4 * 4).map(|i| i as u8).collect();
    let (shm, memory) = with_states(&surface, |states| {
        let mut view = vk.view(output);
        let shm = view
            .import_shm_buffer(&shm_buffer, Some(states), &[])
            .expect("the shm import");
        view.import_shm_buffer(
            &shm_buffer,
            Some(states),
            &[Rectangle::new((2, 3).into(), (4, 5).into())],
        )
        .expect("a damaged shm import");
        let memory = view
            .import_memory(&pixels, DrmFourcc::Argb8888, (4, 4).into(), false)
            .expect("a memory texture");
        view.update_memory(&memory, &pixels, Rectangle::from_size((2, 2).into()))
            .expect("a memory update");
        (shm, memory)
    });
    assert_eq!(cache_counts(env), [0, 0, 1], "the surface's shm texture");

    let client_bo = buffer(env, w as u32, h as u32, DrmFourcc::Xrgb8888);
    let plane = client_bo
        .fd()
        .try_clone_to_owned()
        .expect("dup the dmabuf fd");
    let created = client
        .create_dmabuf(plane, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    client
        .attach_buffer(toplevel, created)
        .expect("the dmabuf commit");
    fixture.roundtrip(&mut client).expect("the commit arrives");
    let dma_buffer = committed_buffer(&surface);
    let surface_dmabuf = with_states(&surface, |states| {
        vk.view(output)
            .import_dma_buffer(&dma_buffer, Some(states), &[])
            .expect("the surface's dmabuf import")
    });
    assert_eq!(cache_counts(env), [1, 0, 0], "the shm texture is forgotten");

    let direct_bo = buffer(env, 16, 16, DrmFourcc::Argb8888);
    let direct = linear_dmabuf(&direct_bo, 16, 16, DrmFourcc::Argb8888);
    let target_bo = buffer_with(
        env,
        w as u32,
        h as u32,
        DrmFourcc::Xrgb8888,
        target_modifier,
    );
    let mut target = dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888, target_modifier);
    let (direct_texture, drawn) = {
        let mut view = vk.view(output);
        let direct_texture = view
            .import_dmabuf(&direct, None)
            .expect("the direct dmabuf import");
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = view
            .render(&mut fb, (w, h).into(), Transform::Normal)
            .expect("a frame");
        frame
            .clear(Color32F::BLACK, &[phys(0, 0, w, h)])
            .expect("clear");
        for (i, texture) in [&shm, &memory, &surface_dmabuf, &direct_texture]
            .into_iter()
            .enumerate()
        {
            let at = phys(16 * i as i32, 0, 16, 16);
            frame
                .render_texture_from_to(
                    texture,
                    Rectangle::from_size(texture.size().to_f64()),
                    at,
                    &[at],
                    &[],
                    Transform::Normal,
                    1.0,
                )
                .expect("draw a texture");
        }
        (direct_texture, frame.finish().expect("the frame"))
    };
    if !drop_in_flight {
        wait(&drawn);
    }
    assert_eq!(
        cache_counts(env),
        [2, 1, 0],
        "two dmabuf textures and a target"
    );

    drop((shm, memory, surface_dmabuf, direct_texture, direct, target));
    drop((shm_buffer, dma_buffer, surface));
    client
        .destroy_toplevel(toplevel)
        .expect("destroy the toplevel");
    fixture
        .roundtrip(&mut client)
        .expect("the surface is destroyed");
    drop(client);
    fixture.settle(&mut []).expect("the client is gone");
    vk.sweep_caches();
    wait(&drawn);
    assert_eq!(cache_counts(env), [0, 0, 0], "every buffer is gone");
    drop((client_bo, direct_bo, target_bo));
}

/// The buffer `surface` has committed (Smithay's renderer surface state).
fn committed_buffer(
    surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
) -> smithay::backend::renderer::utils::Buffer {
    smithay::backend::renderer::utils::with_renderer_surface_state(surface, |s| s.buffer().cloned())
        .flatten()
        .expect("the committed buffer")
}
