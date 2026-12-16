// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeps client buffers alive until the GPU has finished the frames that sample them.
//!
//! Smithay releases a client's `wl_buffer` when the last copy of its `Buffer` is dropped,
//! whether or not the GPU still reads it; the client may then draw into it again.

use koke_resource::census::{Census, Tracked};
use koke_resource::retire::{GpuPoint, Retirement};
use smithay::backend::renderer::utils::Buffer;

use super::census_keys::CLIENT_BUFFERS_IN_FLIGHT;

/// The client buffers of frames the GPU may still be reading, counted in the census
/// (`app.client_buffers_in_flight`).
#[derive(Debug)]
pub(crate) struct ClientBuffersInFlight {
    queue: Retirement<Vec<HeldBuffer>>,
    census: Census,
}

#[derive(Debug)]
struct HeldBuffer {
    _buffer: Buffer,
    _tracked: Tracked,
}

impl ClientBuffersInFlight {
    /// No buffers held; they will be counted in `census`.
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            queue: Retirement::new(),
            census: census.clone(),
        }
    }

    /// Holds `buffers` until the GPU completes `until`.
    pub(crate) fn hold(&mut self, until: GpuPoint, buffers: Vec<Buffer>) {
        if buffers.is_empty() {
            return;
        }
        let held = buffers
            .into_iter()
            .map(|buffer| HeldBuffer {
                _buffer: buffer,
                _tracked: self.census.track(CLIENT_BUFFERS_IN_FLIGHT),
            })
            .collect();
        self.queue.defer(until, held);
    }

    /// Lets go of the buffers of the frames up to `completed`.
    pub(crate) fn release_completed(&mut self, completed: GpuPoint) {
        drop(self.queue.take_completed(completed));
    }

    /// Drops every hold, completed or not: only once the GPU will not read the buffers any
    /// more, or will not complete them (it timed out or was lost). Only kokeWM's copies are
    /// dropped: a buffer is released only if nothing else holds it (Smithay keeps each
    /// surface's current buffer).
    pub(crate) fn drop_all_holds(&mut self) {
        drop(self.queue.take_all());
    }

    /// True if no buffer is held.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
    use koke_resource::census::Census;
    use koke_resource::retire::{CompletionSource, GpuPoint, ManualCompletion};
    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::allocator::{Format, Fourcc, Modifier};
    use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};

    use super::ClientBuffersInFlight;
    use crate::app::census_keys::CLIENT_BUFFERS_IN_FLIGHT;
    use crate::app::completion::{CompletionWatch, GpuTimeline};
    use crate::backend::nested::window::CommitPlan;
    use crate::output::OutputRenderState;
    use crate::output::nested::NestedPresenter;
    use crate::output::render_state::FrameOutcome;
    use crate::testkit::client::ShmContents;
    use crate::testkit::fake_gpu::FakeGpu;
    use crate::testkit::fake_host::FakeHostSurface;
    use crate::testkit::fake_scene::FakeOutputScene;
    use crate::testkit::fixture::Fixture;
    use crate::testkit::memfd::MemfdAllocator;
    use crate::testkit::recording::RecordingRenderer;

    const W: i32 = 320;
    const H: i32 = 200;

    type RenderState =
        OutputRenderState<FakeOutputScene, NestedPresenter<FakeHostSurface, MemfdAllocator>>;

    fn render_state() -> RenderState {
        let output = Output::new(
            "in-flight-test".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "test".into(),
                serial_number: String::new(),
            },
        );
        output.change_current_state(
            Some(Mode {
                size: (W, H).into(),
                refresh: 60_000,
            }),
            None,
            None,
            None,
        );
        let size = Size::new(W, H).expect("a valid size");
        let frame = OutputFrame::new(Point::new(0, 0), size, Scale120::ONE, Transform::Normal)
            .expect("a valid output frame");
        let accepted = FormatSet::from_iter([Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        }]);
        OutputRenderState::new(output, frame, FakeOutputScene::new(size), |output| {
            NestedPresenter::new(
                FakeHostSurface::new(accepted),
                MemfdAllocator::new(),
                (Fourcc::Xrgb8888, vec![Modifier::Linear]),
                output,
                Census::default(),
            )
        })
    }

    #[test]
    fn client_buffer_released_only_after_point_completes() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a mapped toplevel");
        let first = client.shm_buffer(toplevel).expect("the mapped buffer");
        let mut output = render_state();
        let plan = CommitPlan {
            ack: None,
            viewport_dst: Size::new(W, H).expect("a valid size"),
        };
        let outcome = output
            .present(
                &mut RecordingRenderer::new(),
                &fixture.state().scene_snapshot(),
                plan,
            )
            .expect("a frame");
        let FrameOutcome::Queued {
            frame:
                crate::output::PresentedFrame {
                    gpu_work: Some(point),
                    ..
                },
            client_buffers,
            ..
        } = outcome
        else {
            panic!("the frame is submitted: {outcome:?}");
        };
        assert_eq!(point, GpuPoint::new(1));
        let census = fixture.state().census().clone();
        let mut in_flight = ClientBuffersInFlight::new(&census);
        in_flight.hold(point, client_buffers);
        assert_eq!(census.snapshot().count(CLIENT_BUFFERS_IN_FLIGHT), 1);

        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a new buffer replaces the sampled one");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let gpu = ManualCompletion::new();
        in_flight.release_completed(gpu.completed());
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            !client.is_released(first),
            "the GPU may still read the replaced buffer"
        );

        gpu.advance_to(point);
        in_flight.release_completed(gpu.completed());
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert!(client.is_released(first), "released once the frame is done");
        assert!(in_flight.is_empty());
        assert_eq!(census.snapshot().count(CLIENT_BUFFERS_IN_FLIGHT), 0);
    }

    /// The completion watch of the rebuild tests, as loop data of its own loop.
    struct Watched {
        event_loop: calloop::EventLoop<'static, CompletionWatch<FakeGpu>>,
        watch: CompletionWatch<FakeGpu>,
    }

    impl Watched {
        fn new(gpu: &FakeGpu, census: &Census) -> Self {
            Self {
                event_loop: calloop::EventLoop::try_new().expect("an event loop"),
                watch: CompletionWatch::new(gpu.clone(), census),
            }
        }

        /// Presents a frame of `output` on `renderer` and holds its client buffers.
        fn present(
            &mut self,
            output: &mut RenderState,
            renderer: &mut RecordingRenderer,
            fixture: &Fixture,
        ) -> GpuPoint {
            let plan = CommitPlan {
                ack: None,
                viewport_dst: Size::new(W, H).expect("a valid size"),
            };
            let outcome = output
                .present(renderer, &fixture.state().scene_snapshot(), plan)
                .expect("a frame");
            let FrameOutcome::Queued {
                frame:
                    crate::output::PresentedFrame {
                        gpu_work: Some(point),
                        ..
                    },
                client_buffers,
                ..
            } = outcome
            else {
                panic!("the frame is submitted: {outcome:?}");
            };
            assert_eq!(client_buffers.len(), 1, "the toplevel's buffer");
            self.watch
                .hold_until(
                    point,
                    client_buffers,
                    &self.event_loop.handle(),
                    |watch| watch,
                    |_, e| panic!("the GPU failed: {e}"),
                )
                .expect("held");
            point
        }

        /// The rebuild's steps of the watch: the old device was lost and proven idle.
        fn rebuild(&mut self, old: &FakeGpu) -> FakeGpu {
            old.lose();
            self.watch.detach_old_timeline(&self.event_loop.handle());
            let new = FakeGpu::starting_at(old.last_submitted());
            drop(self.watch.replace_timeline(new.clone()));
            new
        }
    }

    /// B7a (R1): a buffer the surface has replaced, held only by a frame of the lost device,
    /// is released by the rebuild: the quiesce proved the old device is done with it.
    #[test]
    fn a_replaced_buffer_held_only_by_an_old_frame_is_released_at_the_rebuild() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a mapped toplevel");
        let first = client.shm_buffer(toplevel).expect("the mapped buffer");
        let census = fixture.state().census().clone();
        let gpu = FakeGpu::new();
        let mut watched = Watched::new(&gpu, &census);
        let mut output = render_state();
        watched.present(
            &mut output,
            &mut RecordingRenderer::on_gpu(gpu.clone()),
            &fixture,
        );
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a new buffer replaces the sampled one");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        watched
            .watch
            .retire()
            .expect("the old device is not lost yet");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!client.is_released(first), "the old device may read it");

        watched.rebuild(&gpu);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert!(client.is_released(first), "released at the rebuild");
        assert_eq!(census.snapshot().count(CLIENT_BUFFERS_IN_FLIGHT), 0);
    }

    /// B7b (R1): the surface's current buffer is Smithay's too: the rebuild drops kokeWM's
    /// holds only, so it stays unreleased while the new device samples it, and is released
    /// once the surface replaces it and the new device's frame that sampled it completes.
    #[test]
    fn the_current_buffer_stays_unreleased_through_the_rebuild_until_it_is_replaced() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a mapped toplevel");
        let current = client.shm_buffer(toplevel).expect("the mapped buffer");
        let census = fixture.state().census().clone();
        let old = FakeGpu::new();
        let mut watched = Watched::new(&old, &census);
        let mut output = render_state();
        let before = watched.present(
            &mut output,
            &mut RecordingRenderer::on_gpu(old.clone()),
            &fixture,
        );

        let new = watched.rebuild(&old);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!client.is_released(current), "the surface still shows it");

        output.rebuild_device(FakeOutputScene::new(Size::new(W, H).expect("a size")));
        let after = watched.present(
            &mut output,
            &mut RecordingRenderer::on_gpu(new.clone()),
            &fixture,
        );
        assert!(after > before, "the new device's point");
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a new buffer replaces it");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        watched.watch.retire().expect("the new device");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            !client.is_released(current),
            "the new device's frame may read it"
        );

        new.complete(after);
        watched.watch.retire().expect("the new device");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            client.is_released(current),
            "released once the frame is done"
        );
    }

    /// F4: the release point of a client buffer with explicit sync is signalled only once
    /// the GPU has finished the frames that sample the buffer, not when a new buffer
    /// replaces it; the buffer still shown is not released. The timelines are real DRM
    /// syncobjs on the GPU tests' render node; the GPU's completion is the test's.
    #[cfg(feature = "gpu-tests")]
    #[test]
    fn an_explicit_release_point_signals_once_the_gpu_is_done() {
        use std::os::fd::AsFd;

        use koke_gpu::testing::GpuTestEnv;

        use crate::app::explicit_sync::open_import_device;
        use crate::testkit::client::{ClientBuffer, DmabufCreate, TestClient, TimelinePoint};
        use crate::testkit::timeline::TestTimeline;

        let env = GpuTestEnv::new("an_explicit_release_point_signals_once_the_gpu_is_done");
        let node = env.device().info().render_node;
        let mut fixture = Fixture::new().expect("a fixture");
        let device = open_import_device(node).expect("the render node");
        assert!(fixture.state_mut().offer_explicit_sync(device));
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("configured");
        let timeline = |client: &mut TestClient| {
            let timeline = TestTimeline::new(node).expect("a timeline");
            let fd = timeline.export().expect("its fd");
            let imported = client.import_timeline(fd.as_fd()).expect("imported");
            (timeline, imported)
        };
        let (acquire, acquire_on) = timeline(&mut client);
        let (release_a, release_a_on) = timeline(&mut client);
        let (release_b, release_b_on) = timeline(&mut client);
        acquire.signal(2).expect("both buffers are drawn");
        // Readable pipes as planes: their implicit fences have signalled too.
        let ready_dmabuf = |client: &mut TestClient| -> (ClientBuffer, _) {
            let (plane, writer) = rustix::pipe::pipe().expect("a pipe");
            rustix::io::write(&writer, b"x").expect("the fence signals");
            let buffer = client
                .create_dmabuf(plane, DmabufCreate::Immediate)
                .expect("a dmabuf");
            (buffer, writer)
        };
        let (a, _a_writer) = ready_dmabuf(&mut client);
        let (b, _b_writer) = ready_dmabuf(&mut client);
        let point = |timeline, point| TimelinePoint { timeline, point };

        client
            .set_sync_points(toplevel, point(acquire_on, 1), point(release_a_on, 1))
            .expect("sync points");
        client
            .ack_configure_and_attach_buffer(toplevel, a)
            .expect("buffer a");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let mut output = render_state();
        let plan = CommitPlan {
            ack: None,
            viewport_dst: Size::new(W, H).expect("a valid size"),
        };
        let outcome = output
            .present(
                &mut RecordingRenderer::new(),
                &fixture.state().scene_snapshot(),
                plan,
            )
            .expect("a frame");
        let FrameOutcome::Queued {
            frame:
                crate::output::PresentedFrame {
                    gpu_work: Some(frame),
                    ..
                },
            client_buffers,
            ..
        } = outcome
        else {
            panic!("the frame is submitted: {outcome:?}");
        };
        let census = fixture.state().census().clone();
        let mut in_flight = ClientBuffersInFlight::new(&census);
        in_flight.hold(frame, client_buffers);

        client
            .set_sync_points(toplevel, point(acquire_on, 2), point(release_b_on, 1))
            .expect("sync points");
        client.attach_buffer(toplevel, b).expect("b replaces a");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let gpu = ManualCompletion::new();
        in_flight.release_completed(gpu.completed());
        assert_eq!(
            release_a.signalled().expect("a query"),
            0,
            "the GPU may still read the replaced buffer"
        );

        gpu.advance_to(frame);
        in_flight.release_completed(gpu.completed());
        assert_eq!(
            release_a.signalled().expect("a query"),
            1,
            "released once the frame is done"
        );
        assert_eq!(
            release_b.signalled().expect("a query"),
            0,
            "the buffer shown is not released"
        );
        drop((output, client));
        env.finish();
    }

    /// A buffer committed again with new sync points (the next point of its own release
    /// timeline, as the protocol recommends) is released, at both points, only once the GPU
    /// has finished the frames that sample it. Smithay 928d4a9 kept the second release point
    /// in the surface's state and signalled it as soon as the next commit with sync points
    /// applied (kokeWM's patch of it, third_party/smithay).
    #[cfg(feature = "gpu-tests")]
    #[test]
    fn a_buffer_committed_again_is_released_once_the_gpu_is_done() {
        use std::os::fd::AsFd;

        use koke_gpu::testing::GpuTestEnv;

        use crate::app::explicit_sync::open_import_device;
        use crate::testkit::client::{ClientBuffer, DmabufCreate, TestClient, TimelinePoint};
        use crate::testkit::timeline::TestTimeline;

        let env = GpuTestEnv::new("a_buffer_committed_again_is_released_once_the_gpu_is_done");
        let node = env.device().info().render_node;
        let mut fixture = Fixture::new().expect("a fixture");
        let device = open_import_device(node).expect("the render node");
        assert!(fixture.state_mut().offer_explicit_sync(device));
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("configured");
        let timeline = |client: &mut TestClient| {
            let timeline = TestTimeline::new(node).expect("a timeline");
            let fd = timeline.export().expect("its fd");
            let imported = client.import_timeline(fd.as_fd()).expect("imported");
            (timeline, imported)
        };
        let (acquire, acquire_on) = timeline(&mut client);
        let (release_a, release_a_on) = timeline(&mut client);
        let (release_b, release_b_on) = timeline(&mut client);
        acquire.signal(3).expect("every commit's buffer is drawn");
        let ready_dmabuf = |client: &mut TestClient| -> (ClientBuffer, _) {
            let (plane, writer) = rustix::pipe::pipe().expect("a pipe");
            rustix::io::write(&writer, b"x").expect("the fence signals");
            let buffer = client
                .create_dmabuf(plane, DmabufCreate::Immediate)
                .expect("a dmabuf");
            (buffer, writer)
        };
        let (a, _a_writer) = ready_dmabuf(&mut client);
        let (b, _b_writer) = ready_dmabuf(&mut client);
        let point = |timeline, point| TimelinePoint { timeline, point };

        client
            .set_sync_points(toplevel, point(acquire_on, 1), point(release_a_on, 1))
            .expect("sync points");
        client
            .ack_configure_and_attach_buffer(toplevel, a)
            .expect("buffer a");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let mut output = render_state();
        let plan = CommitPlan {
            ack: None,
            viewport_dst: Size::new(W, H).expect("a valid size"),
        };
        let outcome = output
            .present(
                &mut RecordingRenderer::new(),
                &fixture.state().scene_snapshot(),
                plan,
            )
            .expect("a frame");
        let FrameOutcome::Queued {
            frame:
                crate::output::PresentedFrame {
                    gpu_work: Some(frame),
                    ..
                },
            client_buffers,
            ..
        } = outcome
        else {
            panic!("the frame is submitted: {outcome:?}");
        };
        let census = fixture.state().census().clone();
        let mut in_flight = ClientBuffersInFlight::new(&census);
        in_flight.hold(frame, client_buffers);

        client
            .set_sync_points(toplevel, point(acquire_on, 2), point(release_a_on, 2))
            .expect("sync points");
        client.attach_buffer(toplevel, a).expect("a again");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .set_sync_points(toplevel, point(acquire_on, 3), point(release_b_on, 1))
            .expect("sync points");
        client.attach_buffer(toplevel, b).expect("b replaces a");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let gpu = ManualCompletion::new();
        in_flight.release_completed(gpu.completed());
        assert_eq!(
            release_a.signalled().expect("a query"),
            0,
            "the GPU may still read the replaced buffer"
        );

        gpu.advance_to(frame);
        in_flight.release_completed(gpu.completed());
        assert_eq!(
            release_a.signalled().expect("a query"),
            2,
            "both commits of a are released once the frame is done"
        );
        assert_eq!(
            release_b.signalled().expect("a query"),
            0,
            "the buffer shown is not released"
        );
        drop((output, client));
        env.finish();
    }

    /// B7a and B7b with explicit sync (R1): through a device rebuild, the release point of a
    /// buffer replaced while only a frame of the lost device held it is signalled at the
    /// rebuild; the current buffer's is not, through the rebuild and the new device's first
    /// frame, and is signalled once the surface replaces it and that frame completes.
    #[cfg(feature = "gpu-tests")]
    #[test]
    fn release_points_through_a_device_rebuild() {
        use std::os::fd::AsFd;

        use koke_gpu::testing::GpuTestEnv;

        use crate::app::explicit_sync::open_import_device;
        use crate::testkit::client::{ClientBuffer, DmabufCreate, TestClient, TimelinePoint};
        use crate::testkit::timeline::TestTimeline;

        let env = GpuTestEnv::new("release_points_through_a_device_rebuild");
        let node = env.device().info().render_node;
        let mut fixture = Fixture::new().expect("a fixture");
        let device = open_import_device(node).expect("the render node");
        assert!(fixture.state_mut().offer_explicit_sync(device));
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("configured");
        let timeline = |client: &mut TestClient| {
            let timeline = TestTimeline::new(node).expect("a timeline");
            let fd = timeline.export().expect("its fd");
            let imported = client.import_timeline(fd.as_fd()).expect("imported");
            (timeline, imported)
        };
        let (acquire, acquire_on) = timeline(&mut client);
        let (release_a, release_a_on) = timeline(&mut client);
        let (release_b, release_b_on) = timeline(&mut client);
        let (release_c, release_c_on) = timeline(&mut client);
        acquire.signal(3).expect("every buffer is drawn");
        let ready_dmabuf = |client: &mut TestClient| -> (ClientBuffer, _) {
            let (plane, writer) = rustix::pipe::pipe().expect("a pipe");
            rustix::io::write(&writer, b"x").expect("the fence signals");
            let buffer = client
                .create_dmabuf(plane, DmabufCreate::Immediate)
                .expect("a dmabuf");
            (buffer, writer)
        };
        let (a, _a_writer) = ready_dmabuf(&mut client);
        let (b, _b_writer) = ready_dmabuf(&mut client);
        let (c, _c_writer) = ready_dmabuf(&mut client);
        let point = |timeline, point| TimelinePoint { timeline, point };
        let census = fixture.state().census().clone();
        let old = FakeGpu::new();
        let mut watched = Watched::new(&old, &census);
        let mut output = render_state();

        client
            .set_sync_points(toplevel, point(acquire_on, 1), point(release_a_on, 1))
            .expect("sync points");
        client
            .ack_configure_and_attach_buffer(toplevel, a)
            .expect("buffer a");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        watched.present(
            &mut output,
            &mut RecordingRenderer::on_gpu(old.clone()),
            &fixture,
        );
        client
            .set_sync_points(toplevel, point(acquire_on, 2), point(release_b_on, 1))
            .expect("sync points");
        client.attach_buffer(toplevel, b).expect("b replaces a");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        watched
            .watch
            .retire()
            .expect("the old device is not lost yet");
        assert_eq!(release_a.signalled().expect("a query"), 0, "a is read");

        let new = watched.rebuild(&old);
        assert_eq!(
            release_a.signalled().expect("a query"),
            1,
            "a, replaced, is released at the rebuild"
        );
        assert_eq!(release_b.signalled().expect("a query"), 0, "b is shown");

        output.rebuild_device(FakeOutputScene::new(Size::new(W, H).expect("a size")));
        let after = watched.present(
            &mut output,
            &mut RecordingRenderer::on_gpu(new.clone()),
            &fixture,
        );
        client
            .set_sync_points(toplevel, point(acquire_on, 3), point(release_c_on, 1))
            .expect("sync points");
        client.attach_buffer(toplevel, c).expect("c replaces b");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        watched.watch.retire().expect("the new device");
        assert_eq!(
            release_b.signalled().expect("a query"),
            0,
            "the new device's frame may read b"
        );

        new.complete(after);
        watched.watch.retire().expect("the new device");
        assert_eq!(
            release_b.signalled().expect("a query"),
            1,
            "released once the frame is done"
        );
        assert_eq!(release_c.signalled().expect("a query"), 0, "c is shown");
        drop((output, watched, client));
        env.finish();
    }

    /// B2-02: the release points of commits a later commit replaced before they applied.
    #[cfg(feature = "gpu-tests")]
    mod superseded {
        use std::os::fd::{AsFd, OwnedFd};

        use koke_gpu::testing::GpuTestEnv;

        use super::*;
        use crate::app::explicit_sync::open_import_device;
        use crate::testkit::client::{
            ClientBuffer, ClientSubsurface, ClientTimeline, ClientToplevel, DmabufCreate,
            TestClient, TimelinePoint,
        };
        use crate::testkit::timeline::TestTimeline;

        /// The subsurface of B2-02's tests: synchronized, with explicit sync, on a mapped
        /// toplevel; the frames that sample it and the GPU that completes them. Its acquire
        /// points are signalled ahead and its buffers are readable pipes as planes, so its
        /// commits apply with its parent's next commit.
        struct ExplicitSubsurface {
            env: GpuTestEnv,
            fixture: Fixture,
            client: TestClient,
            parent: ClientToplevel,
            subsurface: ClientSubsurface,
            _acquire: TestTimeline,
            acquire_on: ClientTimeline,
            acquired: u64,
            writers: Vec<OwnedFd>,
            output: RenderState,
            in_flight: ClientBuffersInFlight,
            gpu: ManualCompletion,
            frame: Option<GpuPoint>,
        }

        impl ExplicitSubsurface {
            /// More acquire points than a test commits.
            const ACQUIRE_POINTS: u64 = 64;

            fn new(test: &str) -> Self {
                let env = GpuTestEnv::new(test);
                let node = env.device().info().render_node;
                let mut fixture = Fixture::new().expect("a fixture");
                let device = open_import_device(node).expect("the render node");
                assert!(fixture.state_mut().offer_explicit_sync(device));
                let mut client = fixture.connect().expect("a client");
                let parent = fixture
                    .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
                    .expect("a mapped toplevel");
                let subsurface = client
                    .create_subsurface(parent, (0, 0))
                    .expect("a subsurface");
                client
                    .set_subsurface_sync(subsurface, true)
                    .expect("synchronized");
                let acquire = TestTimeline::new(node).expect("a timeline");
                acquire
                    .signal(Self::ACQUIRE_POINTS)
                    .expect("the client's work is done");
                let acquire_on = client
                    .import_timeline(acquire.export().expect("its fd").as_fd())
                    .expect("imported");
                let census = fixture.state().census().clone();
                Self {
                    env,
                    fixture,
                    client,
                    parent,
                    subsurface,
                    _acquire: acquire,
                    acquire_on,
                    acquired: 0,
                    writers: Vec::new(),
                    output: render_state(),
                    in_flight: ClientBuffersInFlight::new(&census),
                    gpu: ManualCompletion::new(),
                    frame: None,
                }
            }

            fn import(&mut self, fd: &OwnedFd) -> ClientTimeline {
                self.client.import_timeline(fd.as_fd()).expect("imported")
            }

            /// A release timeline of the client's.
            fn release_timeline(&mut self) -> (TestTimeline, ClientTimeline) {
                let timeline =
                    TestTimeline::new(self.env.device().info().render_node).expect("a timeline");
                let imported = self.import(&timeline.export().expect("its fd"));
                (timeline, imported)
            }

            /// A dmabuf whose implicit fence has signalled.
            fn buffer(&mut self) -> ClientBuffer {
                let (plane, writer) = rustix::pipe::pipe().expect("a pipe");
                rustix::io::write(&writer, b"x").expect("the fence signals");
                self.writers.push(writer);
                self.client
                    .create_dmabuf(plane, DmabufCreate::Immediate)
                    .expect("a dmabuf")
            }

            /// Commits `buffer` on the subsurface with the next acquire point and the release
            /// point `point` of `release`; it applies with the parent's next commit.
            fn commit(&mut self, buffer: ClientBuffer, release: ClientTimeline, point: u64) {
                self.acquired += 1;
                assert!(self.acquired <= Self::ACQUIRE_POINTS);
                let acquire = TimelinePoint {
                    timeline: self.acquire_on,
                    point: self.acquired,
                };
                let release = TimelinePoint {
                    timeline: release,
                    point,
                };
                self.client
                    .set_sync_points(self.subsurface, acquire, release)
                    .expect("sync points");
                self.client
                    .attach_subsurface_buffer(self.subsurface, buffer)
                    .expect("a subsurface commit");
            }

            /// Commits no buffer on the subsurface; it applies with the parent's next commit.
            fn commit_none(&mut self) {
                self.client
                    .unmap_subsurface(self.subsurface)
                    .expect("a subsurface commit");
            }

            /// Commits the parent, which applies the subsurface's commits.
            fn apply(&mut self) {
                self.client
                    .commit(self.parent)
                    .expect("the parent's commit");
                self.fixture
                    .roundtrip(&mut self.client)
                    .expect("a roundtrip");
            }

            /// Presents a frame, whose buffers are held until the GPU completes it.
            fn present(&mut self) {
                let plan = CommitPlan {
                    ack: None,
                    viewport_dst: Size::new(W, H).expect("a valid size"),
                };
                let outcome = self
                    .output
                    .present(
                        &mut RecordingRenderer::new(),
                        &self.fixture.state().scene_snapshot(),
                        plan,
                    )
                    .expect("a frame");
                let FrameOutcome::Queued {
                    frame:
                        crate::output::PresentedFrame {
                            gpu_work: Some(point),
                            ..
                        },
                    client_buffers,
                    ..
                } = outcome
                else {
                    panic!("the frame is submitted: {outcome:?}");
                };
                self.in_flight.hold(point, client_buffers);
                self.frame = Some(point);
            }

            /// Lets go of the buffers of the frames the GPU completed so far (none).
            fn release_completed(&mut self) {
                self.in_flight.release_completed(self.gpu.completed());
            }

            /// The GPU completes the frames presented so far.
            fn complete(&mut self) {
                self.gpu.advance_to(self.frame.expect("a frame"));
                self.in_flight.release_completed(self.gpu.completed());
            }

            fn finish(self) {
                let Self {
                    env,
                    fixture,
                    client,
                    output,
                    in_flight,
                    ..
                } = self;
                drop((output, in_flight, client, fixture));
                env.finish();
            }
        }

        /// A synchronized subsurface that commits the buffer it shows again and then another
        /// buffer before its parent commits (B2-02): the release point of the commit replaced
        /// signals only once the GPU is done with the frames that sample the buffer shown. With
        /// one release timeline per buffer, signalling it signals the earlier point of the
        /// buffer shown too; Smithay signalled it as soon as the later commit replaced it.
        #[test]
        fn a_superseded_commit_of_the_shown_buffer_is_released_once_the_gpu_is_done() {
            let mut s = ExplicitSubsurface::new(
                "a_superseded_commit_of_the_shown_buffer_is_released_once_the_gpu_is_done",
            );
            let (release_b, release_b_on) = s.release_timeline();
            let (release_c, release_c_on) = s.release_timeline();
            let (b, c) = (s.buffer(), s.buffer());
            s.commit(b, release_b_on, 1);
            s.apply();
            s.present();

            s.commit(b, release_b_on, 2);
            s.commit(c, release_c_on, 1);
            s.apply();
            s.release_completed();
            assert_eq!(
                release_b.signalled().expect("a query"),
                0,
                "the GPU may still read b"
            );

            s.complete();
            assert_eq!(
                release_b.signalled().expect("a query"),
                2,
                "both commits of b are released once the frame is done"
            );
            assert_eq!(
                release_c.signalled().expect("a query"),
                0,
                "the buffer shown is not released"
            );
            s.finish();
        }

        /// A synchronized subsurface that commits the buffer it shows twice before its parent
        /// commits (B2-02, as Codex found it) keeps the buffer's points until the buffer is
        /// replaced and the GPU is done with it: the first of the two commits is not released
        /// when the second replaces it.
        #[test]
        fn a_buffer_shown_and_committed_twice_by_a_synchronized_subsurface_keeps_its_points() {
            let mut s = ExplicitSubsurface::new(
                "a_buffer_shown_and_committed_twice_by_a_synchronized_subsurface_keeps_its_points",
            );
            let (release_b, release_b_on) = s.release_timeline();
            let (_release_c, release_c_on) = s.release_timeline();
            let (b, c) = (s.buffer(), s.buffer());
            s.commit(b, release_b_on, 1);
            s.apply();
            s.present();

            s.commit(b, release_b_on, 2);
            s.commit(b, release_b_on, 3);
            s.apply();
            s.release_completed();
            assert_eq!(
                release_b.signalled().expect("a query"),
                0,
                "b is shown and the GPU may still read it"
            );

            s.commit(c, release_c_on, 1);
            s.apply();
            s.release_completed();
            assert_eq!(
                release_b.signalled().expect("a query"),
                0,
                "the GPU may still read the replaced b"
            );
            s.complete();
            assert_eq!(
                release_b.signalled().expect("a query"),
                3,
                "every commit of b is released once the frame is done"
            );
            s.finish();
        }

        /// The release point of a commit replaced before it applied, of a buffer not shown,
        /// signals with the buffer shown before (B2-02): Smithay cannot tell whether the GPU still
        /// reads that buffer for an earlier frame, which the buffer shown since came after.
        #[test]
        fn a_superseded_commit_of_another_buffer_is_released_with_the_buffer_shown_before() {
            let mut s = ExplicitSubsurface::new(
                "a_superseded_commit_of_another_buffer_is_released_with_the_buffer_shown_before",
            );
            let (release_a, release_a_on) = s.release_timeline();
            let (release_b, release_b_on) = s.release_timeline();
            let (release_c, release_c_on) = s.release_timeline();
            let (a, b, c) = (s.buffer(), s.buffer(), s.buffer());
            s.commit(a, release_a_on, 1);
            s.apply();
            s.present();

            s.commit(b, release_b_on, 1);
            s.commit(c, release_c_on, 1);
            s.apply();
            s.release_completed();
            assert_eq!(release_a.signalled().expect("a query"), 0, "a is read");
            assert_eq!(
                release_b.signalled().expect("a query"),
                0,
                "held with the buffer shown before"
            );

            s.complete();
            assert_eq!(release_a.signalled().expect("a query"), 1, "released");
            assert_eq!(release_b.signalled().expect("a query"), 1, "released");
            assert_eq!(
                release_c.signalled().expect("a query"),
                0,
                "the buffer shown is not released"
            );
            s.finish();
        }

        /// A synchronized subsurface that commits the buffer it shows again and then no buffer
        /// before its parent commits (B2-02's other side): the release point of the replaced
        /// commit signals once the GPU is done with the buffer, not never (Smithay kept it in the
        /// surface's state until a later commit with sync points).
        #[test]
        fn a_commit_replaced_by_no_buffer_is_released_once_the_gpu_is_done() {
            let mut s = ExplicitSubsurface::new(
                "a_commit_replaced_by_no_buffer_is_released_once_the_gpu_is_done",
            );
            let (release_b, release_b_on) = s.release_timeline();
            let b = s.buffer();
            s.commit(b, release_b_on, 1);
            s.apply();
            s.present();

            s.commit(b, release_b_on, 2);
            s.commit_none();
            s.apply();
            s.release_completed();
            assert_eq!(
                release_b.signalled().expect("a query"),
                0,
                "the GPU may still read b"
            );

            s.complete();
            assert_eq!(
                release_b.signalled().expect("a query"),
                2,
                "both commits of b are released once the frame is done"
            );
            s.finish();
        }
    }
}
