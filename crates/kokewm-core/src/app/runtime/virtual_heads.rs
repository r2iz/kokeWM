// SPDX-License-Identifier: GPL-3.0-or-later
//! The virtual outputs' heads (ADR-051): what draws the outputs `app::virtual_outputs` wants,
//! on the runtime's own renderer, the same under every backend.
//!
//! Each draws into buffers of its own that nobody scans out (`output::headless`), paced by a
//! `VblankClock` on the synthetic vblanks of its refresh (`backend::headless`), one flip
//! pending at most; its captures, the lock and what is hidden from captures go the way of any
//! output's (`Runtime::scene_at`, `OutputRenderState::present`,
//! `Runtime::draw_redacted_captures`). A render starts as soon as its clock asks: nobody sees
//! the output but through a capture. No KMS is touched, so they go on while the session's VT is
//! away.
//!
//! A backend's loop calls, in each iteration:
//!
//! 1. [`Runtime::follow_virtual_outputs`], before it takes the redraw requests: the outputs
//!    come, change and go as wanted;
//! 2. [`Runtime::virtual_outputs_asked`], with the requests;
//! 3. [`Runtime::draw_virtual_outputs`], after its own outputs, while it may draw;
//! 4. [`Runtime::virtual_outputs_deadline`], for the timer that ends in
//!    [`Runtime::virtual_outputs_due`].
//!
//! With no virtual output, none of them does anything.

use std::time::Duration;

use koke_geom::OutputFrame;
use koke_gpu::GpuError;
use koke_resource::census::Tracked;
use koke_resource::retire::GpuPoint;
use koke_time::{Clock as _, MonoTime};
use koke_timing::{
    ClockActions, ClockEvent, FlipAlarm, FlipLimits, FrameClock as _, PresentOutcome, VblankClock,
};
use smithay::backend::renderer::utils::Buffer;
use smithay::output::Mode as SmithayMode;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;

use super::Runtime;
use crate::app::State;
use crate::app::capture::redacted::DrawnAs;
use crate::app::census_keys::{OUTPUT_GLOBALS, VIRTUAL_OUTPUTS};
use crate::app::clock_log;
use crate::app::entry::LaunchError;
use crate::app::frame_callbacks::FramePace;
use crate::app::frame_times::RecentFrames;
use crate::app::nested::{HostAllocator, host_allocator_on};
use crate::app::presentation::{Redraw, Shown};
use crate::app::recovery::{RecoveryError, replace_scenes};
use crate::app::redraw::RedrawRequests;
use crate::app::virtual_outputs::{VirtualId, Wanted};
use crate::backend::headless::{Flip, SyntheticVblanks};
use crate::input::OutputId;
use crate::output::configure::Mode;
use crate::output::headless::{OffscreenPresenter, offscreen_format};
use crate::output::render_state::{FrameError, FrameOutcome, InvalidateReason, RENDER_FAILED};
use crate::output::{OutputRenderState, PresentError};
use crate::vk_smithay::{OutputScene, VkRenderer, VkSmithayError};

/// When a pending flip is late (a warning) and when it counts as lost: the output ends then.
const FLIP_LIMITS: FlipLimits = FlipLimits {
    late: Duration::from_secs(1),
    lost: Duration::from_secs(12),
};
/// Presents that may fail in a row before the output ends.
const MAX_CONSECUTIVE_FAILURES: u32 = 8;
/// How long the global of an output that went stays, disabled, before it is destroyed, so that
/// a client's bind racing its removal still finds it.
const GLOBAL_LINGER: Duration = Duration::from_secs(5);

/// The client buffers that submissions sample, each until its point.
type Holds = Vec<(GpuPoint, Vec<Buffer>)>;

/// The heads of the virtual outputs there are, and the globals of those that went.
#[derive(Default)]
pub(super) struct VirtualHeads {
    heads: Vec<VirtualHead>,
    /// The disabled globals, the first to be destroyed first.
    lingering: Vec<(MonoTime, OutputGlobal)>,
}

struct OutputGlobal {
    id: GlobalId,
    _counted: Tracked,
}

struct VirtualHead {
    of: VirtualId,
    /// Its output in the state's outputs.
    id: OutputId,
    mode: Mode,
    output: OutputRenderState<OutputScene, OffscreenPresenter<HostAllocator>>,
    clock: VblankClock,
    /// Its vblanks, and the flip that waits for them.
    vblanks: SyntheticVblanks,
    /// When the frame the clock asks for is seen; `None`: it asks for none.
    target: Option<MonoTime>,
    /// When the clock's timer is due.
    timer: Option<MonoTime>,
    /// The latest scene had the session lock.
    locked_scene: bool,
    /// The pending flip shows the session lock.
    locked_flip: bool,
    /// The GPU times of its frames, which the users' effects are tried by.
    recent: RecentFrames,
    global: OutputGlobal,
    _counted: Tracked,
}

/// Why a virtual output is not made or changed.
#[derive(Debug, thiserror::Error)]
enum HeadError {
    #[error("it does not fit beside the others")]
    NoPlace,
    #[error("the renderer draws no offscreen format")]
    NoFormat,
    #[error("its buffers have no allocator: {0}")]
    Allocator(#[from] LaunchError),
    #[error("its scene cannot be made: {0}")]
    Scene(#[from] VkSmithayError),
}

impl Runtime {
    /// The virtual outputs that are wanted no more go, those that are wanted come, each with
    /// its global, and one wanted in another mode, or that a monitor came near, changes.
    pub(crate) fn follow_virtual_outputs(&mut self) {
        if self.virtual_heads.heads.is_empty() && self.state.virtual_outputs().is_empty() {
            return;
        }
        let now = self.clock.now();
        let wanted: Vec<(VirtualId, Wanted)> = (self.state.virtual_outputs().iter())
            .map(|(of, wanted)| (of, wanted.clone()))
            .collect();
        self.with_virtual_heads(|heads, runtime| {
            let gone: Vec<VirtualHead> = (heads.heads)
                .extract_if(.., |head| wanted.iter().all(|(of, _)| *of != head.of))
                .collect();
            for head in gone {
                heads.let_go(runtime, head, now);
            }
            for (of, wanted) in wanted {
                let followed = match heads.heads.iter_mut().find(|head| head.of == of) {
                    Some(head) => head.follow(runtime, wanted.mode, now),
                    None => VirtualHead::make(runtime, of, &wanted, now)
                        .map(|head| heads.heads.push(head)),
                };
                if let Err(e) = followed {
                    tracing::warn!(output = wanted.name, %e, "no virtual output");
                    runtime.state.virtual_output_failed(of, &e.to_string());
                }
            }
        });
    }

    /// The iteration's requests `redraw` ask the virtual outputs for frames too, all of them
    /// if `rebuilt` (a rebuilt device).
    pub(crate) fn virtual_outputs_asked(&mut self, redraw: &RedrawRequests, rebuilt: bool) {
        let now = self.clock.now();
        for head in &mut self.virtual_heads.heads {
            let id = head.id;
            if rebuilt || redraw.damage_of(id).is_some() || redraw.animating.contains(&id) {
                head.tell(&mut self.state, ClockEvent::Damage, now);
            }
            if redraw.frame_callbacks.contains(&id) {
                head.tell(&mut self.state, ClockEvent::FrameRequested, now);
            }
        }
    }

    /// Draws the frames the virtual outputs' clocks ask for. Returns the client buffers to keep
    /// until the GPU completes the points, and why the GPU failed, if it did.
    pub(crate) fn draw_virtual_outputs(&mut self) -> (Holds, Result<(), GpuError>) {
        let mut holds = Holds::new();
        let drawn = self.with_virtual_heads(|heads, runtime| {
            let mut asked = heads.heads.iter_mut().filter(|head| head.target.is_some());
            asked.try_for_each(|head| head.render(runtime, &mut holds))
        });
        (holds, drawn)
    }

    /// When the virtual outputs are to be looked at next ([`Self::virtual_outputs_due`]).
    pub(crate) fn virtual_outputs_deadline(&self) -> Option<MonoTime> {
        let VirtualHeads { heads, lingering } = &self.virtual_heads;
        let of_heads = heads.iter().flat_map(|head| {
            // A frame asked for since the last draw starts at once.
            let render = head.target.map(|_| self.clock.now());
            [head.vblanks.due(), head.timer, render]
        });
        let globals = lingering.iter().map(|(due, _)| Some(*due));
        of_heads.chain(globals).flatten().min()
    }

    /// The deadline came: the frames whose vblanks passed show, the clocks' timers go off, and
    /// the globals whose time came are destroyed. The iteration it ends with draws.
    pub(crate) fn virtual_outputs_due(&mut self) -> Result<(), GpuError> {
        let now = self.clock.now();
        self.virtual_heads
            .destroy_globals(&self.display.handle(), now);
        if self.virtual_heads.heads.is_empty() {
            return Ok(());
        }
        // A GPU that cannot tell what it completed completed nothing: the flips wait for later
        // vblanks.
        let (completed, told) = match self.completed() {
            Ok(point) => (point, Ok(())),
            Err(e) => (GpuPoint::ZERO, Err(e)),
        };
        self.with_virtual_heads(|heads, runtime| {
            for head in &mut heads.heads {
                if let Some(flip) = head.vblanks.look(now, completed) {
                    head.flipped(runtime, flip, now);
                }
                if head.timer.is_some_and(|at| at <= now) {
                    head.tell(&mut runtime.state, ClockEvent::Timer, now);
                }
            }
        });
        told
    }

    /// The virtual outputs' scenes on the new device `new` (ADR-021).
    pub(crate) fn rebuild_virtual_heads(
        &mut self,
        new: &mut VkRenderer,
    ) -> Result<(), RecoveryError> {
        replace_scenes(
            self.virtual_heads.heads.iter_mut().map(|h| &mut h.output),
            |output| {
                new.create_output_scene(output.mode_size())
                    .map_err(|source| RecoveryError::Scene {
                        output: output.output().name(),
                        source,
                    })
            },
            OutputRenderState::rebuild_device,
        )
    }

    /// The frames that waited for their vblanks were cancelled with the lost device: they
    /// never show, and the next takes their place.
    pub(super) fn abandon_virtual_flips(&mut self) {
        let now = self.clock.now();
        for head in &mut self.virtual_heads.heads {
            if head.abandon_flip(&mut self.state) {
                head.tell(&mut self.state, ClockEvent::FrameDone, now);
            }
        }
    }

    /// The exit: the heads go, with the globals of those that went.
    pub(super) fn drop_virtual_heads(&mut self) {
        self.virtual_heads = VirtualHeads::default();
    }

    /// `f` with the heads taken out of the runtime, which they draw with.
    fn with_virtual_heads<R>(&mut self, f: impl FnOnce(&mut VirtualHeads, &mut Self) -> R) -> R {
        let mut heads = std::mem::take(&mut self.virtual_heads);
        let result = f(&mut heads, self);
        self.virtual_heads = heads;
        result
    }
}

impl VirtualHeads {
    /// The output of `head` goes, its global a while later.
    fn let_go(&mut self, runtime: &mut Runtime, head: VirtualHead, now: MonoTime) {
        runtime.state.remove_output(head.id);
        let display = runtime.display.handle();
        display.disable_global::<State>(head.global.id.clone());
        let due = now.checked_add(GLOBAL_LINGER).unwrap_or(now);
        self.lingering.push((due, head.global));
        tracing::info!(
            output = head.output.output().name(),
            "the virtual output is gone"
        );
    }

    fn destroy_globals(&mut self, display: &DisplayHandle, now: MonoTime) {
        let due = self.lingering.partition_point(|(at, _)| *at <= now);
        for (_, global) in self.lingering.drain(..due) {
            display.remove_global::<State>(global.id);
        }
    }
}

impl VirtualHead {
    /// Makes the head of `wanted` and shows its output to the state and the clients.
    fn make(
        runtime: &mut Runtime,
        of: VirtualId,
        wanted: &Wanted,
        now: MonoTime,
    ) -> Result<Self, HeadError> {
        let mode = wanted.mode;
        let frame = runtime.state.virtual_frame(mode.size, None);
        let frame = frame.ok_or(HeadError::NoPlace)?;
        let format = offscreen_format(&runtime.vk.render_formats()).ok_or(HeadError::NoFormat)?;
        let allocator = host_allocator_on(runtime.vk.gpu().info().render_node)?;
        let scene = runtime.vk.create_output_scene(mode.size)?;
        let output = wanted.output();
        output.change_current_state(Some(smithay_mode(mode)), None, None, None);
        let render = OutputRenderState::new(output, frame, scene, |output| {
            OffscreenPresenter::new(allocator, format, output)
        });
        let global = OutputGlobal {
            id: (render.output()).create_global::<State>(&runtime.display.handle()),
            _counted: runtime.census.track(OUTPUT_GLOBALS),
        };
        let shown = render.output().clone();
        let id = runtime.state.add_virtual_output(of.get(), shown, frame);
        tracing::info!(
            output = wanted.name,
            width = mode.size.w(),
            height = mode.size.h(),
            refresh_mhz = mode.refresh_mhz,
            x = frame.origin().x(),
            "a virtual output"
        );
        let mut head = Self {
            of,
            id,
            mode,
            output: render,
            clock: VblankClock::new(refresh(mode), FLIP_LIMITS),
            vblanks: SyntheticVblanks::new(now, refresh(mode)),
            target: None,
            timer: None,
            locked_scene: false,
            locked_flip: false,
            recent: RecentFrames::default(),
            global,
            _counted: runtime.census.track(VIRTUAL_OUTPUTS),
        };
        head.tell(&mut runtime.state, ClockEvent::Poll, now);
        Ok(head)
    }

    /// The head shows `mode`, apart from the monitors as they are now.
    fn follow(
        &mut self,
        runtime: &mut Runtime,
        mode: Mode,
        now: MonoTime,
    ) -> Result<(), HeadError> {
        let frame = runtime.state.virtual_frame(mode.size, Some(self.id));
        let frame = frame.ok_or(HeadError::NoPlace)?;
        if mode != self.mode {
            self.change_mode(runtime, mode, frame, now)?;
        } else if frame != *self.output.frame() {
            let scene = runtime.vk.create_output_scene(mode.size)?;
            (self.output).reconfigure(frame, scene, InvalidateReason::Moved);
        } else {
            return Ok(());
        }
        runtime.state.output_changed(self.id, frame);
        Ok(())
    }

    fn change_mode(
        &mut self,
        runtime: &mut Runtime,
        mode: Mode,
        frame: OutputFrame,
        now: MonoTime,
    ) -> Result<(), HeadError> {
        let scene = runtime.vk.create_output_scene(mode.size)?;
        self.abandon_flip(&mut runtime.state);
        let output = self.output.output();
        let before = output.current_mode();
        output.change_current_state(Some(smithay_mode(mode)), None, None, None);
        if let Some(before) = before.filter(|before| *before != smithay_mode(mode)) {
            output.delete_mode(before);
        }
        (self.output).reconfigure(frame, scene, InvalidateReason::Resized);
        self.mode = mode;
        self.clock = VblankClock::new(refresh(mode), FLIP_LIMITS);
        self.vblanks = SyntheticVblanks::new(now, refresh(mode));
        self.tell(&mut runtime.state, ClockEvent::Poll, now);
        tracing::info!(
            output = self.output.output().name(),
            width = mode.size.w(),
            height = mode.size.h(),
            refresh_mhz = mode.refresh_mhz,
            "a virtual output changed"
        );
        Ok(())
    }

    /// Tells the clock of `event`, and does what it answers.
    fn tell(&mut self, state: &mut State, event: ClockEvent, now: MonoTime) {
        let actions = self.clock.handle(event, now);
        self.apply(state, actions, now);
    }

    /// Carries out the clock's `actions`: the frame callbacks, the render it asks for, its timer
    /// and the alarm of an overdue flip.
    fn apply(&mut self, state: &mut State, mut actions: ClockActions, now: MonoTime) {
        loop {
            clock_log::write(&actions.diagnostics);
            self.target = actions.render;
            self.timer = actions.timer;
            if let Some(alarm) = actions.alarm {
                self.overdue(state, alarm);
            }
            let pace = FramePace {
                refresh: Some(self.vblanks.refresh()),
                next_flip: Some(
                    actions
                        .render
                        .unwrap_or_else(|| self.clock.next_target(now)),
                ),
            };
            if !actions.send_client_frames || !state.send_frame_callbacks(self.id, now, pace) {
                return;
            }
            // Some surfaces were answered too recently: the clock's next answer is never at
            // once.
            actions = self.clock.handle(ClockEvent::FrameRequested, now);
        }
    }

    fn overdue(&self, state: &mut State, alarm: FlipAlarm) {
        let output = self.output.output().name();
        match alarm {
            FlipAlarm::Late => {
                tracing::warn!(output, "flip pending for {:?}", FLIP_LIMITS.late);
            }
            FlipAlarm::Lost => {
                state.virtual_output_failed(self.of, "a frame did not complete");
            }
        }
    }

    /// Draws the frame the clock asked for.
    fn render(&mut self, runtime: &mut Runtime, holds: &mut Holds) -> Result<(), GpuError> {
        let Some(target) = self.target.take() else {
            return Ok(());
        };
        runtime.state.take_client_commit(self.id);
        let snapshot = runtime.scene_at(self.id, target, &self.output);
        self.locked_scene = snapshot.lock.is_some();
        let t_render = runtime.clock.now();
        let result = self.output.present(&mut runtime.vk, &snapshot, ());
        let (scene, error) = (self.output.scene_mut(), result.as_ref().err());
        runtime.state.aero_frame_done(self.id, scene, error);
        let drew = result.is_ok();
        self.presented(runtime, t_render, result, holds)?;
        if drew && !snapshot.redacted.is_empty() {
            let drawn_as = DrawnAs::of(&self.output);
            holds.extend(runtime.draw_redacted_captures(self.id, drawn_as, &snapshot));
        }
        Ok(())
    }

    /// Hands a present that started at `t_render` to the pacing.
    fn presented(
        &mut self,
        runtime: &mut Runtime,
        t_render: MonoTime,
        result: Result<FrameOutcome, FrameError>,
        holds: &mut Holds,
    ) -> Result<(), GpuError> {
        let now = runtime.clock.now();
        // A fifo barrier the redraw latched clears at the output's next frame.
        let mut latched = false;
        let state = &mut runtime.state;
        let outcome = match result {
            Ok(FrameOutcome::Queued {
                frame,
                client_buffers,
                captures,
                planes: _,
                user_drawn,
            }) => {
                if let Some(point) = frame.gpu_work {
                    holds.push((point, client_buffers));
                    state.effects_submitted(self.id, point, &user_drawn);
                }
                latched = state.output_redrawn(self.id, Redraw::Submitted(frame.id));
                self.locked_flip = self.locked_scene;
                self.recent.queued(frame, t_render, None);
                if let Some(point) = captures {
                    holds.push((point, Vec::new()));
                    self.recent.captured(point, t_render);
                }
                let done = frame.gpu_work.unwrap_or(GpuPoint::ZERO);
                self.vblanks.queued(done, now);
                PresentOutcome::Queued
            }
            Ok(outcome @ (FrameOutcome::Skipped | FrameOutcome::Captured { .. })) => {
                if let FrameOutcome::Captured { point } = outcome {
                    holds.push((point, Vec::new()));
                    state.effects_snapshots_recorded(point, Some(self.id));
                    self.recent.captured(point, t_render);
                }
                latched = state.output_redrawn(self.id, Redraw::Unchanged);
                // The output shows the same as the scene: the last flip's frame.
                if self.locked_scene {
                    state.lock_frame_shown(self.id);
                }
                // Imports during the attempt may have staged uploads that no frame submits.
                runtime.flush_uploads();
                PresentOutcome::Unchanged { ack: None }
            }
            Err(e) => self.present_failed(runtime, e, holds)?,
        };
        self.tell(&mut runtime.state, ClockEvent::Presented(outcome), now);
        if self.clock.consecutive_failures() > MAX_CONSECUTIVE_FAILURES {
            (runtime.state).virtual_output_failed(self.of, "presenting keeps failing");
        }
        if latched {
            self.tell(&mut runtime.state, ClockEvent::FrameRequested, now);
        }
        Ok(())
    }

    /// What a failed present means for the pacing; the frame's client buffers are kept while
    /// the GPU may read them. Fails if the GPU did.
    fn present_failed(
        &self,
        runtime: &mut Runtime,
        e: FrameError,
        holds: &mut Holds,
    ) -> Result<PresentOutcome, GpuError> {
        if let Some(point) = e.hold_point(runtime.last_submitted()) {
            holds.push((point, e.client_buffers));
        }
        let output = self.output.output().name();
        match e.error {
            PresentError::SwapchainExhausted => Ok(PresentOutcome::Exhausted),
            error => {
                if matches!(error, PresentError::Render(_)) {
                    tracing::warn!(output, error = %error.with_causes(), "{RENDER_FAILED}");
                }
                tracing::warn!(output, %error, "presenting a frame failed; retrying");
                runtime.retire()?;
                Ok(PresentOutcome::Failed)
            }
        }
    }

    /// The pending frame flipped as `flip` says: it is shown, its clients' feedback is
    /// presented at the vblank, and the clock goes on.
    fn flipped(&mut self, runtime: &mut Runtime, flip: Flip, now: MonoTime) {
        let Some(frame) = self.output.presenter_mut().flipped() else {
            debug_assert!(false, "a flip without a pending frame");
            return;
        };
        let Flip { vblank, .. } = flip;
        self.recent.settle(|point| runtime.frame_times(point));
        let shown = Shown::synthetic_vblank(vblank.at, self.vblanks.refresh(), vblank.seq);
        let state = &mut runtime.state;
        if std::mem::take(&mut self.locked_flip) {
            state.lock_frame_shown(self.id);
        }
        state.frame_shown(self.id, frame.id, shown);
        state.effects_frames_settled(self.id, &self.recent.take_settled());
        let seen = ClockEvent::Shown {
            at: vblank.at,
            refresh: None,
        };
        self.tell(state, seen, now);
        self.tell(state, ClockEvent::FrameDone, now);
    }

    /// The frame that waits for its vblank never shows; false if none does.
    fn abandon_flip(&mut self, state: &mut State) -> bool {
        let Some(frame) = self.output.presenter_mut().abandon_pending() else {
            return false;
        };
        self.vblanks.abandon();
        self.locked_flip = false;
        state.frame_discarded(self.id, frame.id);
        true
    }
}

/// The time between two frames of `mode`.
fn refresh(mode: Mode) -> Duration {
    Duration::from_nanos(1_000_000_000_000 / u64::from(mode.refresh_mhz.max(1)))
}

fn smithay_mode(mode: Mode) -> SmithayMode {
    SmithayMode {
        size: (mode.size.w(), mode.size.h()).into(),
        refresh: i32::try_from(mode.refresh_mhz).unwrap_or(i32::MAX),
    }
}
