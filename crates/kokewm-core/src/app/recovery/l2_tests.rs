// SPDX-License-Identifier: GPL-3.0-or-later
//! The recovery at L2 (no GPU): two outputs' render states on fake KMS chains, the
//! completion watch on a fake device, a recording renderer per device generation, and
//! Fixture clients (a toplevel and a layer surface that never commits again). The backend
//! here does each step of the rebuild as the TTY's does, over these components.

use std::collections::HashSet;
use std::time::Duration;

use calloop::{EventLoop, LoopHandle};
use koke_geom::OutputFrame;
use koke_gpu::{DeviceEpoch, GpuError};
use koke_resource::census::CensusSnapshot;
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::damage::Error as DamageError;
use smithay::backend::renderer::{Bind, Renderer as _};
use smithay::output::{Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Rectangle;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::{
    Installed, LostCause, LostGpu, QuiesceOutcome, RebuildHost, Recovery, RecoveryError,
    RecoveryPolicy, RecoveryStep, RenderDeviceFactory, replace_scenes,
};
use crate::app::census_keys::CLIENT_BUFFERS_IN_FLIGHT;
use crate::app::completion::{CompletionWatch, GpuTimeline};
use crate::app::ui::text_cache::testing::FakeGeneration;
use crate::elements::scene::ScanoutTarget;
use crate::input::OutputId;
use crate::output::drm::{DrmPresenter, Queued};
use crate::output::render_state::{FrameOutcome, OutputRenderState};
use crate::output::{FrameId, PlaneFlags, PresentError, PresentedFrame};
use crate::testkit::client::{ClientToplevel, DmabufCreate, LayerSpec, TestClient};
use crate::testkit::fake_gpu::FakeGpu;
use crate::testkit::fake_scanout::{FakePlanes, FakeScanout};
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{RecordedOp, RecordingError, RecordingRenderer};
use crate::testkit::tty_journal::{DeviceState, TtyJournal};

mod color;
mod ui;

/// Two small outputs side by side at scale 1.
const OUTPUTS: [OutputSpec; 2] = [
    OutputSpec {
        mode: (320, 200),
        scale: 120,
    },
    OutputSpec {
        mode: (320, 200),
        scale: 120,
    },
];
/// The layer surface's height: a top panel on the second output.
const PANEL: u32 = 30;
/// The time between two losses: two of them fit the production guard's 60 s window.
const LOSS_SPACING: Duration = Duration::from_secs(30);

type State = OutputRenderState<FakeOutputScene, DrmPresenter<FakeScanout<MemfdAllocator>>>;

/// The loop data: the completion watch, and the losses its callbacks report.
struct LoopData {
    watch: CompletionWatch<FakeGpu>,
    lost: Vec<GpuError>,
}

/// One output of the backend: the fixture's output it shows, its render state, and the
/// planes its frames may use (none at first).
struct TestOutput {
    id: OutputId,
    frame: OutputFrame,
    state: State,
    flags: PlaneFlags,
}

/// A device generation: the renderer, the fake device it submits to, and the generation's
/// UI textures (`ui`: the decorations' store, as the renderer's `TextureTable` is).
struct Generation {
    renderer: RecordingRenderer,
    gpu: FakeGpu,
    ui: FakeGeneration,
}

/// What the formats of every generation are: what the scanout chains draw.
fn render_formats() -> FormatSet {
    FormatSet::from_iter([Format {
        code: Fourcc::Xrgb8888,
        modifier: Modifier::Linear,
    }])
}

/// The backend's part of the rebuild over the components.
struct Backend {
    outputs: Vec<TestOutput>,
    generation: Generation,
    epoch: DeviceEpoch,
    data: LoopData,
    handle: LoopHandle<'static, LoopData>,
    redraws: usize,
    /// The time of the latest loss; the rebuild takes none.
    now: MonoTime,
}

impl RebuildHost for Backend {
    type Renderer = Generation;
    type Remains = FakeGpu;

    fn quiesce(&mut self) -> Result<LostGpu<FakeGpu>, RecoveryError> {
        let gpu = &self.generation.gpu;
        gpu.lose();
        Ok(LostGpu {
            epoch: self.epoch,
            timeline_from: gpu.last_submitted(),
            outcome: QuiesceOutcome::Idle,
            submit_failed: false,
            remains: gpu.clone(),
        })
    }

    fn detach_old_timeline(&mut self) {
        self.data.watch.detach_old_timeline(&self.handle);
    }

    fn keeps_formats(&self, new: &Generation) -> bool {
        let formats = |renderer: &RecordingRenderer| -> HashSet<Format> {
            Bind::<Dmabuf>::supported_formats(renderer)
                .into_iter()
                .flatten()
                .collect()
        };
        formats(&new.renderer) == formats(&self.generation.renderer)
    }

    fn rebuild_outputs(&mut self, _new: &mut Generation) -> Result<(), RecoveryError> {
        replace_scenes(
            &mut self.outputs,
            |output| Ok(FakeOutputScene::new(output.frame.mode_size())),
            |output, scene| output.state.rebuild_device(scene),
        )
    }

    fn install(
        &mut self,
        new: Generation,
        lost: LostGpu<FakeGpu>,
    ) -> Result<Installed, RecoveryError> {
        drop(self.data.watch.replace_timeline(new.gpu.clone()));
        let old = std::mem::replace(&mut self.generation, new);
        old.renderer.context_id().retire();
        drop(old);
        self.epoch = lost.epoch.next();
        lost.remains
            .destroy()
            .map_err(|_| RecoveryError::OldDeviceRetained { devices: 2 })?;
        Ok(Installed { devices: 1 })
    }

    fn queued_frames(&self) -> Vec<(OutputId, FrameId)> {
        self.outputs
            .iter()
            .filter_map(|output| Some((output.id, output.state.last_frame()?)))
            .collect()
    }

    fn redraw_all(&mut self) {
        self.redraws += 1;
    }

    fn now(&self) -> MonoTime {
        self.now
    }
}

/// Opens each generation on a fake device whose timeline starts where the lost one ended,
/// rendering and sampling `formats`.
struct Factory {
    formats: FormatSet,
}

impl Default for Factory {
    fn default() -> Self {
        Self {
            formats: render_formats(),
        }
    }
}

impl RenderDeviceFactory for Factory {
    type Renderer = Generation;

    fn create(
        &mut self,
        _epoch: DeviceEpoch,
        timeline_from: GpuPoint,
    ) -> Result<Generation, RecoveryError> {
        let gpu = FakeGpu::starting_at(timeline_from);
        let mut renderer = RecordingRenderer::on_gpu(gpu.clone());
        renderer.set_supported_formats(self.formats.clone());
        Ok(Generation {
            renderer,
            gpu,
            ui: FakeGeneration::default(),
        })
    }
}

/// How the toplevel's buffer is shared.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Buffers {
    Shm,
    /// A memfd as the plane of a linear XR24 dmabuf.
    Dmabuf,
}

/// What one present of an output did.
#[derive(Debug)]
enum Presented {
    Queued(PresentedFrame),
    Skipped,
    /// The present failed, and the GPU was still fine.
    Failed,
}

/// The session at L2: the fixture with its client, the loop, the backend, and the
/// recovery.
struct Rig {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    event_loop: EventLoop<'static, LoopData>,
    backend: Backend,
    recovery: Recovery,
    factory: Factory,
}

impl Rig {
    /// The rig with a toplevel of `buffers` and a top panel on the second output that
    /// commits once.
    fn new(buffers: Buffers) -> Self {
        let mut fixture = Fixture::with_outputs(&OUTPUTS).expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = match buffers {
            Buffers::Shm => fixture
                .map_toplevel(&mut client)
                .expect("a mapped toplevel"),
            Buffers::Dmabuf => map_dmabuf_toplevel(&mut fixture, &mut client),
        };
        let panel = client
            .create_layer_surface(&LayerSpec::top_panel(Layer::Top, PANEL).on("fixture-2"))
            .expect("a layer surface");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.ack_layer_and_attach(panel).expect("a drawn panel");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        Self::on(fixture, client, toplevel, Factory::default())
    }

    /// The rig of `fixture`'s outputs, with `client` and its `toplevel` mapped, whose
    /// generations `factory` opens.
    fn on(
        fixture: Fixture,
        client: TestClient,
        toplevel: ClientToplevel,
        mut factory: Factory,
    ) -> Self {
        let event_loop = EventLoop::try_new().expect("an event loop");
        let generation = factory
            .create(DeviceEpoch::FIRST, GpuPoint::ZERO)
            .expect("the first generation");
        let outputs = fixture
            .output_ids()
            .into_iter()
            .map(|id| test_output(&fixture, id))
            .collect();
        let census = fixture.state().census().clone();
        let backend = Backend {
            outputs,
            data: LoopData {
                watch: CompletionWatch::new(generation.gpu.clone(), &census),
                lost: Vec::new(),
            },
            generation,
            epoch: DeviceEpoch::FIRST,
            handle: event_loop.handle(),
            redraws: 0,
            now: MonoTime::from_since_origin(Duration::ZERO),
        };
        Self {
            fixture,
            client,
            toplevel,
            event_loop,
            backend,
            recovery: Recovery::new(RecoveryPolicy::default()),
            factory,
        }
    }

    /// Presents a frame of output `i` after its pending flip (the vblank), and holds the
    /// frame's client buffers as the app does; a failed frame's too, until the point the
    /// GPU may still read them. A loss found by the hold is returned.
    fn present(&mut self, i: usize) -> Result<Presented, GpuError> {
        self.vblank(i);
        // A frame that may use overlays offers the toplevel's surface to the planes (the
        // overlay candidates are m5a-plan D5's).
        let offered = self.backend.outputs[i]
            .flags
            .overlay
            .then(|| toplevel_surface(&self.fixture));
        let output = &mut self.backend.outputs[i];
        let mut scene = self.fixture.state_mut().scene_for(output.id);
        scene.scanout = offered.map(ScanoutTarget::new);
        let renderer = &mut self.backend.generation.renderer;
        let data = &mut self.backend.data;
        let hold = |data: &mut LoopData, point, buffers| {
            data.watch.hold_until(
                point,
                buffers,
                &self.backend.handle,
                |data| &mut data.watch,
                |data, e| data.lost.push(e),
            )
        };
        match output.state.present(renderer, &scene, output.flags) {
            Ok(FrameOutcome::Queued {
                frame,
                client_buffers,
                ..
            }) => {
                if let Some(point) = frame.gpu_work {
                    hold(data, point, client_buffers)?;
                }
                Ok(Presented::Queued(frame))
            }
            Ok(FrameOutcome::Skipped | FrameOutcome::Captured { .. }) => Ok(Presented::Skipped),
            Err(failed) => {
                if let Some(point) = failed.hold_point(data.watch.last_submitted()) {
                    hold(data, point, failed.client_buffers)?;
                }
                Ok(Presented::Failed)
            }
        }
    }

    /// The pending flip of output `i` happens, if one is pending; the recovery learns of it.
    fn vblank(&mut self, i: usize) {
        let output = &mut self.backend.outputs[i];
        let presenter = output.state.presenter_mut();
        if presenter.flip_pending() {
            let queued = presenter
                .flipped()
                .expect("a flip never fails")
                .expect("a flip was pending");
            self.recovery.flipped(output.id, queued.frame);
        }
    }

    /// Presents a frame of every output, which the GPU must draw; their points.
    fn present_all(&mut self) -> Vec<GpuPoint> {
        (0..self.backend.outputs.len())
            .map(|i| match self.present(i) {
                Ok(Presented::Queued(PresentedFrame {
                    gpu_work: Some(point),
                    ..
                })) => point,
                other => panic!("output {i}: the GPU drew no frame: {other:?}"),
            })
            .collect()
    }

    /// Presents output `i` until a present has nothing to show.
    ///
    /// # Panics
    /// If it has not settled within 8 presents.
    fn settle_output(&mut self, i: usize) {
        for _ in 0..8 {
            match self.present(i) {
                Ok(Presented::Queued(_)) => {}
                Ok(Presented::Skipped) => return,
                other => panic!("output {i}: {other:?}"),
            }
        }
        panic!("output {i} did not settle");
    }

    /// The toplevel commits a new buffer, and output `i` presents a frame the GPU does no
    /// work for (the toplevel on an overlay plane).
    fn commit_on_overlay(&mut self, i: usize) -> PresentedFrame {
        let plane =
            rustix::fs::memfd_create("l2-plane", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
        rustix::fs::ftruncate(&plane, crate::testkit::client::DMABUF_PLANE_LEN).expect("its size");
        let buffer = self
            .client
            .create_dmabuf(plane, DmabufCreate::Immediate)
            .expect("a dmabuf");
        self.client
            .attach_buffer(self.toplevel, buffer)
            .expect("a buffer commit");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        match self.present(i) {
            Ok(Presented::Queued(frame)) if frame.gpu_work.is_none() => frame,
            other => panic!("output {i}: not a frame without GPU work: {other:?}"),
        }
    }

    /// The index of the output the toplevel is drawn on.
    fn toplevel_output(&mut self) -> usize {
        let ids: Vec<OutputId> = self.backend.outputs.iter().map(|o| o.id).collect();
        ids.into_iter()
            .position(|id| !self.fixture.state_mut().scene_for(id).windows.is_empty())
            .expect("the toplevel is on an output")
    }

    /// A loss detected the way the app detects it, recorded in the recovery.
    fn lost(&mut self, cause: LostCause) -> RecoveryStep {
        let now = &mut self.backend.now;
        *now = now
            .checked_add(LOSS_SPACING)
            .expect("a time after the latest loss");
        self.recovery.lost(cause, *now)
    }

    /// Runs the pending rebuild, which must succeed.
    fn rebuild(&mut self) -> super::Rebuilt {
        self.recovery
            .run_pending(&mut self.backend, &mut self.factory)
            .expect("rebuilt")
            .expect("a rebuild was pending")
    }

    /// Every flip happens, the device completes every frame, and the watch retires them.
    fn settle(&mut self) {
        for i in 0..self.backend.outputs.len() {
            self.vblank(i);
        }
        let gpu = &self.backend.generation.gpu;
        gpu.complete(gpu.last_submitted());
        self.backend.data.watch.retire().expect("the device");
        self.event_loop
            .dispatch(Some(Duration::ZERO), &mut self.backend.data)
            .expect("the loop dispatches");
    }

    fn held(&self) -> u64 {
        self.fixture.census().count(CLIENT_BUFFERS_IN_FLIGHT)
    }

    fn census(&self) -> CensusSnapshot {
        self.fixture.census()
    }

    /// The shm imports of the current generation's renderer.
    fn shm_imports(&self) -> Vec<RecordedOp> {
        self.backend
            .generation
            .renderer
            .resource_ops()
            .iter()
            .filter(|op| matches!(op, RecordedOp::ImportShm { .. }))
            .cloned()
            .collect()
    }

    /// The renderer contexts the toplevel and the panel keep entries for in Smithay.
    fn contexts_per_surface(&self) -> Vec<usize> {
        self.fixture.state().renderer_contexts_per_surface()
    }

    fn dmabuf_imports(&self) -> usize {
        self.backend
            .generation
            .renderer
            .resource_ops()
            .iter()
            .filter(|op| matches!(op, RecordedOp::ImportDmabuf { .. }))
            .count()
    }
}

/// The render state of the fixture's output `id`, on a fake KMS chain.
fn test_output(fixture: &Fixture, id: OutputId) -> TestOutput {
    let frame = fixture
        .state()
        .output_frame(id)
        .expect("the output's frame");
    let output = Output::new(
        format!("l2-{}", id.0),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "test".into(),
            serial_number: String::new(),
        },
    );
    let journal = TtyJournal::new();
    let state = OutputRenderState::new(
        output,
        frame,
        FakeOutputScene::new(frame.mode_size()),
        |output| {
            DrmPresenter::new(FakeScanout::new(
                output,
                MemfdAllocator::new(),
                render_formats(),
                journal.clone(),
                DeviceState::new(),
            ))
        },
    );
    TestOutput {
        id,
        frame,
        state,
        flags: PlaneFlags::COMPOSITE,
    }
}

/// The surface of the fixture's toplevel.
fn toplevel_surface(fixture: &Fixture) -> WlSurface {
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

/// Maps a toplevel whose buffer is a dmabuf with a memfd as its plane.
fn map_dmabuf_toplevel(fixture: &mut Fixture, client: &mut TestClient) -> ClientToplevel {
    let toplevel = client.create_toplevel().expect("a toplevel");
    fixture.roundtrip(client).expect("configured");
    let plane =
        rustix::fs::memfd_create("l2-plane", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
    rustix::fs::ftruncate(&plane, crate::testkit::client::DMABUF_PLANE_LEN).expect("its size");
    let buffer = client
        .create_dmabuf(plane, DmabufCreate::Immediate)
        .expect("a dmabuf");
    client
        .ack_configure_and_attach_buffer(toplevel, buffer)
        .expect("the buffer commit");
    fixture.roundtrip(client).expect("a roundtrip");
    fixture.settle(&mut [client]).expect("settled");
    toplevel
}

/// `e` is a render error of the damage tracker whose renderer lost the device.
fn is_device_lost(e: &PresentError) -> bool {
    let PresentError::Render(e) = e else {
        return false;
    };
    matches!(
        e.downcast_ref::<DamageError<RecordingError>>(),
        Some(DamageError::Rendering(RecordingError::DeviceLost))
    )
}

/// B8: a loss at a frame's finish fails the present with a render error; holding that
/// frame's buffers retires the completion, which finds the loss, and the recovery rebuilds;
/// every output then submits a frame of the new device.
#[test]
fn a_loss_at_a_frame_finish_reaches_the_recovery_through_the_failed_present() {
    let mut rig = Rig::new(Buffers::Shm);
    rig.present_all();
    rig.settle();
    let i = rig.toplevel_output();
    rig.client
        .rewrite(rig.toplevel, [0, 0, 8, 8])
        .expect("a damaged commit");
    rig.fixture.roundtrip(&mut rig.client).expect("a roundtrip");
    rig.backend.generation.renderer.lose_at_finish(1);

    let detected = rig.present(i);

    let Err(GpuError::DeviceLost) = detected else {
        panic!("the hold of the failed frame finds the loss: {detected:?}");
    };
    assert!(rig.backend.generation.gpu.is_lost());
    assert_eq!(rig.lost(LostCause::Detected), RecoveryStep::Rebuild);
    assert!(rig.recovery.blocks_rendering());
    let from = rig.backend.generation.gpu.last_submitted();
    let rebuilt = rig.rebuild();
    assert_eq!(rebuilt.epoch, DeviceEpoch::new(1));
    assert_eq!(rebuilt.timeline_from, from);
    assert!(!rig.recovery.blocks_rendering());
    let points = rig.present_all();
    assert!(
        points.iter().all(|&p| p > from),
        "{points:?} after {from:?}"
    );
    assert!(rig.backend.data.lost.is_empty());
}

/// B8: the failed present is a render error whose source is the renderer's loss.
#[test]
fn the_failed_present_carries_the_renderers_loss() {
    let mut rig = Rig::new(Buffers::Shm);
    rig.present_all();
    rig.settle();
    let i = rig.toplevel_output();
    rig.client
        .rewrite(rig.toplevel, [0, 0, 8, 8])
        .expect("a damaged commit");
    rig.fixture.roundtrip(&mut rig.client).expect("a roundtrip");
    let renderer = &mut rig.backend.generation.renderer;
    renderer.lose_at_finish(1);
    let output = &mut rig.backend.outputs[i];
    let scene = rig.fixture.state_mut().scene_for(output.id);

    let failed = output
        .state
        .present(renderer, &scene, PlaneFlags::COMPOSITE)
        .expect_err("the frame fails");

    assert!(is_device_lost(&failed.error), "{:?}", failed.error);
}

/// B9: a layer surface that committed once, and a toplevel, are imported again by the next
/// renderer at its first frame, without a client commit in between: shm in full from the
/// held pool, a dmabuf again; that import prunes the lost renderer's context, so each
/// surface keeps the entries of one context (Smithay patch 8).
#[test]
fn a_layer_surface_that_never_commits_is_imported_again_by_the_next_renderer() {
    for buffers in [Buffers::Shm, Buffers::Dmabuf] {
        let mut rig = Rig::new(buffers);
        rig.present_all();
        rig.settle();
        let first = rig.shm_imports();
        let shm_surfaces = if buffers == Buffers::Shm { 2 } else { 1 };
        assert_eq!(first.len(), shm_surfaces, "{buffers:?}: {first:?}");
        assert_eq!(
            rig.dmabuf_imports(),
            usize::from(buffers == Buffers::Dmabuf),
            "{buffers:?}"
        );

        assert_eq!(rig.lost(LostCause::Injected), RecoveryStep::Rebuild);
        rig.rebuild();
        assert!(rig.shm_imports().is_empty(), "{buffers:?}: a new renderer");
        rig.present_all();

        let again = rig.shm_imports();
        assert_eq!(again.len(), shm_surfaces, "{buffers:?}: {again:?}");
        for op in &again {
            let RecordedOp::ImportShm { size, damage, .. } = op else {
                unreachable!("filtered");
            };
            assert_eq!(
                damage,
                &[Rectangle::from_size(*size)],
                "{buffers:?}: uploaded in full"
            );
        }
        assert_eq!(
            rig.dmabuf_imports(),
            usize::from(buffers == Buffers::Dmabuf),
            "{buffers:?}: the dmabuf is imported again"
        );
        assert_eq!(
            rig.contexts_per_surface(),
            [1, 1],
            "{buffers:?}: the lost renderer's context is pruned at the import (patch 8)"
        );
    }
}

/// B10 (R4, R8a): a hundred rebuilds of two outputs, half after a loss at a frame's
/// finish and half injected. After each, one frame per output: the held client buffers are
/// only the new device's, the old points count as complete, each surface keeps the
/// entries of one renderer context (Smithay patch 8), the KMS chains queue no modeset, and
/// once the frames complete the ledger is back at its baseline.
#[test]
fn a_hundred_rebuilds_of_two_outputs_keep_the_ledger_and_queue_no_modeset() {
    const REBUILDS: u64 = 100;
    let mut rig = Rig::new(Buffers::Shm);
    let toplevel = rig.toplevel_output();
    rig.present_all();
    rig.settle();
    let baseline = rig.census();
    assert_eq!(rig.held(), 0);

    for n in 1..=REBUILDS {
        let step = if n % 2 == 0 {
            rig.client
                .rewrite(rig.toplevel, [0, 0, 8, 8])
                .expect("a damaged commit");
            rig.fixture.roundtrip(&mut rig.client).expect("a roundtrip");
            rig.backend.generation.renderer.lose_at_finish(1);
            match rig.present(toplevel) {
                Err(GpuError::DeviceLost) => {}
                other => panic!("rebuild {n}: the loss is not detected: {other:?}"),
            }
            rig.lost(LostCause::Detected)
        } else {
            rig.backend.generation.gpu.lose();
            rig.lost(LostCause::Injected)
        };
        assert_eq!(step, RecoveryStep::Rebuild, "rebuild {n}");
        let from = rig.backend.generation.gpu.last_submitted();
        let rebuilt = rig.rebuild();
        assert_eq!(rebuilt.n, n);
        assert_eq!(rebuilt.epoch, DeviceEpoch::new(n));
        assert_eq!(rebuilt.devices, 1);
        assert_eq!(rig.held(), 0, "rebuild {n}: the old holds are dropped");
        assert!(
            rig.backend.data.watch.completed().expect("the new device") >= from,
            "rebuild {n}: the old points are complete"
        );

        let points = rig.present_all();
        assert!(points.iter().all(|&p| p > from), "rebuild {n}: {points:?}");
        assert_eq!(rig.held(), 2, "rebuild {n}: the toplevel's and the panel's");
        rig.backend.data.watch.retire().expect("the new device");
        assert_eq!(rig.held(), 2, "rebuild {n}: only points after {from:?}");
        assert_eq!(rig.shm_imports().len(), 2, "rebuild {n}: imported again");
        assert_eq!(
            rig.contexts_per_surface(),
            [1, 1],
            "rebuild {n}: one renderer context per surface (patch 8)"
        );
        rig.settle();
        assert_eq!(rig.recovery.deadline(), None, "rebuild {n}: flipped");
        assert_eq!(rig.census(), baseline, "rebuild {n}");
    }

    assert_eq!(rig.backend.redraws, REBUILDS as usize);
    assert!(
        rig.backend.data.lost.is_empty(),
        "{:?}",
        rig.backend.data.lost
    );
    for output in &mut rig.backend.outputs {
        let queued = output.state.presenter_mut().chain_mut().queued();
        assert_eq!(queued[0], Queued { modeset: true }, "the first commit");
        assert!(
            queued[1..].iter().all(|q| *q == Queued { modeset: false }),
            "no modeset after the first: {queued:?}"
        );
        assert!(queued.len() > REBUILDS as usize, "one frame per rebuild");
    }
}

/// P0 (m5a-plan 4.10, 4.9; ADR-028 decision 2): a loss while an output's frames leave the
/// GPU idle (the toplevel's dmabuf commits on an overlay plane, its surface offered). Their flips, queued before the
/// loss, keep the watchdog; the first frame after the rebuild is composited by the new
/// device on each output though a plane could show the toplevel, and its flip stops the
/// watchdog. The frames after it leave the GPU idle again, and no modeset is added.
#[test]
fn the_first_frame_after_a_rebuild_is_composited_and_its_flip_stops_the_watchdog() {
    let mut rig = Rig::new(Buffers::Dmabuf);
    rig.present_all();
    rig.settle();
    let on = rig.toplevel_output();
    let output = &mut rig.backend.outputs[on];
    output.flags.overlay = true;
    output
        .state
        .presenter_mut()
        .chain_mut()
        .set_planes(FakePlanes {
            overlays: 1,
            ..FakePlanes::default()
        });
    rig.settle_output(on);
    let before = rig.commit_on_overlay(on);
    let flags_before = rig.backend.outputs[on]
        .state
        .presenter_mut()
        .chain_mut()
        .drawn_flags()
        .len();

    rig.backend.generation.gpu.lose();
    assert_eq!(rig.lost(LostCause::Injected), RecoveryStep::Rebuild);
    let from = rig.backend.generation.gpu.last_submitted();
    rig.rebuild();
    let deadline = rig.recovery.deadline();
    assert!(deadline.is_some(), "the watchdog runs");
    for i in 0..2 {
        rig.vblank(i);
    }
    assert_eq!(
        rig.recovery.deadline(),
        deadline,
        "the flip queued before the loss: {before:?}"
    );

    let points = rig.present_all();

    assert!(points.iter().all(|&p| p > from), "{points:?}");
    assert_eq!(rig.recovery.deadline(), deadline, "not flipped yet");
    rig.vblank(0);
    assert_eq!(rig.recovery.deadline(), None, "a frame of the new device");
    rig.vblank(1);
    let output = &mut rig.backend.outputs[on];
    let chain = output.state.presenter_mut().chain_mut();
    assert_eq!(
        chain.drawn_flags()[flags_before],
        PlaneFlags::COMPOSITE,
        "the first frame after the rebuild takes no plane"
    );
    rig.settle_output(on);
    let after = rig.commit_on_overlay(on);
    assert!(after.id > before.id, "the ids go on through the rebuild");
    for output in &mut rig.backend.outputs {
        let queued = output.state.presenter_mut().chain_mut().queued();
        assert!(
            queued[1..].iter().all(|q| *q == Queued { modeset: false }),
            "no modeset after the first: {queued:?}"
        );
    }
}
