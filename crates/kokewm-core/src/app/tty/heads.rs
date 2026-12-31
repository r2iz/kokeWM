// SPDX-License-Identifier: GPL-3.0-or-later
//! The driven heads of the TTY mode (M2 B4; m2-plan 3.21, 3.22, 4.4): for each head that a
//! scanout chain drives, its output and what kokeWM keeps per output (a [`TtyHead`]).
//!
//! The configurator (`outputs`) hands each head's chain over when it turns the head on
//! ([`Adoption`], the configurator's [`ChainHolder`]): the head's connector color is written
//! first (the HDR driver's desired choice, from what the app wants of the head, or SDR when
//! KMS refuses it, which the configuration's color step then reports: m2-plan 3.24, O8),
//! then the head's `Output` is made in the chain's mode at the position,
//! scale and transform the app wants, its render state on the chain, with the choice's
//! scanout depth and encode plan; the output is staged in the state (`State::stage_output`),
//! and its first frame (of its scene) is presented: a modeset that KMS may refuse (m2-plan
//! 15.2, O1), which discards the output from the state again, telling no one, and refuses
//! the head; once it shows, the output is published and shows windows
//! (`State::publish_output`; W9#2). Only then does
//! the head get its `wl_output` global (clients that bind it are told which of their
//! surfaces are on it); the app's pacing takes its first frame. Letting a head go turns its
//! CRTC off, removes its output from the state (its windows go to the outputs left),
//! disables its global and drops its chain. What its planes scanned out retires with that
//! turn-off; when KMS refuses it (or it cannot be made: a flip pending, the session away)
//! what may still show stays held until a commit sets that CRTC anew or the activation turns
//! every CRTC off (m5a-tables 3.2 H-E9 to H-E11). The global is destroyed a while later
//! (m2-plan 3.25: 5 s), so that a client's bind racing its removal still finds it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_color::{ImageDescription, Lut3, Primaries};
use koke_geom::{OutputFrame, Point, Scale120, Transform};
use koke_resource::census::{Census, Tracked};
use koke_time::MonoTime;
use koke_timing::{FlipLimits, VblankClock};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::drm::DrmNode;
use smithay::output::{Mode as SmithayMode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;

use super::color::{ColorChoiceError, HdrMode, choose, color_description};
use super::hdr::{ColorSchedule, DrivenFrame, Failing, Faults, HdrDriver, Target, apply_failure};
use super::hdr_toggle::HdrSchedule;
use super::late_events::{FlipEvent, LateEvents};
use super::mirror::{HeadMirror, mirror_showing};
use super::outputs::configuration::{ConfigurationKms, HeadStart, PrepareError, PreparedIds};
use super::outputs::{ChainHolder, DeviceHeads, Drive, HeadFacts, HeadKms};
use super::power::HeadPower;
use super::ramps::RampPacing;
use super::vrr::{HeadVrr, VrrAsks, VrrCapability};
use super::vrr_pacing::HeadPacing;
use super::{TtyOutput, refresh_interval};
use crate::app::State;
use crate::app::census_keys::{OUTPUT_GLOBALS, TTY_OUTPUTS};
use crate::app::clock::MonotonicClock;
use crate::app::color::outputs::OutputColorEpoch;
use crate::app::cursor::path::CursorPathLog;
use crate::app::dmabuf::OutputFeedback;
use crate::app::effects::OutputGlasses;
use crate::app::frame_counts::FrameCounts;
use crate::app::frame_times::RecentFrames;
use crate::app::immediate::Immediate;
use crate::app::output_planes::OutputPlanes;
use crate::app::present_failures::{FailureRun, was_busy};
use crate::app::render_starts::{FrameStart, RenderStarts};
use crate::app::runtime::Runtime;
use crate::app::stats::{FrameLog, StatsWriter};
use crate::backend::tty::atomic_plan::EndState;
use crate::backend::tty::card::primary_plane_formats;
use crate::backend::tty::color::{
    ColorApplyError, ConnectorColorState, ConnectorColors, ConnectorRamps,
};
use crate::backend::tty::device_test::TestError;
use crate::backend::tty::kms::KmsDevice;
use crate::backend::tty::lease::LeaseKms;
use crate::elements::scene::SceneSnapshot;
use crate::geom_bridge::mode_size_to_smithay;
use crate::input::OutputId;
use crate::output::color_switch::StepResult;
use crate::output::configure::{
    ColorOverrides, DesiredColor, DesiredOutput, DesiredOutputs, HeadId, Mode, Power,
};
use crate::output::drm::{
    DrmPresenter, KmsScanout, ScanoutChain, ScanoutError, ScanoutFormat, refused_for_session,
};
use crate::output::render_state::FrameError;
use crate::output::{OutputRenderState, PlaneFlags, PresentError};

/// Makes the scanout chains of the heads on the KMS device `K` ([`DeviceChains`] on
/// hardware, a fake in tests): the chain the configurator asks a head for, and what a
/// configuration prepares, TESTs and makes its chains of (m5a-plan 4.8).
pub(crate) trait HeadChains<K, C> {
    /// Makes `connector`'s chain driven as `drive` says ([`HeadKms::create_chain`]).
    fn create(&mut self, kms: &mut K, connector: u32, drive: &Drive) -> Result<C, ScanoutError>;

    /// The formats the renderer draws (the scanout buffers' formats come from them).
    fn render_formats(&self, kms: &K) -> FormatSet;

    /// Prepares the first buffer of `connector`'s chain driven as `drive` says
    /// ([`ConfigurationKms::prepare_head`]), and how its chain is made of it.
    fn prepare(
        &mut self,
        kms: &mut K,
        connector: u32,
        drive: &Drive,
        format: &ScanoutFormat,
        color: &ConnectorColorState,
    ) -> Result<(PreparedChain<K, C>, PreparedIds), PrepareError>;

    /// TESTs `end` on the whole device (`device_test::run`).
    fn test(&mut self, kms: &mut K, end: &EndState) -> Result<(), TestError>;
}

/// The maker of the heads' chains the app is started with.
pub(crate) type ChainMaker<K, C> = Box<dyn HeadChains<K, C>>;

/// The first buffer a configuration prepared for a head, and how the head's chain is made
/// of it ([`ConfigurationKms::create_prepared_chain`]); dropping it lets the buffer, its
/// framebuffer and its blobs go.
pub(crate) struct PreparedChain<K, C>(PrepareChainFn<K, C>);

type PrepareChainFn<K, C> = Box<dyn FnOnce(&mut K, u32, &Drive) -> Result<C, ScanoutError>>;

impl<K, C> PreparedChain<K, C> {
    /// A prepared buffer that `make` makes a chain of (on the device, for the connector,
    /// driven as the drive says), holding what it captures until then.
    pub(crate) fn new(
        make: impl FnOnce(&mut K, u32, &Drive) -> Result<C, ScanoutError> + 'static,
    ) -> Self {
        Self(Box::new(make))
    }

    /// Makes the chain of `connector` driven as `drive` says on `kms`, starting with the
    /// prepared buffer.
    pub(crate) fn make(
        self,
        kms: &mut K,
        connector: u32,
        drive: &Drive,
    ) -> Result<C, ScanoutError> {
        (self.0)(kms, connector, drive)
    }
}

/// The chains of the heads on the KMS device on hardware: of the renderer's formats
/// ([`DeviceHeads`]), each chain's format and fencing logged, and the primary plane of its
/// CRTC read for the heads' scanout tranches ([`ScanoutPlanes`]).
pub(crate) struct DeviceChains {
    render_formats: FormatSet,
    /// The node of the client dmabufs the chains may scan out (the renderer's).
    render_node: Option<DrmNode>,
    planes: ScanoutPlanes,
}

impl DeviceChains {
    pub(crate) fn new(
        render_formats: FormatSet,
        render_node: Option<DrmNode>,
        planes: ScanoutPlanes,
    ) -> Self {
        Self {
            render_formats,
            render_node,
            planes,
        }
    }

    fn heads<'a>(&'a self, kms: &'a mut KmsDevice) -> DeviceHeads<'a> {
        DeviceHeads {
            kms,
            render_formats: &self.render_formats,
            render_node: self.render_node,
        }
    }
}

/// `connector`'s chain `scanout` was made on `kms` driven as `drive` says: its format and
/// whether its CRTC takes fences are logged, and its primary plane is read into `planes`.
fn chain_made(
    kms: &KmsDevice,
    planes: &ScanoutPlanes,
    connector: u32,
    drive: &Drive,
    scanout: &KmsScanout,
) {
    let (fourcc, modifiers) = scanout.format();
    let modifiers: Vec<String> = modifiers
        .iter()
        .map(|&m| format!("{:#x}", u64::from(m)))
        .collect();
    tracing::info!(connector, %fourcc, ?modifiers, "scanout chain");
    match kms.fencing_supported_on(drive.crtc) {
        Ok(supported) => tracing::info!(connector, crtc = drive.crtc, supported, "fencing"),
        Err(e) => tracing::warn!(connector, %e, "cannot read whether KMS takes IN_FENCE"),
    }
    match primary_plane_formats(kms.gbm(), drive.crtc) {
        Ok(formats) => planes.read(drive.crtc, formats),
        Err(e) => tracing::warn!(
            connector,
            %e,
            "the primary plane's formats cannot be read; its outputs have no scanout tranche"
        ),
    }
}

impl HeadChains<KmsDevice, KmsScanout> for DeviceChains {
    fn create(
        &mut self,
        kms: &mut KmsDevice,
        connector: u32,
        drive: &Drive,
    ) -> Result<KmsScanout, ScanoutError> {
        let scanout = self.heads(kms).create_chain(connector, drive)?;
        chain_made(kms, &self.planes, connector, drive, &scanout);
        Ok(scanout)
    }

    fn render_formats(&self, _kms: &KmsDevice) -> FormatSet {
        self.render_formats.clone()
    }

    fn prepare(
        &mut self,
        kms: &mut KmsDevice,
        connector: u32,
        drive: &Drive,
        format: &ScanoutFormat,
        color: &ConnectorColorState,
    ) -> Result<(PreparedChain<KmsDevice, KmsScanout>, PreparedIds), PrepareError> {
        let (prepared, ids) = self
            .heads(kms)
            .prepare_head(connector, drive, format, color)?;
        let (render_formats, render_node) = (self.render_formats.clone(), self.render_node);
        let planes = self.planes.clone();
        let chain = PreparedChain::new(move |kms: &mut KmsDevice, connector, drive: &Drive| {
            let mut heads = DeviceHeads {
                kms,
                render_formats: &render_formats,
                render_node,
            };
            let scanout = heads.create_prepared_chain(connector, drive, prepared)?;
            chain_made(heads.kms, &planes, connector, drive, &scanout);
            Ok(scanout)
        });
        Ok((chain, ids))
    }

    fn test(&mut self, kms: &mut KmsDevice, end: &EndState) -> Result<(), TestError> {
        self.heads(kms).test_end_state(end)
    }
}

/// One driven head: its output, and the pacing, color, stats and global of that output.
pub(crate) struct TtyHead<C: ScanoutChain> {
    /// The head's output in the state's outputs; a mirror's names none of them.
    pub(super) id: OutputId,
    /// What it shows instead of a part of the desktop, if it mirrors another head (ADR-041).
    pub(super) mirror: Option<HeadMirror>,
    pub(super) connector: u32,
    /// The CRTC whose vblanks pace it.
    pub(super) crtc: u32,
    /// The connector's name, for the log.
    pub(super) name: String,
    pub(super) output: TtyOutput<C>,
    pub(super) clock: VblankClock,
    pub(super) callbacks: super::callbacks::Pacing,
    /// The failures of the run of failed presents the clock counts (`app::present_failures`).
    pub(super) failures: FailureRun,
    /// The latest pacing decision asks for a render, of a frame expected to be seen then
    /// (ADR-006): the clock's target, which the head's starts plan for.
    pub(super) render_target: Option<MonoTime>,
    /// When its renders start (m5a-plan T2): the plan of the frame the clock asks for, the
    /// estimate of its frames' cost.
    pub(super) starts: RenderStarts,
    /// How the frame being drawn started, until its present is handed to the pacing.
    pub(super) drawing: Option<FrameStart>,
    /// When the clock's timer is due.
    pub(super) timer: Option<MonoTime>,
    /// When its output's gamma ramp may be written (`tty::ramps`).
    pub(super) ramp: RampPacing,
    /// Per-output scene damage waiting to be submitted, excluding cursor-only updates.
    pub(super) scene_dirty: bool,
    pub(super) idle_wakeups: u64,
    /// The connector's color: the desired choice, and its switches.
    pub(super) hdr: HdrDriver,
    /// The color the app wanted of the head when it was made, which KMS refused (it shows
    /// SDR): the color step of the configuration that made it takes it as its refusal
    /// ([`TtyHead::take_refused_color`]).
    refused_color: Option<RefusedColor>,
    /// The connector's color state written at the latest pause.
    pub(super) color_at_pause: ConnectorColorState,
    /// The latest scene had the session lock, or showed nothing of the desktop on a mirror.
    pub(super) locked_scene: bool,
    /// The pending flip shows the session lock.
    pub(super) locked_flip: bool,
    /// The color epoch the frame whose flip is pending was drawn at: its flip tells the HDR
    /// driver it was shown (m5b-plan Q4).
    pub(super) flip_epoch: Option<OutputColorEpoch>,
    /// The display's primaries from its EDID, if it states usable ones: the target of the
    /// output's image description (ADR-029 decision 32).
    primaries: Option<Primaries>,
    pub(super) stats: Option<FrameLog>,
    /// The latest frames and their GPU pass times (`kokectl debug frames`, m3-plan Z3).
    pub(super) recent: RecentFrames,
    /// What the iterations asked of the head and what its attempts ended in since it was
    /// adopted (`kokectl debug frames`; `app::frame_counts`).
    pub(super) counts: FrameCounts,
    /// When the first damage since the head's latest frame began was recorded (a commit
    /// applied, not the iteration's end; the stats' `t_damage`, m3-plan 3 の 52).
    pub(super) damage_since: Option<MonoTime>,
    /// The frame presented when the head was adopted, until the pacing takes it.
    pub(super) first: Option<DrivenFrame>,
    /// Whether it shows anything (DPMS, `tty::power`).
    pub(super) power: HeadPower,
    /// When its chain was adopted (just before its first frame was presented): while its
    /// CRTC is owed the late event of a chain let go on it with a flip pending, a vblank
    /// stamped earlier is that late event (`tty::late_events`).
    pub(super) adopted: MonoTime,
    /// The late events of chains let go on its CRTC it dropped since its adoption, for the
    /// log.
    pub(super) late_dropped: u32,
    /// What the output's planes take and hold, and the path its frames took (declared after
    /// `output`: the chain dropped with the head turns the CRTC off before the holds go).
    pub(super) planes: OutputPlanes,
    pub(super) immediate: Result<Immediate, &'static str>,
    /// Where its frames showed the cursor last, as the log was told (m6-s11 2's s11-cursor).
    pub(super) cursor_path: CursorPathLog,
    /// The dmabuf feedback the output gives the surface its planes try.
    pub(super) feedback: OutputFeedback,
    /// `None` for a mirror.
    global: Option<OutputGlobal>,
    _counted: Tracked,
}

/// What the CRTCs' primary planes take (their IN_FORMATS), as the chains are made, and the
/// device the planes are on: the heads' scanout tranches (m5a-plan D4). Shared between the
/// chain maker, which reads the planes, and the heads; empty (no scanout tranche) on a fake
/// device.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScanoutPlanes {
    device: Option<u64>,
    formats: Rc<RefCell<BTreeMap<u32, FormatSet>>>,
}

impl ScanoutPlanes {
    /// The planes of the KMS device `device` (`dev_t`), none read yet.
    pub(crate) fn on(device: u64) -> Self {
        Self {
            device: Some(device),
            formats: Rc::default(),
        }
    }

    /// The primary plane of `crtc` takes `formats`.
    pub(crate) fn read(&self, crtc: u32, formats: FormatSet) {
        self.formats.borrow_mut().insert(crtc, formats);
    }

    /// The feedbacks of the output of `crtc` for a renderer on `main_device` that samples
    /// `render`; render only without the plane's formats, or if they cannot be built (WARN).
    fn feedback(&self, main_device: u64, render: &FormatSet, crtc: u32) -> OutputFeedback {
        let plane = self
            .formats
            .borrow()
            .get(&crtc)
            .cloned()
            .unwrap_or_default();
        let target = self.device.unwrap_or(main_device);
        OutputFeedback::new(main_device, render, target, &plane)
            .or_else(|e| {
                tracing::warn!(%e, crtc, "the scanout feedback cannot be made; render only");
                OutputFeedback::new(main_device, render, target, &FormatSet::default())
            })
            .unwrap_or_else(|e| {
                tracing::warn!(%e, crtc, "no dmabuf feedback can be made");
                OutputFeedback::empty()
            })
    }
}

/// The `wl_output` global of a head's output, counted from its creation until it is
/// destroyed.
struct OutputGlobal {
    id: GlobalId,
    _counted: Tracked,
}

/// A color KMS refused to write when the head was made (m2-plan 3.24).
#[derive(Debug)]
struct RefusedColor {
    color: DesiredColor,
    error: ColorApplyError,
}

impl<C: ScanoutChain> TtyHead<C> {
    fn permits_immediate(&self, state: &State) -> Result<(), &'static str> {
        if self.hdr.held() {
            return Err("color_transition");
        }
        if state.session_locked() {
            return Err("session_locked");
        }
        if state.output_animating(self.id) {
            return Err("output_animation");
        }
        if state
            .overview_shown()
            .is_some_and(|(_, output)| output == self.id)
        {
            return Err("overview");
        }
        let vrr = self.output.presenter().vrr();
        if vrr.applied != Some(vrr.prepared)
            || vrr.prepared != matches!(self.clock.grid(), koke_timing::Grid::Variable { .. })
        {
            return Err("vrr_unsettled");
        }
        Ok(())
    }

    /// VRR already starts immediately and needs no advance cadence check.
    pub(super) fn predict_start(&self, state: &State, now: MonoTime) -> bool {
        crate::app::immediate::predict_start(
            self.clock.grid(),
            self.output.presenter().last_queued(),
            || self.immediate_due(state, now),
        )
    }

    /// Bypass predictive delay only for new content from the established source.
    pub(super) fn immediate_due(&self, state: &State, now: MonoTime) -> bool {
        if matches!(self.clock.grid(), koke_timing::Grid::Variable { .. })
            && !self.output.presenter().async_pacing_ready()
        {
            return false;
        }
        self.immediate.as_ref().is_ok_and(|policy| {
            policy.due(
                self.clock.grid(),
                state.config().vrr.immediate,
                now,
                |surface| state.forces_tearing(surface),
            ) && self.permits_immediate(state).is_ok()
                && !state.immediate_blocked(self.id, now)
        })
    }

    /// Recheck the actual scene after scheduling. A color operation resets the source.
    pub(super) fn prepare_immediate(&mut self, state: &State, now: MonoTime, scene_frame: bool) {
        if let Err(reason) = self.immediate {
            self.output.presenter_mut().decide_async_next(Err(reason));
            return;
        }
        let source = if scene_frame {
            self.permits_immediate(state)
                .and_then(|()| self.planes.fullscreen_source(self.id))
        } else {
            Err("color_operation")
        };
        let policy = self.immediate.as_mut().expect("checked above");
        let decision = policy
            .observe(
                source,
                self.clock.grid(),
                state.config().vrr.immediate,
                now,
                |surface| state.forces_tearing(surface),
            )
            .and_then(|request| {
                if state.immediate_blocked(self.id, now) {
                    Err("timed_commit")
                } else {
                    Ok(request)
                }
            });
        self.output.presenter_mut().decide_async_next(decision);
    }

    /// Why KMS refused `color` when the head was made in its mode (it shows SDR instead),
    /// if it did: the color step of the configuration that made it is refused with it, so
    /// that the head shows its new mode in SDR with the reason (m2-plan 3.24).
    pub(super) fn take_refused_color(&mut self, color: DesiredColor) -> Option<ColorApplyError> {
        self.refused_color
            .take()
            .filter(|refused| refused.color == color)
            .map(|refused| refused.error)
    }

    /// A commit turned the head's CRTC off (DPMS): what its planes held retires (H-E8), and
    /// the surface it gave its scanout feedback gets the render feedback back.
    pub(super) fn turned_off(&mut self) {
        self.immediate = Err("output_off");
        self.planes.disabled();
        self.feedback.output_gone(self.output.output());
    }

    /// A frame of the head drawn at `epoch` was shown (its flip completed): the image
    /// description its screen shows now, if that changed it (m5b-plan Q4).
    pub(super) fn color_shown(&mut self, epoch: OutputColorEpoch) -> Option<ImageDescription> {
        let choice = self.hdr.shown(epoch)?;
        Some(color_description(&choice, self.primaries.as_ref()))
    }

    /// Whether KMS refused the color the app wanted of the head when it was made (it shows
    /// SDR instead), until that is forgotten.
    pub(super) fn color_refused(&self) -> bool {
        self.refused_color.is_some()
    }

    /// Forgets the color KMS refused when the head was made, once its configuration is
    /// over: a later color step asks the HDR driver again.
    pub(super) fn forget_refused_color(&mut self) {
        self.refused_color = None;
    }

    /// The head is let go (a configuration turns it off, its connector went): its CRTC is
    /// turned off before its chain goes, whose drop would only warn of a refusal. Once that
    /// commit went through, what its planes held retires (H-E9); else (KMS refused it, a flip
    /// is pending, the session is away) what may still show stays held (H-E10) and is
    /// returned, for a later commit that turns the CRTC off or sets it anew to retire.
    fn let_go(&mut self, census: &Census) -> Option<UnprovenOff> {
        self.feedback.output_gone(self.output.output());
        let e = match self.output.presenter_mut().turn_off() {
            Ok(()) => {
                self.planes.disabled();
                return None;
            }
            Err(e) => e,
        };
        if matches!(e, ScanoutError::Kms(_)) {
            tracing::warn!(
                %e,
                connector = %self.name,
                "KMS did not turn the CRTC of the head let go off; what it showed stays held"
            );
        } else {
            tracing::debug!(%e, connector = %self.name, "the CRTC of the head let go is left on");
        }
        self.planes.disable_unproven();
        let planes = std::mem::replace(&mut self.planes, OutputPlanes::new(census));
        (!planes.holds_nothing()).then_some(UnprovenOff {
            crtc: self.crtc,
            planes,
        })
    }
}

/// What the planes of a head let go of held when no commit was seen to turn its CRTC off
/// (m5a-tables 3.2, H-E10): the buffers may still show until a commit sets the CRTC anew or
/// turns every CRTC off (H-E11), or the device is closed.
#[derive(Debug)]
struct UnprovenOff {
    crtc: u32,
    planes: OutputPlanes,
}

/// The driven heads, by head, and what making one takes.
pub(crate) struct DrivenHeads<C: ScanoutChain> {
    heads: BTreeMap<HeadId, TtyHead<C>>,
    /// The connectors found at the start, by head.
    facts: BTreeMap<HeadId, HeadFacts>,
    /// The command line's HDR toggles (from the start), for the heads that can show HDR.
    toggles: HdrSchedule,
    /// `--debug-fail-hdr-first-frame`.
    fail_first_frame: Option<NonZeroU32>,
    limits: FlipLimits,
    /// `--stats`: each head writes its lines through its own handle of it.
    stats: Option<StatsWriter>,
    census: Census,
    display: DisplayHandle,
    /// The first frames KMS refused, whose client buffers the app holds until the GPU is
    /// done with them.
    refused: Vec<FrameError>,
    /// How long the global of a head let go stays, disabled, before it is destroyed.
    global_linger: Duration,
    /// The disabled globals of the heads let go, with when each is destroyed, in that order.
    lingering: Vec<(MonoTime, OutputGlobal)>,
    /// What the CRTCs' primary planes take.
    scanout_planes: ScanoutPlanes,
    /// The VRR of each head adopted so far, kept when it is let go (`tty::vrr`).
    vrr: BTreeMap<HeadId, HeadVrr>,
    /// What paces each head adopted so far by its VRR, kept when it is let go
    /// (`tty::vrr_pacing`).
    pacing: BTreeMap<HeadId, HeadPacing>,
    /// The LUT the frames of each head go through, driven or not (`tty::corrections`).
    pub(super) luts: BTreeMap<HeadId, Arc<Lut3>>,
    /// `[vrr] cursor_max_interval_ms`: the longest a throttled cursor waits, if shorter than
    /// a head's range tells.
    cursor_max_interval: Option<Duration>,
    /// The CRTCs of the heads let go since the last call of
    /// [`DrivenHeads::take_released_crtcs`]: their chains no longer flip.
    released_crtcs: Vec<u32>,
    /// What the heads let go of without a turn-off seen still hold.
    unproven_off: Vec<UnprovenOff>,
    /// The late flip events each CRTC is owed by the chains let go on it with a flip pending.
    late_events: LateEvents,
}

/// What [`DrivenHeads`] is made with.
pub(crate) struct HeadsSetup {
    pub(crate) facts: Vec<HeadFacts>,
    pub(crate) toggles: HdrSchedule,
    pub(crate) fail_first_frame: Option<NonZeroU32>,
    pub(crate) limits: FlipLimits,
    pub(crate) stats: Option<StatsWriter>,
    pub(crate) census: Census,
    pub(crate) display: DisplayHandle,
    /// How long the global of a head let go stays, disabled, before it is destroyed.
    pub(crate) global_linger: Duration,
    /// What the CRTCs' primary planes take, as the chains are made.
    pub(crate) scanout_planes: ScanoutPlanes,
}

impl<C: ScanoutChain> DrivenHeads<C> {
    /// No head driven yet.
    pub(crate) fn new(setup: HeadsSetup) -> Self {
        Self {
            heads: BTreeMap::new(),
            facts: setup
                .facts
                .into_iter()
                .map(|f| (HeadId(f.connector.id), f))
                .collect(),
            toggles: setup.toggles,
            fail_first_frame: setup.fail_first_frame,
            limits: setup.limits,
            stats: setup.stats,
            census: setup.census,
            display: setup.display,
            refused: Vec::new(),
            global_linger: setup.global_linger,
            lingering: Vec::new(),
            scanout_planes: setup.scanout_planes,
            vrr: BTreeMap::new(),
            pacing: BTreeMap::new(),
            luts: BTreeMap::new(),
            cursor_max_interval: None,
            released_crtcs: Vec::new(),
            unproven_off: Vec::new(),
            late_events: LateEvents::default(),
        }
    }

    /// Whether the monitor of `head` can run at a variable refresh in a mode of
    /// `refresh_mhz` (m5a-tables 4.1: vrr_capable, and a range of its EDID that holds it).
    pub(crate) fn vrr_capable(&self, head: HeadId, refresh_mhz: u32) -> bool {
        self.facts.get(&head).is_some_and(|facts| {
            VrrCapability::of(facts.vrr_capable, &facts.vrr_range, refresh_mhz).is_capable()
        })
    }

    /// The connectors are those of `facts` from now on (a hotplug): the heads made later are
    /// made of them.
    pub(crate) fn follow(&mut self, facts: &[HeadFacts]) {
        self.facts = facts
            .iter()
            .map(|f| (HeadId(f.connector.id), f.clone()))
            .collect();
    }

    /// The facts of `head`'s connector the heads are made of now (its output advertises
    /// those it was made of).
    pub(crate) fn facts(&self, head: HeadId) -> Option<&HeadFacts> {
        self.facts.get(&head)
    }

    /// When the next global of a head let go is to be destroyed.
    pub(crate) fn next_global_removal(&self) -> Option<MonoTime> {
        self.lingering.first().map(|(due, _)| *due)
    }

    /// Destroys the globals of the heads let go whose time came by `now`.
    pub(crate) fn remove_due_globals(&mut self, now: MonoTime) {
        let due = self.lingering.partition_point(|(at, _)| *at <= now);
        for (_, global) in self.lingering.drain(..due) {
            self.display.remove_global::<State>(global.id);
        }
    }

    pub(crate) fn get(&self, head: HeadId) -> Option<&TtyHead<C>> {
        self.heads.get(&head)
    }

    pub(crate) fn get_mut(&mut self, head: HeadId) -> Option<&mut TtyHead<C>> {
        self.heads.get_mut(&head)
    }

    /// The driven heads, in id order.
    pub(crate) fn ids(&self) -> Vec<HeadId> {
        self.heads.keys().copied().collect()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (HeadId, &TtyHead<C>)> {
        self.heads.iter().map(|(&head, h)| (head, h))
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (HeadId, &mut TtyHead<C>)> {
        self.heads.iter_mut().map(|(&head, h)| (head, h))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.heads.is_empty()
    }

    /// When a flip is late, and when it counts as lost.
    pub(crate) fn limits(&self) -> FlipLimits {
        self.limits
    }

    /// Whether the heads write stats (`--stats`).
    pub(crate) fn has_stats(&self) -> bool {
        self.stats.is_some()
    }

    /// The VRR of `head` (`tty::vrr`), if it was ever driven.
    pub(crate) fn vrr(&self, head: HeadId) -> Option<&HeadVrr> {
        self.vrr.get(&head)
    }

    /// The VRR pacing state of `head`, if it has one.
    pub(crate) fn pacing(&self, head: HeadId) -> Option<&HeadPacing> {
        self.pacing.get(&head)
    }

    /// What paces driven `head` by its VRR, the capability of its VRR, and the head
    /// (`tty::vrr_pacing`).
    pub(crate) fn pacing_of(
        &mut self,
        head: HeadId,
    ) -> Option<(&mut HeadPacing, VrrCapability, &mut TtyHead<C>)> {
        let h = self.heads.get_mut(&head)?;
        let capability = self
            .vrr
            .get(&head)
            .map_or(VrrCapability::NotCapable, HeadVrr::capability);
        Some((self.pacing.entry(head).or_default(), capability, h))
    }

    /// The longest a throttled cursor waits, if shorter than a head's range tells
    /// (`[vrr] cursor_max_interval_ms`).
    pub(crate) fn cursor_max_interval(&self) -> Option<Duration> {
        self.cursor_max_interval
    }

    pub(crate) fn set_cursor_max_interval(&mut self, max: Option<Duration>) {
        self.cursor_max_interval = max;
    }

    /// The VRR of driven `head` and the head (`tty::vrr`).
    pub(crate) fn vrr_of(&mut self, head: HeadId) -> Option<(&mut HeadVrr, &mut TtyHead<C>)> {
        let h = self.heads.get_mut(&head)?;
        Some((self.vrr.entry(head).or_default(), h))
    }

    /// The CRTCs of the heads let go since the last call whose flips no one waits for: one
    /// a head driven since (a mode change lights the same CRTC again) waits for its own
    /// first flip on is left out.
    pub(crate) fn take_released_crtcs(&mut self) -> Vec<u32> {
        let mut released = std::mem::take(&mut self.released_crtcs);
        released.retain(|&crtc| {
            !self
                .heads
                .values_mut()
                .any(|h| h.crtc == crtc && h.output.presenter_mut().flip_pending())
        });
        released
    }

    /// The activation turned every CRTC off: what the heads let go of without a turn-off
    /// seen held retires (H-E11).
    pub(crate) fn every_crtc_turned_off(&mut self) {
        self.crtc_set(None);
    }

    /// A commit turned `crtc` off or set it anew (`None`: every CRTC): what a head let go of
    /// on it without a turn-off seen held retires (H-E11).
    fn crtc_set(&mut self, crtc: Option<u32>) {
        self.unproven_off.retain_mut(|off| {
            let set = crtc.is_none_or(|crtc| crtc == off.crtc);
            if set {
                off.planes.disabled();
            }
            !set
        });
    }

    /// Whether a flip event of `crtc` stamped `stamp` (its monotonic time, if it has one) is
    /// the late event of a chain let go on the CRTC with its flip pending (`late_events`):
    /// then the late events the CRTC is still owed, and the head driving it counts the drop.
    pub(crate) fn late_event(&mut self, crtc: u32, stamp: Option<MonoTime>) -> Option<u32> {
        let head = self.on_crtc(crtc);
        let adopted = head
            .and_then(|head| self.heads.get(&head))
            .map(|h| h.adopted);
        match self.late_events.on_vblank(crtc, stamp, adopted) {
            FlipEvent::Take => None,
            FlipEvent::Late { owed } => {
                if let Some(h) = head.and_then(|head| self.heads.get_mut(&head)) {
                    h.late_dropped += 1;
                }
                Some(owed)
            }
        }
    }

    /// The head on `crtc`, whose vblanks pace it.
    pub(crate) fn on_crtc(&self, crtc: u32) -> Option<HeadId> {
        self.iter()
            .find_map(|(head, h)| (h.crtc == crtc).then_some(head))
    }

    /// The head showing output `id`.
    pub(crate) fn showing(&self, id: OutputId) -> Option<HeadId> {
        self.iter()
            .find_map(|(head, h)| (h.id == id).then_some(head))
    }

    /// The head of `connector`.
    pub(crate) fn of_connector(&self, connector: u32) -> Option<HeadId> {
        self.iter()
            .find_map(|(head, h)| (h.connector == connector).then_some(head))
    }

    /// The first frames of the heads adopted since the last call, for the pacing.
    pub(crate) fn take_first_frames(&mut self) -> Vec<(HeadId, DrivenFrame)> {
        self.iter_mut()
            .filter_map(|(head, h)| Some((head, h.first.take()?)))
            .collect()
    }

    /// The first frames KMS refused since the last call, whose client buffers are to be held
    /// until the GPU is done with them.
    pub(crate) fn take_refused_frames(&mut self) -> Vec<FrameError> {
        std::mem::take(&mut self.refused)
    }

    /// The colors `head` is asked to show over time: what the app wants of it (`color`),
    /// with the command line's toggles if its sink can show HDR, and SDR (with a WARN) if
    /// it is wanted in HDR and cannot show it.
    pub(crate) fn colors(&self, head: HeadId, color: DesiredColor) -> ColorSchedule {
        self.schedule(head, color).unwrap_or_else(|e| {
            tracing::warn!(
                connector = head.0,
                %e,
                "HDR is wanted of the head, which cannot show it; driving it in SDR"
            );
            self.sdr_schedule(head, color)
        })
    }

    /// How `head` starts once a configuration lights it in a mode of `refresh_mhz`, the app
    /// wanting `color` of it and the configuration asking VRR `vrr` of it (`None`: as asked
    /// now): the connector color and scanout depth its adoption writes first (the start of
    /// [`colors`](Self::colors), SDR if it is wanted in HDR and cannot show it), and the VRR
    /// its first modeset carries ([`HeadVrr::wanted_on`]). What the configuration's TEST
    /// tests of it (m5a-plan 4.8).
    pub(crate) fn start_of(
        &self,
        head: HeadId,
        color: DesiredColor,
        refresh_mhz: u32,
        vrr: Option<bool>,
    ) -> HeadStart {
        self.try_start_of(head, color, refresh_mhz, vrr)
            .unwrap_or_else(|_| {
                self.start_in(head, &self.sdr_schedule(head, color), refresh_mhz, vrr)
            })
    }

    /// How `head` starts as [`start_of`](Self::start_of) says, or why its sink cannot show
    /// `color` (what a change asking `color` of it is refused with, cp-m5a-4 G2-2).
    pub(crate) fn try_start_of(
        &self,
        head: HeadId,
        color: DesiredColor,
        refresh_mhz: u32,
        vrr: Option<bool>,
    ) -> Result<HeadStart, ColorChoiceError> {
        let colors = self.schedule(head, color)?;
        Ok(self.start_in(head, &colors, refresh_mhz, vrr))
    }

    /// How `head` starts with `colors` in a mode of `refresh_mhz`, VRR `asked` of it.
    fn start_in(
        &self,
        head: HeadId,
        colors: &ColorSchedule,
        refresh_mhz: u32,
        asked: Option<bool>,
    ) -> HeadStart {
        let choice = colors.at(Duration::ZERO);
        let vrr = self.facts.get(&head).is_some_and(|facts| {
            self.vrr
                .get(&head)
                .is_some_and(|vrr| vrr.wanted_on(facts, refresh_mhz, asked))
        });
        HeadStart {
            color: *choice.connector(),
            depth: choice.depth(),
            vrr,
        }
    }

    /// The colors of [`colors`](Self::colors), or why its sink cannot show them.
    fn schedule(
        &self,
        head: HeadId,
        color: DesiredColor,
    ) -> Result<ColorSchedule, ColorChoiceError> {
        let sink = self.facts.get(&head).and_then(|f| f.sink.as_ref());
        let (initial, overrides) = initial(color);
        let shows_hdr = choose(HdrMode::On, sink, overrides).is_ok();
        let schedule = if shows_hdr {
            self.toggles.starting(initial)
        } else {
            HdrSchedule::starting_at(initial)
        };
        Ok(ColorSchedule::new(schedule, sink, overrides)?
            .with_sdr10(matches!(color, DesiredColor::Sdr10)))
    }

    /// SDR all along, for a head whose sink cannot show the colors wanted of it.
    fn sdr_schedule(&self, head: HeadId, color: DesiredColor) -> ColorSchedule {
        let sink = self.facts.get(&head).and_then(|f| f.sink.as_ref());
        let (_, overrides) = initial(color);
        ColorSchedule::new(HdrSchedule::starting_at(HdrMode::Off), sink, overrides)
            .expect("SDR is always a choice")
    }
}

/// The HDR mode `color` starts in, and its overrides.
fn initial(color: DesiredColor) -> (HdrMode, ColorOverrides) {
    match color {
        DesiredColor::Sdr | DesiredColor::Sdr10 => (HdrMode::Off, ColorOverrides::default()),
        DesiredColor::Hdr(overrides) => (HdrMode::On, overrides),
    }
}

/// The configurator's [`ChainHolder`] of the app: the driven heads, with the runtime that
/// draws and shows their outputs, what the app wants of them, and their outputs' scenes.
pub(crate) struct Adoption<'a, C: ScanoutChain> {
    pub(crate) heads: &'a mut DrivenHeads<C>,
    pub(crate) runtime: &'a mut Runtime,
    pub(crate) desired: &'a DesiredOutputs,
    /// What the heads showed before the configuration: a rollback drives them as that says.
    pub(crate) shown: &'a DesiredOutputs,
    /// The VRR the configuration asks of the heads it lights, where it is not as asked now
    /// (a rollback asks what was asked before).
    pub(crate) vrr: &'a VrrAsks,
    /// The configuration is rolled back (from [`ChainHolder::rolling_back`] to
    /// [`ChainHolder::rolled_back`]).
    pub(crate) rolling_back: bool,
    /// The scene of an output of the state now.
    pub(crate) scene:
        &'a mut dyn FnMut(&mut Runtime, OutputId, &dyn OutputGlasses) -> SceneSnapshot,
}

/// The KMS device of the app as the configurator drives it: its chains made by the app's
/// [`ChainMaker`], its connectors' colors written by the [`Adoption`].
pub(crate) struct AppKms<'a, K, C> {
    pub(crate) kms: &'a mut K,
    pub(crate) make: &'a mut ChainMaker<K, C>,
}

impl<K: LeaseKms + ConnectorRamps, C> HeadKms for AppKms<'_, K, C> {
    type Chain = C;

    fn create_chain(&mut self, connector: u32, drive: &Drive) -> Result<C, ScanoutError> {
        self.make.create(self.kms, connector, drive)
    }

    fn leased_crtcs(&self) -> BTreeSet<u32> {
        self.kms.leased_crtcs()
    }

    fn drop_ramp(&mut self, connector: u32) {
        self.kms.drop_ramp(connector);
    }
}

impl<K: LeaseKms + ConnectorRamps, C> ConfigurationKms for AppKms<'_, K, C> {
    type Prepared = PreparedChain<K, C>;

    fn render_formats(&self) -> FormatSet {
        self.make.render_formats(self.kms)
    }

    fn prepare_head(
        &mut self,
        connector: u32,
        drive: &Drive,
        format: &ScanoutFormat,
        color: &ConnectorColorState,
    ) -> Result<(PreparedChain<K, C>, PreparedIds), PrepareError> {
        self.make.prepare(self.kms, connector, drive, format, color)
    }

    fn test_end_state(&mut self, end: &EndState) -> Result<(), TestError> {
        self.make.test(self.kms, end)
    }

    fn create_prepared_chain(
        &mut self,
        connector: u32,
        drive: &Drive,
        prepared: PreparedChain<K, C>,
    ) -> Result<C, ScanoutError> {
        prepared.make(self.kms, connector, drive)
    }
}

impl<'k, K: ConnectorColors + LeaseKms, C: ScanoutChain + 'static> ChainHolder<AppKms<'k, K, C>>
    for Adoption<'_, C>
{
    fn rolling_back(&mut self) {
        self.rolling_back = true;
    }

    fn rolled_back(&mut self) {
        self.rolling_back = false;
    }

    fn release(&mut self, head: HeadId) {
        let Some(mut gone) = self.heads.heads.remove(&head) else {
            return;
        };
        // Its turn-off waits for a flip pending, whose event still comes.
        self.heads.pacing.remove(&head);
        let flip_pending = gone.output.presenter_mut().flip_pending();
        if let Some(off) = gone.let_go(&self.heads.census) {
            self.heads.unproven_off.push(off);
        }
        self.heads.late_events.let_go(gone.crtc, flip_pending);
        self.heads.released_crtcs.push(gone.crtc);
        match gone.global.take() {
            Some(global) => {
                self.runtime.state_mut().remove_output(gone.id);
                self.heads
                    .display
                    .disable_global::<State>(global.id.clone());
                let now = self.runtime.now();
                let due = now.checked_add(self.heads.global_linger).unwrap_or(now);
                self.heads.lingering.push((due, global));
            }
            None => self.runtime.state_mut().mirror_gone(gone.id),
        }
        tracing::info!(connector = %gone.name, "the head's output is gone");
    }

    fn adopt(
        &mut self,
        kms: &mut AppKms<'k, K, C>,
        head: HeadId,
        drive: &Drive,
        chain: C,
    ) -> Result<(), ScanoutError> {
        let facts = self.heads.facts.get(&head).cloned().ok_or_else(|| {
            ScanoutError::Kms(format!("connector {} was not found at the start", head.0).into())
        })?;
        let wanted = self
            .rolling_back
            .then(|| self.shown.get(head))
            .flatten()
            .or_else(|| self.desired.get(head))
            .copied()
            .unwrap_or_else(|| default_output(drive.mode));
        let faults = Faults::new();
        let colors = self.heads.colors(head, wanted.color);
        let mut hdr = HdrDriver::new(colors, self.heads.fail_first_frame, faults.clone());
        let refused_color =
            write_start_color(&mut hdr, &mut kms.kms.on(head.0), &facts.connector.name)?.map(
                |error| RefusedColor {
                    color: wanted.color,
                    error,
                },
            );

        let output = tty_output(&facts, drive.mode);
        let frame = OutputFrame::new(
            wanted.position,
            drive.mode.size,
            wanted.scale,
            wanted.transform,
        )
        .or_else(|_| {
            OutputFrame::new(
                wanted.position,
                drive.mode.size,
                Scale120::ONE,
                Transform::Normal,
            )
        })
        .map_err(|e| ScanoutError::Render(Box::new(e)))?;
        let scene = self
            .runtime
            .renderer_mut()
            .create_output_scene(frame.mode_size())
            .map_err(|e| ScanoutError::Render(Box::new(e)))?;
        let mut render = OutputRenderState::try_new(output, frame, scene, |output| {
            let mut chain = chain;
            chain.follow(output);
            Ok::<_, ScanoutError>(DrmPresenter::new(Failing::new(chain, faults)))
        })?;
        render.enable_single_pass();
        render.scene_mut().correct(self.heads.lut(head));
        hdr.start_output(&mut render)?;
        let mirror = mirror_showing(wanted.shows);
        let vrr = self.heads.vrr.entry(head).or_default();
        if let Some(on) = self.vrr.of(head, self.rolling_back) {
            vrr.ask_at_adoption(on);
        }
        vrr.mirrors_at_adoption(mirror.is_some());
        let vrr = vrr.adopted(&facts, drive.mode.refresh_mhz);
        render.presenter_mut().want_vrr(vrr);
        let state = self.runtime.state_mut();
        // A mirror starts black: its source has handed it no scene yet.
        let (id, scene) = if mirror.is_some() {
            (state.reserve_output_id(), SceneSnapshot::default())
        } else {
            let id = state.stage_output(render.output().clone(), frame, head);
            (id, (self.scene)(self.runtime, id, &render))
        };
        // As late as it can be: a late event of the chain before that comes after it is taken
        // for this chain's (`TtyHead::adopted`).
        let adopted = self.runtime.now();
        let leased = !kms.leased_crtcs().is_empty();
        let first = hdr.present(&mut Target {
            output: &mut render,
            renderer: self.runtime.renderer_mut(),
            kms: &mut kms.kms.on(head.0),
            scene: &scene,
            client_commit: None,
            planes: PlaneFlags::COMPOSITE,
            clock: &MonotonicClock,
            at_fd_limit: super::at_fd_limit,
            leased,
        });
        match first.result {
            Ok(_) => {
                let state = self.runtime.state_mut();
                match mirror {
                    Some(_) => state.set_mirror_lit(id, true),
                    None => state.publish_output(id),
                }
                // Its modeset set the CRTC anew.
                self.heads.crtc_set(Some(drive.crtc));
            }
            Err(e) => {
                if mirror.is_none() {
                    self.runtime.state_mut().discard_staged_output(id);
                }
                let refused = refusal(&e.error, super::at_fd_limit, leased);
                self.heads.refused.push(e);
                return Err(refused);
            }
        };

        let global = mirror.is_none().then(|| {
            // What the output's color objects are told it shows: its start color (m5b-plan Q4).
            let shows = color_description(hdr.presented(), facts.primaries.as_ref());
            self.runtime.state_mut().output_color_presented(id, shows);
            OutputGlobal {
                id: render.output().create_global::<State>(&self.heads.display),
                _counted: self.heads.census.track(OUTPUT_GLOBALS),
            }
        });
        let stats = self.heads.stats.as_ref().and_then(|writer| {
            writer
                .for_output(&facts.connector.name)
                .map_err(|e| tracing::warn!(%e, "the head's stats cannot be written"))
                .ok()
                .map(FrameLog::new)
        });
        let refresh = refresh_interval(render.output());
        let feedback = {
            let renderer = self.runtime.renderer_mut();
            let (main_device, render_formats) = (renderer.main_device(), renderer.dmabuf_formats());
            self.heads
                .scanout_planes
                .feedback(main_device, &render_formats, drive.crtc)
        };
        let color_at_pause = *kms.kms.written_on(head.0);
        let locked_scene = scene.lock.is_some() || mirror.is_some();
        tracing::info!(
            connector = %facts.connector.name,
            output = id.0,
            x = frame.origin().x(),
            y = frame.origin().y(),
            scale = frame.scale().as_f64(),
            shows = ?wanted.shows,
            "the head shows an output"
        );
        self.heads.heads.insert(
            head,
            TtyHead {
                id,
                mirror,
                connector: head.0,
                crtc: drive.crtc,
                name: facts.connector.name.clone(),
                output: render,
                clock: VblankClock::new(refresh, self.heads.limits),
                callbacks: super::callbacks::Pacing::default(),
                failures: FailureRun::default(),
                render_target: None,
                ramp: RampPacing::default(),
                starts: RenderStarts::default(),
                drawing: None,
                timer: None,
                scene_dirty: true,
                idle_wakeups: 0,
                hdr,
                refused_color,
                color_at_pause,
                locked_scene,
                locked_flip: false,
                flip_epoch: None,
                primaries: facts.primaries,
                recent: RecentFrames::default(),
                counts: FrameCounts::default(),
                damage_since: None,
                stats,
                first: Some(first),
                power: HeadPower::On,
                adopted,
                late_dropped: 0,
                planes: OutputPlanes::new(&self.heads.census),
                immediate: Err("output_pending"),
                cursor_path: CursorPathLog::default(),
                feedback,
                global,
                _counted: self.heads.census.track(TTY_OUTPUTS),
            },
        );
        Ok(())
    }
}

/// Writes the head's desired color to its connector before its first frame; a color KMS
/// refuses falls back to SDR (a WARN), and is returned; a session going away refuses the
/// head.
fn write_start_color(
    hdr: &mut HdrDriver,
    color: &mut impl crate::backend::tty::color::ConnectorColor,
    name: &str,
) -> Result<Option<ColorApplyError>, ScanoutError> {
    let Err(e) = hdr.write_start_color(color) else {
        return Ok(None);
    };
    match apply_failure(&e) {
        StepResult::SessionGone => Err(ScanoutError::Inactive),
        StepResult::Failed | StepResult::Ok => {
            if !hdr.fall_back_to_sdr() {
                return Err(ScanoutError::Kms(Box::new(e)));
            }
            tracing::warn!(connector = name, %e, "the head's color cannot be written; driving it in SDR");
            hdr.write_start_color(color)
                .map_err(|e| ScanoutError::Kms(Box::new(e)))?;
            Ok(Some(e))
        }
    }
}

/// The refusal of a head whose first frame failed with `error`: the session going away; what
/// passes, so that the head may light later (judgment-log J-11490): the want of fds (EMFILE or
/// ENFILE in its chain, or `at_fd_limit`: whether kokeWM's fds are at its limit, asked only
/// when no errno is in the chain: `PresentError::out_of_fds`), or a busy GPU, or KMS busy
/// while a part of the device is `leased` (`was_busy`); or KMS refusing it.
fn refusal(error: &PresentError, at_fd_limit: impl FnOnce() -> bool, leased: bool) -> ScanoutError {
    if refused_for_session(error) {
        return ScanoutError::Inactive;
    }
    let failed = format!("the first frame failed: {}", error.with_causes());
    // Asked first: a busy GPU has no errno to tell it from the want of fds at the limit.
    if was_busy(error, leased) {
        return ScanoutError::NotYet(format!("the GPU or KMS is busy: {failed}"));
    }
    if error.out_of_fds(at_fd_limit) {
        return ScanoutError::NotYet(format!("kokeWM is out of fds: {failed}"));
    }
    ScanoutError::Kms(failed.into())
}

/// What the app wants of a head it lists nothing for: `mode` at the origin, scale 1, SDR.
fn default_output(mode: Mode) -> DesiredOutput {
    DesiredOutput {
        enabled: true,
        mode,
        position: Point::new(0, 0),
        scale: Scale120::ONE,
        transform: Transform::Normal,
        color: DesiredColor::Sdr,
        power: Power::On,
        shows: crate::output::configure::Shows::Desktop,
    }
}

/// kokeWM's output of the head of `facts` in `mode` (whose refresh the pacing takes): named
/// after its connector, its monitor's make, model and serial from its EDID (empty without
/// one), its physical size as KMS reports it.
pub(crate) fn tty_output(facts: &HeadFacts, mode: Mode) -> Output {
    let mm = |v: u32| i32::try_from(v).unwrap_or(0);
    let (width_mm, height_mm) = facts.connector.size_mm;
    let identity = &facts.identity;
    let output = Output::new(
        facts.connector.name.clone(),
        PhysicalProperties {
            size: (mm(width_mm), mm(height_mm)).into(),
            subpixel: Subpixel::Unknown,
            make: identity.make.clone(),
            model: identity.model.clone(),
            serial_number: identity.serial.clone(),
        },
    );
    let refresh = i32::try_from(mode.refresh_mhz).unwrap_or(0);
    let current = SmithayMode {
        size: mode_size_to_smithay(mode.size),
        refresh,
    };
    output.change_current_state(Some(current), None, None, None);
    output
}

#[cfg(test)]
mod tests {
    use std::io;

    use koke_geom::Size;
    use koke_gpu::{GpuError, SubmitError};
    use koke_render::RenderError;
    use rustix::io::Errno;
    use smithay::backend::renderer::damage::Error as DamageError;

    use super::{refusal, tty_output};
    use crate::app::tty::outputs::HeadFacts;
    use crate::output::PresentError;
    use crate::output::configure::Mode;
    use crate::output::drm::ScanoutError;
    use crate::testkit::fake_tty::dp2_connector;
    use crate::vk_smithay::VkSmithayError;

    /// H1-5 (a) (judgment-log J-11490; W9): a head whose first frame failed for want of fds
    /// is refused for want of fds, whether its errno tells (EMFILE) or kokeWM was at its fd
    /// limit (Vulkan tells a fence export that found no fd by a VkResult alone); a KMS
    /// refusal stays one, and a session going away refuses the head as gone, whatever the
    /// fds.
    #[test]
    fn a_first_frame_failing_for_want_of_fds_refuses_the_head_for_want_of_fds() {
        let emfile = PresentError::Render(Box::new(io::Error::from_raw_os_error(
            Errno::MFILE.raw_os_error(),
        )));
        let fence_export =
            PresentError::Render(Box::new(DamageError::Rendering(VkSmithayError::Render(
                RenderError::Submit(SubmitError::FenceExport(GpuError::Vulkan {
                    op: "vkGetSemaphoreFdKHR(SYNC_FD)",
                    code: -10,
                })),
            ))));
        let einval = PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(
            io::Error::from_raw_os_error(Errno::INVAL.raw_os_error()),
        ))));
        let paused = PresentError::Kms(Box::new(ScanoutError::Inactive));

        let by_errno = refusal(&emfile, || false, false);
        let at_the_limit = refusal(&fence_export, || true, false);
        let by_kms = refusal(&einval, || false, false);
        let gone = refusal(&paused, || true, true);

        assert!(
            matches!(&by_errno, ScanoutError::NotYet(reason)
                if reason.starts_with("kokeWM is out of fds: the first frame failed: ")),
            "EMFILE: {by_errno:?}"
        );
        assert!(
            matches!(at_the_limit, ScanoutError::NotYet(_)),
            "a VkResult at the limit: {at_the_limit:?}"
        );
        assert!(matches!(by_kms, ScanoutError::Kms(_)), "EINVAL: {by_kms:?}");
        assert!(matches!(gone, ScanoutError::Inactive), "paused: {gone:?}");
    }

    /// A first frame KMS refused with an errno that is not the want of fds (EINVAL) stays a
    /// KMS refusal while kokeWM's fds are near its limit: the limit is asked only when no
    /// errno in the failure tells, so the head is still asked again with implicit modifiers
    /// and is not tried again for want of fds.
    #[test]
    fn a_kms_refusal_with_its_errno_near_the_fd_limit_stays_a_kms_refusal() {
        let einval = PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(
            io::Error::from_raw_os_error(Errno::INVAL.raw_os_error()),
        ))));

        let refused = refusal(&einval, || true, true);

        assert!(
            matches!(refused, ScanoutError::Kms(_)),
            "EINVAL: {refused:?}"
        );
    }

    /// A head whose first frame found every submission slot of the GPU in flight, or KMS busy
    /// while a part of the device is leased, is left for later, with the reason; KMS busy
    /// without a lease refuses it.
    #[test]
    fn a_first_frame_that_found_the_gpu_or_a_leased_kms_busy_leaves_the_head_for_later() {
        let gpu = PresentError::Render(Box::new(DamageError::Rendering(VkSmithayError::Render(
            RenderError::Gpu(GpuError::Busy),
        ))));
        let kms = PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(
            io::Error::from_raw_os_error(Errno::BUSY.raw_os_error()),
        ))));

        for (error, leased) in [(&gpu, false), (&gpu, true), (&kms, true)] {
            for at_fd_limit in [false, true] {
                let refused = refusal(error, || at_fd_limit, leased);
                assert!(
                    matches!(&refused, ScanoutError::NotYet(reason) if reason.contains("busy")),
                    "{error:?}, leased {leased}, at the limit {at_fd_limit}: {refused:?}"
                );
            }
        }
        let unleased = refusal(&kms, || false, false);
        assert!(matches!(unleased, ScanoutError::Kms(_)), "{unleased:?}");
    }

    /// W9#7: a first frame KMS refused with an EINVAL wrapped by `io::Error::other` stays a
    /// KMS refusal at the fd limit: the errno is seen inside the wrapper.
    #[test]
    fn a_kms_refusal_whose_errno_is_wrapped_stays_a_kms_refusal() {
        let wrapped = PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(io::Error::other(
            io::Error::from_raw_os_error(Errno::INVAL.raw_os_error()),
        )))));

        let refused = refusal(&wrapped, || true, true);

        assert!(
            matches!(refused, ScanoutError::Kms(_)),
            "a wrapped EINVAL: {refused:?}"
        );
    }

    /// The output names its connector, the monitor of the EDID (none here) and the size KMS
    /// reports, in the head's mode.
    #[test]
    fn the_output_advertises_the_connector_the_monitor_and_the_mode() {
        let facts = HeadFacts::read(dp2_connector(), None);
        let mode = Mode {
            size: Size::new(3840, 2160).expect("a size"),
            refresh_mhz: 60_000,
        };

        let output = tty_output(&facts, mode);

        assert_eq!(output.name(), "DP-2");
        let physical = output.physical_properties();
        assert_eq!(physical.size, (600, 340).into());
        assert_eq!((physical.make.as_str(), physical.model.as_str()), ("", ""));
        let current = output.current_mode().expect("a current mode");
        assert_eq!(current.size, (3840, 2160).into());
        assert_eq!(current.refresh, 60_000);
    }
}
