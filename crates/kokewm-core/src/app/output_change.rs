// SPDX-License-Identifier: GPL-3.0-or-later
//! The changes of the outputs while kokeWM runs, as kokectl and the output-management
//! clients ask for them (m2-plan 3.23, 3.24, 3.26, O2b, O3, O8; m6-plan 3.18–3.22, 4.13): a
//! change of one monitor's settings ([`OutputChange`]: the output by its connector's name,
//! what the change sets of it (its scale, its HDR and SDR white; what it leaves unset stays),
//! and whether it is saved into `outputs.toml`), a change of outputs' power
//! ([`PowerChange`]), and why one does not happen (for people: the output and the step by
//! name, the rules' refusal with its limit).
//!
//! A change of every head at once ([`HeadsChange`], wlr-output-management's `apply` and
//! `test`) is all or nothing: it is applied whole, refused before anything is touched, or
//! put back whole ([`HeadsChangeOutcome`]); it never sets a color, and is never saved. What a
//! client asks of a head becomes the monitor's runtime wishes by one mapping
//! ([`HeadWanted::output_settings`]: m6-plan 12.9), and the backend of the session carries
//! the change out ([`HeadsBackend`]). The serial a client saw ([`HeadsSerial`]) is not the
//! device's configuration generation: a configuration made at another serial is cancelled
//! ([`check_configuration`]), while the backend prepares every change anew in the
//! generation of the device as it is (ADR-030 decision 19).

use std::fmt;

use koke_geom::{GlobalLogical, Point, Scale120, Transform};
use smithay::backend::allocator::Format;

use super::control::ControlError;
use super::output_config::{ConfigureOutputsError, Step};
use super::profiles::file::ProfilesError;
use super::profiles::{MirrorProblem, ModeSpec, OutputSettings};
use crate::output::configure::{
    ConfigureError, DesiredColor, FirstFailure, Head, HeadId, HeadIdentity, Mode, PlanError, Power,
};
use crate::output::vrr::VrrMode;

#[cfg(test)]
mod tests;

/// A change of the monitor of one output.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutputChange {
    /// The output's name: its connector's (`DP-2`).
    pub(crate) output: String,
    /// What the change sets; the monitor's other settings stay as they are.
    pub(crate) settings: OutputSettings,
    /// Also writes the monitor's runtime changes into its profile of `outputs.toml`.
    pub(crate) save: bool,
}

/// A change of the power of outputs: their monitors are blanked or lit again, their
/// configuration kept. It is not saved, and lasts until kokeWM ends or it is changed again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PowerChange {
    pub(crate) outputs: OutputSet,
    pub(crate) power: Power,
}

/// A change of what one output mirrors (ADR-041).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MirrorChange {
    pub(crate) output: String,
    /// The output it mirrors; `None`: none.
    pub(crate) source: Option<String>,
    /// Also writes it into the monitor's profile of `outputs.toml`.
    pub(crate) save: bool,
}

/// An output that mirrors another one, as it is shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShownMirror {
    pub(crate) identity: HeadIdentity,
    pub(crate) mode: Mode,
    pub(crate) transform: Transform,
    pub(crate) color: DesiredColor,
    /// The output it mirrors; `None` while that is away and it shows black.
    pub(crate) source: Option<String>,
}

/// The outputs a change acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OutputSet {
    /// Every connected output.
    All,
    /// The output of this connector name.
    One(String),
}

/// A configuration `kokectl output test` TESTed, which KMS takes (m5a-plan X2): each output
/// it lights, as it would start.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TestedOutputs {
    pub(crate) outputs: Vec<TestedOutput>,
}

/// One output a TESTed configuration lights.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TestedOutput {
    /// The output's name: its connector's (`DP-2`).
    pub(crate) output: String,
    pub(crate) mode: Mode,
    /// It starts in HDR10.
    pub(crate) hdr: bool,
    /// The format and modifier of the first buffer it would scan out.
    pub(crate) format: Format,
}

/// A change that did not happen, or was not saved.
#[derive(Debug, thiserror::Error)]
pub(crate) enum OutputChangeError {
    /// The backend does not change its outputs while running (the nested one shows its one
    /// output as the host window is).
    #[error("this backend does not change its outputs while running")]
    Unsupported,
    /// No connected head has that name.
    #[error("no output {0:?} is connected")]
    UnknownOutput(String),
    /// The session is paused (another VT is shown): nothing changes.
    #[error("the session is paused")]
    Paused,
    /// The rules refuse what the change asks of the output `output` (m2-plan 3.24): nothing
    /// changed. The rules are `config.toml`'s.
    #[error("{output}: {error} (hdr_max_refresh_hz in config.toml's [outputs])")]
    Rules { output: String, error: PlanError },
    /// The rules or the display refused it: the outputs are as they were (unless the error
    /// names heads that are now off).
    #[error(transparent)]
    Refused(ConfigureOutputsError),
    /// The backend refused these steps: their outputs show them as they were, and the rest
    /// of the change applies (it is not saved).
    #[error("{}", RefusedSteps(.0))]
    StepsRefused(Vec<RefusedOutputStep>),
    /// The change applies, but `outputs.toml` was not written.
    #[error("the change applies but is not saved: {0}")]
    NotSaved(ProfilesError),
    /// The output cannot mirror what the change asks: nothing changed.
    #[error("{output}: {problem}")]
    Mirror {
        output: String,
        problem: MirrorProblem,
    },
    /// The power asked of `output` alone is that of the output it mirrors.
    #[error("{output} mirrors {mirrored}, whose power it follows")]
    MirrorPower { output: String, mirrored: String },
    /// The configuration could not be TESTed (`kokectl output test`): the device's state
    /// could not be read or planned, or its buffers not prepared.
    #[error("the configuration cannot be TESTed: {0}")]
    Untested(String),
}

/// A step of a change that the backend refused for one output.
#[derive(Debug)]
pub(crate) struct RefusedOutputStep {
    /// The output's connector name.
    pub(crate) output: String,
    pub(crate) step: Step,
    pub(crate) error: ControlError,
}

/// The refused steps, for people: `the backend refused DP-2's power off: …; …`.
struct RefusedSteps<'a>(&'a [RefusedOutputStep]);

impl fmt::Display for RefusedSteps<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the backend refused ")?;
        for (n, refused) in self.0.iter().enumerate() {
            if n > 0 {
                f.write_str("; ")?;
            }
            let output = &refused.output;
            match refused.step {
                Step::Power(Power::On) => write!(f, "{output}'s power on")?,
                Step::Power(Power::Off) => write!(f, "{output}'s power off")?,
                Step::Color(DesiredColor::Hdr(_)) => write!(f, "{output}'s HDR")?,
                Step::Color(DesiredColor::Sdr | DesiredColor::Sdr10) => {
                    write!(f, "{output}'s SDR")?
                }
            }
            match &refused.error {
                ControlError::Refused(why) => write!(f, ": {why}")?,
                error => write!(f, ": {error}")?,
            }
        }
        Ok(())
    }
}

/// A change of every head at once, as an output-management client asks for it (m6-plan
/// 3.18): what each connected monitor is to be. Never a color: the color the app wants of a
/// monitor (HDR, its SDR white, its luminances) stays as it is (m5b-plan 3.30).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeadsChange {
    /// Each connected head's monitor once, enabled with its settings or disabled.
    pub(crate) heads: Vec<(HeadIdentity, HeadWanted)>,
}

/// What a change wants of one head.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum HeadWanted {
    Disabled,
    Enabled(HeadSettings),
}

/// The settings an output-management client sets of a head: those it does not set stay.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct HeadSettings {
    pub(crate) mode: Option<HeadMode>,
    pub(crate) position: Option<Point<i32, GlobalLogical>>,
    pub(crate) scale: Option<HeadScale>,
    pub(crate) transform: Option<Transform>,
    /// `adaptive_sync`: on keeps the monitor's VRR mode (on demand if it is off), off is off.
    pub(crate) adaptive_sync: Option<bool>,
}

/// The mode a client asks of a head.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum HeadMode {
    /// One of the modes the head offers.
    Listed(Mode),
    /// A custom mode of a positive size and a refresh not below 0, which kokeWM sets none
    /// of (m6-plan 12.9 (ii)): the change is refused.
    Custom,
}

impl HeadMode {
    /// The custom mode `width`×`height` at `refresh_mhz` (0: any) as a client asks it, or
    /// `None` when it is malformed (a side not positive, a refresh below 0:
    /// `invalid_custom_mode`).
    pub(crate) fn custom(width: i32, height: i32, refresh_mhz: i32) -> Option<Self> {
        (width > 0 && height > 0 && refresh_mhz >= 0).then_some(Self::Custom)
    }
}

/// The scale a client asks of a head, rounded to the nearest 1/120 (m6-plan 12.9 (i)).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum HeadScale {
    Scale(Scale120),
    /// Positive, but nearer no scale kokeWM shows than the smallest or the largest: the
    /// change is refused.
    OutOfRange,
}

impl HeadScale {
    /// The scale nearest to `value`, or `None` when it is not above 0 or not a number
    /// (`invalid_scale`).
    pub(crate) fn of(value: f64) -> Option<Self> {
        if value.is_nan() || value <= 0.0 {
            return None;
        }
        Some(Scale120::from_f64_rounded(value).map_or(Self::OutOfRange, Self::Scale))
    }
}

impl HeadWanted {
    /// What this sets of the runtime wishes of the monitor of `head` (m6-plan 12.9; ADR-030
    /// decisions 16 and 21): enabled or not; its mode as the mode of the color it shows
    /// (`hdr_mode` while it shows HDR, `mode` while SDR: the client does not know HDR, and
    /// the mode SDR goes back to stays); its position, scale and transform; its VRR mode from
    /// `adaptive_sync` (on keeps `vrr`, the mode it runs now, unless that is off, which is
    /// on demand then; off is off); never a color. Refused for a mode the head does not offer
    /// or a custom one, and for a scale out of range.
    pub(crate) fn output_settings(
        &self,
        head: &Head,
        shows_hdr: bool,
        vrr: VrrMode,
    ) -> Result<OutputSettings, HeadsChangeRefusal> {
        let settings = match *self {
            Self::Disabled => {
                return Ok(OutputSettings {
                    enabled: Some(false),
                    ..OutputSettings::default()
                });
            }
            Self::Enabled(settings) => settings,
        };
        let mode = match settings.mode {
            None => None,
            Some(HeadMode::Listed(mode)) if head.modes.contains(&mode) => Some(ModeSpec {
                width: mode.size.w(),
                height: mode.size.h(),
                refresh_mhz: Some(mode.refresh_mhz),
            }),
            Some(HeadMode::Listed(_) | HeadMode::Custom) => {
                return Err(HeadsChangeRefusal::Mode { head: head.id });
            }
        };
        let scale = match settings.scale {
            None => None,
            Some(HeadScale::Scale(scale)) => Some(scale),
            Some(HeadScale::OutOfRange) => {
                return Err(HeadsChangeRefusal::Setting { head: head.id });
            }
        };
        let vrr = settings.adaptive_sync.map(|on| match (on, vrr) {
            (false, _) => VrrMode::Off,
            (true, VrrMode::Off) => VrrMode::OnDemand,
            (true, running) => running,
        });
        let (mode, hdr_mode) = if shows_hdr {
            (None, mode)
        } else {
            (mode, None)
        };
        Ok(OutputSettings {
            enabled: Some(true),
            mode,
            hdr_mode,
            position: settings.position,
            scale,
            transform: settings.transform,
            vrr,
            ..OutputSettings::default()
        })
    }
}

/// What became of a [`HeadsChange`].
#[derive(Debug)]
pub(crate) enum HeadsChangeOutcome {
    /// Everything was applied, and the change is now what the app wants.
    Applied,
    /// Nothing was touched: the change was refused before (the rules, the TEST, a paused
    /// session).
    Refused(HeadsChangeRefusal),
    /// Something failed while applying, and every head was put back as it was.
    RolledBack(HeadsChangeFailure),
    /// Putting the heads back failed too: `off` are off (the heads show what they show).
    RollbackFailed {
        cause: HeadsChangeFailure,
        off: Vec<HeadId>,
    },
}

/// Why a [`HeadsChange`] was refused: nothing was touched.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HeadsChangeRefusal {
    /// The backend does not change its outputs while running (nested, headless).
    #[error("this backend does not change its outputs while running")]
    Unsupported,
    /// The session is paused (another VT is shown).
    #[error("the session is paused")]
    Paused,
    /// The rebuild after a device loss failed: kokeWM is stopping (exit code 1).
    #[error("the GPU could not be rebuilt; kokeWM is stopping")]
    NoDevice,
    /// The change names a monitor that is not connected, or leaves one out.
    #[error("the change does not name each connected head once")]
    Heads,
    /// The change turns every head off (m6-plan 3.22).
    #[error("the change turns every head off")]
    AllOff,
    /// A head has no such mode, or a custom mode (M6 sets none: 12.9 (ii)).
    #[error("head {} has no such mode", head.0)]
    Mode { head: HeadId },
    /// The heads to drive need more CRTCs than the device shares (`ConfigureError::NoCrtc`).
    #[error("no CRTC is left to drive head {}", head.0)]
    NoCrtc { head: HeadId },
    /// A scale out of `Scale120`'s range, or VRR asked of a head without it.
    #[error("head {} cannot be set so", head.0)]
    Setting { head: HeadId },
    /// The rules refuse it (`config.toml`'s `[outputs]`: HDR above its refresh).
    #[error("the rules refuse it: {0} (hdr_max_refresh_hz in config.toml's [outputs])")]
    Rules(PlanError),
    /// KMS refused the TEST of the whole device, or it could not be TESTed.
    #[error("the display refused the configuration: {0}")]
    Test(String),
}

/// What failed while a [`HeadsChange`] was applied.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HeadsChangeFailure {
    /// KMS refused a head on the way (`ApplyError::Failed`, `ConfigureError::Refused`, a
    /// `ConfigureError::RollbackFailed` of `FirstFailure::Kms`).
    #[error("KMS refused head {}: {reason}", head.0)]
    Head { head: HeadId, reason: String },
    /// A head could not be lit on the way while kokeWM was out of fds, or the GPU or KMS busy
    /// (`ConfigureError::NotYet`, a `ConfigureError::RollbackFailed` of
    /// `FirstFailure::NotYet`): KMS did not refuse it.
    #[error("head {} could not be lit: {reason}", head.0)]
    NotYet { head: HeadId, reason: String },
    /// A head could not be lit on the way, and neither KMS nor what passes was why (a
    /// `ConfigureError::RollbackFailed` of `FirstFailure::Other`: its scene could not be
    /// made, for one); the reason says what (W11#6).
    #[error("head {} could not be lit: {reason}", head.0)]
    Unlit { head: HeadId, reason: String },
    /// The backend refused a head's power or color step (`Configured::refused`).
    #[error("the backend refused head {}'s {step:?}: {reason}", head.0)]
    Step {
        head: HeadId,
        step: Step,
        reason: String,
    },
    /// A head's HDR mode plan lost its color after the modeset (`Configured::unfinished`).
    #[error("head {}'s HDR was refused after its modeset", head.0)]
    HdrPlan { head: HeadId },
}

impl HeadsChangeFailure {
    /// The head that failed.
    pub(crate) fn head(&self) -> HeadId {
        match *self {
            Self::Head { head, .. }
            | Self::NotYet { head, .. }
            | Self::Unlit { head, .. }
            | Self::Step { head, .. }
            | Self::HdrPlan { head } => head,
        }
    }
}

impl From<ConfigureOutputsError> for HeadsChangeOutcome {
    /// What a configuration that was not carried out is for a heads change
    /// (m6-output-change 1): what the rules and KMS refused before anything was touched is a
    /// refusal; a head KMS refused on the way, or one that could not be lit for now,
    /// the heads driven again in the modes they had, is rolled back (the backend puts their
    /// power and color back too); a rollback that left heads off is that.
    fn from(error: ConfigureOutputsError) -> Self {
        let error = match error {
            ConfigureOutputsError::Rules(e) => return Self::Refused(HeadsChangeRefusal::Rules(e)),
            ConfigureOutputsError::Modes(ControlError::Configure(e)) => e,
            ConfigureOutputsError::Modes(ControlError::Unsupported) => {
                return Self::Refused(HeadsChangeRefusal::Unsupported);
            }
            ConfigureOutputsError::Modes(e @ ControlError::Refused(_)) => {
                return Self::Refused(HeadsChangeRefusal::Test(e.to_string()));
            }
        };
        match error {
            ConfigureError::TestRefused { reason } => {
                Self::Refused(HeadsChangeRefusal::Test(reason))
            }
            ConfigureError::UnknownHead(_) => Self::Refused(HeadsChangeRefusal::Heads),
            ConfigureError::UnknownMode { head, .. } => {
                Self::Refused(HeadsChangeRefusal::Mode { head })
            }
            ConfigureError::NoCrtc(head) => Self::Refused(HeadsChangeRefusal::NoCrtc { head }),
            ConfigureError::Refused { head, reason } => {
                Self::RolledBack(HeadsChangeFailure::Head { head, reason })
            }
            ConfigureError::NotYet { head, reason } => {
                Self::RolledBack(HeadsChangeFailure::NotYet { head, reason })
            }
            ConfigureError::RollbackFailed {
                head,
                reason,
                cause,
                off,
                ..
            } => Self::RollbackFailed {
                cause: match cause {
                    FirstFailure::Kms => HeadsChangeFailure::Head { head, reason },
                    FirstFailure::NotYet => HeadsChangeFailure::NotYet { head, reason },
                    FirstFailure::Other => HeadsChangeFailure::Unlit { head, reason },
                },
                off,
            },
        }
    }
}

/// The backend of the session as it carries out the changes of every head (wlr-output-
/// management's `apply` and `test`): the TTY's through the one path of the outputs, the
/// nested and the headless ones refuse them (`Unsupported`), as they refuse kokectl's.
pub(crate) trait HeadsBackend {
    /// Carries `change` out whole, or not at all.
    fn change_heads(&mut self, change: &HeadsChange) -> HeadsChangeOutcome;

    /// TESTs `change` as [`Self::change_heads`] would configure it, without applying
    /// anything: nothing the app wants or shows changes.
    fn test_heads(&mut self, change: &HeadsChange) -> Result<(), HeadsChangeRefusal>;
}

/// The serial of the heads as output-management clients see them: it goes on (wrapping)
/// each time what they see changes and `done` is sent. Serials are only told equal or not.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeadsSerial(pub(crate) u32);

impl HeadsSerial {
    /// The serial after this one.
    #[must_use]
    pub(crate) fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

/// What an `apply` or a `test` of a configuration answers before anything is carried out
/// (ADR-030 decision 19), in this order.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConfigurationCheck {
    /// The configuration was applied or tested already: `already_used` (an error).
    AlreadyUsed,
    /// It was made at another serial than the heads' now: `cancelled` (its client saw heads
    /// that changed since; it is not read against the heads as they are now).
    Cancelled,
    /// It neither enables nor disables a head of its serial: `unconfigured_head` (an error).
    UnconfiguredHead,
    /// It is carried out: a change of the heads as they are now (prepared anew in the
    /// device's configuration generation, which may have gone on since its serial).
    CarryOut,
}

/// What an `apply` or a `test` of a configuration made at `made_at` answers first, the
/// heads being at `now`: `used` once it was applied or tested, `names_every_head` when it
/// enables or disables each head of its serial.
pub(crate) fn check_configuration(
    used: bool,
    made_at: HeadsSerial,
    now: HeadsSerial,
    names_every_head: bool,
) -> ConfigurationCheck {
    if used {
        ConfigurationCheck::AlreadyUsed
    } else if made_at != now {
        ConfigurationCheck::Cancelled
    } else if !names_every_head {
        ConfigurationCheck::UnconfiguredHead
    } else {
        ConfigurationCheck::CarryOut
    }
}
