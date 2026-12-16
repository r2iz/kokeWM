// SPDX-License-Identifier: GPL-3.0-or-later
//! Lets go of the client buffers of each frame once the GPU has completed it (CT-6): a
//! one-shot event source on the GPU's completion fence, or, when there is no fence to
//! watch, a poll of the timeline while work is pending (GPU-8). At exit, a bounded wait for
//! the GPU, which lets go of every held buffer only if the GPU timed out or failed. After a
//! device loss, the rebuild detaches the old device's sources and watches the new device
//! (ADR-021).

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use koke_gpu::{GpuDevice, GpuError, SyncFile};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use koke_time::{Clock, MonoTime};
use smithay::backend::renderer::utils::Buffer;

use super::clock::MonotonicClock;
use super::in_flight::ClientBuffersInFlight;

mod seen;

use seen::SeenCompletions;

/// How often the timeline is polled while work is pending and no completion fence can be
/// watched (GPU-8): a client waiting for a buffer release waits about this long at most.
const COMPLETION_POLL: Duration = Duration::from_millis(4);
/// How long [`CompletionWatch::settle`] waits between two looks at the timeline.
const SETTLE_SLICE: Duration = Duration::from_millis(5);
/// How many times [`CompletionWatch::settle`] asks the GPU to destroy what it is done with.
const SETTLE_MAINTAINS: usize = 8;

/// Tells the loop data that the GPU failed (a lost device ends the session).
pub(crate) type GpuLost<D> = fn(&mut D, GpuError);

/// Why the GPU did not become idle at exit.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SettleError {
    /// It did not complete its submissions in time.
    #[error("the GPU did not finish within {0:?}")]
    TimedOut(Duration),
    /// It failed (it was lost, for one).
    #[error("the GPU failed while exiting: {0}")]
    Failed(#[from] GpuError),
}

/// The timeline the GPU completes its submissions on: the device, or a fake in tests.
pub(crate) trait GpuTimeline {
    /// The latest completed point. Never blocks.
    fn completed(&self) -> Result<GpuPoint, GpuError>;
    /// The point of the latest submission.
    fn last_submitted(&self) -> GpuPoint;
    /// A fence that signals once the latest submission has completed, to watch in the loop.
    /// `None` if there is none to watch: the submission has completed, or its fence cannot
    /// be exported, and the timeline must be polled.
    fn completion_fence(&self) -> Option<SyncFile>;
    /// Destroys what completed submissions used. Returns how many objects still wait.
    fn maintain(&self) -> Result<usize, GpuError>;
}

impl GpuTimeline for GpuDevice {
    fn completed(&self) -> Result<GpuPoint, GpuError> {
        GpuDevice::completed(self)
    }

    fn last_submitted(&self) -> GpuPoint {
        GpuDevice::last_submitted(self)
    }

    fn completion_fence(&self) -> Option<SyncFile> {
        GpuDevice::completion_fence(self)
    }

    fn maintain(&self) -> Result<usize, GpuError> {
        Ok(GpuDevice::maintain(self)?.pending)
    }
}

/// Holds the client buffers of submitted frames until the GPU has completed them, and
/// notices those completions in the event loop, noting when it first saw each (J-2201).
pub(crate) struct CompletionWatch<T> {
    timeline: T,
    in_flight: ClientBuffersInFlight,
    /// The event sources on the completion fences of this timeline, by key.
    fences: HashMap<u64, RegistrationToken>,
    next_fence: u64,
    /// The timer that polls the timeline, while one runs (one at a time).
    polling: Option<RegistrationToken>,
    /// Advanced when the timeline is detached: a callback of an earlier timeline does
    /// nothing.
    generation: u64,
    /// When each of the timeline's points was first seen complete (every read of the
    /// timeline is a look).
    seen: RefCell<SeenCompletions>,
}

impl<T: GpuTimeline> CompletionWatch<T> {
    /// Holds nothing yet; what it holds is counted in `census`.
    pub(crate) fn new(timeline: T, census: &Census) -> Self {
        Self {
            timeline,
            in_flight: ClientBuffersInFlight::new(census),
            fences: HashMap::new(),
            next_fence: 0,
            polling: None,
            generation: 0,
            seen: RefCell::default(),
        }
    }

    /// Keeps the client `buffers` of a frame until the GPU completes `point`, and lets go of
    /// them once it has. `watch` gives the loop data's watch to the event sources this
    /// registers; `lost` is called if the GPU fails later. An error now is returned.
    pub(crate) fn hold_until<D: 'static>(
        &mut self,
        point: GpuPoint,
        buffers: Vec<Buffer>,
        handle: &LoopHandle<'static, D>,
        watch: impl Fn(&mut D) -> &mut Self + Copy + 'static,
        lost: GpuLost<D>,
    ) -> Result<(), GpuError> {
        self.in_flight.hold(point, buffers);
        self.watch_completion(handle, watch, lost)
    }

    /// Retires once the GPU completes its latest submission: a one-shot source on its
    /// completion fence. Without a fence to watch it retires now, and polls the timeline
    /// every [`COMPLETION_POLL`] while work is pending.
    fn watch_completion<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        watch: impl Fn(&mut D) -> &mut Self + Copy + 'static,
        lost: GpuLost<D>,
    ) -> Result<(), GpuError> {
        if let Some(fence) = self.timeline.completion_fence() {
            let (generation, key) = (self.generation, self.next_fence);
            let registered = handle.insert_source(
                Generic::new(fence, Interest::READ, Mode::OneShot),
                move |_, _, data| {
                    let this = watch(data);
                    if this.generation == generation {
                        this.fences.remove(&key);
                        if let Err(e) = this.retire() {
                            lost(data, e);
                        }
                    }
                    Ok(PostAction::Remove)
                },
            );
            match registered {
                Ok(token) => {
                    self.next_fence += 1;
                    self.fences.insert(key, token);
                    return Ok(());
                }
                Err(e) => tracing::warn!(error = %e.error, "cannot watch the GPU; polling it"),
            }
        }
        self.retire()?;
        if self.polling.is_none() && self.is_busy()? {
            self.poll_completion(handle, watch, lost);
        }
        Ok(())
    }

    /// Retires every [`COMPLETION_POLL`] until the GPU has completed every submission.
    fn poll_completion<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        watch: impl Fn(&mut D) -> &mut Self + Copy + 'static,
        lost: GpuLost<D>,
    ) {
        let generation = self.generation;
        let timer =
            handle.insert_source(Timer::from_duration(COMPLETION_POLL), move |_, _, data| {
                let this = watch(data);
                if this.generation != generation {
                    return TimeoutAction::Drop;
                }
                match this.retire().and_then(|()| this.is_busy()) {
                    Ok(true) => return TimeoutAction::ToDuration(COMPLETION_POLL),
                    Ok(false) => this.polling = None,
                    Err(e) => {
                        this.polling = None;
                        lost(data, e);
                    }
                }
                TimeoutAction::Drop
            });
        match timer {
            Ok(token) => self.polling = Some(token),
            Err(e) => {
                tracing::warn!(error = %e.error, "cannot poll the GPU; the idle maintenance does");
            }
        }
    }

    /// True while a submission has not completed.
    fn is_busy(&self) -> Result<bool, GpuError> {
        Ok(self.look()? < self.timeline.last_submitted())
    }

    /// Lets go of the client buffers of completed frames, and destroys what the GPU is done
    /// with.
    pub(crate) fn retire(&mut self) -> Result<(), GpuError> {
        self.in_flight.release_completed(self.look()?);
        self.timeline.maintain()?;
        Ok(())
    }

    /// The point up to which the GPU has completed its submissions.
    pub(crate) fn completed(&self) -> Result<GpuPoint, GpuError> {
        self.look()
    }

    /// Reads how far the GPU has completed its submissions, noting when that was seen.
    fn look(&self) -> Result<GpuPoint, GpuError> {
        let completed = self.timeline.completed()?;
        self.seen
            .borrow_mut()
            .looked(completed, MonotonicClock.now());
        Ok(completed)
    }

    /// When the CPU first saw `point` complete (J-2201): at the look at the timeline (a
    /// completion fence's or a poll's retire, a backend's look at a flip) that found it so.
    /// `None` until one did, or once that look is no longer kept.
    pub(crate) fn seen_done(&self, point: GpuPoint) -> Option<MonoTime> {
        self.seen.borrow().seen(point)
    }

    /// The point of the latest submission: a render error may come after a frame's submit,
    /// so what it sampled is held until then.
    pub(crate) fn last_submitted(&self) -> GpuPoint {
        self.timeline.last_submitted()
    }

    /// After a device loss whose quiesce proved the device's work finished: removes this
    /// timeline's completion sources from the loop, so that their callbacks never run (a
    /// fence of the lost device may never signal), and drops the old frames' holds. A held
    /// buffer is released only if nothing else holds it: Smithay keeps each surface's
    /// current buffer, which the next device samples.
    pub(crate) fn detach_old_timeline<D>(&mut self, handle: &LoopHandle<'static, D>) {
        for (_, token) in self.fences.drain() {
            handle.remove(token);
        }
        if let Some(token) = self.polling.take() {
            handle.remove(token);
        }
        self.generation += 1;
        self.in_flight.drop_all_holds();
    }

    /// Watches `timeline`, the next device's, from now on (what was seen of the detached
    /// one is forgotten); returns the detached one.
    pub(crate) fn replace_timeline(&mut self, timeline: T) -> T {
        self.seen.get_mut().clear();
        std::mem::replace(&mut self.timeline, timeline)
    }

    /// The event sources this watch has in the loop.
    #[cfg(test)]
    pub(crate) fn registered_sources(&self) -> usize {
        self.fences.len() + usize::from(self.polling.is_some())
    }

    /// At exit: waits up to `timeout` until the GPU has completed every submission, then
    /// lets go of the client buffers of the frames it completed. If it did not complete them
    /// all (it timed out or failed), it is not waited for any more: every held buffer is let
    /// go of, and why is returned.
    pub(crate) fn let_go_at_exit(
        &mut self,
        clock: &impl Clock,
        timeout: Duration,
    ) -> Result<(), SettleError> {
        let idle = self
            .settle(clock, timeout)
            .and_then(|()| self.look().map_err(SettleError::from));
        match idle {
            Ok(completed) => {
                self.in_flight.release_completed(completed);
                Ok(())
            }
            Err(e) => {
                tracing::warn!("letting go of client buffers the GPU may not have completed");
                self.in_flight.drop_all_holds();
                Err(e)
            }
        }
    }

    /// Waits up to `timeout` until the GPU has completed every submission, then destroys
    /// what it is done with; at exit only, as it blocks. The held buffers stay held.
    pub(crate) fn settle(&self, clock: &impl Clock, timeout: Duration) -> Result<(), SettleError> {
        let deadline = clock.now().checked_add(timeout);
        while self.is_busy()? {
            if deadline.is_some_and(|d| clock.now() >= d) {
                return Err(SettleError::TimedOut(timeout));
            }
            self.wait_briefly();
        }
        for _ in 0..SETTLE_MAINTAINS {
            if self.timeline.maintain()? == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Waits up to [`SETTLE_SLICE`] for the completion fence (or just sleeps when there is
    /// none to watch).
    fn wait_briefly(&self) {
        match self.timeline.completion_fence() {
            Some(fence) => {
                let mut fds = [rustix::event::PollFd::new(
                    &fence,
                    rustix::event::PollFlags::IN,
                )];
                let timeout =
                    rustix::event::Timespec::try_from(SETTLE_SLICE).expect("5 ms fits a timespec");
                if let Err(e) = rustix::event::poll(&mut fds, Some(&timeout)) {
                    tracing::debug!(%e, "polling the completion fence failed");
                }
            }
            None => std::thread::sleep(SETTLE_SLICE),
        }
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use std::time::Duration;

    use calloop::EventLoop;
    use koke_gpu::GpuError;
    use koke_resource::census::Census;
    use koke_resource::retire::GpuPoint;
    use koke_time::Clock as _;
    use rustix::io::Errno;
    use smithay::backend::renderer::utils::{Buffer, with_renderer_surface_state};

    use super::{CompletionWatch, GpuTimeline, SettleError};
    use crate::app::census_keys::CLIENT_BUFFERS_IN_FLIGHT;
    use crate::app::clock::MonotonicClock;
    use crate::testkit::client::TestClient;
    use crate::testkit::fake_gpu::FakeGpu;
    use crate::testkit::fixture::Fixture;

    /// Dispatches of this timeout that a test waits at most for a poll or a fence.
    const DISPATCH: Duration = Duration::from_millis(10);
    const MAX_DISPATCHES: usize = 100;
    /// How long the exit waits for the fake GPU.
    const EXIT_TIMEOUT: Duration = Duration::from_millis(20);

    /// The loop data of the tests.
    struct Data {
        watch: CompletionWatch<FakeGpu>,
        lost: Vec<GpuError>,
    }

    struct Harness {
        event_loop: EventLoop<'static, Data>,
        data: Data,
        gpu: FakeGpu,
        census: Census,
        buffer: Buffer,
        _fixture: Fixture,
        _client: TestClient,
    }

    impl Harness {
        fn new() -> Self {
            let mut fixture = Fixture::new().expect("a fixture");
            let mut client = fixture.connect().expect("a client");
            fixture
                .map_toplevel(&mut client)
                .expect("a mapped toplevel");
            let buffer = committed_buffer(&fixture);
            let gpu = FakeGpu::new();
            let census = Census::default();
            Self {
                event_loop: EventLoop::try_new().expect("an event loop"),
                data: Data {
                    watch: CompletionWatch::new(gpu.clone(), &census),
                    lost: Vec::new(),
                },
                gpu,
                census,
                buffer,
                _fixture: fixture,
                _client: client,
            }
        }

        /// Submits a frame at `point` that samples the client buffer.
        fn submit_and_hold(&mut self, point: GpuPoint) -> Result<(), GpuError> {
            self.gpu.submit(point);
            self.hold(point)
        }

        /// Holds the client buffer until `point`, submitted or not.
        fn hold(&mut self, point: GpuPoint) -> Result<(), GpuError> {
            self.data.watch.hold_until(
                point,
                vec![self.buffer.clone()],
                &self.event_loop.handle(),
                |data| &mut data.watch,
                |data, e| data.lost.push(e),
            )
        }

        fn held(&self) -> u64 {
            self.census.snapshot().count(CLIENT_BUFFERS_IN_FLIGHT)
        }

        fn dispatch(&mut self) {
            self.event_loop
                .dispatch(Some(DISPATCH), &mut self.data)
                .expect("the loop dispatches");
        }

        /// Dispatches until `done` holds; false if it does not within [`MAX_DISPATCHES`].
        fn dispatch_until(&mut self, mut done: impl FnMut(&Self) -> bool) -> bool {
            for _ in 0..MAX_DISPATCHES {
                if done(self) {
                    return true;
                }
                self.dispatch();
            }
            done(self)
        }
    }

    fn committed_buffer(fixture: &Fixture) -> Buffer {
        let (_, record) = fixture
            .state()
            .windows()
            .iter()
            .next()
            .expect("the toplevel");
        let toplevel = record.window().toplevel().expect("a Wayland toplevel");
        with_renderer_surface_state(toplevel.wl_surface(), |s| s.buffer().cloned())
            .flatten()
            .expect("the committed buffer")
    }

    /// GPU-8: without a completion fence, a hold retires at once and then polls the
    /// timeline until the GPU is idle, and a later hold polls again.
    #[test]
    fn without_a_fence_it_polls_the_timeline_until_the_gpu_is_idle() {
        let mut h = Harness::new();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        assert_eq!(h.held(), 1, "the frame is not complete");
        assert_eq!(h.gpu.maintains(), 1, "retired at once");

        h.gpu.complete(GpuPoint::new(1));
        assert!(
            h.dispatch_until(|h| h.held() == 0),
            "the poll notices the completion"
        );
        let maintains = h.gpu.maintains();
        for _ in 0..3 {
            h.dispatch();
        }
        assert_eq!(h.gpu.maintains(), maintains, "the poll ends once idle");

        h.submit_and_hold(GpuPoint::new(2)).expect("held");
        h.gpu.complete(GpuPoint::new(2));
        assert!(
            h.dispatch_until(|h| h.held() == 0),
            "a later hold polls again"
        );
        assert!(h.data.lost.is_empty());
    }

    /// A completion fence is watched instead: nothing is retired until it signals.
    #[test]
    fn with_a_fence_it_retires_once_the_fence_signals() {
        let mut h = Harness::new();
        let signal = h.gpu.export_fences();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        h.gpu.complete(GpuPoint::new(1));
        h.dispatch();
        assert_eq!(h.held(), 1, "the fence has not signalled");

        rustix::io::write(&signal, b"x").expect("the fence signals");
        assert!(h.dispatch_until(|h| h.held() == 0), "retired on the fence");
    }

    /// J-2201: a frame's completion is seen when the loop notices it, its fence's signal,
    /// not before: nothing looked at the timeline while the fence had not signalled.
    #[test]
    fn a_completion_is_seen_when_its_fence_signals() {
        let mut h = Harness::new();
        let signal = h.gpu.export_fences();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        h.gpu.complete(GpuPoint::new(1));
        h.dispatch();
        assert_eq!(h.data.watch.seen_done(GpuPoint::new(1)), None);

        let before = MonotonicClock.now();
        rustix::io::write(&signal, b"x").expect("the fence signals");
        assert!(h.dispatch_until(|h| h.held() == 0), "retired on the fence");
        let after = MonotonicClock.now();
        let seen = h.data.watch.seen_done(GpuPoint::new(1)).expect("seen");
        assert!(
            before <= seen && seen <= after,
            "{before:?} {seen:?} {after:?}"
        );
        assert_eq!(h.data.watch.seen_done(GpuPoint::new(2)), None);
    }

    /// A GPU lost while polling is reported, and a hold on a lost GPU fails at once.
    #[test]
    fn a_lost_gpu_is_reported() {
        let mut h = Harness::new();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        h.gpu.lose();
        assert!(
            h.dispatch_until(|h| !h.data.lost.is_empty()),
            "the poll reports the loss"
        );
        assert!(matches!(h.data.lost[..], [GpuError::DeviceLost]));

        let held = h.submit_and_hold(GpuPoint::new(2));
        assert!(matches!(held, Err(GpuError::DeviceLost)), "{held:?}");
    }

    /// At exit, an idle GPU lets go only of the buffers of the frames it completed: a hold
    /// that cannot complete (past the latest submission) stays, for the census check to find.
    #[test]
    fn at_exit_an_idle_gpu_lets_go_only_of_the_frames_it_completed() {
        let mut h = Harness::new();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        h.hold(GpuPoint::new(2)).expect("held");
        h.gpu.complete(GpuPoint::new(1));

        let exited = h.data.watch.let_go_at_exit(&MonotonicClock, EXIT_TIMEOUT);
        assert!(exited.is_ok(), "{exited:?}");
        assert_eq!(h.held(), 1, "the hold past the latest submission stays");
    }

    /// At exit, a GPU that does not complete its submissions in time is reported, and every
    /// held buffer is let go of, as the GPU is not waited for any more.
    #[test]
    fn at_exit_a_gpu_that_does_not_finish_is_reported_and_let_go_of() {
        let mut h = Harness::new();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        h.submit_and_hold(GpuPoint::new(2)).expect("held");
        h.gpu.complete(GpuPoint::new(1));

        let exited = h.data.watch.let_go_at_exit(&MonotonicClock, EXIT_TIMEOUT);
        assert!(
            matches!(exited, Err(SettleError::TimedOut(EXIT_TIMEOUT))),
            "{exited:?}"
        );
        assert_eq!(h.held(), 0);
    }

    /// At exit, a lost GPU is reported, and every held buffer is let go of: it completes
    /// nothing any more.
    #[test]
    fn at_exit_a_lost_gpu_is_reported_and_let_go_of() {
        let mut h = Harness::new();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        h.gpu.lose();

        let exited = h.data.watch.let_go_at_exit(&MonotonicClock, EXIT_TIMEOUT);
        assert!(
            matches!(exited, Err(SettleError::Failed(GpuError::DeviceLost))),
            "{exited:?}"
        );
        assert_eq!(h.held(), 0);
    }

    /// B7 (R1): after a proven quiesce, the rebuild drops the old frames' holds and stops
    /// watching the old device; the watch then follows the new device, whose timeline starts
    /// at the old one's last point, so nothing old keeps it busy.
    #[test]
    fn a_rebuild_drops_the_old_holds_and_watches_the_new_timeline() {
        let mut h = Harness::new();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        h.submit_and_hold(GpuPoint::new(2)).expect("held");
        assert_eq!(h.data.watch.registered_sources(), 1, "the poll");
        h.gpu.lose();

        h.data.watch.detach_old_timeline(&h.event_loop.handle());

        assert_eq!(h.held(), 0, "the old frames' holds are dropped");
        assert_eq!(h.data.watch.registered_sources(), 0);
        let new = FakeGpu::starting_at(h.gpu.last_submitted());
        let old = h.data.watch.replace_timeline(new.clone());
        assert!(old.is_lost(), "the old timeline is handed back");
        drop(old);
        h.gpu = new;
        assert!(!h.data.watch.is_busy().expect("the new device"));
        assert_eq!(h.data.watch.completed().ok(), Some(GpuPoint::new(2)));

        h.submit_and_hold(GpuPoint::new(3))
            .expect("held on the new device");
        assert_eq!(h.held(), 1);
        h.gpu.complete(GpuPoint::new(3));
        assert!(
            h.dispatch_until(|h| h.held() == 0),
            "retired on the new timeline"
        );
        assert!(h.data.lost.is_empty(), "{:?}", h.data.lost);
    }

    /// B7c (R5): the completion fence of the old device's last frame may never signal; the
    /// rebuild removes its source from the loop (closing its fd), so that no old callback
    /// runs against the new device.
    #[test]
    fn an_old_fence_that_never_signals_is_detached_at_the_rebuild() {
        let mut h = Harness::new();
        let signal = h.gpu.export_fences();
        h.submit_and_hold(GpuPoint::new(1)).expect("held");
        assert_eq!(h.data.watch.registered_sources(), 1, "the fence's source");
        h.gpu.lose();

        h.data.watch.detach_old_timeline(&h.event_loop.handle());

        assert_eq!(h.data.watch.registered_sources(), 0);
        let new = FakeGpu::starting_at(h.gpu.last_submitted());
        drop(h.data.watch.replace_timeline(new.clone()));
        h.gpu = new;
        assert_eq!(
            rustix::io::write(&signal, b"x"),
            Err(Errno::PIPE),
            "every read end of the fence is closed"
        );
        for _ in 0..3 {
            h.dispatch();
        }
        assert_eq!(h.gpu.maintains(), 0, "no old callback ran");
        assert!(h.data.lost.is_empty(), "{:?}", h.data.lost);
    }
}
