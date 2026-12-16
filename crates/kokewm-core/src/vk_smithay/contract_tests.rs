// SPDX-License-Identifier: GPL-3.0-or-later
//! Compile contracts of the adapter against Smithay (functions that are type-checked and
//! never called), including `generic_seam_typechecks` from `target/scratch-seam`
//! (docs/research/evidence/seam/), extended in M1b with the output elements.
//!
//! Each test only coerces the checked functions to function pointers: the test passes when
//! the crate compiles. The exceptions are run without a GPU: the facts a texture handle
//! tells without its table, and Smithay's pruning of a retired renderer context (patch 8).

use std::fs::File;

use koke_geom::OutputFrame;
use koke_render::{FrameRecorder, RenderTarget};
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufAllocator};
use smithay::backend::allocator::gbm::GbmAllocator;
use smithay::backend::allocator::{Allocator, Fourcc};
use smithay::backend::drm::compositor::{FrameFlags, PrimaryPlaneElement};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind, RenderElement};
use smithay::backend::renderer::sync::Fence;
use smithay::backend::renderer::utils::{
    Buffer, CommitCounter, import_surface_tree, with_renderer_surface_state,
};
use smithay::backend::renderer::{Color32F, ImportAll, ImportMem, Renderer, Texture};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer as BufferCoords, Rectangle};

use super::coverage::SceneFrame;
use super::fence::VkFence;
use super::frame::VkBackdrop;
use super::renderer::VkRenderer;
use super::scene::OutputScene;
use super::texture::VkFramebuffer;
use super::texture_table::{TEXTURES, TextureTable};
use super::view::OutputRenderer;
use crate::backend::nested::host::WaylandHostWindow;
use crate::backend::nested::window::CommitPlan;
use crate::backend::nested::{HostCommit, HostSurface};
use crate::elements::backdrop::BackdropElement;
use crate::elements::effect::{BackdropEffect, EffectRenderer};
use crate::elements::image::ImageElement;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneSnapshot, surface_elements};
use crate::output::drm::{DrmPresenter, GbmDrmCompositor};
use crate::output::nested::NestedPresenter;
use crate::output::nested::chain::{ChainError, HostBufferChain};
use crate::output::render_state::{FrameError, FrameOutcome};
use crate::output::{
    FrameId, OutputPresenter, OutputRenderState, OutputSceneOps, OutputViewSource, PlaneOutcome,
    PresentError, PresentOutcome, PresentRenderer, PresentedFrame,
};
use crate::testkit::fake_host::FakeHostSurface;
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::fixture::Fixture;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};

type Elements<'a> = [OutputElement<OutputRenderer<'a>>];

fn present_renderer<R: PresentRenderer + ImportAll>() {}

/// What the output elements need of a view besides presenting: framebuffer effects and
/// memory imports (M1b).
fn effect_and_memory_renderer<R: EffectRenderer + ImportMem>() {}

fn thread_safe_fence<F: Fence + Send + Sync + 'static>() {}

/// The adapter's backdrops are logical handles: keys of the output's `Backdrops` (M1b G3).
fn backdrops_are_keys<R: EffectRenderer<Backdrop = VkBackdrop>>() {}

fn view_source<S, V: OutputViewSource<S>>() {}

#[test]
fn output_renderer_satisfies_present_renderer_and_import_all() {
    present_renderer::<OutputRenderer<'static>>();
}

#[test]
fn output_renderer_is_an_effect_renderer_that_imports_memory() {
    effect_and_memory_renderer::<OutputRenderer<'static>>();
}

#[test]
fn output_renderer_backdrops_are_vk_backdrops() {
    backdrops_are_keys::<OutputRenderer<'static>>();
}

#[test]
fn vk_fence_is_fence_send_sync() {
    thread_safe_fence::<VkFence>();
}

#[test]
fn recording_view_satisfies_output_view_source() {
    view_source::<FakeOutputScene, RecordingRenderer>();
    view_source::<OutputScene, VkRenderer>();
    present_renderer::<<RecordingRenderer as OutputViewSource<FakeOutputScene>>::View<'static>>();
}

/// The surface elements of the view render through Smithay's damage tracker (the nested
/// presenter).
fn render_with_damage_tracker<'a>(
    tracker: &mut OutputDamageTracker,
    r: &mut OutputRenderer<'a>,
    fb: &mut VkFramebuffer<'_>,
    elements: &Elements<'a>,
) -> bool {
    tracker
        .render_output(r, fb, 0, elements, Color32F::BLACK)
        .is_ok_and(|result| result.damage.is_some())
}

/// The surface elements of the view render through Smithay's DRM compositor (the TTY
/// presenter).
fn render_with_drm_compositor<'a>(
    compositor: &mut GbmDrmCompositor,
    r: &mut OutputRenderer<'a>,
    elements: &Elements<'a>,
) -> bool {
    compositor
        .render_frame(r, elements, Color32F::BLACK, FrameFlags::empty())
        .is_ok_and(|frame| frame.is_empty)
}

/// One frame holds the GPU recorder (over the scene buffer) and the scene's side of the
/// frame (over the scene history) at once, both for as long as the frame (C4).
fn frame_parts<'f>(
    r: &'f mut koke_render::Renderer,
    scene: &'f mut OutputScene,
    target: &'f RenderTarget,
) -> (FrameRecorder<'f>, SceneFrame<'f>) {
    let (buffer, backdrops, history) = scene.parts_mut();
    let size = buffer.size();
    (
        r.frame(buffer, backdrops, target),
        SceneFrame::begin(history, size),
    )
}

#[test]
fn frame_holds_recorder_and_scene_history_together() {
    let _ = frame_parts;
}

#[test]
fn elements_fit_damage_tracker_and_drm_compositor() {
    let _ = render_with_damage_tracker;
    let _ = render_with_drm_compositor;
}

/// M1b G3b: the elements the overlays and the cursor become (with the windows'), made with
/// the view, render through both presenters' Smithay paths.
fn scene_elements_render_with_both<'a>(
    r: &mut OutputRenderer<'a>,
    snapshot: &SceneSnapshot,
    frame: &OutputFrame,
    cache: &mut OverlayCache,
    tracker: &mut OutputDamageTracker,
    fb: &mut VkFramebuffer<'_>,
    compositor: &mut GbmDrmCompositor,
) -> bool {
    let Ok(placed) = output_elements(r, snapshot, frame, cache) else {
        return false;
    };
    render_with_damage_tracker(tracker, r, fb, &placed.elements)
        && render_with_drm_compositor(compositor, r, &placed.elements)
}

#[test]
fn overlay_elements_fit_damage_tracker_and_drm_compositor() {
    let _ = scene_elements_render_with_both;
}

/// Seam body 1: `OutputRenderState::present` — the view borrows the scene, the element
/// list (the cursor, the overlays, then the windows) is built once and handed to the
/// presenter, and the client buffers are collected.
fn present_body<S, P, V>(
    scene: &mut S,
    presenter: &mut P,
    src: &mut V,
    snapshot: &SceneSnapshot,
    frame: &OutputFrame,
    commit: P::Commit,
) -> Result<(PresentOutcome, Vec<Buffer>), PresentError>
where
    S: OutputSceneOps,
    P: OutputPresenter,
    V: OutputViewSource<S>,
{
    let mut view = src.view(scene);
    let mut cache = OverlayCache::new();
    let elements = output_elements(&mut view, snapshot, frame, &mut cache)
        .map_err(|e| PresentError::Render(Box::new(e)))?
        .elements;
    let outcome = presenter.present(&mut view, &elements, commit)?;
    Ok((
        outcome,
        elements
            .iter()
            .flat_map(OutputElement::client_buffers)
            .cloned()
            .collect(),
    ))
}

/// Seam body 4 (M1b G3b): every kind of output element, each made with the view as the
/// overlays make it (an image imported from memory, a backdrop, a solid rectangle), in
/// front of the windows, and presented. Images are `ImageElement`s: Smithay's
/// `MemoryRenderBuffer` needs a `Send` texture, which the adapter's is not.
fn overlay_present_body<S, P, V>(
    scene: &mut S,
    presenter: &mut P,
    src: &mut V,
    snapshot: &SceneSnapshot,
    frame: &OutputFrame,
    commit: P::Commit,
) -> Result<PresentOutcome, PresentError>
where
    S: OutputSceneOps,
    P: OutputPresenter,
    V: OutputViewSource<S>,
{
    let mut view = src.view(scene);
    let area = Rectangle::from_size((8, 8).into());
    let texture = view
        .import_memory(&[0; 4], Fourcc::Argb8888, (1, 1).into(), false)
        .map_err(|e| PresentError::Render(Box::new(e)))?;
    let mut elements: Vec<OutputElement<V::View<'_>>> = vec![
        ImageElement::new(Id::new(), CommitCounter::default(), texture, (0, 0).into()).into(),
        BackdropElement::new(
            Id::new(),
            area,
            CommitCounter::default(),
            BackdropEffect::Invert,
        )
        .into(),
        SolidColorRenderElement::new(
            Id::new(),
            area,
            CommitCounter::default(),
            Color32F::BLACK,
            Kind::Unspecified,
        )
        .into(),
    ];
    elements.extend(
        surface_elements(
            &mut view,
            snapshot,
            frame,
            &crate::elements::color::SceneColor::default(),
        )
        .elements,
    );
    presenter.present(&mut view, &elements, commit)
}

/// Seam body 2: the DRM presenter — `DrmCompositor::render_frame` with its error boxed, and
/// the completion point taken from the swapchain element's sync point.
fn drm_present_body<R, E>(
    compositor: &mut GbmDrmCompositor,
    r: &mut R,
    elements: &[E],
) -> Result<PresentOutcome, PresentError>
where
    R: PresentRenderer,
    R::TextureId: Clone + 'static,
    R::Error: Send + Sync + 'static,
    E: RenderElement<R>,
{
    let frame = compositor
        .render_frame(r, elements, Color32F::BLACK, FrameFlags::empty())
        .map_err(|e| PresentError::Render(Box::new(e)))?;
    if frame.is_empty {
        return Ok(PresentOutcome::Skipped);
    }
    let point = match &frame.primary_element {
        PrimaryPlaneElement::Swapchain(element) if !frame.needs_sync() => {
            R::completion_point(&element.sync)
        }
        _ => None,
    };
    drop(frame);
    let point = point.ok_or(PresentError::NonExportableRenderFence)?;
    compositor
        .queue_frame(())
        .map_err(|e| PresentError::Kms(Box::new(e)))?;
    Ok(PresentOutcome::Queued(
        PresentedFrame {
            id: FrameId(1),
            gpu_work: Some(point),
        },
        PlaneOutcome::default(),
    ))
}

/// Seam body 3: the nested presenter — from `bind` of a leased host buffer to
/// `OutputDamageTracker::render_output` and the host commit.
fn nested_present_body<H, A, R, E>(
    host: &mut H,
    chain: &mut HostBufferChain<A>,
    tracker: &mut OutputDamageTracker,
    r: &mut R,
    elements: &[E],
    plan: CommitPlan,
) -> Result<PresentOutcome, PresentError>
where
    H: HostSurface,
    A: Allocator<Buffer = Dmabuf>,
    A::Error: Send + Sync + 'static,
    R: PresentRenderer,
    R::TextureId: Clone + 'static,
    R::Error: Send + Sync + 'static,
    E: RenderElement<R>,
{
    let lease = match chain.acquire(host) {
        Ok(Some(lease)) => lease,
        Ok(None) => return Err(PresentError::SwapchainExhausted),
        Err(ChainError::Allocate(e)) => return Err(PresentError::Allocate(e)),
        Err(ChainError::Host(e)) => return Err(PresentError::Host(e)),
    };
    let mut target = lease.dmabuf().clone();
    let mut fb = r
        .bind(&mut target)
        .map_err(|e| PresentError::Render(Box::new(e)))?;
    let result = tracker
        .render_output(r, &mut fb, lease.age(), elements, Color32F::BLACK)
        .map_err(|e| PresentError::Render(Box::new(e)))?;
    let Some(damage) = result.damage else {
        return Ok(PresentOutcome::Skipped);
    };
    let damage: Vec<Rectangle<i32, BufferCoords>> = damage
        .iter()
        .map(|d| Rectangle::new((d.loc.x, d.loc.y).into(), (d.size.w, d.size.h).into()))
        .collect();
    let point = R::completion_point(&result.sync).ok_or(PresentError::NonExportableRenderFence)?;
    host.commit_buffer(
        lease.id(),
        &HostCommit {
            damage: &damage,
            plan,
        },
    )?;
    chain.submitted(lease);
    Ok(PresentOutcome::Queued(
        PresentedFrame {
            id: FrameId(1),
            gpu_work: Some(point),
        },
        PlaneOutcome::default(),
    ))
}

type TestNested = NestedPresenter<FakeHostSurface, MemfdAllocator>;
type ProductNested = NestedPresenter<WaylandHostWindow, DmabufAllocator<GbmAllocator<File>>>;

/// The mirrored bodies instantiated with both views: the adapter's `OutputRenderer<'a>`
/// (through `VkRenderer: OutputViewSource<OutputScene>`) and the recording view (through
/// `RecordingRenderer: OutputViewSource<FakeOutputScene>`), with the test and production
/// nested presenters and the DRM presenter; also the real `OutputRenderState::present`.
#[test]
fn generic_seam_typechecks() {
    type Present<S, P, V> = fn(
        &mut S,
        &mut P,
        &mut V,
        &SceneSnapshot,
        &OutputFrame,
        <P as OutputPresenter>::Commit,
    ) -> Result<(PresentOutcome, Vec<Buffer>), PresentError>;
    let _: Present<OutputScene, TestNested, VkRenderer> = present_body;
    let _: Present<OutputScene, ProductNested, VkRenderer> = present_body;
    let _: Present<OutputScene, DrmPresenter, VkRenderer> = present_body;
    let _: Present<FakeOutputScene, TestNested, RecordingRenderer> = present_body;
    let _: Present<FakeOutputScene, DrmPresenter, RecordingRenderer> = present_body;

    type Overlays<S, P, V> = fn(
        &mut S,
        &mut P,
        &mut V,
        &SceneSnapshot,
        &OutputFrame,
        <P as OutputPresenter>::Commit,
    ) -> Result<PresentOutcome, PresentError>;
    let _: Overlays<OutputScene, TestNested, VkRenderer> = overlay_present_body;
    let _: Overlays<OutputScene, ProductNested, VkRenderer> = overlay_present_body;
    let _: Overlays<OutputScene, DrmPresenter, VkRenderer> = overlay_present_body;
    let _: Overlays<FakeOutputScene, TestNested, RecordingRenderer> = overlay_present_body;
    let _: Overlays<FakeOutputScene, DrmPresenter, RecordingRenderer> = overlay_present_body;

    type DrmBody<'a, R> = fn(
        &mut GbmDrmCompositor,
        &mut R,
        &[OutputElement<R>],
    ) -> Result<PresentOutcome, PresentError>;
    let _: DrmBody<'_, OutputRenderer<'_>> = drm_present_body;
    let _: DrmBody<'_, <RecordingRenderer as OutputViewSource<FakeOutputScene>>::View<'_>> =
        drm_present_body;

    type NestedBody<H, A, R> = fn(
        &mut H,
        &mut HostBufferChain<A>,
        &mut OutputDamageTracker,
        &mut R,
        &[OutputElement<R>],
        CommitPlan,
    ) -> Result<PresentOutcome, PresentError>;
    let _: NestedBody<FakeHostSurface, MemfdAllocator, OutputRenderer<'_>> = nested_present_body;
    let _: NestedBody<WaylandHostWindow, DmabufAllocator<GbmAllocator<File>>, OutputRenderer<'_>> =
        nested_present_body;
    let _: NestedBody<
        FakeHostSurface,
        MemfdAllocator,
        <RecordingRenderer as OutputViewSource<FakeOutputScene>>::View<'_>,
    > = nested_present_body;

    type RealPresent<S, P, V> = fn(
        &mut OutputRenderState<S, P>,
        &mut V,
        &SceneSnapshot,
        <P as OutputPresenter>::Commit,
    ) -> Result<FrameOutcome, FrameError>;
    let _: RealPresent<OutputScene, TestNested, VkRenderer> = OutputRenderState::present;
    let _: RealPresent<OutputScene, ProductNested, VkRenderer> = OutputRenderState::present;
    let _: RealPresent<OutputScene, DrmPresenter, VkRenderer> = OutputRenderState::present;
    let _: RealPresent<FakeOutputScene, TestNested, RecordingRenderer> = OutputRenderState::present;
    let _: RealPresent<FakeOutputScene, DrmPresenter, RecordingRenderer> =
        OutputRenderState::present;
}

/// A8: a texture handle tells its size, format and row order without its table, as
/// Smithay's maps and the element caches ask it after the renderer that issued it is gone.
#[test]
fn a_texture_handle_tells_its_size_and_format_without_its_table() {
    let census = koke_resource::census::Census::default();
    let mut table = TextureTable::new(koke_gpu::DeviceEpoch::FIRST);
    let handle = table.insert(
        (),
        (3, 2).into(),
        Fourcc::Xrgb8888,
        true,
        census.track(TEXTURES),
    );
    drop(table);

    assert_eq!(
        (handle.width(), handle.height(), handle.format()),
        (3, 2, Some(Fourcc::Xrgb8888))
    );
    let info = handle.info();
    assert_eq!(info.size, (3, 2).into());
    assert!(info.y_invert && info.opaque, "{info:?}");
    assert_eq!(
        census.snapshot().count(TEXTURES),
        0,
        "the table's entry is gone"
    );
}

/// The surfaces of the fixture's toplevels.
fn toplevel_surfaces(fixture: &Fixture) -> Vec<WlSurface> {
    fixture
        .state()
        .windows()
        .iter()
        .map(|(_, record)| {
            record
                .window()
                .toplevel()
                .expect("a Wayland toplevel")
                .wl_surface()
                .clone()
        })
        .collect()
}

/// The renderer contexts `surface` keeps a texture or a commit mark for (Smithay patch 8).
fn context_count(surface: &WlSurface) -> usize {
    with_renderer_surface_state(surface, |s| s.renderer_context_count())
        .expect("the surface's renderer state")
}

/// A10 (Smithay patch 8, the rebuild plan's R4): a surface drawn by a renderer whose
/// predecessor's context was retired drops that context's texture and commit mark at the
/// import, so it keeps the entries of one context however many renderers drew it.
#[test]
fn a_retired_context_is_pruned_at_the_next_import() {
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a toplevel with an shm buffer");
    let surface = toplevel_surfaces(&fixture).remove(0);
    let mut earlier = RecordingRenderer::default();
    import_surface_tree(&mut earlier, &surface).expect("the earlier import");
    assert_eq!(context_count(&surface), 1);

    for _ in 0..3 {
        earlier.context_id().retire();
        let mut next = RecordingRenderer::default();
        import_surface_tree(&mut next, &surface).expect("the next import");

        assert_eq!(context_count(&surface), 1, "the retired context is pruned");
        let textures = with_renderer_surface_state(&surface, |s| {
            (
                s.texture::<RecordingTexture>(earlier.context_id())
                    .is_some(),
                s.texture::<RecordingTexture>(next.context_id()).is_some(),
            )
        });
        assert_eq!(textures, Some((false, true)));
        earlier = next;
    }
}

/// A10: a surface that no renderer draws again keeps what it had, retired or not: it gains
/// no entry, and the pruning waits for its next import.
#[test]
fn a_surface_not_drawn_again_keeps_its_count() {
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    for _ in 0..2 {
        fixture
            .map_toplevel(&mut client)
            .expect("a toplevel with an shm buffer");
    }
    let [drawn, hidden]: [WlSurface; 2] = toplevel_surfaces(&fixture)
        .try_into()
        .expect("two toplevels");
    let mut renderer = RecordingRenderer::default();
    for surface in [&drawn, &hidden] {
        import_surface_tree(&mut renderer, surface).expect("the first import");
    }

    for _ in 0..3 {
        renderer.context_id().retire();
        renderer = RecordingRenderer::default();
        import_surface_tree(&mut renderer, &drawn).expect("the drawn surface's import");

        assert_eq!(
            (context_count(&drawn), context_count(&hidden)),
            (1, 1),
            "the drawn surface keeps the current context only, the hidden one what it had"
        );
    }
}
