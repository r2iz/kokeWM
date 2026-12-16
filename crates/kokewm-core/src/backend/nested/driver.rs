// SPDX-License-Identifier: GPL-3.0-or-later
//! The decisions about the one host window. Pure.

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::{ClockActions, ClockEvent, FrameClock, HostFrameClock, PresentOutcome};

use super::geometry::HostGeometry;
use super::window::{CommitPlan, WindowState};
use super::{HostBufferId, HostEvent, NestedWindowConfig};

/// While hidden, commit about once per this interval.
const HIDDEN_INTERVAL: Duration = Duration::from_secs(1);
/// A frame callback outstanding this long counts as done.
const STARVATION: Duration = Duration::from_secs(1);

/// Combines the window state and the frame clock of the host window.
#[derive(Debug)]
pub(crate) struct NestedOutputDriver {
    window: WindowState,
    clock: HostFrameClock,
}

/// The result of a host event.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DriverUpdate {
    /// The new geometry, if it changed. Any change is full damage, even when `buffer_px`
    /// and the scale stay the same (only `host_logical` moved, as rounding at small scales
    /// or the size limit allow): only a buffer commit acks a configure of a new size.
    pub(crate) geometry: Option<HostGeometry>,
    pub(crate) pacing: ClockActions,
    /// A buffer the host released.
    pub(crate) released: Option<HostBufferId>,
    /// The host asked to close the window. The pacing is then empty: the app stops.
    pub(crate) close: bool,
}

/// How a present attempt ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PresentResultKind {
    Committed,
    Skipped,
    Exhausted,
    /// Nothing was committed and the attempt should be retried later (a render or
    /// allocation failure).
    Failed,
}

impl NestedOutputDriver {
    /// A driver for a window opened with `cfg`.
    ///
    /// # Panics
    /// If `cfg.initial` is empty.
    pub(crate) fn new(cfg: &NestedWindowConfig, max_px: u32) -> Self {
        Self {
            window: WindowState::new(cfg, max_px),
            clock: HostFrameClock::new(HIDDEN_INTERVAL, STARVATION),
        }
    }

    /// Applies a host event.
    pub(crate) fn on_host_event(&mut self, ev: HostEvent, now: MonoTime) -> DriverUpdate {
        let mut update = DriverUpdate {
            geometry: None,
            pacing: self.clock.handle(ClockEvent::Poll, now),
            released: None,
            close: false,
        };
        match ev {
            HostEvent::Configure {
                serial,
                width,
                height,
            } => {
                update.geometry = self.window.on_configure(serial, width, height);
                update.pacing = self.clock.handle(ClockEvent::Configure, now);
            }
            HostEvent::PreferredScale(scale) => {
                update.geometry = self.window.on_preferred_scale(scale);
                if update.geometry.is_some() {
                    update.pacing = self.clock.handle(ClockEvent::Damage, now);
                }
            }
            HostEvent::Entered { output } => {
                self.window.on_enter(output);
                let visible = ClockEvent::Visibility(self.window.visible());
                update.pacing = self.clock.handle(visible, now);
            }
            HostEvent::Left { output } => {
                self.window.on_leave(output);
                let visible = ClockEvent::Visibility(self.window.visible());
                update.pacing = self.clock.handle(visible, now);
            }
            HostEvent::FrameDone => update.pacing = self.clock.handle(ClockEvent::FrameDone, now),
            HostEvent::Released(id) => {
                update.released = Some(id);
                update.pacing = self.clock.handle(ClockEvent::BufferReleased, now);
            }
            HostEvent::CloseRequested => {
                update.close = true;
                update.pacing = ClockActions::default();
            }
        }
        if let Some(g) = &update.geometry {
            tracing::debug!(
                width = g.host_logical.w(),
                height = g.host_logical.h(),
                scale = g.host_scale.as_f64(),
                buffer_width = g.buffer_px.w(),
                buffer_height = g.buffer_px.h(),
                "host window geometry changed"
            );
        }
        update
    }

    /// Something was damaged.
    pub(crate) fn on_damage(&mut self, now: MonoTime) -> ClockActions {
        self.clock.handle(ClockEvent::Damage, now)
    }

    /// The host presented a frame at `at`, with its refresh (zero if it told none). It moves
    /// the targets of the next renders only (ADR-006): the host's frame dones pace.
    pub(crate) fn on_host_presented(
        &mut self,
        at: MonoTime,
        refresh: Duration,
        now: MonoTime,
    ) -> ClockActions {
        let refresh = Some(refresh).filter(|r| !r.is_zero());
        self.clock.handle(ClockEvent::Shown { at, refresh }, now)
    }

    /// A client requested a frame callback.
    pub(crate) fn on_client_frame_request(&mut self, now: MonoTime) -> ClockActions {
        self.clock.handle(ClockEvent::FrameRequested, now)
    }

    /// The pacing timer fired.
    pub(crate) fn on_timer(&mut self, now: MonoTime) -> ClockActions {
        self.clock.handle(ClockEvent::Timer, now)
    }

    /// The plan of the next buffer commit (`WindowState::plan_commit`).
    pub(crate) fn commit_plan(&self) -> CommitPlan {
        self.window.plan_commit()
    }

    /// Records the end of a present attempt made with `plan`. Committed settles the ack;
    /// Skipped offers the state-only ack as a commit without a buffer; Exhausted waits for
    /// a release; Failed keeps everything pending and retries from the timer, with a delay
    /// that grows with [`consecutive_failures`](Self::consecutive_failures).
    pub(crate) fn after_present(
        &mut self,
        r: PresentResultKind,
        plan: &CommitPlan,
        now: MonoTime,
    ) -> ClockActions {
        let outcome = match r {
            PresentResultKind::Committed => {
                self.window.committed(plan);
                PresentOutcome::Queued
            }
            PresentResultKind::Skipped => PresentOutcome::Unchanged {
                ack: self.window.bufferless_ack(),
            },
            PresentResultKind::Exhausted => PresentOutcome::Exhausted,
            PresentResultKind::Failed => PresentOutcome::Failed,
        };
        self.clock.handle(ClockEvent::Presented(outcome), now)
    }

    /// How many presents in a row failed; the app ends the session past its bound.
    pub(crate) fn consecutive_failures(&self) -> u32 {
        self.clock.consecutive_failures()
    }

    /// True while there is work for a frame: damage to draw, or clients waiting for a
    /// frame callback.
    pub(crate) fn has_work(&self) -> bool {
        self.clock.has_work()
    }

    /// Call after the app sent a commit without a buffer.
    pub(crate) fn bufferless_committed(&mut self, ack: Option<u32>) {
        self.window.bufferless_committed(ack);
    }

    /// The current geometry.
    pub(crate) fn geometry(&self) -> &HostGeometry {
        self.window.current()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_geom::{OutputLogical, Scale120, Size};
    use koke_time::MonoTime;
    use koke_timing::BufferlessCommit;

    use tracing::Level;

    use super::*;
    use crate::backend::nested::HostOutputKey;
    use crate::testkit::log_capture::capture;

    const MAX: u32 = 8192;

    fn ms(n: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(n))
    }

    fn logical(w: i32, h: i32) -> Size<i32, OutputLogical> {
        Size::new(w, h).unwrap()
    }

    fn config() -> NestedWindowConfig {
        NestedWindowConfig {
            title: "kokeWM nested".into(),
            app_id: "kokewm-nested".into(),
            initial: logical(1280, 800),
            request_ssd: true,
        }
    }

    fn configure(serial: u32, width: i32, height: i32) -> HostEvent {
        HostEvent::Configure {
            serial,
            width,
            height,
        }
    }

    /// Mapped at 1280x800 (serial 1 acked at 0 ms), frame done, visible, idle.
    fn mapped() -> NestedOutputDriver {
        let mut d = NestedOutputDriver::new(&config(), MAX);
        assert!(
            d.on_host_event(configure(1, 0, 0), ms(0))
                .pacing
                .render
                .is_some()
        );
        let plan = d.commit_plan();
        assert_eq!(plan.ack, Some(1));
        d.after_present(PresentResultKind::Committed, &plan, ms(0));
        d.on_host_event(HostEvent::FrameDone, ms(10));
        d.on_host_event(
            HostEvent::Entered {
                output: HostOutputKey(1),
            },
            ms(10),
        );
        d
    }

    /// ADR-006: the host's presentation goes to the clock as the time its frame was seen,
    /// which the next render targets the host's refresh after; it does not pace.
    #[test]
    fn a_host_presentation_moves_the_targets_and_does_not_pace() {
        let mut d = mapped();
        assert!(d.on_damage(ms(20)).render.is_some());
        let plan = d.commit_plan();
        d.after_present(PresentResultKind::Committed, &plan, ms(20));
        d.on_damage(ms(21));
        let p = d.on_host_presented(ms(30), Duration::from_millis(8), ms(31));
        assert!(
            p.render.is_none() && !p.send_client_frames,
            "the frame done is still awaited: {p:?}"
        );
        let u = d.on_host_event(HostEvent::FrameDone, ms(31));
        assert_eq!(u.pacing.render, Some(ms(38)));

        let plan = d.commit_plan();
        d.after_present(PresentResultKind::Committed, &plan, ms(31));
        d.on_host_presented(ms(38), Duration::ZERO, ms(39));
        d.on_host_event(HostEvent::FrameDone, ms(39));
        assert_eq!(
            d.on_damage(ms(40)).render,
            ms(38).checked_add(Duration::from_nanos(16_666_667)),
            "a zero refresh is none told: 1/60 s"
        );
    }

    #[test]
    fn driver_reports_pending_work() {
        let mut d = mapped();
        assert!(!d.has_work());
        assert!(d.on_damage(ms(20)).render.is_some());
        assert!(d.has_work());
        let plan = d.commit_plan();
        d.after_present(PresentResultKind::Committed, &plan, ms(20));
        assert!(!d.has_work());
        d.on_client_frame_request(ms(22));
        assert!(d.has_work());
    }

    #[test]
    fn driver_routes_released_and_close() {
        let mut d = mapped();
        assert!(d.on_damage(ms(20)).render.is_some());
        d.after_present(PresentResultKind::Exhausted, &d.commit_plan(), ms(20));

        let u = d.on_host_event(HostEvent::Released(HostBufferId(4)), ms(30));
        assert_eq!(u.released, Some(HostBufferId(4)));
        assert!(!u.close);
        assert_eq!(u.geometry, None);
        assert!(
            u.pacing.render.is_some(),
            "the release frees a slot for the pending damage"
        );

        let u = d.on_host_event(HostEvent::CloseRequested, ms(40));
        assert!(u.close);
        assert_eq!(u.released, None);
        assert!(u.pacing.render.is_none());
    }

    #[test]
    fn configure_reports_geometry_and_forces_render() {
        let mut d = mapped();
        assert!(d.on_damage(ms(20)).render.is_some());
        let plan = d.commit_plan();
        d.after_present(PresentResultKind::Committed, &plan, ms(20));

        let u = d.on_host_event(configure(2, 1920, 1080), ms(25));
        assert_eq!(u.geometry.unwrap().host_logical, logical(1920, 1080));
        assert!(
            u.pacing.render.is_some(),
            "answered while a frame callback is outstanding"
        );
        assert_eq!(d.geometry().host_logical, logical(1920, 1080));
        let plan = d.commit_plan();
        assert_eq!(plan.ack, Some(2));
        assert_eq!(plan.viewport_dst, logical(1920, 1080));
    }

    #[test]
    fn geometry_changes_are_logged() {
        let mut d = mapped();

        let (_, events) = capture(|| {
            d.on_host_event(
                HostEvent::PreferredScale(Scale120::from_wire(180).unwrap()),
                ms(20),
            );
            d.on_host_event(
                HostEvent::PreferredScale(Scale120::from_wire(180).unwrap()),
                ms(21),
            );
        });

        let [change] = events.lines("host window geometry changed")[..] else {
            panic!("only the change is logged: {events:?}");
        };
        assert_eq!(change.level, Level::DEBUG);
        for (field, value) in [
            ("width", "1280"),
            ("height", "800"),
            ("scale", "1.5"),
            ("buffer_width", "1920"),
            ("buffer_height", "1200"),
        ] {
            assert_eq!(change.field(field), Some(value), "{field}");
        }
    }

    #[test]
    fn scale_change_redraws() {
        let mut d = mapped();
        let u = d.on_host_event(
            HostEvent::PreferredScale(Scale120::from_wire(180).unwrap()),
            ms(20),
        );
        assert_eq!(
            u.geometry.unwrap().buffer_px,
            Size::new(1920, 1200).unwrap()
        );
        assert!(u.pacing.render.is_some());

        let u = d.on_host_event(
            HostEvent::PreferredScale(Scale120::from_wire(180).unwrap()),
            ms(21),
        );
        assert_eq!(u.geometry, None);
    }

    #[test]
    fn skipped_present_offers_state_only_ack() {
        let mut d = mapped();
        assert!(
            d.on_host_event(configure(2, 1280, 800), ms(20))
                .pacing
                .render
                .is_some()
        );
        let plan = d.commit_plan();
        let p = d.after_present(PresentResultKind::Skipped, &plan, ms(21));
        assert_eq!(p.bufferless_commit, BufferlessCommit::Ack(2));
        d.bufferless_committed(Some(2));
        assert_eq!(d.commit_plan().ack, None);
    }

    #[test]
    fn leaving_every_output_throttles() {
        let mut d = mapped();
        d.on_host_event(
            HostEvent::Left {
                output: HostOutputKey(1),
            },
            ms(20),
        );
        let p = d.on_damage(ms(30));
        assert!(p.render.is_none());
        assert_eq!(p.timer, Some(ms(1000)));
        assert!(d.on_timer(ms(1000)).render.is_some());
    }

    #[test]
    fn client_frame_request_while_idle_attempts_a_render() {
        let mut d = mapped();
        assert!(d.on_client_frame_request(ms(20)).render.is_some());
        let p = d.after_present(PresentResultKind::Skipped, &d.commit_plan(), ms(21));
        assert_eq!(p.bufferless_commit, BufferlessCommit::FrameOnly);
        d.bufferless_committed(None);
        assert!(
            d.on_host_event(HostEvent::FrameDone, ms(30))
                .pacing
                .send_client_frames
        );
    }

    #[test]
    fn failed_present_is_retried_from_the_timer() {
        let mut d = mapped();
        assert!(d.on_damage(ms(20)).render.is_some());
        let p = d.after_present(PresentResultKind::Failed, &d.commit_plan(), ms(21));
        assert!(p.render.is_none(), "no retry in a hot loop");
        assert_eq!(d.consecutive_failures(), 1);
        let retry = p.timer.expect("a retry timer");
        let p = d.on_timer(retry);
        assert!(p.render.is_some() && p.send_client_frames);
        let plan = d.commit_plan();
        d.after_present(PresentResultKind::Committed, &plan, retry);
        assert_eq!(d.consecutive_failures(), 0);
    }

    #[test]
    fn failed_present_keeps_the_ack_for_the_retry() {
        let mut d = mapped();
        assert!(
            d.on_host_event(configure(2, 1920, 1080), ms(20))
                .pacing
                .render
                .is_some()
        );
        let plan = d.commit_plan();
        let p = d.after_present(PresentResultKind::Failed, &plan, ms(21));
        assert_eq!(p.bufferless_commit, BufferlessCommit::None);
        assert_eq!(d.commit_plan(), plan, "nothing settled");
        let retry = p.timer.expect("a retry timer");
        assert!(
            d.on_timer(retry).render.is_some(),
            "the configure is still answered"
        );
        d.after_present(PresentResultKind::Committed, &plan, retry);
        assert_eq!(d.commit_plan().ack, None);
    }

    #[test]
    fn failed_state_only_answer_is_retried_as_a_bufferless_ack() {
        let mut d = mapped();
        assert!(
            d.on_host_event(configure(2, 1280, 800), ms(20))
                .pacing
                .render
                .is_some()
        );
        let p = d.after_present(PresentResultKind::Failed, &d.commit_plan(), ms(21));
        assert_eq!(p.bufferless_commit, BufferlessCommit::None);
        let retry = p.timer.expect("a retry timer");
        assert!(d.on_timer(retry).render.is_some());
        let p = d.after_present(PresentResultKind::Skipped, &d.commit_plan(), retry);
        assert_eq!(p.bufferless_commit, BufferlessCommit::Ack(2));
        assert_eq!(d.consecutive_failures(), 0);
    }

    #[test]
    fn skipped_present_never_acks_a_pending_resize() {
        let mut d = mapped();
        d.on_host_event(configure(2, 1280, 800), ms(20));
        let u = d.on_host_event(configure(3, 1920, 1080), ms(20));
        assert!(u.geometry.is_some() && u.pacing.render.is_some());
        // The app lost the damage of the resize: nothing drawn.
        let p = d.after_present(PresentResultKind::Skipped, &d.commit_plan(), ms(21));
        assert_eq!(
            p.bufferless_commit,
            BufferlessCommit::Ack(2),
            "only the configure of the surface's size"
        );
        d.bufferless_committed(Some(2));
        assert_eq!(
            d.on_host_event(HostEvent::FrameDone, ms(30)).pacing.timer,
            None
        );

        assert!(
            d.on_host_event(configure(4, 0, 0), ms(40))
                .pacing
                .render
                .is_some()
        );
        let p = d.after_present(PresentResultKind::Skipped, &d.commit_plan(), ms(41));
        assert_eq!(p.bufferless_commit, BufferlessCommit::None);

        assert!(d.on_damage(ms(50)).render.is_some());
        let plan = d.commit_plan();
        assert_eq!(plan.ack, Some(4));
        assert_eq!(plan.viewport_dst, logical(1920, 1080));
    }

    mod invariants {
        use std::collections::VecDeque;

        use koke_timing::ClockActions;
        use proptest::prelude::*;

        use super::*;

        #[derive(Clone, Debug)]
        enum Op {
            Configure {
                w: i32,
                h: i32,
            },
            Scale(u32),
            Enter(u32),
            Leave(u32),
            FrameDone,
            Release,
            Damage,
            ClientFrameRequest,
            Advance(u64),
            /// The next this many present attempts fail.
            Fail(u32),
            /// The next present finds nothing to draw: the app drops its pending damage,
            /// even that of a resize, as a damage tracker that sees no change would.
            DropDamage,
        }

        fn op() -> impl Strategy<Value = Op> {
            let edge = prop::sample::select(vec![0, 100, 200]);
            prop_oneof![
                2 => (edge.clone(), edge).prop_map(|(w, h)| Op::Configure { w, h }),
                1 => prop::sample::select(vec![120u32, 180, 240]).prop_map(Op::Scale),
                1 => (1u32..=2).prop_map(Op::Enter),
                1 => (1u32..=2).prop_map(Op::Leave),
                3 => Just(Op::FrameDone),
                2 => Just(Op::Release),
                3 => Just(Op::Damage),
                2 => Just(Op::ClientFrameRequest),
                2 => (1u64..1500).prop_map(Op::Advance),
                1 => (1u32..=4).prop_map(Op::Fail),
                1 => Just(Op::DropDamage),
            ]
        }

        /// A configure sent by the host model.
        #[derive(Clone, Copy, Debug)]
        struct Sent {
            serial: u32,
            arrival: u64,
            /// The logical size the reducer must resolve it to.
            size: (i32, i32),
        }

        const SLOTS: usize = 3;

        /// The driver inside a model world: a wlroots-like host (`configure_list`, fatal
        /// acks of unknown serials, buffers held until release) and an app that obeys every
        /// pacing decision.
        struct World {
            driver: NestedOutputDriver,
            now: MonoTime,
            timer: Option<MonoTime>,
            // Host.
            configure_list: VecDeque<Sent>,
            next_serial: u32,
            arrivals: u64,
            last_acked_arrival: Option<u64>,
            callback_outstanding: bool,
            held: VecDeque<HostBufferId>,
            next_buffer: u32,
            entered: Vec<u32>,
            buffer_committed: bool,
            acked_any: bool,
            // The size the reducer should resolve the next zero edge from.
            target: (i32, i32),
            // The logical size of the last committed buffer.
            surface: Option<(i32, i32)>,
            // App.
            free_slots: usize,
            damaged: bool,
            client_requests: bool,
            fail_next: u32,
            drop_next: bool,
            /// Damage was dropped while a configure of another size was pending, and no
            /// buffer was committed since: that configure waits for new damage.
            dropped_resize: bool,
            /// A present failed and none succeeded since: the driver retries from its timer.
            retrying: bool,
            /// When a present failed while clients awaited frame callbacks, until they get
            /// them.
            failed_with_requests: Option<MonoTime>,
            // Invariant bookkeeping.
            configure_unanswered: bool,
            /// The last commit, configure answers included, awaits its frame done.
            awaiting_frame_done: bool,
            bufferless_commits: u64,
            act_depth: u32,
        }

        impl World {
            fn new() -> Self {
                World {
                    driver: NestedOutputDriver::new(&config(), MAX),
                    now: MonoTime::ORIGIN,
                    timer: None,
                    configure_list: VecDeque::new(),
                    // Serials wrap around during the run.
                    next_serial: u32::MAX - 5,
                    arrivals: 0,
                    last_acked_arrival: None,
                    callback_outstanding: false,
                    held: VecDeque::new(),
                    next_buffer: 0,
                    entered: Vec::new(),
                    buffer_committed: false,
                    acked_any: false,
                    target: (1280, 800),
                    surface: None,
                    free_slots: SLOTS,
                    // The first frame is always fully damaged.
                    damaged: true,
                    client_requests: false,
                    fail_next: 0,
                    drop_next: false,
                    dropped_resize: false,
                    retrying: false,
                    failed_with_requests: None,
                    configure_unanswered: false,
                    awaiting_frame_done: false,
                    bufferless_commits: 0,
                    act_depth: 0,
                }
            }

            fn idle(&self) -> bool {
                !self.damaged
                    && !self.client_requests
                    && !self.configure_unanswered
                    && self.configure_list.is_empty()
            }

            fn apply(&mut self, op: &Op) -> Result<(), TestCaseError> {
                let idle_before = self.idle();
                let commits_before = self.total_commits_marker();
                match *op {
                    Op::Configure { w, h } => {
                        let resolve = |e: i32, prev: i32| if e > 0 { e } else { prev };
                        let size = (resolve(w, self.target.0), resolve(h, self.target.1));
                        self.target = size;
                        let serial = self.next_serial;
                        self.next_serial = serial.wrapping_add(1);
                        self.arrivals += 1;
                        self.configure_list.push_back(Sent {
                            serial,
                            arrival: self.arrivals,
                            size,
                        });
                        self.configure_unanswered = true;
                        let u = self.driver.on_host_event(
                            HostEvent::Configure {
                                serial,
                                width: w,
                                height: h,
                            },
                            self.now,
                        );
                        if u.geometry.is_some() {
                            self.damaged = true;
                        }
                        self.act(u.pacing)?;
                    }
                    Op::Scale(wire) => {
                        let s = Scale120::from_wire(wire).unwrap();
                        let u = self
                            .driver
                            .on_host_event(HostEvent::PreferredScale(s), self.now);
                        if u.geometry.is_some() {
                            self.damaged = true;
                        }
                        self.act(u.pacing)?;
                    }
                    Op::Enter(o) => {
                        if !self.entered.contains(&o) {
                            self.entered.push(o);
                        }
                        let ev = HostEvent::Entered {
                            output: HostOutputKey(o),
                        };
                        let u = self.driver.on_host_event(ev, self.now);
                        self.act(u.pacing)?;
                    }
                    Op::Leave(o) => {
                        self.entered.retain(|&e| e != o);
                        let ev = HostEvent::Left {
                            output: HostOutputKey(o),
                        };
                        let u = self.driver.on_host_event(ev, self.now);
                        self.act(u.pacing)?;
                    }
                    Op::FrameDone => {
                        // Outstanding or not: Wayfire sends early frame dones.
                        let awaited_damage = self.callback_outstanding
                            && self.damaged
                            && !self.entered.is_empty()
                            && self.free_slots > 0
                            && self.acked_any
                            && !self.retrying
                            && self.fail_next == 0
                            && !self.drop_next;
                        let buffers_before = self.next_buffer;
                        self.callback_outstanding = false;
                        self.awaiting_frame_done = false;
                        let u = self.driver.on_host_event(HostEvent::FrameDone, self.now);
                        prop_assert!(u.pacing.send_client_frames);
                        self.act(u.pacing)?;
                        if awaited_damage {
                            prop_assert_eq!(
                                self.next_buffer,
                                buffers_before + 1,
                                "damage that waited for the frame done renders once"
                            );
                        }
                    }
                    Op::Release => {
                        if let Some(id) = self.held.pop_front() {
                            self.free_slots += 1;
                            let u = self.driver.on_host_event(HostEvent::Released(id), self.now);
                            prop_assert_eq!(u.released, Some(id));
                            self.act(u.pacing)?;
                        }
                    }
                    Op::Damage => {
                        self.damaged = true;
                        let p = self.driver.on_damage(self.now);
                        self.act(p)?;
                    }
                    Op::ClientFrameRequest => {
                        self.client_requests = true;
                        let p = self.driver.on_client_frame_request(self.now);
                        self.act(p)?;
                    }
                    Op::Advance(ms) => {
                        self.now = self.now.checked_add(Duration::from_millis(ms)).unwrap();
                        self.fire_timer()?;
                        if let Some(failed) = self.failed_with_requests {
                            prop_assert!(
                                self.now < failed.checked_add(STARVATION).unwrap(),
                                "clients wait longer than the starvation bound after a \
                                 failed present"
                            );
                        }
                    }
                    Op::Fail(n) => self.fail_next = n,
                    Op::DropDamage => self.drop_next = true,
                }
                if idle_before
                    && matches!(
                        op,
                        Op::FrameDone | Op::Release | Op::Enter(_) | Op::Leave(_) | Op::Advance(_)
                    )
                {
                    prop_assert_eq!(
                        self.total_commits_marker(),
                        commits_before,
                        "an idle driver commits nothing on {:?}",
                        op
                    );
                }
                Ok(())
            }

            fn total_commits_marker(&self) -> (u32, u64) {
                (self.next_buffer, self.bufferless_commits)
            }

            /// Fires the timer while it is due, as an event loop fires an overdue timer.
            fn fire_timer(&mut self) -> Result<(), TestCaseError> {
                for _ in 0..8 {
                    let Some(t) = self.timer.filter(|&t| t <= self.now) else {
                        return Ok(());
                    };
                    self.timer = None;
                    let p = self.driver.on_timer(self.now);
                    if p.send_client_frames {
                        // Starvation or a retry: treated as a frame done.
                        self.awaiting_frame_done = false;
                    }
                    self.act(p)?;
                    prop_assert!(
                        self.timer != Some(t),
                        "the timer fired at {:?} is armed again",
                        t
                    );
                }
                prop_assert!(false, "the timer keeps firing without time passing");
                Ok(())
            }

            fn act(&mut self, p: ClockActions) -> Result<(), TestCaseError> {
                self.act_depth += 1;
                prop_assert!(self.act_depth < 8, "the decisions loop without an event");
                let result = self.act_once(p);
                self.act_depth -= 1;
                result
            }

            fn act_once(&mut self, p: ClockActions) -> Result<(), TestCaseError> {
                // Here a timer fires as soon as it is due, so a due one is a stale deadline.
                prop_assert!(
                    p.timer.is_none_or(|t| t > self.now),
                    "a decision at {:?} arms an already due timer: {:?}",
                    self.now,
                    p
                );
                self.timer = p.timer;
                if p.send_client_frames {
                    self.client_requests = false;
                    self.failed_with_requests = None;
                }
                match p.bufferless_commit {
                    BufferlessCommit::None => {}
                    BufferlessCommit::FrameOnly => self.bufferless_commit(None)?,
                    BufferlessCommit::Ack(serial) => self.bufferless_commit(Some(serial))?,
                }
                if self.idle() && !self.awaiting_frame_done {
                    // P3: with nothing to do and no frame callback outstanding, the loop
                    // sleeps until the next event.
                    prop_assert!(
                        p.render.is_none() && p.timer.is_none(),
                        "an idle driver asks for {:?}",
                        p
                    );
                }
                if p.render.is_some() {
                    self.present()?;
                }
                Ok(())
            }

            fn present(&mut self) -> Result<(), TestCaseError> {
                let plan = self.driver.commit_plan();
                let kind = if self.free_slots == 0 {
                    PresentResultKind::Exhausted
                } else if self.fail_next > 0 {
                    self.fail_next -= 1;
                    if self.client_requests {
                        self.failed_with_requests.get_or_insert(self.now);
                    }
                    self.retrying = true;
                    PresentResultKind::Failed
                } else if self.drop_next {
                    self.drop_next = false;
                    self.damaged = false;
                    if self
                        .configure_list
                        .iter()
                        .any(|c| Some(c.size) != self.surface)
                    {
                        self.dropped_resize = true;
                    }
                    PresentResultKind::Skipped
                } else if self.damaged {
                    self.buffer_commit(&plan)?;
                    PresentResultKind::Committed
                } else {
                    PresentResultKind::Skipped
                };
                if matches!(
                    kind,
                    PresentResultKind::Committed | PresentResultKind::Skipped
                ) {
                    self.retrying = false;
                }
                let p = self.driver.after_present(kind, &plan, self.now);
                self.act(p)?;
                if kind == PresentResultKind::Skipped {
                    // Answered, with a commit without a buffer or with nothing.
                    self.configure_unanswered = false;
                }
                Ok(())
            }

            fn buffer_commit(&mut self, plan: &CommitPlan) -> Result<(), TestCaseError> {
                let dst = (plan.viewport_dst.w(), plan.viewport_dst.h());
                if let Some(serial) = plan.ack {
                    self.host_ack(serial, dst)?;
                }
                prop_assert!(
                    self.acked_any,
                    "a buffer is attached before any configure is acked"
                );
                prop_assert_eq!(
                    dst,
                    self.target,
                    "the viewport follows the latest configure"
                );
                self.surface = Some(dst);
                self.buffer_committed = true;
                self.free_slots -= 1;
                self.held.push_back(HostBufferId(self.next_buffer));
                self.next_buffer += 1;
                self.damaged = false;
                self.dropped_resize = false;
                self.committed()
            }

            fn bufferless_commit(&mut self, ack: Option<u32>) -> Result<(), TestCaseError> {
                if let Some(serial) = ack {
                    let surface = self.surface;
                    prop_assert!(
                        surface.is_some(),
                        "a bufferless ack before the first buffer"
                    );
                    self.host_ack(serial, surface.unwrap())?;
                }
                self.driver.bufferless_committed(ack);
                self.bufferless_commits += 1;
                self.committed()
            }

            /// Bookkeeping common to every commit.
            fn committed(&mut self) -> Result<(), TestCaseError> {
                self.callback_outstanding = true;
                prop_assert!(
                    !self.awaiting_frame_done || self.configure_unanswered,
                    "a commit before the previous one's frame done answers no new configure"
                );
                self.configure_unanswered = false;
                self.awaiting_frame_done = true;
                if let Some(surface) = self.surface {
                    prop_assert!(
                        self.configure_list.iter().all(|c| c.size != surface),
                        "a state-only configure is left unacked after a commit"
                    );
                }
                Ok(())
            }

            /// wlroots' `xdg_surface.ack_configure`: an unknown serial is fatal; older
            /// configures are discarded. `surface` is the logical size the commit carrying
            /// the ack gives the surface; it must be the acked size.
            fn host_ack(&mut self, serial: u32, surface: (i32, i32)) -> Result<(), TestCaseError> {
                let position = self.configure_list.iter().position(|c| c.serial == serial);
                prop_assert!(position.is_some(), "acked serial {} is not pending", serial);
                let acked = self.configure_list[position.unwrap()];
                prop_assert_eq!(
                    acked.size,
                    surface,
                    "the ack of serial {} travels with a commit of another size",
                    serial
                );
                if let Some(last) = self.last_acked_arrival {
                    prop_assert!(acked.arrival > last, "acked serials go backwards");
                }
                self.last_acked_arrival = Some(acked.arrival);
                self.configure_list.drain(..=position.unwrap());
                self.acked_any = true;
                Ok(())
            }

            /// Runs the host and the timers until nothing is left to do.
            fn settle(&mut self) -> Result<(), TestCaseError> {
                if self.arrivals == 0 {
                    // Every host answers the initial commit with a configure.
                    self.apply(&Op::Configure { w: 0, h: 0 })?;
                }
                // From here on, the app draws whatever it damages.
                self.drop_next = false;
                if self.dropped_resize {
                    // The app damages again sometime; only that commits the dropped size.
                    self.apply(&Op::Damage)?;
                }
                for _ in 0..20 {
                    // Only the frame dones a real host owes: those of sent commits.
                    if self.callback_outstanding {
                        self.apply(&Op::FrameDone)?;
                    }
                    while !self.held.is_empty() {
                        self.apply(&Op::Release)?;
                    }
                    self.apply(&Op::Advance(1100))?;
                }
                prop_assert!(self.configure_list.is_empty(), "configures left unacked");
                prop_assert!(!self.damaged, "damage never rendered");
                prop_assert!(
                    !self.client_requests,
                    "client frame requests never answered"
                );
                Ok(())
            }
        }

        proptest! {
            #[test]
            fn pacing_and_ack_invariants_hold(ops in prop::collection::vec(op(), 1..80)) {
                let mut world = World::new();
                for op in &ops {
                    world.apply(op)?;
                }
                world.settle()?;
            }
        }
    }
}
