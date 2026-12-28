// SPDX-License-Identifier: GPL-3.0-or-later
//! The headless mode (m3-plan R2): the runtime composed with offscreen outputs, drawn by the
//! real renderer into buffers of their own and flipped at the vblanks of a timer grid
//! (`backend::headless`), with no KMS, seat or host compositor.
//!
//! Start-up (after the signal source, which `app::run` creates first): open the GPU of the
//! first render node and its renderer, create the display, then each output of `--outputs`
//! (`HEADLESS-1`, `HEADLESS-2`, … left to right in that order, top edges at 0) with its
//! global, scene and offscreen presenter (`output::headless`); then listen for clients, start
//! the `--run` ones and the services.
//!
//! Each output is paced by its own `VblankClock` (ADR-006 decision 3) on its synthetic
//! vblanks, one flip pending at most: a frame drawn waits for the first vblank of its grid
//! after it, and flips there once the GPU has finished it (or misses it for a later one).
//! Its renders start as the output's `RenderStarts` plans them (m5a-plan T2, as on the TTY:
//! the start timer wakes the loop for a planned start), which the scheduler's headless A/B
//! switches (`headless_scheduler_ab`).
//! The vblank timer wakes the loop at the earliest vblank a pending flip waits for; a flip
//! shows the frame, presents its clients' feedback at the vblank's time, answers their frame
//! callbacks and draws the damage left. The rest (the deferred requests, the policy, the
//! idle and batch timers, the device-loss recovery, the exit) is as in the other modes.
//!
//! There is no input device: what clients type through a virtual keyboard goes the one input
//! path as in any mode, with the bindings of kokeWM's own keyboard (`ModContext::Tty`). The
//! outputs' configuration, power and color are not changed: kokectl's output requests and
//! the backend's output controls are unsupported.

mod ipc;

#[cfg(test)]
mod bar_pictures;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(test)]
mod tests;

use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

use calloop::{EventLoop, LoopHandle, LoopSignal};
use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_gpu::{DrmNodeId, GpuError};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use koke_time::{Clock as _, MonoTime};
use koke_timing::{
    ClockActions, ClockEvent, FlipAlarm, FlipLimits, FrameClock as _, GenerationChange,
    PresentOutcome, VblankClock, draw_order,
};
use smithay::backend::renderer::utils::Buffer;
use smithay::output::{Mode as SmithayMode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_server::Display;

use super::State;
use super::actions::{self, Launcher};
use super::agent::Authority;
use super::capture::redacted::DrawnAs;
use super::cli::{BackendConfig, LaunchConfig, ValidationMode};
use super::clock::MonotonicClock;
use super::clock_log;
use super::control::{BackendControl, ConfigureMode, ControlError};
use super::deadline::DeadlineTimer;
use super::debug_scene::{DebugScene, PatternColor};
use super::deferred::AppData;
use super::effects::session_trials;
use super::entry::{LaunchError, LaunchErrorKind};
use super::env_import::SessionKind;
use super::frame_callbacks::FramePace;
use super::frame_counts::{Attempt, FrameCounts, IterationAsks};
use super::frame_times::RecentFrames;
use super::nested::{HostAllocator, host_allocator_on};
use super::power::PowerAnswer;
use super::presentation::{Redraw, Shown};
use super::rebuild_host::OutputsRebuild;
use super::recovery::{LostCause, Recovery, RecoveryStep, RenderDeviceFactory};
use super::redraw::{DamageCause, DamageCauses};
use super::render_device::VkRenderDeviceFactory;
use super::render_starts::{FrameStart, RenderStarts, Watch, class_of};
use super::runtime::{AgentChannel, Runtime};
use super::selfcheck::ExitStatus;
use super::stats::{FrameLog, FrameReport, FramesInFlight, StatsOutcome, StatsWriter};
use super::stop::{SessionSignals, SessionStop, Stop};
use super::supervisor::ServiceId;
use crate::backend::headless::{Flip, SyntheticVblanks};
use crate::backend::tty::node::render_nodes;
use crate::config::ModContext;
use crate::elements::scene::SceneSnapshot;
use crate::input::OutputId;
use crate::output::configure::{DesiredColor, HeadId, KmsStep, Mode, Power};
use crate::output::headless::{OffscreenPresenter, offscreen_format};
use crate::output::planes::Capture as PlaneCapture;
use crate::output::render_state::{FrameError, FrameOutcome, RENDER_FAILED};
use crate::output::{OutputRenderState, PresentError};
use crate::vk_smithay::{OutputScene, VkRenderer};

/// The name of the `n`th output (from 1): `HEADLESS-n`, as wlroots names its own.
const OUTPUT_PREFIX: &str = "HEADLESS-";
/// When a pending flip is late (a warning) and when it counts as lost (exit code 4): the
/// TTY's, for a frame the GPU does not finish.
const FLIP_LIMITS: FlipLimits = FlipLimits {
    late: Duration::from_secs(1),
    lost: Duration::from_secs(12),
};
/// The slowest refresh an output may have (mHz; Codex's D3-04): a frame waits up to a whole
/// refresh for its vblank, and [`FLIP_LIMITS`] count from the submit, so the refresh must be
/// well short of `late` (1 Hz would make every frame queued on a vblank late at its flip).
pub(crate) const MIN_REFRESH_MHZ: u32 = 2_000;
/// Presents that may fail in a row before the session ends (PresentFailed).
const MAX_CONSECUTIVE_FAILURES: u32 = 8;
/// Where the GPU nodes are.
const DRI_DIR: &str = "/dev/dri";

/// One offscreen output of `--outputs`: its mode and scale.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HeadlessOutput {
    pub(crate) mode: Mode,
    pub(crate) scale: Scale120,
}

impl HeadlessOutput {
    /// The output of a session that lists none: 1920x1080 at 60 Hz, scale 1.
    pub(crate) fn full_hd() -> Self {
        Self {
            mode: Mode {
                size: Size::new(1920, 1080).expect("a valid size"),
                refresh_mhz: 60_000,
            },
            scale: Scale120::ONE,
        }
    }

    /// The time between two of its vblanks.
    fn refresh(&self) -> Duration {
        Duration::from_nanos(1_000_000_000_000 / u64::from(self.mode.refresh_mhz.max(1)))
    }
}

/// The render state of an offscreen output.
pub(crate) type HeadlessOutputState =
    OutputRenderState<OutputScene, OffscreenPresenter<HostAllocator>>;

/// One offscreen output and its pacing.
struct HeadlessHead {
    /// Its output in the state's outputs.
    id: OutputId,
    name: String,
    output: HeadlessOutputState,
    clock: VblankClock,
    /// Its vblanks, and the flip that waits for them.
    vblanks: SyntheticVblanks,
    /// The target presentation time of the render the latest pacing decision asks for: the
    /// clock's, which its starts plan for.
    render_target: Option<MonoTime>,
    /// When its renders start (m5a-plan T2).
    starts: RenderStarts,
    /// How the frame being drawn started, until its present is handed to the pacing.
    drawing: Option<FrameStart>,
    /// When the clock's timer is due.
    timer: Option<MonoTime>,
    /// The latest scene had the session lock.
    locked_scene: bool,
    /// The pending flip shows the session lock.
    locked_flip: bool,
    stats: Option<FrameLog>,
    /// The latest frames and their GPU pass times (`kokectl debug frames`).
    recent: RecentFrames,
    /// What the iterations asked of the output and what its attempts ended in
    /// (`kokectl debug frames`; `app::frame_counts`).
    counts: FrameCounts,
    /// When the first damage since the output's latest frame began was recorded (the
    /// stats' `t_damage`).
    damage_since: Option<MonoTime>,
}

/// The loop data of the headless mode.
pub(crate) struct HeadlessApp {
    runtime: Runtime,
    /// The outputs, in the order of `--outputs`; the `i`th is head `i`.
    heads: Vec<HeadlessHead>,
    handle: LoopHandle<'static, HeadlessApp>,
    /// The pacing timer, at the earliest of the clocks' timers.
    pacing: DeadlineTimer<HeadlessApp>,
    /// Wakes the loop at the earliest planned start of an output's render (m5a-plan T2).
    start_timer: DeadlineTimer<HeadlessApp>,
    /// Wakes the loop at the earliest vblank a pending flip waits for.
    vblank_timer: DeadlineTimer<HeadlessApp>,
    /// The frames the GPU may still render, for the stats.
    frames_in_flight: FramesInFlight,
    /// What the `--debug-*` flags draw, and when the session started.
    debug: DebugScene,
    started: MonoTime,
    /// Wakes the loop while the debug scene moves.
    animation_timer: DeadlineTimer<HeadlessApp>,
    stop: SessionStop,
    /// The device-loss recovery (ADR-021).
    recovery: Recovery,
    /// Opens the renderer of the next generation after a device loss.
    devices: Box<dyn RenderDeviceFactory<Renderer = VkRenderer>>,
    /// Gives up a rebuild that flips no frame of the new device in time.
    recovery_timer: DeadlineTimer<HeadlessApp>,
    /// `--debug-allow-gpu-lost`: whether `kokectl debug gpu-lost` may inject a loss.
    debug_allow_gpu_lost: bool,
    /// Wakes the loop at once when the end of an iteration left redraw requests.
    wake: LoopSignal,
    /// Wakes the loop for the input's next deadline (a held binding's repeat).
    input_timer: DeadlineTimer<HeadlessApp>,
    /// Wakes the loop when a batch of window operations stops waiting for sizes.
    txn_timer: DeadlineTimer<HeadlessApp>,
    /// Wakes the loop for the fallback's frame callbacks (what no output paces).
    frame_callbacks_timer: DeadlineTimer<HeadlessApp>,
    /// Wakes the loop when an idle notification is due (`after_iteration` sends it).
    idle_timer: DeadlineTimer<HeadlessApp>,
    /// Wakes the loop for the policy (an answer's deadline, a ping).
    policy_timer: DeadlineTimer<HeadlessApp>,
    /// Wakes the loop at the capture engine's deadline (a screen cast's frame).
    capture_timer: DeadlineTimer<HeadlessApp>,
    /// The virtual outputs' next vblank or timer (`runtime::virtual_heads`).
    virtual_outputs_timer: DeadlineTimer<HeadlessApp>,
}

impl HeadlessApp {
    /// Starts the headless mode on the GPU of the render node `node` up to its outputs: the
    /// renderer, the display, each output of `--outputs`, the configuration, and the display
    /// and maintenance sources.
    pub(crate) fn start(
        cfg: &LaunchConfig,
        node: DrmNodeId,
        handle: LoopHandle<'static, HeadlessApp>,
        signal: LoopSignal,
    ) -> Result<Self, LaunchError> {
        let BackendConfig::Headless { outputs } = &cfg.backend else {
            unreachable!("app::run starts the headless mode for --backend headless only");
        };
        let census = Census::default();
        let mut devices = VkRenderDeviceFactory::new(node, &census, cfg);
        let mut vk = devices.open_first()?;
        let render_node = vk.gpu().info().render_node;
        let format = offscreen_format(&vk.render_formats()).ok_or_else(|| {
            LaunchErrorKind::Io(std::io::Error::other(
                "the renderer draws no offscreen format",
            ))
        })?;
        tracing::info!(fourcc = %format.0, modifiers = ?format.1, "offscreen buffer format");

        let display =
            Display::<State>::new().map_err(|e| LaunchErrorKind::Io(std::io::Error::other(e)))?;
        let dh = display.handle();
        let mut state = State::new(&dh, census.clone());
        state
            .advertise_dmabuf(vk.main_device(), &vk.dmabuf_formats())
            .map_err(LaunchErrorKind::Io)?;
        state.offer_explicit_sync_on(render_node);

        let stats = cfg
            .stats
            .as_deref()
            .map(StatsWriter::create)
            .transpose()
            .map_err(LaunchErrorKind::Io)?;
        let now = MonotonicClock.now();
        let mut heads = Vec::with_capacity(outputs.len());
        let mut left = 0;
        for (index, spec) in outputs.iter().enumerate() {
            let name = format!("{OUTPUT_PREFIX}{}", index + 1);
            let frame = OutputFrame::new(
                Point::new(left, 0),
                spec.mode.size,
                spec.scale,
                Transform::Normal,
            )
            .map_err(|e| LaunchErrorKind::Io(std::io::Error::other(e)))?;
            left = frame.logical_rect().right();
            let output = headless_output(&name, spec.mode);
            output.create_global::<State>(&dh);
            let scene = vk
                .create_output_scene(frame.mode_size())
                .map_err(LaunchErrorKind::Renderer)?;
            let alloc = host_allocator_on(render_node)?;
            let render = OutputRenderState::new(output, frame, scene, |output| {
                OffscreenPresenter::new(alloc, format.clone(), output)
            });
            let head = HeadId(u32::try_from(index).expect("a few outputs"));
            let id = state.add_output(render.output().clone(), frame, head);
            let stats = stats.as_ref().and_then(|writer| {
                writer
                    .for_output(&name)
                    .map_err(|e| tracing::warn!(%e, "the output's stats cannot be written"))
                    .ok()
                    .map(FrameLog::new)
            });
            tracing::info!(
                output = %name,
                width = spec.mode.size.w(),
                height = spec.mode.size.h(),
                refresh_mhz = spec.mode.refresh_mhz,
                scale = spec.scale.as_f64(),
                x = frame.origin().x(),
                "an offscreen output"
            );
            heads.push(HeadlessHead {
                id,
                name,
                output: render,
                clock: VblankClock::new(spec.refresh(), FLIP_LIMITS),
                vblanks: SyntheticVblanks::new(now, spec.refresh()),
                render_target: None,
                starts: RenderStarts::default(),
                drawing: None,
                timer: None,
                locked_scene: false,
                locked_flip: false,
                stats,
                recent: RecentFrames::default(),
                counts: FrameCounts::default(),
                damage_since: None,
            });
        }

        let mut runtime = Runtime::new(display, state, vk, census);
        runtime.state_mut().set_font_dir(cfg.font_dir.clone());
        runtime.start_config(&handle, |app| &mut app.runtime, &cfg.dirs, ModContext::Tty)?;
        runtime.state_mut().start_effects(session_trials(cfg));
        runtime.state_mut().place_shader_pipelines(cfg);
        // The default package draws kokeWM's effects (E4) and its overview modes (O4): the
        // built-ins no longer stand in; with no source of effects the transitions are at once
        // (J-5683), and with no declared mode no overview mode opens (m7-plan 4.8).
        runtime
            .state_mut()
            .set_built_ins(crate::app::declared_copy::source::BuiltIns::Retired);
        // kokeWM's copy of the policy's UI (m6-plan U10; `app::ui::last_good`).
        runtime
            .state_mut()
            .start_last_good(cfg.dirs.state.as_deref());
        runtime.insert_display_source(&handle, |app| &mut app.runtime)?;
        runtime.insert_ui_wakes(&handle)?;
        runtime.insert_screenshot_wake(&handle)?;
        runtime.insert_shader_wake(&handle)?;
        Runtime::insert_maintain_timer(&handle, |app| &mut app.runtime, Self::gpu_failed)?;

        let started = runtime.now();
        let mut app = Self {
            runtime,
            heads,
            pacing: DeadlineTimer::new(handle.clone(), Self::on_pacing_timer),
            start_timer: DeadlineTimer::new(handle.clone(), Self::on_start_timer),
            vblank_timer: DeadlineTimer::new(handle.clone(), Self::on_vblank_timer),
            animation_timer: DeadlineTimer::new(handle.clone(), Self::on_animation_timer),
            input_timer: DeadlineTimer::new(handle.clone(), Self::on_input_timer),
            txn_timer: DeadlineTimer::new(handle.clone(), Self::on_txn_timer),
            frame_callbacks_timer: DeadlineTimer::new(
                handle.clone(),
                Self::on_frame_callbacks_timer,
            ),
            idle_timer: DeadlineTimer::new(handle.clone(), Self::on_idle_timer),
            policy_timer: DeadlineTimer::new(handle.clone(), Self::on_policy_timer),
            capture_timer: DeadlineTimer::new(handle.clone(), Self::on_capture_timer),
            virtual_outputs_timer: DeadlineTimer::new(
                handle.clone(),
                Self::on_virtual_outputs_timer,
            ),
            recovery_timer: DeadlineTimer::new(handle.clone(), Self::on_recovery_timer),
            handle,
            frames_in_flight: FramesInFlight::default(),
            debug: DebugScene::new(&cfg.debug, PatternColor::nominal()),
            started,
            stop: SessionStop::new(cfg, signal.clone()),
            recovery: Recovery::new(cfg.recovery),
            devices: Box::new(devices),
            debug_allow_gpu_lost: cfg.debug_allow_gpu_lost,
            wake: signal,
        };
        app.arm_animation(started);
        // Each clock starts with a full frame to draw.
        for index in 0..app.heads.len() {
            let decision = app.heads[index].clock.handle(ClockEvent::Poll, started);
            app.apply(index, decision);
        }
        Ok(app)
    }

    /// The input timer fired: a held binding may repeat.
    fn on_input_timer(&mut self) {
        self.input_timer.fired();
        let now = self.runtime.now();
        super::input::repeat(self.runtime.state_mut(), now);
        self.after_input();
    }

    /// Carries out what the input asked of the backend, and arms the input timer.
    fn after_input(&mut self) {
        self.carry_out_actions();
        self.arm_input_timer();
    }

    /// Sets the input timer for what the input next waits for.
    fn arm_input_timer(&mut self) {
        let deadline = self.runtime.state().input_deadline();
        self.arm(|app| &mut app.input_timer, deadline);
    }

    /// Carries out what the input and the policy asked of the backend (`app::actions`).
    fn carry_out_actions(&mut self) {
        for action in self.runtime.state_mut().take_actions() {
            actions::carry_out(action, self);
        }
    }

    /// A batch of window operations waited for its windows' sizes long enough: it applies
    /// (`after_iteration` draws it and arms the timer again).
    fn on_txn_timer(&mut self) {
        self.txn_timer.fired();
        let now = self.runtime.now();
        self.runtime.state_mut().apply_due_batches(now);
    }

    /// The capture engine's deadline came (`after_iteration` arms the timer again).
    fn on_capture_timer(&mut self) {
        self.capture_timer.fired();
        self.runtime.state_mut().capture_deadline_passed();
    }

    /// The virtual outputs' deadline came (`after_iteration` arms the timer again).
    fn on_virtual_outputs_timer(&mut self) {
        self.virtual_outputs_timer.fired();
        if let Err(e) = self.runtime.virtual_outputs_due() {
            self.gpu_failed(e);
        }
    }

    /// The fallback's frame callbacks are due (`after_iteration` arms the timer again).
    fn on_frame_callbacks_timer(&mut self) {
        self.frame_callbacks_timer.fired();
        let now = self.runtime.now();
        self.runtime.state_mut().frame_callbacks_due(now);
    }

    /// An idle notification is due: `after_iteration` sends it and arms the timer again.
    fn on_idle_timer(&mut self) {
        self.idle_timer.fired();
    }

    /// The policy's deadline came: what is due applies, and the input it held goes on.
    fn on_policy_timer(&mut self) {
        self.policy_timer.fired();
        self.runtime.state_mut().policy_due();
        self.after_input();
    }

    /// The pacing timer fired: the outputs whose clocks' timers are due are told.
    fn on_pacing_timer(&mut self) {
        self.pacing.fired();
        let now = self.runtime.now();
        for index in 0..self.heads.len() {
            let head = &mut self.heads[index];
            if !head.timer.is_some_and(|at| at <= now) {
                continue;
            }
            head.timer = None;
            let decision = head.clock.handle(ClockEvent::Timer, now);
            self.apply(index, decision);
        }
        self.arm_pacing();
    }

    /// An output's planned start came: the loop iteration it ends with draws it.
    fn on_start_timer(&mut self) {
        self.start_timer.fired();
    }

    /// Arms the start timer at the earliest planned start of the outputs' renders still to
    /// come now.
    fn arm_starts(&mut self) {
        let now = self.runtime.now();
        self.arm_starts_after(now);
    }

    /// Arms the start timer at the earliest planned start of the outputs' renders after
    /// `scanned_at`, when the loop last looked for the starts due: one that passed since
    /// (while another output drew) fires at the next dispatch, which draws it; one due by
    /// then and held (a recovery) is what holds it to wake (cp-m5a-4-review G1-1).
    fn arm_starts_after(&mut self, scanned_at: MonoTime) {
        let deadline = self
            .heads
            .iter()
            .filter_map(|h| h.starts.waits_until(scanned_at))
            .min();
        self.arm(|app| &mut app.start_timer, deadline);
    }

    /// Arms the pacing timer at the earliest of the clocks' timers.
    fn arm_pacing(&mut self) {
        let deadline = self.heads.iter().filter_map(|h| h.timer).min();
        self.arm(|app| &mut app.pacing, deadline);
    }

    /// The vblank timer fired: the pending flips whose vblanks have come flip, or miss them
    /// for later ones while the GPU is not done. A GPU that cannot tell what it completed
    /// (a device loss, which the recovery then rebuilds) completed nothing: the flips wait
    /// for later vblanks.
    fn on_vblank_timer(&mut self) {
        self.vblank_timer.fired();
        let completed = self.runtime.completed().unwrap_or_else(|e| {
            self.gpu_failed(e);
            GpuPoint::ZERO
        });
        let now = self.runtime.now();
        for index in 0..self.heads.len() {
            if let Some(flip) = self.heads[index].vblanks.look(now, completed) {
                self.flipped(index, flip);
            }
        }
        self.arm_vblanks();
    }

    /// Arms the vblank timer at the earliest vblank a pending flip waits for.
    fn arm_vblanks(&mut self) {
        let deadline = self.heads.iter().filter_map(|h| h.vblanks.due()).min();
        self.arm(|app| &mut app.vblank_timer, deadline);
    }

    /// Output `index`'s pending frame flipped as `flip` says: it is shown, its clients'
    /// feedback is presented at the vblank, the clock is told the vblank's time as the frame
    /// seen before the frame is done (ADR-006 decision 3, as the TTY does), their frame
    /// callbacks are answered, and the damage left is drawn. While stopping, the flip is
    /// only taken.
    fn flipped(&mut self, index: usize, flip: Flip) {
        let head = &mut self.heads[index];
        let Some(frame) = head.output.presenter_mut().flipped() else {
            debug_assert!(false, "a flip without a pending frame");
            return;
        };
        debug_assert_eq!(
            frame.gpu_work,
            Some(flip.point),
            "the presenter's pending frame flipped"
        );
        if self.recovery.deadline().is_some() {
            let id = head.id;
            self.recovery.flipped(id, frame);
            self.arm_recovery_timer();
        }
        if self.stop.is_stopping() {
            return;
        }
        let now = self.runtime.now();
        let head = &mut self.heads[index];
        if std::mem::take(&mut head.locked_flip) {
            self.runtime.state_mut().lock_frame_shown(head.id);
        }
        let runtime = &self.runtime;
        head.recent.settle(|point| runtime.frame_times(point));
        let Flip { vblank, .. } = flip;
        // The flip tells the frame's GPU time, from its submission to the completion the
        // loop saw (`on_vblank_timer`'s look at the latest): the estimate's sample (m5a-plan
        // 4.7, J-2201).
        head.starts.flipped(
            vblank.at,
            frame.gpu_work.map(|point| runtime.frame_times(point)),
            frame.gpu_work.and_then(|point| runtime.seen_done(point)),
        );
        if let Some(stats) = &mut head.stats {
            stats.gpu_times(|point| runtime.frame_times(point));
            stats.gpu_done_seen(|point| runtime.seen_done(point));
            let seq = u32::try_from(vblank.seq).ok();
            stats.vblank(vblank.at, seq, head.clock.has_work(), Some(true));
        }
        let shown = Shown::synthetic_vblank(vblank.at, head.vblanks.refresh(), vblank.seq);
        let id = head.id;
        let settled = head.recent.take_settled();
        let state = self.runtime.state_mut();
        state.frame_shown(id, frame.id, shown);
        state.effects_frames_settled(id, &settled);
        let clock = &mut self.heads[index].clock;
        let seen = clock.handle(
            ClockEvent::Shown {
                at: vblank.at,
                refresh: None,
            },
            now,
        );
        let decision = clock.handle(ClockEvent::FrameDone, now);
        self.apply(index, seen);
        self.apply(index, decision);
    }

    /// The debug scene's timer fired: the loop iteration it ends with draws the scene again
    /// (`after_iteration`), and the timer is armed for the next tick.
    fn on_animation_timer(&mut self) {
        self.animation_timer.fired();
        let now = self.runtime.now();
        self.arm_animation(now);
    }

    /// Arms the debug scene's timer a tick after `now` while the scene moves and the session
    /// is not stopping.
    fn arm_animation(&mut self, now: MonoTime) {
        let tick = (self.debug.is_animated() && !self.stop.is_stopping())
            .then(|| now.checked_add(DebugScene::TICK))
            .flatten();
        self.arm(|app| &mut app.animation_timer, tick);
    }

    /// Arms the timer `timer` picks at `deadline`; a timer that cannot be armed ends the
    /// session.
    fn arm(
        &mut self,
        timer: impl FnOnce(&mut Self) -> &mut DeadlineTimer<Self>,
        deadline: Option<MonoTime>,
    ) {
        let now = self.runtime.now();
        if let Err(e) = timer(self).set(deadline, now) {
            tracing::error!(error = %e, "cannot arm a timer");
            self.stop
                .stop(Stop::Fatal(LaunchErrorKind::EventLoop(e).into()));
        }
    }

    /// The GPU failed (from the idle maintenance, a completion or a look at a flip).
    fn gpu_failed(&mut self, e: GpuError) {
        if matches!(e, GpuError::DeviceLost) {
            self.on_device_lost(LostCause::Detected);
        } else {
            tracing::error!(%e, "the GPU failed");
        }
    }

    /// A device loss: the recovery records it, and the loop's next iteration rebuilds the
    /// device ([`rebuild_after_loss`](Self::rebuild_after_loss)); nothing renders until
    /// then. A loss too many ends the session (exit code 1).
    fn on_device_lost(&mut self, cause: LostCause) {
        if self.stop.is_stopping() {
            return;
        }
        self.runtime.state_mut().effects_device_lost();
        let now = self.runtime.now();
        match self.recovery.lost(cause, now) {
            RecoveryStep::Rebuild => self.wake.wakeup(),
            RecoveryStep::GiveUp => self
                .stop
                .stop(Stop::Fatal(LaunchErrorKind::DeviceLost.into())),
        }
    }

    /// Rebuilds the device a loss left pending, with a new scene for every output (ADR-021),
    /// at the top of an iteration, where no output's work is in progress. Returns whether
    /// every output is to be drawn again. A rebuild that fails ends the session (exit code
    /// 1).
    fn rebuild_after_loss(&mut self) -> bool {
        if !self.recovery.blocks_rendering() || self.stop.is_stopping() {
            return false;
        }
        let outputs = self.heads.iter_mut().map(|h| (h.id, &mut h.output));
        let mut host = OutputsRebuild::new(&mut self.runtime, &self.handle, outputs);
        let rebuilt = self.recovery.run_pending(&mut host, &mut *self.devices);
        let redraw = host.redraw_asked();
        if rebuilt.is_err() {
            self.stop
                .stop(Stop::Fatal(LaunchErrorKind::DeviceLost.into()));
            return false;
        }
        // The frames of the new device cost what nothing measured yet.
        for head in &mut self.heads {
            head.starts.change(GenerationChange::Rebuild);
        }
        self.abandon_pending_flips();
        self.arm_recovery_timer();
        redraw
    }

    /// After a rebuild, the frames that waited for their vblanks were cancelled with the lost
    /// device (CP-M3-1a's D3-03; ADR-021's presenter that is kept, the headless exception):
    /// they never flip, their clients' feedback is discarded, and each clock is told its
    /// flip ended, so that the frame of the new device takes its place.
    fn abandon_pending_flips(&mut self) {
        let now = self.runtime.now();
        for index in 0..self.heads.len() {
            let head = &mut self.heads[index];
            let Some(frame) = head.output.presenter_mut().abandon_pending() else {
                continue;
            };
            head.vblanks.abandon();
            head.locked_flip = false;
            let id = head.id;
            tracing::debug!(output = %head.name, frame = frame.id.0, "abandoned a cancelled flip");
            self.runtime.state_mut().frame_discarded(id, frame.id);
            let decision = self.heads[index].clock.handle(ClockEvent::FrameDone, now);
            self.apply(index, decision);
        }
        self.arm_vblanks();
    }

    /// The watchdog of a rebuild: it gives up (exit code 1) once no frame of the new device
    /// flipped in time.
    fn on_recovery_timer(&mut self) {
        self.recovery_timer.fired();
        let now = self.runtime.now();
        if self.recovery.tick(now) == Some(RecoveryStep::GiveUp) {
            self.stop
                .stop(Stop::Fatal(LaunchErrorKind::DeviceLost.into()));
            return;
        }
        self.arm_recovery_timer();
    }

    /// Arms the watchdog's timer at the recovery's deadline, or disarms it.
    fn arm_recovery_timer(&mut self) {
        let deadline = self.recovery.deadline();
        self.arm(|app| &mut app.recovery_timer, deadline);
    }

    /// The end of every loop iteration: deferred requests, what the iteration asked of the
    /// backend, the redraw requests of the iteration's commits, the renders the pacing asks
    /// for, then the flush.
    fn after_iteration(&mut self) {
        let rebuilt = self.rebuild_after_loss();
        for head in &mut self.heads {
            if let Some(stats) = &mut head.stats {
                stats.woke();
            }
        }
        if let Err(e) = self
            .runtime
            .process_deferred(&self.handle, |app| &mut app.runtime)
        {
            self.gpu_failed(e);
        }
        self.after_input();
        self.runtime.follow_virtual_outputs();
        self.runtime.state_mut().follow_restored_windows();
        // The decorations' loop: their configures, layouts, publications and notices
        // (`app::ui::drive`), before the deadlines and the frames.
        self.runtime.state_mut().run_decorations();
        let deadline = self.runtime.state().txn_deadline();
        self.arm(|app| &mut app.txn_timer, deadline);
        let deadline = self.runtime.state().policy_deadline();
        self.arm(|app| &mut app.policy_timer, deadline);
        let now = self.runtime.now();
        let session = self
            .runtime
            .follow_session(&self.handle, |app| &mut app.runtime, now);
        self.arm(|app| &mut app.idle_timer, session);
        // Output-management clients are told the outputs as heads; their configurations fail
        // (this backend changes no output while running).
        crate::app::shell::heads::served::serve(self);
        // The offscreen outputs have no power to set (DPMS is the TTY's): the
        // output-power controls that asked are told it cannot.
        for (head, ask) in self.runtime.state_mut().take_power_requests() {
            if let Err(e) = self.set_power(head, ask.power()) {
                tracing::debug!(%e, ?ask, "the output's power is not set");
                self.runtime
                    .state_mut()
                    .power_answered(head, PowerAnswer::Unsupported);
            }
        }
        // No flip of these outputs outlives a sleep: a sleep waiting for them may come.
        self.runtime.settle_sleep(true);
        let redraw = self.runtime.state_mut().take_redraw();
        // A debug scene that moves is new at every iteration (each vblank wakes one).
        let moving_scene = rebuilt || self.debug.is_animated();
        // Each output counts the iteration with what its requests ask of it, as they are
        // handed out (`app::frame_counts`).
        let own = DamageCauses::default()
            .with(DamageCause::Rebuilt, rebuilt)
            .with(DamageCause::DebugScene, self.debug.is_animated());
        for head in &mut self.heads {
            head.counts.asked(IterationAsks::of(&redraw, own, head.id));
        }
        // An output is asked to draw by the damage asked of it (`RedrawRequests::hand_out`).
        let hand_out = redraw.hand_out(self.heads.iter().map(|h| h.id), moving_scene, now);
        for index in 0..self.heads.len() {
            let head = &mut self.heads[index];
            let Some(since) = hand_out.since_of(head.id) else {
                continue;
            };
            head.damage_since = Some(head.damage_since.map_or(since, |old| old.min(since)));
            head.starts.damaged(false);
            let decision = head.clock.handle(ClockEvent::Damage, now);
            self.apply(index, decision);
        }
        self.runtime.virtual_outputs_asked(&redraw, moving_scene);
        for id in redraw.frame_callbacks {
            let Some(index) = self.heads.iter().position(|h| h.id == id) else {
                continue;
            };
            let decision = self.heads[index]
                .clock
                .handle(ClockEvent::FrameRequested, now);
            self.apply(index, decision);
        }
        // The animations' next frames (ADR-027 decision 7), as for damage.
        for id in redraw.animating {
            let Some(index) = self.heads.iter().position(|h| h.id == id) else {
                continue;
            };
            let decision = self.heads[index].clock.handle(ClockEvent::Damage, now);
            self.apply(index, decision);
        }
        self.render_due();
        // The outputs with no monitor (ADR-051).
        if !self.stop.is_stopping() && !self.recovery.blocks_rendering() {
            let (holds, drawn) = self.runtime.draw_virtual_outputs();
            for (point, buffers) in holds {
                self.hold_until(point, buffers);
            }
            if let Err(e) = drawn {
                self.gpu_failed(e);
            }
        }
        // The captures drawn on offscreens of their own (ADR-010 decision 5).
        if !self.stop.is_stopping() && !self.recovery.blocks_rendering() {
            for (point, buffers) in self.runtime.draw_offscreen_captures() {
                self.hold_until(point, buffers);
            }
        }
        // The client buffers of the offscreen draws (layers, snapshots) that the
        // iteration's submissions recorded, held as a frame's (ADR-003's M4 addendum, 5).
        for (point, buffers) in self.runtime.take_offscreen_inputs() {
            self.hold_until(point, buffers);
        }
        // After the pacing, whose frame callbacks may hand surfaces to the fallback.
        let deadline = self.runtime.state().frame_callbacks_deadline();
        self.arm(|app| &mut app.frame_callbacks_timer, deadline);
        // Commits a frame let go after the requests were taken (`app::frame_callbacks`).
        if self.runtime.state().redraw_pending() {
            self.wake.wakeup();
        }
        self.stop
            .after_iteration(|| self.runtime.clients_are_gone());
        self.runtime.flush_clients();
        // A capture that ended in the flush (its source went) takes the capture indicator's
        // badge away in another iteration (`app::capture::indicator`).
        if self.runtime.state().capture_indicator_behind() {
            self.wake.wakeup();
        }
        // A window shot left for the next loop (one is drawn a loop), or one read back whose
        // offscreen images the pool takes back, wakes another iteration, while the offscreen
        // captures are drawn at all (`app::screenshot`'s `window`).
        if !self.stop.is_stopping()
            && !self.recovery.blocks_rendering()
            && self.runtime.state().window_shots_behind()
        {
            self.wake.wakeup();
        }
        // A shared window's Captured look that turned in the flush is laid out in another
        // iteration (`app::ui::drive`).
        if self.runtime.state().decorations_behind() {
            self.wake.wakeup();
        }
        // The IPC subscribers hear what the iteration changed (`app::ipc`).
        crate::app::ipc::publish_events(self);
        // After the flush, which may find an input capture's client behind
        // (`app::input_capture`): it is sent the rest then.
        self.arm_input_timer();
        // After the flush, where the captures took their frames.
        let deadline = self.runtime.state().capture_deadline();
        self.arm(|app| &mut app.capture_timer, deadline);
        // They wait for a rebuild: the iteration that does it arms their timer.
        let draws = !self.recovery.blocks_rendering();
        let deadline = draws.then(|| self.runtime.virtual_outputs_deadline());
        self.arm(|app| &mut app.virtual_outputs_timer, deadline.flatten());
    }

    /// Carries out output `index`'s pacing decision: its diagnostics, frame callbacks, the
    /// render wish, the timer and the alarm of an overdue flip. Nothing is paced once the
    /// session is stopping.
    ///
    /// A flip answers the surfaces the output paces at most once per half a refresh; those
    /// left waiting are asked of the clock again, whose answer to that request is never at
    /// once (the next flip, or a refresh later).
    fn apply(&mut self, index: usize, d: ClockActions) {
        clock_log::write(&d.diagnostics);
        if self.stop.is_stopping() {
            return;
        }
        let now = self.runtime.now();
        let predictive = self.runtime.state().predictive();
        let head = &mut self.heads[index];
        let refresh = head.vblanks.refresh();
        // The render the clock asks for is planned now: the target it is planned for is the
        // next flip its answers tell (ADR-006's M5a addendum, 9).
        let next_flip = match d.render {
            Some(target) => head.starts.ask(target, now, head.clock.grid(), predictive),
            None => {
                head.starts.withdrawn();
                head.clock.next_target(now)
            }
        };
        let pace = FramePace {
            refresh: Some(refresh),
            next_flip: Some(next_flip),
        };
        let waiting = d.send_client_frames
            && self
                .runtime
                .state_mut()
                .send_frame_callbacks(head.id, now, pace);
        head.render_target = d.render;
        head.timer = d.timer;
        self.arm_pacing();
        self.arm_starts();
        let name = &self.heads[index].name;
        match d.alarm {
            Some(FlipAlarm::Late) => {
                tracing::warn!(output = %name, "flip pending for {:?}", FLIP_LIMITS.late);
            }
            Some(FlipAlarm::Lost) => {
                tracing::error!(
                    output = %name,
                    "a flip did not complete within {:?}",
                    FLIP_LIMITS.lost
                );
                self.stop.stop(Stop::PresentFailed);
            }
            None => {}
        }
        if waiting {
            let decision = self.heads[index]
                .clock
                .handle(ClockEvent::FrameRequested, now);
            self.apply(index, decision);
        }
    }

    /// Draws the outputs whose renders the clocks ask for and whose planned starts came, the
    /// earliest target first (m5a-plan 4.7), after telling each output's starts what started
    /// on it; then arms the start timer at the next planned start after the look
    /// ([`arm_starts_after`](Self::arm_starts_after)).
    fn render_due(&mut self) {
        let now = self.runtime.now();
        let predictive = self.runtime.state().predictive();
        let state = self.runtime.state();
        let mut due = Vec::new();
        for (index, head) in self.heads.iter_mut().enumerate() {
            head.starts.watch(Watch {
                animating: state.output_animating(head.id),
                captured: state.capture_on_output(head.id) != PlaneCapture::None,
            });
            let Some(target) = head.render_target else {
                continue;
            };
            head.starts.ask(target, now, head.clock.grid(), predictive);
            if let Some(planned) = head.starts.due(now) {
                due.push((index, planned));
            }
        }
        for index in draw_order(due) {
            if self.stop.is_stopping() {
                break;
            }
            self.render(index);
        }
        self.arm_starts_after(now);
    }

    /// Presents one frame of output `index` if its planned start came, for the target it
    /// was planned for, and hands its result to the pacing.
    fn render(&mut self, index: usize) {
        if self.recovery.blocks_rendering() {
            return;
        }
        let now = self.runtime.now();
        let t = now.saturating_duration_since(self.started);
        let head = &mut self.heads[index];
        let Some(started) = head.starts.start(now) else {
            return;
        };
        head.render_target = None;
        head.drawing = Some(started.start);
        let target = started.target;
        // What the attempt shows first (its stats' `t_client_commit=`, `t_input=`): the
        // client commits applied before its scene is taken, also those an answer of the
        // frame callbacks let go in this iteration (cp-m5a-4-review G1-4).
        let commit = self.runtime.state_mut().take_client_commit(head.id);
        if let (Some(stats), Some(commit)) = (&mut head.stats, commit) {
            stats.shows_first(commit);
        }
        let mut snapshot = self.runtime.scene_at(head.id, target, &head.output);
        if let Some(frame) = self.runtime.state().output_frame(head.id) {
            self.debug.add_to(&mut snapshot, &frame, t);
        }
        head.locked_scene = snapshot.lock.is_some();
        let t_render = self.runtime.now();
        let result = head
            .output
            .present(self.runtime.renderer_mut(), &snapshot, ());
        self.runtime.state_mut().aero_frame_done(
            head.id,
            head.output.scene_mut(),
            result.as_ref().err(),
        );
        let (id, drawn_as) = (head.id, DrawnAs::of(&head.output));
        let drew = result.is_ok();
        self.presented(index, t_render, result);
        if drew {
            self.draw_redacted_captures(id, drawn_as, &snapshot);
        }
    }

    /// Hands a present of output `index`, started at `t_render`, to its pacing and stats.
    fn presented(
        &mut self,
        index: usize,
        t_render: MonoTime,
        result: Result<FrameOutcome, FrameError>,
    ) {
        self.heads[index].counts.attempted(Attempt::of(&result));
        let now = self.runtime.now();
        // A fifo barrier the redraw latched clears at the output's next frame.
        let mut latched = false;
        let kind = match result {
            Ok(FrameOutcome::Queued {
                frame,
                client_buffers,
                captures,
                planes: _,
                user_drawn,
            }) => {
                let in_flight = frame.gpu_work.and_then(|point| {
                    let in_flight = self.count_in_flight(point);
                    self.hold_until(point, client_buffers);
                    in_flight
                });
                // Captures drawn without the frame complete on the GPU's timeline too.
                if let Some(point) = captures {
                    self.hold_until(point, Vec::new());
                }
                self.stop.frame_submitted();
                let head = &mut self.heads[index];
                latched = self
                    .runtime
                    .state_mut()
                    .output_redrawn(head.id, Redraw::Submitted(frame.id));
                // The lock shows once the frame flips.
                head.locked_flip = head.locked_scene;
                let start = head.drawing.take();
                let gpu_work = frame.gpu_work.is_some();
                // The frame's cost counts from its start, before its scene was made; a first
                // frame, drawn without a plan, from its render.
                let started = start.map_or(t_render, |start| start.started);
                head.starts
                    .queued(class_of(false, gpu_work), started, now, gpu_work);
                head.recent.queued(frame, t_render, start);
                if let Some(point) = captures {
                    head.recent.captured(point, t_render);
                }
                let id = head.id;
                if let Some(point) = frame.gpu_work {
                    self.runtime
                        .state_mut()
                        .effects_submitted(id, point, &user_drawn);
                }
                // A frame without GPU work (the offscreen presenter draws every one) waits
                // for nothing but its vblank.
                head.vblanks
                    .queued(frame.gpu_work.unwrap_or(GpuPoint::ZERO), now);
                let t_damage = head.damage_since.take();
                if let Some(stats) = &mut head.stats {
                    if let Some(start) = start {
                        stats.planned(start.record);
                    }
                    stats.frame(FrameReport {
                        outcome: StatsOutcome::Submitted,
                        t_render,
                        t_commit: Some(now),
                        ack: None,
                        in_flight,
                        in_fence: None,
                        modeset: false,
                        frame: Some(frame.id),
                        point: frame.gpu_work,
                        t_damage,
                    });
                }
                self.arm_vblanks();
                PresentOutcome::Queued
            }
            Ok(outcome @ (FrameOutcome::Skipped | FrameOutcome::Captured { .. })) => {
                // Captures drawn without a frame complete on the GPU's timeline too; they
                // recorded the snapshot copies queued before them.
                if let FrameOutcome::Captured { point } = outcome {
                    self.hold_until(point, Vec::new());
                    let id = self.heads[index].id;
                    self.runtime
                        .state_mut()
                        .effects_snapshots_recorded(point, Some(id));
                }
                // Imports during the attempt may have staged uploads that no frame submits.
                self.runtime.flush_uploads();
                let head = &mut self.heads[index];
                let start = head.drawing.take();
                // `debug frames` shows the captures' GPU time of a submission without a frame.
                if let FrameOutcome::Captured { point } = outcome {
                    head.recent.captured(point, t_render);
                }
                latched = self
                    .runtime
                    .state_mut()
                    .output_redrawn(head.id, Redraw::Unchanged);
                // The output shows the same as the scene: the last flip's frame.
                if head.locked_scene {
                    self.runtime.state_mut().lock_frame_shown(head.id);
                }
                let t_damage = head.damage_since.take();
                if let Some(stats) = &mut head.stats {
                    if let Some(start) = start {
                        stats.planned(start.record);
                    }
                    stats.frame(FrameReport {
                        outcome: StatsOutcome::Skipped,
                        t_render,
                        t_commit: None,
                        ack: None,
                        in_flight: None,
                        in_fence: None,
                        modeset: false,
                        frame: None,
                        point: None,
                        t_damage,
                    });
                }
                PresentOutcome::Unchanged { ack: None }
            }
            Err(e) => {
                self.heads[index].drawing = None;
                match self.present_failed(e) {
                    Some(kind) => kind,
                    None => return,
                }
            }
        };
        let head = &mut self.heads[index];
        let decision = head.clock.handle(ClockEvent::Presented(kind), now);
        if kind == PresentOutcome::Failed
            && head.clock.consecutive_failures() > MAX_CONSECUTIVE_FAILURES
        {
            tracing::error!(
                failures = head.clock.consecutive_failures(),
                output = %head.name,
                "presenting keeps failing"
            );
            self.stop.stop(Stop::PresentFailed);
        }
        self.apply(index, decision);
        if latched {
            let decision = self.heads[index]
                .clock
                .handle(ClockEvent::FrameRequested, now);
            self.apply(index, decision);
        }
    }

    /// For the stats: the frames in flight once a frame is submitted as `point`.
    fn count_in_flight(&mut self, point: GpuPoint) -> Option<u32> {
        if self.heads.iter().all(|h| h.stats.is_none()) {
            return None;
        }
        let completed = self.runtime.completed().ok()?;
        Some(self.frames_in_flight.submitted(point, completed))
    }

    /// Draws the captures of output `id` that something in `snapshot` is hidden from, which the
    /// output drew as `drawn_as` says (ADR-045), and keeps what they sample.
    fn draw_redacted_captures(
        &mut self,
        id: OutputId,
        drawn_as: DrawnAs,
        snapshot: &SceneSnapshot,
    ) {
        if snapshot.redacted.is_empty() || self.recovery.blocks_rendering() {
            return;
        }
        for (point, buffers) in (self.runtime).draw_redacted_captures(id, drawn_as, snapshot) {
            self.hold_until(point, buffers);
        }
    }

    /// Keeps a frame's client buffers until the GPU completes `point`.
    fn hold_until(&mut self, point: GpuPoint, buffers: Vec<Buffer>) {
        let held = self.runtime.hold_until(
            point,
            buffers,
            &self.handle,
            |app| &mut app.runtime,
            Self::gpu_failed,
        );
        if let Err(e) = held {
            self.gpu_failed(e);
        }
    }

    /// What a failed present means for the pacing; `None` if the session ends. The frame's
    /// client buffers stay alive until the GPU is done when it may have been submitted
    /// (CT-6).
    fn present_failed(&mut self, e: FrameError) -> Option<PresentOutcome> {
        if let Some(point) = e.hold_point(self.runtime.last_submitted()) {
            self.hold_until(point, e.client_buffers);
            if self.stop.is_stopping() {
                return None;
            }
        }
        match e.error {
            // The clock draws only while no flip is pending.
            PresentError::SwapchainExhausted => Some(PresentOutcome::Exhausted),
            error @ (PresentError::Render(_)
            | PresentError::Allocate(_)
            | PresentError::NonExportableRenderFence
            | PresentError::Host(_)
            | PresentError::Undelivered { .. }
            | PresentError::Kms(_)) => {
                if matches!(error, PresentError::Render(_)) {
                    tracing::warn!(error = %error.with_causes(), "{RENDER_FAILED}");
                }
                tracing::warn!(%error, "presenting a frame failed; retrying");
                if let Err(e) = self.runtime.retire() {
                    self.gpu_failed(e);
                    if self.stop.is_stopping() {
                        return None;
                    }
                }
                Some(PresentOutcome::Failed)
            }
        }
    }

    /// Serves until the loop stops: announces the socket, starts the `--run` clients and
    /// the services, and runs the loop.
    fn serve(
        &mut self,
        event_loop: &mut EventLoop<'static, HeadlessApp>,
        run: &[String],
        socket: &str,
    ) -> Result<(), LaunchError> {
        let mut stdout = std::io::stdout();
        writeln!(stdout, "KOKEWM_READY socket={socket}")
            .and_then(|()| stdout.flush())
            .map_err(LaunchErrorKind::Io)?;
        self.runtime.spawn_clients(run, socket)?;
        let handle = self.handle.clone();
        let startup = self.runtime.state().startup_entries();
        self.runtime.start_services(
            &handle,
            |app| &mut app.runtime,
            &startup,
            socket,
            SessionKind::Headless,
        );
        event_loop
            .run(None, self, HeadlessApp::after_iteration)
            .map_err(LaunchErrorKind::EventLoop)?;
        Ok(())
    }

    /// Ends the session, however it stopped, through [`Runtime::exit`] (with one more
    /// dispatch of `event_loop`, and the outputs dropped with the rest of the app), and
    /// reports the exit checks. A fatal error is returned once all that is done.
    fn exit(
        mut self,
        event_loop: &mut EventLoop<'static, HeadlessApp>,
        census_check: bool,
        validation: ValidationMode,
    ) -> Result<ExitStatus, LaunchError> {
        for head in &mut self.heads {
            if let Some(stats) = &mut head.stats {
                stats.flush();
            }
        }
        if self.stop.is_orderly() {
            self.runtime.stops_in_order();
        }
        let handle = self.handle.clone();
        let mut stop = None;
        let checks = Runtime::exit(
            self,
            |app| &mut app.runtime,
            &handle,
            |app| {
                if let Err(e) = event_loop.dispatch(Some(Duration::ZERO), app) {
                    tracing::warn!(%e, "the dispatch after closing the clients failed");
                }
            },
            |app| {
                stop = app.stop.into_reason();
                app.runtime
            },
        );
        SessionStop::conclude(stop, &checks, census_check, validation)
    }
}

impl AppData for HeadlessApp {
    fn state_mut(&mut self) -> &mut State {
        self.runtime.state_mut()
    }
}

/// The headless mode has no VT, and its outputs stay as `--outputs` made them: it only
/// exits.
impl BackendControl for HeadlessApp {
    fn switch_vt(&mut self, _vt: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn configure_outputs(
        &mut self,
        _mode: ConfigureMode,
        _kms: &[KmsStep],
    ) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn set_power(&mut self, _head: HeadId, _power: Power) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn set_color(&mut self, _head: HeadId, _color: DesiredColor) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn request_exit(&mut self) {
        self.stop.stop(Stop::Requested);
    }
}

impl Launcher for HeadlessApp {
    fn start_program(&mut self, argv: &[String]) {
        let handle = self.handle.clone();
        self.runtime
            .start_program(&handle, |app| &mut app.runtime, argv);
    }

    fn start_bell_command(&mut self, argv: &[String]) {
        let handle = self.handle.clone();
        self.runtime
            .start_bell_command(&handle, |app| &mut app.runtime, argv);
    }

    fn restart_service(&mut self, svc: ServiceId) {
        let handle = self.handle.clone();
        let restarted = self
            .runtime
            .restart_service(&handle, |app| &mut app.runtime, svc);
        if let Err(e) = restarted {
            tracing::warn!(service = ?svc, %e, "cannot restart a service");
        }
    }
}

/// kokeWM's output `name` in `mode`, whose refresh the pacing takes.
fn headless_output(name: &str, mode: Mode) -> Output {
    let output = Output::new(
        name.to_owned(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "headless".into(),
            serial_number: String::new(),
        },
    );
    let current = SmithayMode {
        size: (mode.size.w(), mode.size.h()).into(),
        refresh: i32::try_from(mode.refresh_mhz).unwrap_or(i32::MAX),
    };
    output.change_current_state(Some(current), None, None, None);
    output
}

/// The first render node under /dev/dri, the GPU the session renders on.
fn first_render_node() -> Result<DrmNodeId, LaunchError> {
    let io_error = |e| LaunchError::from(LaunchErrorKind::Io(e));
    let names = std::fs::read_dir(DRI_DIR)
        .map_err(io_error)?
        .filter_map(|entry| entry.ok().map(|entry| entry.file_name()));
    let first = render_nodes(names).into_iter().next().ok_or_else(|| {
        io_error(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no render node under /dev/dri",
        ))
    })?;
    DrmNodeId::from_path(&Path::new(DRI_DIR).join(first)).map_err(io_error)
}

/// Runs the headless mode with the signal source created first by `app::run`. Once the
/// socket listens, every way out goes through the exit sequence.
pub(crate) fn run(
    cfg: LaunchConfig,
    signals: SessionSignals,
    agents: Option<AgentChannel>,
) -> Result<ExitStatus, LaunchError> {
    let node = first_render_node()?;
    let mut event_loop: EventLoop<'static, HeadlessApp> =
        EventLoop::try_new().map_err(LaunchErrorKind::EventLoop)?;
    let mut app = HeadlessApp::start(&cfg, node, event_loop.handle(), event_loop.get_signal())?;
    SessionStop::insert_sources(
        &app.handle,
        signals,
        cfg.exit_after,
        |app| &mut app.stop,
        |app| app.runtime.reap_clients(),
    )?;
    // Nobody sits at a headless session: whoever made it answers for its agents.
    if let Some(channel) = agents {
        app.runtime.dedicate_to_agents(channel, Authority::Owner);
    }
    let socket = app
        .runtime
        .listen(&app.handle, cfg.socket.as_deref(), |app| &mut app.runtime)?;
    tracing::info!(socket, "listening");
    app.runtime.open_x_display(&cfg.x_sockets);
    app.runtime
        .import_environment(&socket, SessionKind::Headless);
    if let Err(e) = app.serve(&mut event_loop, &cfg.run, &socket) {
        tracing::error!(%e, "the session failed");
        app.stop.stop(Stop::Fatal(e));
    }
    app.exit(&mut event_loop, cfg.census_check, cfg.validation)
}
