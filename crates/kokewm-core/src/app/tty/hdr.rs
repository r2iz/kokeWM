// SPDX-License-Identifier: GPL-3.0-or-later
//! The HDR output of the TTY mode (M1b 4.5): the color the output is asked to show over
//! time, and the driver that carries out the color switch (`output::color_switch`) on the
//! output's render state, its DRM presenter and the KMS device's connector color.
//!
//! The driver owns the desired choice: what the output is to show, which the start and
//! every activation write to the connector. A switch holds the output's drawing (the app
//! renders nothing while [`HdrDriver::held`]), presents its own frames (a black frame, the
//! first frame of the new color) and hands them to the app for the pacing and the stats. A
//! pause during a switch makes its goal the desired choice, and the resume completes it:
//! the activation writes the connector state, then the driver sets the scanout depth and
//! the encode plan (after a flip queued before the pause) and releases the output. A request
//! while the resume waits for that flip comes after the activation's write: it waits for
//! the resume to complete (or for the next pause).
//!
//! Before every frame it presents, the driver checks that the connector's written state,
//! the scanout depth and the encode plan are those of one choice; if not, it draws black
//! and logs an ERROR. Each switch ends with one INFO line ([`SWITCH_DONE`]) of its step
//! times, the Apply's blocking time, the first frame's path, the link status and
//! VRR_ENABLED as read back.

mod failing;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::time::Duration;

use koke_color::OutputColor;
use koke_time::{Clock, MonoTime};

use super::color::{ColorChoiceError, HdrMode, OutputColorChoice, choose};
use super::hdr_toggle::HdrSchedule;
use crate::app::color::outputs::{OutputColorEpoch, OutputColorStates};
use crate::app::present_failures::was_busy;
use crate::backend::tty::color::{ColorApplyError, ConnectorColor, ConnectorColorState, ReadBack};
use crate::backend::tty::edid::HdrSink;
use crate::elements::scene::SceneSnapshot;
use crate::output::color_switch::{ColorSwitch, StepResult, SwitchAction, SwitchEvent};
use crate::output::configure::{ColorOverrides, DesiredColor};
use crate::output::drm::{
    DrmPresenter, ScanoutChain, ScanoutDepth, ScanoutError, refused_for_session,
};
use crate::output::presenter::for_want_of_fds;
use crate::output::render_state::{FrameError, FrameOutcome};
use crate::output::{
    EncodePlan, InvalidateReason, OutputRenderState, OutputSceneOps, OutputViewSource, PlaneFlags,
    PresentError,
};
pub(crate) use failing::{Failing, Faults};

/// The log line of a switch that starts.
pub(crate) const SWITCH_STARTED: &str = "color switch";
/// The log line of a switch that ends: its steps, as [`HdrDriver`] says.
pub(crate) const SWITCH_DONE: &str = "color switch done";
/// A pause interrupted a switch: the resume completes it.
pub(crate) const SWITCH_COMPLETED_ON_RESUME: &str = "color switch completed on resume";
/// The display refused the black frame: the switch ends before anything was applied.
pub(crate) const SWITCH_ABANDONED: &str = "color switch abandoned: the black frame was refused";
/// The first frame of the new color was refused once: an INFO, as plan 3 expects i915 to
/// refuse it at times and the retry is a designed path. "The whole state" is Smithay's full
/// frame after `reset_state` (every plane, tested again): within the session a page flip,
/// not a modeset.
pub(crate) const FIRST_FRAME_RETRY: &str =
    "the first frame of the color switch was refused; presenting it again with the whole state";
/// A frame of the switch failed for want of fds (its first frame only), or found the GPU or
/// KMS busy: the switch keeps its step and presents it again at the present's retry
/// (judgment-log J-10122; H1-5).
pub(crate) const FRAME_WAITS: &str =
    "a frame of the color switch failed for now; presenting it again later";
/// The rollback's SetFormat failed for want of fds: the rollback keeps its step and sets the
/// format again at the present's retry (judgment-log J-11489; W8-R3#3(b)).
pub(crate) const SET_FORMAT_WAITS: &str =
    "the rollback's scanout format failed for want of fds; setting it again later";
/// How long a frame of a switch waits for a busy GPU or KMS before it is taken as refused: a
/// switch is black meanwhile. Two waits (the new color's first frame, then the rollback's) end
/// before the lasting busy KMS ends the session (`present_failures::Cause::BusyWithLease`: as
/// long as a flip may be pending, 12 s).
const BUSY_FOR: Duration = Duration::from_secs(5);
/// A step failed: the switch rolls back.
pub(crate) const STEP_FAILED: &str = "a step of the color switch failed; rolling back";
/// The rollback failed: the session ends (exit code 4), and the guard restores SDR.
pub(crate) const ROLLBACK_FAILED: &str =
    "the rollback of the color switch failed; the output's color is unknown";
/// `--debug-fail-hdr-first-frame` armed its refusals.
pub(crate) const INJECTED_FIRST_FRAME: &str =
    "--debug-fail-hdr-first-frame: the display refuses this switch's first frame and its retry";
/// The three-way check failed: black is drawn.
pub(crate) const DISAGREE: &str =
    "the connector's color, the scanout depth and the encode plan disagree; drawing black";
/// The resume cannot set the desired depth or plan: it falls back to SDR.
pub(crate) const RESUME_FALLBACK: &str =
    "the desired color cannot be shown after the resume; falling back to SDR";
/// HDR's display peak is below its SDR white (J-2463): SDR content asks for more light than
/// the display shows.
pub(crate) const PEAK_BELOW_SDR_WHITE: &str =
    "the display's peak is below SDR white: SDR content asks for more light than it shows";
/// The SDR fallback of a resume failed too.
pub(crate) const RESUME_FAILED: &str =
    "the SDR color cannot be shown after the resume; the output's color is unknown";

/// A resolved choice and the HDR overrides that selected it, before EDID defaults.
#[derive(Clone, Copy, Debug)]
struct ColorRequest {
    choice: OutputColorChoice,
    hdr: Option<ColorOverrides>,
}

/// The color an output is asked to show over time: the HDR schedule, with both choices it
/// may name made up front from the sink's EDID and the user's overrides, which it keeps for
/// the choices of the configuration's color steps.
#[derive(Clone, Debug)]
pub(crate) struct ColorSchedule {
    schedule: HdrSchedule,
    sdr: OutputColorChoice,
    /// Opt-in 10-bit SDR choice (`ConnectorColorState::SDR_10BPC`, `ScanoutDepth::Bits10`).
    sdr10: OutputColorChoice,
    /// Start in 10-bit SDR while the schedule asks for SDR.
    start_sdr10: bool,
    /// HDR10, made only if the schedule ever asks for it.
    hdr: Option<OutputColorChoice>,
    sink: Option<HdrSink>,
    overrides: ColorOverrides,
}

impl ColorSchedule {
    /// The choices of an output whose sink's EDID says `sink` (`None`: no EDID, or no HDR
    /// static metadata in it). Fails, before anything is written, if `schedule` ever asks
    /// for HDR and the sink cannot show it.
    pub(crate) fn new(
        schedule: HdrSchedule,
        sink: Option<&HdrSink>,
        overrides: ColorOverrides,
    ) -> Result<Self, ColorChoiceError> {
        let sdr = choose(HdrMode::Off, sink, overrides)?;
        let hdr = schedule
            .asks_for_hdr()
            .then(|| choose(HdrMode::On, sink, overrides))
            .transpose()?;
        if let Some(hdr) = &hdr {
            warn_of_a_dim_peak(hdr);
        }
        Ok(Self {
            schedule,
            sdr,
            sdr10: OutputColorChoice::sdr10(),
            start_sdr10: false,
            hdr,
            sink: sink.cloned(),
            overrides,
        })
    }

    /// Configures whether the SDR baseline of this schedule starts in 10-bit SDR.
    pub(crate) fn with_sdr10(mut self, sdr10: bool) -> Self {
        self.start_sdr10 = sdr10;
        self
    }

    /// The choice of a color step: SDR, 10-bit SDR, or HDR10 with the step's SDR white, or
    /// else the user's. Fails for HDR if the sink cannot show it.
    fn choice(&self, color: DesiredColor) -> Result<OutputColorChoice, ColorChoiceError> {
        match color {
            DesiredColor::Sdr => Ok(self.sdr),
            DesiredColor::Sdr10 => Ok(self.sdr10),
            DesiredColor::Hdr(overrides) => {
                let hdr = choose(
                    HdrMode::On,
                    self.sink.as_ref(),
                    overrides.over(self.overrides),
                )?;
                warn_of_a_dim_peak(&hdr);
                Ok(hdr)
            }
        }
    }

    /// The choice asked for `since_start` after the start (a toggle at that time has
    /// happened).
    pub(crate) fn at(&self, since_start: Duration) -> &OutputColorChoice {
        match (self.schedule.mode_at(since_start), &self.hdr) {
            (HdrMode::On, Some(hdr)) => hdr,
            // `new` made HDR if the schedule ever asks for it.
            _ if self.start_sdr10 => &self.sdr10,
            _ => &self.sdr,
        }
    }

    fn scheduled(&self, since_start: Duration) -> ColorRequest {
        let choice = *self.at(since_start);
        ColorRequest {
            choice,
            hdr: matches!(choice.color(), OutputColor::Hdr10 { .. }).then_some(self.overrides),
        }
    }

    /// The first toggle after `since_start`, if any.
    pub(crate) fn next_toggle(&self, since_start: Duration) -> Option<Duration> {
        self.schedule.next_toggle(since_start)
    }

    /// The SDR choice.
    pub(crate) fn sdr(&self) -> &OutputColorChoice {
        &self.sdr
    }

    /// The HDR10 choice, if the schedule asks for HDR.
    pub(crate) fn hdr(&self) -> Option<&OutputColorChoice> {
        self.hdr.as_ref()
    }
}

/// A WARN where `choice` is HDR10 whose display peak is below its SDR white (an override, or
/// an EDID, that says so; J-2463): it is shown as asked, and S10 decides whether to clamp.
fn warn_of_a_dim_peak(choice: &OutputColorChoice) {
    if let OutputColor::Hdr10 {
        reference_white,
        display: luminance,
    } = choice.color()
        && luminance.peak < *reference_white
    {
        tracing::warn!(
            peak = luminance.peak.get(),
            sdr_white = reference_white.get(),
            "{PEAK_BELOW_SDR_WHITE}"
        );
    }
}

/// What the driver acts on: the output, the renderer of its view, the KMS device of its
/// connector, the output's scene (what a frame of the scene draws) and the planes a frame of
/// it may use (the plane policy's wish), and the clock of the step times.
pub(crate) struct Target<'a, S, C, V, K> {
    pub(crate) output: &'a mut OutputRenderState<S, DrmPresenter<C>>,
    pub(crate) renderer: &'a mut V,
    pub(crate) kms: &'a mut K,
    pub(crate) scene: &'a SceneSnapshot,
    pub(crate) client_commit: Option<MonoTime>,
    /// The planes a frame of `scene` may use; the black frames use none.
    pub(crate) planes: PlaneFlags,
    pub(crate) clock: &'a dyn Clock,
    /// Whether kokeWM's open fds are at its limit now: asked of a failed first frame or
    /// rollback SetFormat whose errno does not tell whether it failed for want of fds
    /// (`presenter::for_want_of_fds`).
    pub(crate) at_fd_limit: fn() -> bool,
    /// Whether a part of the device is leased (ADR-044): KMS may be busy then with a commit
    /// of the lessee's.
    pub(crate) leased: bool,
}

/// A frame the driver presented, for the app's pacing and stats: when it started, and how
/// its present ended.
#[derive(Debug)]
pub(crate) struct DrivenFrame {
    pub(crate) t_render: MonoTime,
    pub(crate) t_submit: MonoTime,
    pub(crate) client_commit: Option<MonoTime>,
    pub(crate) result: Result<FrameOutcome, FrameError>,
    /// The color epoch it was drawn at: once it is shown, the app tells the driver
    /// ([`HdrDriver::shown`]).
    pub(crate) epoch: OutputColorEpoch,
}

/// What a call of the driver did that the app carries out.
#[derive(Debug, Default)]
pub(crate) struct Driven {
    /// The frames presented, in order.
    pub(crate) frames: Vec<DrivenFrame>,
    /// The output's color is unknown (a rollback, or the SDR fallback of a resume,
    /// failed): the session ends with exit code 4, and the guard restores SDR.
    pub(crate) fatal: bool,
    /// A resume could not show the desired HDR and showed SDR instead: the app takes SDR as
    /// what the head shows and wants of it (CP-M5b-2 I4-02).
    pub(crate) fell_back_to_sdr: bool,
    /// A step of the switch failed for want of fds and waits
    /// ([`HdrDriver::step_waits`]) with no failed frame among `frames` to tell it (a
    /// rollback's SetFormat): the app counts it as a present that failed for want of fds, so
    /// that the head's clock retries it (W8-R3#3(b)).
    pub(crate) waits_for_fds: bool,
}

/// The color switch of the TTY output (M1b 4.5): runs the actions of a [`ColorSwitch`] of
/// [`OutputColorChoice`]s, feeds it the events of the output and the session, and keeps the
/// desired choice.
///
/// It follows the switch's driver contract: every flip and, once no flip is pending after a
/// hold or a flip, `NoFlipPending`; every pause and resume; a step that found the session
/// gone is `SessionGone` (Apply, SetFormat) or nothing (a present: the pause follows). A
/// step that finds a flip pending waits for the flip. The black frame is an empty scene
/// drawn over the whole output; the first frame is a frame of the scene, checked as every
/// frame is. A first frame that failed for want of fds is not refused: it waits for the app
/// to present it again ([`HdrDriver::retry_step`]) when its frame clock retries the failed
/// present (judgment-log J-10122; H1-5). So does the rollback's SetFormat (W8-R3#3(b)), and so
/// does either frame that found the GPU busy, or KMS while a part of the device is leased
/// (`present_failures::was_busy`), for up to [`BUSY_FOR`].
#[derive(Debug)]
pub(crate) struct HdrDriver {
    colors: ColorSchedule,
    switch: ColorSwitch<OutputColorChoice>,
    /// The output's three colors (m5b-plan 4.3): what it is to show (what the start and
    /// every activation write), what its frames are drawn for (its scanout depth and encode
    /// plan) with the epoch of that drawing, and what its screen shows.
    states: OutputColorStates<OutputColorChoice>,
    /// The choice of the latest request, which the next switch goes to.
    requested: ColorRequest,
    /// From Hold to Release, independent of later requests replacing the queued choice.
    leg: Option<ColorRequest>,
    /// The HDR overrides of the last completed switch, retained across rollback.
    settled_hdr: Option<ColorOverrides>,
    /// A resume waits for a flip queued before the pause to set the desired depth and plan.
    resuming: bool,
    /// The latest request made while `resuming`: the activation wrote the desired choice
    /// already, so it is made once the resume is complete, or at the next pause.
    after_resume: Option<ColorRequest>,
    /// A step the switch asked for while a flip was pending, or a color commit the device's
    /// order kept: run after the flip, or once the order hands it back.
    deferred: Option<SwitchAction<OutputColorChoice>>,
    /// The order handed back the kept commit: the next commit is made without asking it.
    admitted: bool,
    /// The switch frame whose flip is awaited.
    awaiting: Option<SwitchFrame>,
    /// A step of the switch failed for want of fds, or for a busy GPU or KMS: the switch
    /// keeps it, and it is made again by [`HdrDriver::retry_step`].
    waiting: Option<Waiting>,
    /// When the switch's black frame, or the first frame of the color it goes to or back to,
    /// first found the GPU or KMS busy, with no other failure since.
    busy_since: Option<MonoTime>,
    /// Switches started so far.
    switches: u32,
    /// `--debug-fail-hdr-first-frame N`.
    fail_first_frame: Option<NonZeroU32>,
    /// Shared with the output's chain ([`Failing`]).
    faults: Faults,
    /// The steps of the running switch, for its log line.
    record: Option<SwitchRecord>,
    /// The three-way disagreement was logged, and has not ended since.
    disagreeing: bool,
    /// The CRTC's VRR_ENABLED as the latest color commit read it back.
    read_back_vrr: Option<bool>,
}

/// A step of a switch that failed for now (for want of fds, or for a busy GPU or KMS) and
/// waits to be made again.
#[derive(Copy, Clone, Debug)]
enum Waiting {
    /// The black frame.
    Black,
    /// The first frame of the color the output now draws (`reset_state`: its retry with the
    /// whole state).
    FirstFrame { reset_state: bool },
    /// The rollback's SetFormat to `choice`'s depth.
    SetFormat(OutputColorChoice),
}

/// A frame of a switch.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SwitchFrame {
    Black,
    /// The first frame of a choice; `reset_state` for its retry, presented again after
    /// Smithay's `reset_state`.
    First {
        reset_state: bool,
    },
}

/// What a switch did, for its log line.
#[derive(Debug)]
struct SwitchRecord {
    n: u32,
    from: OutputColorChoice,
    to: OutputColorChoice,
    held_at: MonoTime,
    black_flipped: Option<MonoTime>,
    /// The forward Apply's blocking time, and the rollback's.
    apply: Option<Duration>,
    rollback_apply: Option<Duration>,
    set_format: Option<Duration>,
    /// When the first frame of the switch's goal was presented and flipped.
    first_presented: Option<MonoTime>,
    first_flipped: Option<MonoTime>,
    /// How the first frame of the goal reached the screen: `flip`, `reset_state`, or
    /// `refused` (twice, which rolls back).
    first_frame: Option<&'static str>,
    /// From the forward Apply's read-back: `good`, or `bad` for a link that failed to
    /// train; none where the connector has no link-status.
    link_status: Option<&'static str>,
    vrr_enabled: Option<bool>,
    rolled_back: bool,
    completed_on_resume: bool,
}

impl SwitchRecord {
    fn new(n: u32, from: OutputColorChoice, to: OutputColorChoice, held_at: MonoTime) -> Self {
        Self {
            n,
            from,
            to,
            held_at,
            black_flipped: None,
            apply: None,
            rollback_apply: None,
            set_format: None,
            first_presented: None,
            first_flipped: None,
            first_frame: None,
            link_status: None,
            vrr_enabled: None,
            rolled_back: false,
            completed_on_resume: false,
        }
    }

    /// An Apply of `choice` took `took` and ended with `result`.
    fn applied(
        &mut self,
        choice: &OutputColorChoice,
        took: Duration,
        result: &Result<ReadBack, ColorApplyError>,
    ) {
        if *choice != self.to {
            self.rolled_back = true;
            self.rollback_apply = Some(took);
            return;
        }
        self.apply = Some(took);
        self.link_status = match result {
            Ok(read_back) => read_back
                .link_good
                .map(|good| if good { "good" } else { "unknown" }),
            Err(ColorApplyError::LinkBad) => Some("bad"),
            Err(_) => None,
        };
        self.vrr_enabled = result.as_ref().ok().and_then(|r| r.vrr_enabled);
    }

    /// Logs the switch, which ends at `now` showing `shows`, or with its rollback failed.
    fn log_done(&self, shows: &OutputColorChoice, now: MonoTime, rollback_failed: bool) {
        let held =
            |t: Option<MonoTime>| t.map(|t| millis(t.saturating_duration_since(self.held_at)));
        let first_frame_ms = self
            .first_presented
            .zip(self.first_flipped)
            .map(|(presented, flipped)| millis(flipped.saturating_duration_since(presented)));
        tracing::info!(
            n = self.n,
            from = name(&self.from),
            to = name(&self.to),
            shows = name(shows),
            rolled_back = self.rolled_back,
            rollback_failed,
            completed_on_resume = self.completed_on_resume,
            black_ms = held(self.black_flipped),
            apply_ms = self.apply.map(millis),
            set_format_ms = self.set_format.map(millis),
            first_frame = self.first_frame,
            first_frame_ms,
            rollback_apply_ms = self.rollback_apply.map(millis),
            link_status = self.link_status,
            vrr_enabled = self.vrr_enabled,
            total_ms = millis(now.saturating_duration_since(self.held_at)),
            "{SWITCH_DONE}"
        );
    }
}

type Event = SwitchEvent<OutputColorChoice>;
type Action = SwitchAction<OutputColorChoice>;

impl HdrDriver {
    /// A driver of `colors`, starting with the choice asked at the start.
    /// `fail_first_frame`: the Nth switch's first frame and its retry are refused, through
    /// `faults` (shared with the output's chain).
    pub(crate) fn new(
        colors: ColorSchedule,
        fail_first_frame: Option<NonZeroU32>,
        faults: Faults,
    ) -> Self {
        let requested = colors.scheduled(Duration::ZERO);
        Self {
            colors,
            switch: ColorSwitch::new(),
            states: OutputColorStates::new(requested.choice),
            requested,
            leg: None,
            settled_hdr: requested.hdr,
            resuming: false,
            after_resume: None,
            deferred: None,
            admitted: false,
            awaiting: None,
            waiting: None,
            busy_since: None,
            switches: 0,
            fail_first_frame,
            faults,
            record: None,
            disagreeing: false,
            read_back_vrr: None,
        }
    }

    /// Preserve the active profile during an HDR exit or after a refused change.
    pub(super) fn hdr_to_keep(&self) -> Option<DesiredColor> {
        let request = self.after_resume.unwrap_or(self.requested);
        if request.hdr.is_some() && (self.held() || request.choice == *self.states.applied()) {
            return None;
        }
        self.settled_hdr.map(DesiredColor::Hdr)
    }

    /// The choices over time.
    pub(crate) fn colors(&self) -> &ColorSchedule {
        &self.colors
    }

    /// The applied color for the next scene, including the first frame after a switch.
    pub(crate) fn drawing_color(&self) -> &OutputColor {
        self.states.applied().color()
    }

    /// What the output is to show: the activations write its connector state.
    pub(crate) fn desired(&self) -> &OutputColorChoice {
        self.states.desired()
    }

    /// Whether the output is driven for `color`, with no switch on its way: asking for it would
    /// change nothing.
    pub(crate) fn is_driven_for(&self, color: DesiredColor) -> bool {
        !self.held() && (self.colors.choice(color)).is_ok_and(|choice| choice == *self.desired())
    }

    /// What the output's screen shows: a frame of the color its frames are drawn for was
    /// shown ([`Self::shown`]).
    pub(crate) fn presented(&self) -> &OutputColorChoice {
        self.states.presented()
    }

    /// The epoch of the color the output's frames are drawn for now: it goes on before the
    /// first frame of a new color is drawn (ADR-029 decision 34).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "W1 adapts by the drawing epoch (W7 draws the output's frames at it)"
        )
    )]
    pub(crate) fn epoch(&self) -> OutputColorEpoch {
        self.states.epoch()
    }

    /// A frame drawn at `epoch` was shown (its flip completed): what the screen shows, if
    /// that changed it (the first frame of a new color; a frame of an older epoch, or of a
    /// rollback to what was shown, changes nothing).
    pub(crate) fn shown(&mut self, epoch: OutputColorEpoch) -> Option<OutputColorChoice> {
        self.states.shown(epoch)
    }

    /// The CRTC's VRR_ENABLED as the latest color commit of a switch read it back, once
    /// (`None` before one, after it was taken, or where KMS reports none), for the app to
    /// check against the VRR applied when the switch ends (m5a-tables V-E13).
    pub(crate) fn take_read_back_vrr(&mut self) -> Option<bool> {
        self.read_back_vrr.take()
    }

    /// Whether the driver switches the output's color (from the switch's start to its end;
    /// the VRR policy's color switch, m5a-tables 4.2).
    pub(crate) fn switching(&self) -> bool {
        self.leg.is_some()
    }

    /// Whether the driver holds the output: nothing else is drawn on it.
    pub(crate) fn held(&self) -> bool {
        self.switching() || self.resuming
    }

    /// Whether a step of the switch failed for now and waits to be made again
    /// ([`Self::retry_step`]): the black frame, the first frame of the switch's color, or the
    /// rollback's SetFormat (W8-R3#3(b)).
    pub(crate) fn step_waits(&self) -> bool {
        self.waiting.is_some()
    }

    /// Makes again the step that failed for now: presents the black frame or the first frame
    /// in full, or sets the rollback's format; nothing if none waits ([`Self::step_waits`]).
    /// The app calls it when the frame clock's retry of the failed present comes
    /// (judgment-log J-10122: such failures do not count to the eight, and those for want of
    /// fds end the session only after a minute; H1-5).
    pub(crate) fn retry_step<S, C, V, K>(&mut self, t: &mut Target<'_, S, C, V, K>) -> Driven
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let mut driven = Driven::default();
        let event = match self.waiting.take() {
            None => return driven,
            Some(Waiting::Black) => self.present_black(t, &mut driven),
            Some(Waiting::FirstFrame { reset_state }) => {
                let forward = self
                    .record
                    .as_ref()
                    .is_some_and(|r| r.to == *self.states.applied());
                t.output
                    .invalidate_render_state(InvalidateReason::ColorSwitch);
                self.show_first(reset_state, forward, t, &mut driven)
            }
            Some(Waiting::SetFormat(choice)) => self.set_format(choice, t, &mut driven),
        };
        if let Some(event) = event {
            self.run(event, t, &mut driven);
        }
        driven
    }

    /// Start-up, before the output's scanout chain is made: writes the desired connector
    /// state (which also clears what an HDR session or probe left).
    pub(crate) fn write_start_color(
        &self,
        kms: &mut impl ConnectorColor,
    ) -> Result<ReadBack, ColorApplyError> {
        kms.apply(self.states.desired().connector())
    }

    /// Start-up, before the output's first frame: its scanout depth and encode plan become
    /// the desired choice's.
    pub(crate) fn start_output<S: OutputSceneOps, C: ScanoutChain>(
        &mut self,
        output: &mut OutputRenderState<S, DrmPresenter<C>>,
    ) -> Result<(), ScanoutError> {
        let desired = *self.states.desired();
        self.show(output, &desired)
    }

    /// Makes the output's scanout depth `choice`'s, then draws its frames in `choice`: its
    /// frames are drawn at the epoch of `choice` applied (a new one if it is another color
    /// than the applied one) with its encode plan, and the render state is invalidated if
    /// the epoch or the plan changes (ADR-029 decision 39: an epoch of the same encode too).
    fn show<S: OutputSceneOps, C: ScanoutChain>(
        &mut self,
        output: &mut OutputRenderState<S, DrmPresenter<C>>,
        choice: &OutputColorChoice,
    ) -> Result<(), ScanoutError> {
        if output.presenter_mut().depth() != choice.depth() {
            output.presenter_mut().set_format(choice.depth())?;
        }
        let epoch = self.states.apply(*choice);
        if matches!(choice.color(), OutputColor::Sdr) {
            self.settled_hdr = None;
        }
        let plan = choice.color().encode_plan();
        if *output.encode() != plan || output.color_epoch() != epoch {
            output.set_color(choice.color(), epoch);
        }
        Ok(())
    }

    /// The activation with the desired choice failed for a reason of its color (KMS refused
    /// it, not the session): SDR becomes the desired choice. Whether it was not already.
    pub(crate) fn fall_back_to_sdr(&mut self) -> bool {
        let sdr = *self.colors.sdr();
        if *self.states.desired() == sdr {
            return false;
        }
        self.states.desire(sdr);
        true
    }

    /// A frame of the output's scene, or black when the connector's color, the scanout
    /// depth and the encode plan disagree (an ERROR when that starts).
    pub(crate) fn present<S, C, V, K>(&mut self, t: &mut Target<'_, S, C, V, K>) -> DrivenFrame
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let written = *t.kms.written();
        let depth = t.output.presenter_mut().depth();
        let plan = *t.output.encode();
        if self.agree(&written, depth, &plan) {
            self.disagreeing = false;
            let applied = self.states.applied();
            let planes = if depth == ScanoutDepth::Bits10
                && (applied.connector() != &written
                    || applied.depth() != depth
                    || applied.color().encode_plan() != plan)
            {
                PlaneFlags::COMPOSITE
            } else {
                t.planes
            };
            return present_scene(t, t.scene, t.client_commit, planes, self.states.epoch());
        }
        if !self.disagreeing {
            self.disagreeing = true;
            tracing::error!(
                connector = ?written,
                ?depth,
                pq = plan.pq().is_some(),
                "{DISAGREE}"
            );
        }
        present_scene(
            t,
            &SceneSnapshot::default(),
            None,
            PlaneFlags::COMPOSITE,
            self.states.epoch(),
        )
    }

    /// The schedule's time `since_start`: asks for its choice.
    pub(crate) fn follow_schedule<S, C, V, K>(
        &mut self,
        since_start: Duration,
        t: &mut Target<'_, S, C, V, K>,
    ) -> Driven
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let to = self.colors.scheduled(since_start);
        self.ask_for(to, t)
    }

    /// A color step of the configuration (m2-plan 3.24): asks for its choice as the
    /// schedule's toggles ask for theirs. Refused, before anything changes, if the sink
    /// cannot show it.
    pub(crate) fn ask<S, C, V, K>(
        &mut self,
        color: DesiredColor,
        t: &mut Target<'_, S, C, V, K>,
    ) -> Result<Driven, ColorChoiceError>
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let to = ColorRequest {
            choice: self.colors.choice(color)?,
            hdr: match color {
                DesiredColor::Hdr(overrides) => Some(overrides),
                DesiredColor::Sdr | DesiredColor::Sdr10 => None,
            },
        };
        Ok(self.ask_for(to, t))
    }

    /// Asks for `to` (once the resume is complete, while it waits for a flip).
    fn ask_for<S, C, V, K>(&mut self, to: ColorRequest, t: &mut Target<'_, S, C, V, K>) -> Driven
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let mut driven = Driven::default();
        if self.resuming {
            self.after_resume = Some(to);
        } else {
            self.request(to, t, &mut driven);
        }
        driven
    }

    /// Whether the connector's written state, the scanout depth and the encode plan are
    /// those of one choice the driver knows: the schedule's, what the output is to show and
    /// what it shows.
    fn agree(&self, written: &ConnectorColorState, depth: ScanoutDepth, plan: &EncodePlan) -> bool {
        [
            Some(self.colors.sdr()),
            self.colors.hdr(),
            Some(self.states.desired()),
            Some(self.states.applied()),
        ]
        .into_iter()
        .flatten()
        .any(|c| c.connector() == written && c.depth() == depth && c.color().encode_plan() == *plan)
    }

    /// A flip of the output completed (the presenter took it).
    pub(crate) fn flipped<S, C, V, K>(&mut self, t: &mut Target<'_, S, C, V, K>) -> Driven
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let mut driven = Driven::default();
        if let Some(frame) = self.awaiting.take() {
            self.note_flip(frame, t.clock.now());
        }
        let flip_pending = |t: &mut Target<'_, S, C, V, K>| t.output.presenter_mut().flip_pending();
        if self.resuming {
            if !flip_pending(t) {
                self.complete_resume(t, &mut driven);
            }
            return driven;
        }
        if let Some(action) = self.deferred.take() {
            if flip_pending(t) {
                self.deferred = Some(action);
            } else if let Some(event) = self.execute(action, t, &mut driven) {
                self.run(event, t, &mut driven);
            }
            return driven;
        }
        self.run(Event::Flipped, t, &mut driven);
        if !flip_pending(t) {
            self.run(Event::NoFlipPending, t, &mut driven);
        }
        driven
    }

    /// The device's order handed back the color commit it kept (`ConnectorColor::may_commit`
    /// was false, m5a-plan 4.11): the step that waited for it runs now, unless a flip is
    /// pending (the flip runs it then).
    pub(crate) fn admitted<S, C, V, K>(&mut self, t: &mut Target<'_, S, C, V, K>) -> Driven
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let mut driven = Driven::default();
        let Some(action) = self.deferred.take() else {
            return driven;
        };
        if t.output.presenter_mut().flip_pending() {
            self.deferred = Some(action);
            return driven;
        }
        self.admitted = true;
        let event = self.execute(action, t, &mut driven);
        self.admitted = false;
        if let Some(event) = event {
            self.run(event, t, &mut driven);
        }
        driven
    }

    /// The session was paused (the device is paused).
    pub(crate) fn paused<S, C, V, K>(&mut self, t: &mut Target<'_, S, C, V, K>) -> Driven
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        self.resuming = false;
        self.deferred = None;
        self.waiting = None;
        self.busy_since = None;
        let mut driven = Driven::default();
        self.run(Event::Paused, t, &mut driven);
        if let Some(to) = self.after_resume.take() {
            self.request(to, t, &mut driven);
        }
        driven
    }

    /// The session is active again: the activation wrote the desired connector state, the
    /// presenter was resumed and the render state invalidated. Sets the desired depth and
    /// plan (after a flip still pending) and ends an interrupted switch.
    pub(crate) fn resumed<S, C, V, K>(&mut self, t: &mut Target<'_, S, C, V, K>) -> Driven
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let mut driven = Driven::default();
        self.deferred = None;
        let desired = *self.states.desired();
        let changes = t.output.presenter_mut().depth() != desired.depth()
            || *t.output.encode() != desired.color().encode_plan();
        if changes && t.output.presenter_mut().flip_pending() {
            self.resuming = true;
            return driven;
        }
        self.complete_resume(t, &mut driven);
        driven
    }

    /// The resume sets the desired depth and plan (no flip is pending), falling back to SDR
    /// if it cannot, then tells the switch.
    fn complete_resume<S, C, V, K>(&mut self, t: &mut Target<'_, S, C, V, K>, driven: &mut Driven)
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        self.resuming = false;
        let desired = *self.states.desired();
        match self.show(t.output, &desired) {
            Ok(()) => {}
            Err(e) if scanout_step(&e) != Some(StepResult::Failed) => {
                // The session is going away again (or a flip came back): the next resume
                // starts over.
                tracing::info!(%e, "the output cannot take the desired color yet");
                self.resuming = true;
                return;
            }
            Err(e) => {
                let sdr = *self.colors.sdr();
                if desired == sdr {
                    tracing::error!(%e, "{RESUME_FAILED}");
                    driven.fatal = true;
                    return;
                }
                tracing::warn!(%e, to = name(&desired), "{RESUME_FALLBACK}");
                let applied = t
                    .output
                    .presenter_mut()
                    .when_idle(|| t.kms.apply(sdr.connector()));
                let fallback = match applied {
                    Ok(Ok(_)) => self.show(t.output, &sdr).map_err(|e| {
                        let step = scanout_step(&e).unwrap_or(StepResult::Failed);
                        (step, e.to_string())
                    }),
                    Ok(Err(e)) => Err((apply_failure(&e), e.to_string())),
                    Err(e) => Err((StepResult::Failed, e.to_string())),
                };
                match fallback {
                    Ok(()) => {
                        self.states.desire(sdr);
                        driven.fell_back_to_sdr = true;
                    }
                    Err((StepResult::Failed, e)) => {
                        tracing::error!(error = %e, "{RESUME_FAILED}");
                        driven.fatal = true;
                        return;
                    }
                    Err((_, e)) => {
                        tracing::info!(error = %e, "the output cannot take SDR yet");
                        self.resuming = true;
                        return;
                    }
                }
            }
        }
        self.run(Event::Resumed, t, driven);
        if let Some(to) = self.after_resume.take() {
            self.request(to, t, driven);
        }
    }

    /// Asks the switch for `to`, from the desired choice (what the output shows, or what the
    /// resume shows while the session is paused).
    fn request<S, C, V, K>(
        &mut self,
        to: ColorRequest,
        t: &mut Target<'_, S, C, V, K>,
        driven: &mut Driven,
    ) where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        self.requested = to;
        let from = *self.states.desired();
        // Equivalent choices (e.g. implicit and explicit 203 nits) need no new flip.
        if let Some(leg) = &mut self.leg {
            if leg.choice == to.choice {
                leg.hdr = to.hdr;
            }
        } else if from == to.choice {
            self.settled_hdr = to.hdr;
        }
        self.run(
            Event::Requested {
                from,
                to: to.choice,
            },
            t,
            driven,
        );
    }

    /// Feeds `event` to the switch and runs its actions, and the events they end with.
    fn run<S, C, V, K>(&mut self, event: Event, t: &mut Target<'_, S, C, V, K>, driven: &mut Driven)
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let mut events = VecDeque::from([event]);
        while let Some(event) = events.pop_front() {
            for action in self.switch.handle(event) {
                events.extend(self.execute(action, t, driven));
            }
        }
    }

    /// Runs one action of the switch; the event it ended with, if it ended at once.
    fn execute<S, C, V, K>(
        &mut self,
        action: Action,
        t: &mut Target<'_, S, C, V, K>,
        driven: &mut Driven,
    ) -> Option<Event>
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        match action {
            Action::Hold => self.hold(t),
            Action::PresentBlack => self.present_black(t, driven),
            Action::Apply(choice) => self.apply(choice, t),
            Action::SetFormat(choice) => self.set_format(choice, t, driven),
            Action::UseColor(choice) => {
                // A new color is drawn at a new epoch, before its first frame (ADR-029
                // decision 34): what the frames adapt to and are encoded for is that epoch's.
                let epoch = self.states.apply(choice);
                t.output.set_color(choice.color(), epoch);
                self.states.desire(choice);
                None
            }
            Action::PresentFull => self.present_first(false, t, driven),
            Action::ResetStateAndPresent => self.present_first(true, t, driven),
            Action::Release => {
                if let Some(leg) = self.leg.take() {
                    let applied = *self.states.applied();
                    if applied == self.requested.choice {
                        self.settled_hdr = self.requested.hdr;
                    } else if applied == leg.choice {
                        self.settled_hdr = leg.hdr;
                    }
                }
                if let Some(record) = self.record.take() {
                    record.log_done(self.states.applied(), t.clock.now(), false);
                }
                None
            }
            Action::CompleteOnResume(goal) => {
                self.leg = Some(if goal == self.requested.choice {
                    self.requested
                } else {
                    ColorRequest {
                        choice: goal,
                        hdr: self.settled_hdr,
                    }
                });
                self.states.desire(goal);
                if let Some(record) = &mut self.record {
                    record.completed_on_resume = true;
                }
                tracing::info!(to = name(&goal), "{SWITCH_COMPLETED_ON_RESUME}");
                None
            }
            Action::Fatal => {
                driven.fatal = true;
                if let Some(record) = self.record.take() {
                    record.log_done(self.states.applied(), t.clock.now(), true);
                }
                tracing::error!(shows = name(self.states.applied()), "{ROLLBACK_FAILED}");
                None
            }
        }
    }

    /// A switch starts: from what the output shows to the latest request.
    fn hold<S, C, V, K>(&mut self, t: &mut Target<'_, S, C, V, K>) -> Option<Event>
    where
        S: OutputSceneOps,
        C: ScanoutChain,
    {
        self.leg = Some(self.requested);
        self.awaiting = None;
        self.waiting = None;
        self.busy_since = None;
        self.switches = self.switches.saturating_add(1);
        let (from, to) = (*self.states.applied(), self.requested.choice);
        tracing::info!(
            n = self.switches,
            from = name(&from),
            to = name(&to),
            "{SWITCH_STARTED}"
        );
        self.record = Some(SwitchRecord::new(self.switches, from, to, t.clock.now()));
        (!t.output.presenter_mut().flip_pending()).then_some(Event::NoFlipPending)
    }

    /// Whether a frame of the switch that failed with `error` waits to be presented again: the
    /// GPU or KMS was busy, and has been for less than [`BUSY_FOR`]. Past that the frame is
    /// refused, for the switch to end as after any refusal.
    fn waits_for_busy<S, C, V, K>(
        &mut self,
        error: &PresentError,
        t: &Target<'_, S, C, V, K>,
    ) -> bool {
        if !was_busy(error, t.leased) {
            self.busy_since = None;
            return false;
        }
        let now = t.clock.now();
        let since = *self.busy_since.get_or_insert(now);
        now.saturating_duration_since(since) < BUSY_FOR
    }

    /// An empty scene over the whole output, so that it flips. One that finds the GPU or KMS
    /// busy waits to be presented again ([`Self::waits_for_busy`]).
    fn present_black<S, C, V, K>(
        &mut self,
        t: &mut Target<'_, S, C, V, K>,
        driven: &mut Driven,
    ) -> Option<Event>
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
    {
        t.output
            .invalidate_render_state(InvalidateReason::ColorSwitch);
        let frame = present_scene(
            t,
            &SceneSnapshot::default(),
            None,
            PlaneFlags::COMPOSITE,
            self.states.epoch(),
        );
        let event = match &frame.result {
            Ok(FrameOutcome::Queued { .. }) => {
                self.awaiting = Some(SwitchFrame::Black);
                None
            }
            Err(e) if refused_for_session(&e.error) => None,
            Err(e) if self.waits_for_busy(&e.error, t) => {
                tracing::debug!(error = %e.error.with_causes(), "{FRAME_WAITS}");
                self.waiting = Some(Waiting::Black);
                None
            }
            Ok(FrameOutcome::Skipped | FrameOutcome::Captured { .. }) => {
                tracing::warn!("{SWITCH_ABANDONED}");
                Some(Event::BlackRefused)
            }
            Err(e) => {
                tracing::warn!(error = %e.error, "{SWITCH_ABANDONED}");
                Some(Event::BlackRefused)
            }
        };
        driven.frames.push(frame);
        event
    }

    /// Writes `choice`'s connector state while no flip is pending.
    fn apply<S, C, V, K>(
        &mut self,
        choice: OutputColorChoice,
        t: &mut Target<'_, S, C, V, K>,
    ) -> Option<Event>
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        K: ConnectorColor,
    {
        let Target {
            output, kms, clock, ..
        } = t;
        // The device's order may keep the commit for later; it hands it back (`admitted`).
        let admitted = std::mem::take(&mut self.admitted);
        if !output.presenter_mut().flip_pending() && !admitted && !kms.may_commit() {
            self.deferred = Some(Action::Apply(choice));
            return None;
        }
        let started = clock.now();
        let Ok(result) = output
            .presenter_mut()
            .when_idle(|| kms.apply(choice.connector()))
        else {
            self.deferred = Some(Action::Apply(choice));
            return None;
        };
        let took = clock.now().saturating_duration_since(started);
        let step = applied(&result);
        if let Ok(read_back) = &result {
            self.read_back_vrr = read_back.vrr_enabled;
        }
        if let Some(record) = &mut self.record {
            record.applied(&choice, took, &result);
            if let Err(e) = &result
                && step == StepResult::Failed
                && choice == record.to
            {
                tracing::warn!(step = "apply", error = %e, "{STEP_FAILED}");
            }
        }
        Some(Event::Applied(step))
    }

    /// Makes the chain's buffers `choice`'s depth while no flip is pending. A chain that has
    /// that depth already is left as it is (a rollback after a refused Apply or SetFormat:
    /// the chain kept its buffers); the `UseColor` that follows draws the next frame in full.
    /// The rollback's SetFormat that failed for want of fds keeps its step (instead of failing
    /// the rollback, which ends the session): it waits to be made again
    /// ([`Self::retry_step`]), and `driven` tells the app to retry it as a failed present
    /// (judgment-log J-11489; W8-R3#3(b)).
    fn set_format<S, C, V, K>(
        &mut self,
        choice: OutputColorChoice,
        t: &mut Target<'_, S, C, V, K>,
        driven: &mut Driven,
    ) -> Option<Event>
    where
        S: OutputSceneOps,
        C: ScanoutChain,
    {
        if t.output.presenter_mut().depth() == choice.depth() {
            return Some(Event::FormatSet(StepResult::Ok));
        }
        let started = t.clock.now();
        let result = t.output.presenter_mut().set_format(choice.depth());
        let took = t.clock.now().saturating_duration_since(started);
        let step = match &result {
            Ok(()) => StepResult::Ok,
            Err(e) => match scanout_step(e) {
                Some(step) => step,
                None => {
                    self.deferred = Some(Action::SetFormat(choice));
                    return None;
                }
            },
        };
        let rolling_back = self.record.as_ref().is_some_and(|r| choice != r.to);
        if let Err(e @ (ScanoutError::Kms(cause) | ScanoutError::Render(cause))) = &result
            && rolling_back
            && for_want_of_fds(cause.as_ref(), t.at_fd_limit)
        {
            tracing::debug!(error = %e, "{SET_FORMAT_WAITS}");
            self.waiting = Some(Waiting::SetFormat(choice));
            driven.waits_for_fds = true;
            return None;
        }
        if let Some(record) = &mut self.record
            && choice == record.to
        {
            record.set_format = Some(took);
            if let Err(e) = &result
                && step == StepResult::Failed
            {
                tracing::warn!(step = "set_format", error = %e, "{STEP_FAILED}");
            }
        }
        Some(Event::FormatSet(step))
    }

    /// The first frame of the color the output now draws; if `reset_state`, its retry, after
    /// Smithay's `reset_state`.
    fn present_first<S, C, V, K>(
        &mut self,
        reset_state: bool,
        t: &mut Target<'_, S, C, V, K>,
        driven: &mut Driven,
    ) -> Option<Event>
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        let forward = self
            .record
            .as_ref()
            .is_some_and(|r| r.to == *self.states.applied());
        if reset_state {
            // Smithay reads the CRTC back from KMS, and the next frame is a full one with
            // every plane it may use, tested again. It is drawn at its buffer age: in full, as
            // the refused one was, since a refused queue forgot the contents. Within the
            // session KMS holds what Smithay committed, so that is a page flip, not a modeset
            // (unlike after a resume, whose activation turned the outputs off).
            if let Err(e) = t.output.presenter_mut().resume() {
                if refused_for_session(&e) {
                    return None;
                }
                return Some(self.first_frame_refused(true, forward, &e.to_string()));
            }
        } else {
            self.busy_since = None;
            if forward {
                self.arm_injected_refusals();
            }
            if let Some(record) = &mut self.record
                && forward
            {
                record.first_presented = Some(t.clock.now());
            }
        }
        self.show_first(reset_state, forward, t, driven)
    }

    /// Presents the first frame of the color the output now draws (`reset_state`: its retry
    /// with the whole state). One that failed for want of fds, or found the GPU or KMS busy
    /// ([`Self::waits_for_busy`]), keeps the switch at its step: it waits to be presented again
    /// ([`Self::retry_step`]) instead of being refused, which would roll back, and fail the
    /// session where the rollback's is refused too (H1-5).
    fn show_first<S, C, V, K>(
        &mut self,
        reset_state: bool,
        forward: bool,
        t: &mut Target<'_, S, C, V, K>,
        driven: &mut Driven,
    ) -> Option<Event>
    where
        S: OutputSceneOps,
        C: ScanoutChain,
        V: OutputViewSource<S>,
        K: ConnectorColor,
    {
        // The first frame of the new color is the switch's own and takes no plane: the
        // planes were wished for the color before it (m5b-plan 6.3; an HDR output's planes
        // would show a client buffer and the cursor unencoded). The next frame wishes anew.
        t.planes = PlaneFlags::COMPOSITE;
        let frame = self.present(t);
        let event = match &frame.result {
            Ok(FrameOutcome::Queued { .. }) => {
                self.awaiting = Some(SwitchFrame::First { reset_state });
                None
            }
            Err(e) if refused_for_session(&e.error) => None,
            Err(e)
                if self.waits_for_busy(&e.error, t)
                    || (!was_busy(&e.error, t.leased) && e.error.out_of_fds(t.at_fd_limit)) =>
            {
                tracing::debug!(error = %e.error.with_causes(), "{FRAME_WAITS}");
                self.waiting = Some(Waiting::FirstFrame { reset_state });
                None
            }
            Ok(FrameOutcome::Skipped | FrameOutcome::Captured { .. }) => {
                Some(self.first_frame_refused(reset_state, forward, "nothing to draw"))
            }
            Err(e) => Some(self.first_frame_refused(reset_state, forward, &e.error.to_string())),
        };
        driven.frames.push(frame);
        event
    }

    /// The first frame was refused, once or (`again`) twice.
    fn first_frame_refused(&mut self, again: bool, forward: bool, error: &str) -> Event {
        if !again {
            tracing::info!(error, "{FIRST_FRAME_RETRY}");
        } else if forward {
            if let Some(record) = &mut self.record {
                record.first_frame = Some("refused");
            }
            tracing::warn!(step = "first_frame", error, "{STEP_FAILED}");
        }
        Event::FirstFrameRefused
    }

    /// `--debug-fail-hdr-first-frame N`: the first frame of the Nth switch's goal and its
    /// retry are refused.
    fn arm_injected_refusals(&self) {
        if self.fail_first_frame.map(NonZeroU32::get) == Some(self.switches) {
            self.faults.refuse_queues(2);
            tracing::info!(n = self.switches, "{INJECTED_FIRST_FRAME}");
        }
    }

    /// The flip of the switch's `frame` happened at `now`.
    fn note_flip(&mut self, frame: SwitchFrame, now: MonoTime) {
        let Some(record) = &mut self.record else {
            return;
        };
        match frame {
            SwitchFrame::Black => record.black_flipped = Some(now),
            SwitchFrame::First { reset_state } => {
                if record.to == *self.states.applied() && record.first_frame.is_none() {
                    record.first_flipped = Some(now);
                    record.first_frame = Some(if reset_state { "reset_state" } else { "flip" });
                }
            }
        }
    }
}

/// Presents `scene` on the output, its elements on the planes `planes` allow, drawn at the
/// color epoch `epoch`.
fn present_scene<S, C, V, K>(
    t: &mut Target<'_, S, C, V, K>,
    scene: &SceneSnapshot,
    client_commit: Option<MonoTime>,
    planes: PlaneFlags,
    epoch: OutputColorEpoch,
) -> DrivenFrame
where
    S: OutputSceneOps,
    C: ScanoutChain,
    V: OutputViewSource<S>,
{
    let t_render = t.clock.now();
    let result = t.output.present(t.renderer, scene, planes);
    DrivenFrame {
        t_render,
        t_submit: t.clock.now(),
        client_commit,
        result,
        epoch,
    }
}

/// How a choice is logged.
fn name(choice: &OutputColorChoice) -> &'static str {
    match choice.color() {
        OutputColor::Sdr | OutputColor::SdrToneMapped { .. } => match choice.depth() {
            ScanoutDepth::Bits10 => "sdr10",
            ScanoutDepth::Bits8 => "sdr",
        },
        OutputColor::Hdr10 { .. } => "hdr",
    }
}

/// `d` in milliseconds.
fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// How an `Apply` ended, for the switch.
pub(crate) fn applied(result: &Result<ReadBack, ColorApplyError>) -> StepResult {
    result
        .as_ref()
        .map_or_else(apply_failure, |_| StepResult::Ok)
}

/// How an `Apply` (or an activation's color write) that failed with `e` ended: KMS
/// refusing the state, or a state that did not take, is a failure; a lost session (not the
/// DRM master, or paused) is none.
pub(crate) fn apply_failure(e: &ColorApplyError) -> StepResult {
    match e {
        ColorApplyError::NotMaster | ColorApplyError::Inactive => StepResult::SessionGone,
        ColorApplyError::Refused(_)
        | ColorApplyError::Unsupported(_)
        | ColorApplyError::ReadBackMismatch { .. }
        | ColorApplyError::LinkBad => StepResult::Failed,
    }
}

/// How a `SetFormat` that failed with `e` ended, for the switch: `None` while a flip is
/// pending (the step waits for it); a lost session is no failure.
pub(crate) fn scanout_step(e: &ScanoutError) -> Option<StepResult> {
    match e {
        ScanoutError::FlipPending => None,
        ScanoutError::Inactive | ScanoutError::NotMaster => Some(StepResult::SessionGone),
        ScanoutError::Render(_)
        | ScanoutError::Exhausted
        | ScanoutError::NoRenderFormat(_)
        | ScanoutError::Kms(_)
        | ScanoutError::NotYet(_) => Some(StepResult::Failed),
    }
}
