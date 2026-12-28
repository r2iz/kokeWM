// SPDX-License-Identifier: GPL-3.0-or-later
//! The configuration of the outputs as data (m2-plan 3.21–3.24, 4.4): what the app wants
//! of each head ([`DesiredOutputs`], the one source of every mode, position, scale,
//! transform, color and power), the [`plan`] from what is shown to what is wanted, split by
//! who carries each part out, and the backend's seam that sets the modes
//! ([`OutputConfigurator`]). Pure: no KMS here.

use std::collections::{BTreeMap, BTreeSet};

use koke_color::Nits;
use koke_geom::{
    Framebuffer, GeomError, GlobalLogical, OutputFrame, Point, Scale120, Size, Transform,
};

/// Identifies one head of the backend (a DRM connector, the nested host's window) while
/// it exists.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct HeadId(pub(crate) u32);

/// Which monitor a head shows, the same across reconnections: from its EDID (the serial
/// empty if it has none, the connector then telling monitors apart).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct HeadIdentity {
    pub(crate) make: String,
    pub(crate) model: String,
    pub(crate) serial: String,
    pub(crate) connector: String,
}

impl HeadIdentity {
    /// Whether it is the panel of the machine: on an embedded connector (eDP, LVDS, DSI).
    pub(crate) fn is_built_in(&self) -> bool {
        ["eDP", "LVDS", "DSI"]
            .iter()
            .any(|kind| self.connector.starts_with(kind))
    }

    /// Whether `other` shows the same monitor: the same make and model, and the same serial
    /// when either has one (on any connector), else the same connector. A serial is any
    /// non-empty string, a placeholder one too (`edid.rs`).
    pub(crate) fn is_same_monitor(&self, other: &Self) -> bool {
        let product = self.make == other.make && self.model == other.model;
        if self.serial.is_empty() && other.serial.is_empty() {
            product && self.connector == other.connector
        } else {
            product && self.serial == other.serial
        }
    }
}

/// A display mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Mode {
    pub(crate) size: Size<i32, Framebuffer>,
    /// In millihertz.
    pub(crate) refresh_mhz: u32,
}

/// The color an output is driven with.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum DesiredColor {
    Sdr,
    /// Opt-in 10-bit SDR RGB (default colorimetry, no HDR metadata, 10 bpc).
    Sdr10,
    /// HDR10, with what the user sets over its defaults.
    Hdr(ColorOverrides),
}

/// What the user sets over the defaults of an output's HDR10 (`outputs.toml`, kokectl):
/// what it leaves `None` comes from the sink's EDID or the defaults
/// (`app::tty::color::choose`).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct ColorOverrides {
    /// The luminance of SDR white (blend-space 1.0).
    pub(crate) reference_white: Option<Nits>,
    /// The display's peak luminance, over the EDID's.
    pub(crate) peak: Option<Nits>,
    /// The display's minimum luminance, over the EDID's.
    pub(crate) min: Option<Nits>,
}

impl ColorOverrides {
    /// These overrides, with `below`'s where these set nothing.
    pub(crate) fn over(self, below: Self) -> Self {
        Self {
            reference_white: self.reference_white.or(below.reference_white),
            peak: self.peak.or(below.peak),
            min: self.min.or(below.min),
        }
    }
}

/// Whether an enabled output shows anything (DPMS).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Power {
    On,
    Off,
}

/// What an enabled head shows (ADR-041).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shows {
    /// Its own part of the desktop: it has a place in the layout.
    #[default]
    Desktop,
    /// The image of another head, which shows the desktop. It has no place in the layout.
    Mirror(HeadId),
    /// Black: the head it mirrors is not there. It has no place in the layout.
    Black,
}

/// What the app wants of one head.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct DesiredOutput {
    /// Driven at all; a disabled head is turned off and shows no output.
    pub(crate) enabled: bool,
    pub(crate) mode: Mode,
    pub(crate) position: Point<i32, GlobalLogical>,
    pub(crate) scale: Scale120,
    pub(crate) transform: Transform,
    pub(crate) color: DesiredColor,
    pub(crate) power: Power,
    pub(crate) shows: Shows,
}

impl DesiredOutput {
    /// As it is, but for its power.
    pub(crate) fn powered(self, power: Power) -> Self {
        Self { power, ..self }
    }

    /// Whether the head is in the same mode as `other`, and in the same role (showing the
    /// desktop or a mirror): no modeset is between the two, if both are driven.
    pub(crate) fn is_driven_as(&self, other: &Self) -> bool {
        self.mode == other.mode && self.is_laid_out() == other.is_laid_out()
    }

    /// Whether the head has a place in the layout: it is driven, and shows the desktop.
    pub(crate) fn is_laid_out(&self) -> bool {
        self.enabled && self.shows == Shows::Desktop
    }

    /// The frame its output is shown in: its mode at its position, scale and transform.
    pub(crate) fn frame(&self) -> Result<OutputFrame, GeomError> {
        OutputFrame::new(self.position, self.mode.size, self.scale, self.transform)
    }
}

/// What the app wants of every head it knows. A head it does not list is disabled.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DesiredOutputs {
    heads: BTreeMap<HeadId, DesiredOutput>,
}

impl DesiredOutputs {
    /// Wants `output` of `head`.
    pub(crate) fn set(&mut self, head: HeadId, output: DesiredOutput) {
        self.heads.insert(head, output);
    }

    /// Forgets `head` (it was unplugged).
    pub(crate) fn remove(&mut self, head: HeadId) -> Option<DesiredOutput> {
        self.heads.remove(&head)
    }

    /// `head` is enabled no more, if it is listed.
    pub(crate) fn disable(&mut self, head: HeadId) {
        if let Some(output) = self.heads.get_mut(&head) {
            output.enabled = false;
        }
    }

    /// What is wanted of `head`, if it is listed.
    pub(crate) fn get(&self, head: HeadId) -> Option<&DesiredOutput> {
        self.heads.get(&head)
    }

    /// The heads enabled here that `shown` does not show.
    pub(crate) fn unlit_in(&self, shown: &Self) -> impl Iterator<Item = HeadId> {
        self.heads
            .iter()
            .filter(|(head, output)| output.enabled && shown.enabled(**head).is_none())
            .map(|(head, _)| *head)
    }

    /// Whether a head has a place in the layout.
    pub(crate) fn has_a_desktop(&self) -> bool {
        self.heads.values().any(DesiredOutput::is_laid_out)
    }

    /// These, made for a change of the heads' power alone, after `before` (what the heads show, or
    /// what was wanted of them): a power takes no modeset of a lit head. If one would need it, for
    /// what is wanted apart from the power, each lit head stays as `before` but for its power:
    /// the rest (a mode, the layout with it, a color) waits for a change that asks for it.
    pub(crate) fn power_alone(mut self, before: &Self) -> Self {
        let lit = |head| Some((*self.enabled(head)?, *before.enabled(head)?));
        let lit: Vec<_> = (before.heads.keys())
            .filter_map(|&head| lit(head).map(|(asked, before)| (head, asked, before)))
            .collect();
        if lit
            .iter()
            .any(|(_, asked, before)| !asked.is_driven_as(before))
        {
            for (head, asked, before) in lit {
                self.set(head, before.powered(asked.power));
            }
        }
        self
    }

    /// What is wanted of `head`, if it is listed and enabled.
    pub(crate) fn enabled(&self, head: HeadId) -> Option<&DesiredOutput> {
        self.get(head).filter(|output| output.enabled)
    }
}

/// A head the backend can drive.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Head {
    pub(crate) id: HeadId,
    pub(crate) identity: HeadIdentity,
    /// The modes the head offers, its preferred one first.
    pub(crate) modes: Vec<Mode>,
}

/// A change of the heads' modes, which only the backend makes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum KmsStep {
    /// Turns the head off.
    Disable(HeadId),
    /// Drives the head in `mode` (a modeset).
    Enable { head: HeadId, mode: Mode },
}

/// A change of a head's color (the HDR driver's, after the modes).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ColorStep {
    pub(crate) head: HeadId,
    pub(crate) color: DesiredColor,
}

/// A change of a head's power.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PowerStep {
    pub(crate) head: HeadId,
    pub(crate) power: Power,
}

/// What changes from one configuration to another, by who changes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plan {
    /// The disables first, then the enables.
    pub(crate) kms: Vec<KmsStep>,
    /// For every head of an enable and every other head whose color changes.
    pub(crate) color: Vec<ColorStep>,
    /// The dark mirrors whose color changes: a dark head takes none, and only its source decides
    /// when a mirror is lit (ADR-041). The plan that lights one has its color step.
    pub(crate) color_once_lit: Vec<HeadId>,
    /// The outputs' layout changed (a position, scale or transform, what a head shows, or
    /// the set of enabled heads): the windows and the outputs' frames follow.
    pub(crate) relayout: bool,
    /// For every head whose power changes; a modeset leaves a head on, so also for every
    /// head of an enable that is wanted off.
    pub(crate) power: Vec<PowerStep>,
}

/// The limits a configuration must keep, whatever KMS would accept.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rules {
    /// The fastest refresh HDR is driven at (i915 lowers the depth above it, which
    /// TEST_ONLY lets through), give or take [`REFRESH_SLACK_MHZ`].
    pub(crate) hdr_max_refresh_mhz: u32,
}

/// How far a mode's refresh may be from its nominal one and still count as it: 60 Hz modes
/// are 59.951 Hz or 60.020 Hz.
const REFRESH_SLACK_MHZ: u32 = 500;

impl Rules {
    /// Whether HDR may be driven in `mode`.
    pub(crate) fn allow_hdr_in(&self, mode: &Mode) -> bool {
        mode.refresh_mhz <= self.hdr_max_refresh_mhz.saturating_add(REFRESH_SLACK_MHZ)
    }
}

/// A configuration the rules refuse.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PlanError {
    #[error(
        "HDR at {} Hz is above the {} Hz the rules allow",
        Hz(*refresh_mhz),
        Hz(*max_mhz)
    )]
    HdrRefresh {
        head: HeadId,
        refresh_mhz: u32,
        max_mhz: u32,
    },
}

/// A refresh in millihertz, written for people in hertz: `143.998`, `60`.
struct Hz(u32);

impl std::fmt::Display for Hz {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (whole, milli) = (self.0 / 1000, self.0 % 1000);
        if milli == 0 {
            return write!(f, "{whole}");
        }
        let fraction = format!("{milli:03}");
        write!(f, "{whole}.{}", fraction.trim_end_matches('0'))
    }
}

/// The plan from `current` to `desired`, or why `rules` refuse what `desired` asks: the rules
/// hold for each head whose mode or color changes, and leave a head that shows the same as
/// it is (the rules may have been lowered since it was asked for).
pub(crate) fn plan(
    current: &DesiredOutputs,
    desired: &DesiredOutputs,
    rules: &Rules,
) -> Result<Plan, PlanError> {
    let heads: BTreeSet<HeadId> = current
        .heads
        .keys()
        .chain(desired.heads.keys())
        .copied()
        .collect();
    let mut plan = Plan::default();
    let mut enables = Vec::new();
    for head in heads {
        let was = current.enabled(head);
        let Some(want) = desired.enabled(head) else {
            if was.is_some() {
                plan.kms.push(KmsStep::Disable(head));
                plan.relayout = true;
            }
            continue;
        };
        if let Some(refused) = refused_hdr(head, was, want, rules) {
            return Err(refused);
        }
        // A modeset makes the head anew and on (3.22): its color and power are set again
        // after it. A head that gets a place in the layout, or loses it, is made anew too
        // (ADR-041): it is another output, or none.
        let modeset = was.is_none_or(|was| !was.is_driven_as(want));
        if modeset {
            enables.push(KmsStep::Enable {
                head,
                mode: want.mode,
            });
        }
        if modeset || was.is_some_and(|was| was.color != want.color) {
            if want.is_laid_out() || want.power == Power::On {
                plan.color.push(ColorStep {
                    head,
                    color: want.color,
                });
            } else {
                plan.color_once_lit.push(head);
            }
        }
        plan.relayout |= was.is_none_or(|was| {
            was.mode.size != want.mode.size
                || was.position != want.position
                || was.scale != want.scale
                || was.transform != want.transform
                || was.shows != want.shows
        });
        let power_before = was.filter(|_| !modeset).map_or(Power::On, |was| was.power);
        if power_before != want.power {
            plan.power.push(PowerStep {
                head,
                power: want.power,
            });
        }
    }
    plan.kms.extend(enables);
    Ok(plan)
}

/// Why `rules` refuse the HDR `want` asks of `head`, which shows `was` (`None`: off): only
/// where the head's mode or color changes (one shown as asked is left as it is, the rules
/// may have been lowered since it was asked for).
fn refused_hdr(
    head: HeadId,
    was: Option<&DesiredOutput>,
    want: &DesiredOutput,
    rules: &Rules,
) -> Option<PlanError> {
    let asked = was.is_none_or(|was| was.mode != want.mode || was.color != want.color);
    if !asked || !matches!(want.color, DesiredColor::Hdr(_)) || rules.allow_hdr_in(&want.mode) {
        return None;
    }
    Some(PlanError::HdrRefresh {
        head,
        refresh_mhz: want.mode.refresh_mhz,
        max_mhz: rules.hdr_max_refresh_mhz,
    })
}

/// `desired`, but each head whose HDR `rules` refuse where [`plan`] from `current` would ask
/// it asked in SDR instead (its mode, place and power as asked); and the rules' refusals of
/// those heads. What a put-back plans from (CP-M6-2 E1's reviewer's note (1)): HDR the rules
/// were lowered under since it was shown is not given back, and the rest is.
pub(crate) fn hdr_within_rules(
    current: &DesiredOutputs,
    desired: &DesiredOutputs,
    rules: &Rules,
) -> (DesiredOutputs, Vec<PlanError>) {
    let mut within = desired.clone();
    let mut refused = Vec::new();
    for &head in desired.heads.keys() {
        let Some(want) = desired.enabled(head) else {
            continue;
        };
        if let Some(refusal) = refused_hdr(head, current.enabled(head), want, rules) {
            within.set(
                head,
                DesiredOutput {
                    color: DesiredColor::Sdr,
                    ..*want
                },
            );
            refused.push(refusal);
        }
    }
    (within, refused)
}

/// A mode setting the backend refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ConfigureError {
    #[error("no head {0:?}")]
    UnknownHead(HeadId),
    #[error("{head:?} has no mode {mode:?}")]
    UnknownMode { head: HeadId, mode: Mode },
    /// The heads to drive need more CRTCs than they can share.
    #[error("no CRTC is left to drive {0:?}")]
    NoCrtc(HeadId),
    /// The heads are driven as they were before.
    #[error("the display refused {head:?}: {reason}")]
    Refused { head: HeadId, reason: String },
    /// As [`Refused`](Self::Refused) (as [`NotYet`](Self::NotYet) when `head` could not
    /// be lit for now; `head` could not be lit, with the reason, when it failed of
    /// something else: `cause`), but the heads `off` could not be driven again as they were:
    /// they are off. Those of them, and `head`, that may light later are in `not_yet`.
    #[error(
        "{}; {off:?} could not be turned on again",
        if *.cause == FirstFailure::Kms {
            format!("the display refused {head:?}: {reason}")
        } else {
            format!("{head:?} could not be lit: {reason}")
        }
    )]
    RollbackFailed {
        head: HeadId,
        reason: String,
        cause: FirstFailure,
        off: Vec<HeadId>,
        not_yet: Vec<HeadId>,
    },
    /// The display refused the configuration as a whole before anything was changed (the
    /// TTY's TEST of the whole device, which names no head): the heads are as they were.
    #[error("the display refused the configuration: {reason}; nothing was changed")]
    TestRefused { reason: String },
    /// As [`Refused`](Self::Refused), but the display did not refuse `head`: it could not be
    /// lit while kokeWM was out of fds, or the GPU or KMS busy, and may light once that passed
    /// (judgment-log J-11490).
    #[error("{head:?} could not be lit: {reason}")]
    NotYet { head: HeadId, reason: String },
}

impl ConfigureError {
    /// The heads that could not be lit, but may light later.
    pub(crate) fn may_light_later(&self) -> &[HeadId] {
        match self {
            Self::NotYet { head, .. } => std::slice::from_ref(head),
            Self::RollbackFailed { not_yet, .. } => not_yet,
            _ => &[],
        }
    }
}

/// What a head that a configuration could not light failed of first, as a failed rollback
/// tells it (W11#6, judgment-log J-12177).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FirstFailure {
    /// The display (KMS) refused it.
    Kms,
    /// It could not be lit while kokeWM was out of fds, or the GPU or KMS busy: the display
    /// did not refuse it (judgment-log J-11490).
    NotYet,
    /// It could not be lit for something else than the display or what passes (its scene could
    /// not be made, for one): the reason says what.
    Other,
}

/// Sets the heads' modes (the TTY backend's KMS; m2-plan 3.22).
pub(crate) trait OutputConfigurator {
    /// The heads that are connected now.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "O2b and O4 read the heads through the configurator"
        )
    )]
    fn heads(&self) -> &[Head];

    /// Checks `kms` against the heads, their modes and the CRTCs that can drive them,
    /// without touching the display.
    fn test(&self, kms: &[KmsStep]) -> Result<(), ConfigureError>;

    /// Checks `kms` as [`test`](Self::test) does, then carries it out: the disables, then
    /// each enable; if one is refused, the heads go back to the modes they had.
    fn apply(&mut self, kms: &[KmsStep]) -> Result<(), ConfigureError>;
}

#[cfg(test)]
mod tests {
    use koke_color::Nits;
    use koke_geom::{Point, Scale120, Size, Transform};

    use super::{
        ColorOverrides, ColorStep, DesiredColor, DesiredOutput, DesiredOutputs, HeadId,
        HeadIdentity, KmsStep, Mode, Plan, PlanError, Power, PowerStep, Rules, Shows,
        hdr_within_rules, plan,
    };

    fn monitor(make: &str, model: &str, serial: &str, connector: &str) -> HeadIdentity {
        HeadIdentity {
            make: make.into(),
            model: model.into(),
            serial: serial.into(),
            connector: connector.into(),
        }
    }

    /// m7 dog2 A1 (the homes' rule of the same monitor): a monitor with a serial is itself on
    /// any connector, one without is told apart by its connector, one with a serial is never
    /// one without; a head without an EDID is its connector; a placeholder serial
    /// (`0000000000000`) is a serial like any other (the rule as it stands).
    #[test]
    fn the_same_monitor_is_its_serial_or_else_its_connector() {
        let cases = [
            (
                monitor("IOC", "27M2V", "S1", "DP-2"),
                monitor("IOC", "27M2V", "S1", "DP-5"),
                true,
            ),
            (
                monitor("IOC", "27M2V", "S1", "DP-2"),
                monitor("IOC", "27M2V", "S2", "DP-2"),
                false,
            ),
            (
                monitor("ONK", "HTX-22HDX", "", "DP-1"),
                monitor("ONK", "HTX-22HDX", "", "DP-1"),
                true,
            ),
            (
                monitor("ONK", "HTX-22HDX", "", "DP-1"),
                monitor("ONK", "HTX-22HDX", "", "HDMI-A-2"),
                false,
            ),
            (
                monitor("IOC", "27M2V", "S1", "DP-2"),
                monitor("IOC", "27M2V", "", "DP-2"),
                false,
            ),
            (
                monitor("IOC", "27M2V", "S1", "DP-2"),
                monitor("BNQ", "GW2480", "S1", "DP-2"),
                false,
            ),
            (
                monitor("", "", "", "DP-3"),
                monitor("", "", "", "DP-3"),
                true,
            ),
            (
                monitor("", "", "", "DP-3"),
                monitor("", "", "", "DP-4"),
                false,
            ),
            (
                monitor("IOC", "27M2V", "0000000000000", "DP-2"),
                monitor("IOC", "27M2V", "0000000000000", "DP-6"),
                true,
            ),
        ];
        for (a, b, same) in cases {
            assert_eq!(a.is_same_monitor(&b), same, "{a:?} and {b:?}");
            assert_eq!(b.is_same_monitor(&a), same, "{b:?} and {a:?}");
        }
    }

    const RULES: Rules = Rules {
        hdr_max_refresh_mhz: 60_000,
    };

    fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
        Mode {
            size: Size::new(w, h).expect("a valid size"),
            refresh_mhz,
        }
    }

    fn output(x: i32) -> DesiredOutput {
        DesiredOutput {
            enabled: true,
            mode: mode(1920, 1080, 60_000),
            position: Point::new(x, 0),
            scale: Scale120::from_wire(120).expect("a valid scale"),
            transform: Transform::Normal,
            color: DesiredColor::Sdr,
            power: Power::On,
            shows: crate::output::configure::Shows::Desktop,
        }
    }

    fn outputs(list: &[(u32, DesiredOutput)]) -> DesiredOutputs {
        let mut outputs = DesiredOutputs::default();
        for (head, output) in list {
            outputs.set(HeadId(*head), *output);
        }
        outputs
    }

    #[test]
    fn the_same_configuration_is_an_empty_plan() {
        let both = outputs(&[(1, output(0)), (2, output(1920))]);
        assert_eq!(plan(&both, &both, &RULES), Ok(Plan::default()));
    }

    #[test]
    fn heads_turn_off_before_heads_turn_on() {
        let current = outputs(&[(1, output(0))]);
        let mut off = output(0);
        off.enabled = false;
        let desired = outputs(&[(1, off), (2, output(0))]);

        let plan = plan(&current, &desired, &RULES).expect("a plan");

        assert_eq!(
            plan.kms,
            [
                KmsStep::Disable(HeadId(1)),
                KmsStep::Enable {
                    head: HeadId(2),
                    mode: mode(1920, 1080, 60_000)
                }
            ]
        );
        assert_eq!(
            plan.color,
            [ColorStep {
                head: HeadId(2),
                color: DesiredColor::Sdr
            }],
            "a head that turns on gets its color"
        );
        assert!(plan.relayout);
    }

    #[test]
    fn a_scale_or_a_position_changes_the_layout_without_a_modeset() {
        let current = outputs(&[(1, output(0))]);
        let mut scaled = output(0);
        scaled.scale = Scale120::from_wire(180).expect("a valid scale");
        let mut moved = output(10);
        moved.power = Power::Off;

        for desired in [scaled, moved] {
            let plan = plan(&current, &outputs(&[(1, desired)]), &RULES).expect("a plan");
            assert!(plan.kms.is_empty() && plan.color.is_empty() && plan.relayout);
        }
        let plan = plan(&current, &outputs(&[(1, moved)]), &RULES).expect("a plan");
        assert_eq!(
            plan.power,
            [PowerStep {
                head: HeadId(1),
                power: Power::Off
            }]
        );
    }

    #[test]
    fn a_mode_is_a_modeset_and_a_color_is_the_color_steps() {
        let current = outputs(&[(1, output(0))]);
        let mut faster = output(0);
        faster.mode = mode(1920, 1080, 144_000);
        let mut hdr = output(0);
        hdr.color = DesiredColor::Hdr(ColorOverrides {
            reference_white: Some(Nits::new(203.0).expect("a luminance")),
            ..ColorOverrides::default()
        });

        let plan_mode = plan(&current, &outputs(&[(1, faster)]), &RULES).expect("a plan");
        let plan_color = plan(&current, &outputs(&[(1, hdr)]), &RULES).expect("a plan");

        assert_eq!(
            plan_mode.kms,
            [KmsStep::Enable {
                head: HeadId(1),
                mode: faster.mode
            }]
        );
        assert_eq!(
            plan_mode.color,
            [ColorStep {
                head: HeadId(1),
                color: DesiredColor::Sdr
            }],
            "a modeset is followed by the head's color"
        );
        assert!(!plan_mode.relayout, "the same size keeps the layout");
        assert!(plan_color.kms.is_empty());
        assert_eq!(
            plan_color.color,
            [ColorStep {
                head: HeadId(1),
                color: hdr.color
            }]
        );
    }

    /// A modeset makes the head anew (m2-plan 3.22), so its color is set again after it.
    #[test]
    fn an_hdr_head_whose_mode_changes_gets_its_color_again() {
        let mut big = output(0);
        big.mode = mode(3840, 2160, 60_000);
        big.color = DesiredColor::Hdr(ColorOverrides::default());
        let mut small = big;
        small.mode = mode(2560, 1440, 60_000);

        let plan = plan(&outputs(&[(2, big)]), &outputs(&[(2, small)]), &RULES).expect("a plan");

        assert_eq!(
            plan.kms,
            [KmsStep::Enable {
                head: HeadId(2),
                mode: small.mode
            }]
        );
        assert_eq!(
            plan.color,
            [ColorStep {
                head: HeadId(2),
                color: small.color
            }]
        );
    }

    #[test]
    fn turning_one_head_of_two_off_changes_the_layout() {
        let both = outputs(&[(1, output(0)), (2, output(1920))]);
        let mut off = output(1920);
        off.enabled = false;

        for desired in [
            outputs(&[(1, output(0)), (2, off)]),
            outputs(&[(1, output(0))]),
        ] {
            let plan = plan(&both, &desired, &RULES).expect("a plan");
            assert_eq!(plan.kms, [KmsStep::Disable(HeadId(2))]);
            assert!(plan.color.is_empty() && plan.power.is_empty());
            assert!(plan.relayout, "the windows leave the head turned off");
        }
    }

    #[test]
    fn a_size_or_a_transform_alone_changes_the_layout() {
        let current = outputs(&[(1, output(0))]);
        let mut bigger = output(0);
        bigger.mode = mode(2560, 1440, 60_000);
        let mut turned = output(0);
        turned.transform = Transform::_90;

        let plan_size = plan(&current, &outputs(&[(1, bigger)]), &RULES).expect("a plan");
        let plan_turn = plan(&current, &outputs(&[(1, turned)]), &RULES).expect("a plan");

        assert_eq!(
            plan_size.kms,
            [KmsStep::Enable {
                head: HeadId(1),
                mode: bigger.mode
            }]
        );
        assert!(plan_size.relayout, "a new size moves the outputs' frames");
        assert!(plan_turn.kms.is_empty() && plan_turn.color.is_empty());
        assert!(plan_turn.relayout, "a transform turns the output's frame");
    }

    /// ADR-041: a head that starts or ends mirroring is made anew in its mode, with its color
    /// and power set again; one that mirrors another head than before is not, and only the
    /// layout follows.
    #[test]
    fn a_head_that_gets_or_loses_its_place_in_the_layout_is_made_anew() {
        let desktop = output(1920);
        let shows = |shows| DesiredOutput { shows, ..desktop };
        let (mirror, black) = (Shows::Mirror(HeadId(1)), Shows::Black);
        for (was, want) in [
            (Shows::Desktop, mirror),
            (Shows::Desktop, black),
            (mirror, Shows::Desktop),
            (black, Shows::Desktop),
        ] {
            let current = outputs(&[(1, output(0)), (2, shows(was))]);
            let desired = outputs(&[(1, output(0)), (2, hdr(shows(want)))]);
            assert_eq!(
                plan(&current, &desired, &RULES),
                Ok(Plan {
                    kms: vec![enable(2, desktop.mode)],
                    color: vec![color(2, hdr(desktop).color)],
                    relayout: true,
                    ..Plan::default()
                }),
                "{was:?} to {want:?}"
            );
        }
        for (was, want) in [(mirror, black), (black, Shows::Mirror(HeadId(3)))] {
            let current = outputs(&[(1, output(0)), (2, shows(was))]);
            let desired = outputs(&[(1, output(0)), (2, shows(want))]);
            assert_eq!(
                plan(&current, &desired, &RULES),
                Ok(Plan {
                    relayout: true,
                    ..Plan::default()
                }),
                "{was:?} to {want:?}"
            );
        }
    }

    /// ADR-041: a mirror that is dark, or goes dark, is not asked for a color it cannot take;
    /// the plan that lights it asks. An output of the desktop is asked either way, for its
    /// power is what was asked of it.
    #[test]
    fn a_dark_mirror_takes_its_color_once_lit() {
        let mirror = DesiredOutput {
            shows: Shows::Mirror(HeadId(1)),
            ..output(0)
        };
        let to = |was, want| {
            let [was, want] = [was, want].map(|o| outputs(&[(1, output(0)), (2, o)]));
            plan(&was, &want, &RULES).expect("a plan")
        };
        let asked = vec![color(2, hdr(mirror).color)];

        let begun = to(output(0), powered_off(hdr(mirror)));
        assert_eq!(
            (begun.color, begun.color_once_lit),
            (vec![], vec![HeadId(2)])
        );
        assert_eq!(begun.power, [power(2, Power::Off)]);
        let dark = to(powered_off(mirror), powered_off(hdr(mirror)));
        assert_eq!((dark.color, dark.color_once_lit), (vec![], vec![HeadId(2)]));

        let lit = to(powered_off(mirror), hdr(mirror));
        assert_eq!((lit.color, lit.color_once_lit), (asked.clone(), vec![]));
        let desktop = to(powered_off(output(0)), powered_off(hdr(output(0))));
        assert_eq!((desktop.color, desktop.color_once_lit), (asked, vec![]));
    }

    #[test]
    fn a_desktop_needs_a_head_that_shows_it() {
        let shows = |shows| DesiredOutput { shows, ..output(0) };
        let mirror = shows(Shows::Mirror(HeadId(1)));
        assert!(outputs(&[(1, output(0)), (2, mirror)]).has_a_desktop());
        assert!(!outputs(&[(2, shows(Shows::Black))]).has_a_desktop());
        let off = DesiredOutput {
            enabled: false,
            ..output(0)
        };
        assert!(!outputs(&[(1, off), (2, mirror)]).has_a_desktop());
        assert!(!DesiredOutputs::default().has_a_desktop());
    }

    #[test]
    fn the_unlit_heads_are_those_wanted_on_that_are_not_shown() {
        let off = DesiredOutput {
            enabled: false,
            ..output(0)
        };
        let wanted = outputs(&[(1, output(0)), (2, output(1920)), (3, off), (4, output(0))]);
        let shown = outputs(&[(1, powered_off(output(0))), (2, off), (3, off)]);
        let unlit: Vec<_> = wanted.unlit_in(&shown).collect();
        assert_eq!(unlit, [HeadId(2), HeadId(4)]);
        assert_eq!(wanted.unlit_in(&wanted).count(), 0);
    }

    /// A power asked while a lit head lacks the mode, or the role, wanted of it: no modeset goes
    /// with it, nor another head's place or color. Without such a head all that is wanted goes
    /// with the power, and what is wanted of a dark head always does.
    #[test]
    fn a_power_asks_no_modeset_of_a_lit_head() {
        let shown = outputs(&[(1, output(0)), (2, output(1920)), (3, disabled(output(0)))]);
        let mirror = DesiredOutput {
            shows: Shows::Mirror(HeadId(2)),
            ..output(0)
        };
        let moved = powered_off(hdr(output(2560)));
        for owed in [
            in_mode(hdr(output(0)), mode(3840, 2160, 60_000)),
            hdr(mirror),
        ] {
            let wanted = outputs(&[(1, powered_off(owed)), (2, moved), (3, output(5000))]);
            let kept = [
                (1, powered_off(output(0))),
                (2, powered_off(output(1920))),
                (3, output(5000)),
            ];
            assert_eq!(wanted.power_alone(&shown), outputs(&kept));
        }

        let wanted = outputs(&[(1, output(0)), (2, moved), (3, output(5000))]);
        assert_eq!(wanted.clone().power_alone(&shown), wanted);
    }

    fn hdr(mut output: DesiredOutput) -> DesiredOutput {
        output.color = DesiredColor::Hdr(ColorOverrides::default());
        output
    }

    fn powered_off(mut output: DesiredOutput) -> DesiredOutput {
        output.power = Power::Off;
        output
    }

    fn in_mode(mut output: DesiredOutput, mode: Mode) -> DesiredOutput {
        output.mode = mode;
        output
    }

    fn disabled(mut output: DesiredOutput) -> DesiredOutput {
        output.enabled = false;
        output
    }

    fn enable(head: u32, mode: Mode) -> KmsStep {
        KmsStep::Enable {
            head: HeadId(head),
            mode,
        }
    }

    fn color(head: u32, color: DesiredColor) -> ColorStep {
        ColorStep {
            head: HeadId(head),
            color,
        }
    }

    fn power(head: u32, power: Power) -> PowerStep {
        PowerStep {
            head: HeadId(head),
            power,
        }
    }

    /// m2-plan 3.22, 3.24: the plan of each kind of change, by its four parts.
    #[test]
    fn the_plan_of_each_change() {
        let fhd = mode(1920, 1080, 60_000);
        let fhd_75 = mode(1920, 1080, 75_000);
        let uhd_144 = mode(3840, 2160, 143_998);
        let one = |o| outputs(&[(1, o)]);
        let sdr = DesiredColor::Sdr;
        let rows: [(&str, DesiredOutputs, DesiredOutputs, Plan); 11] = [
            (
                "a head turns on: a modeset, its color, a new layout",
                DesiredOutputs::default(),
                one(output(0)),
                Plan {
                    kms: vec![enable(1, fhd)],
                    color: vec![color(1, sdr)],
                    relayout: true,
                    power: vec![],
                    ..Plan::default()
                },
            ),
            (
                "a head turns on powered off: it is turned off after its modeset",
                DesiredOutputs::default(),
                one(powered_off(output(0))),
                Plan {
                    kms: vec![enable(1, fhd)],
                    color: vec![color(1, sdr)],
                    relayout: true,
                    power: vec![power(1, Power::Off)],
                    ..Plan::default()
                },
            ),
            (
                "a powered-off head changes its refresh: made anew, it is turned off again",
                one(powered_off(output(0))),
                one(powered_off(in_mode(output(0), fhd_75))),
                Plan {
                    kms: vec![enable(1, fhd_75)],
                    color: vec![color(1, sdr)],
                    relayout: false,
                    power: vec![power(1, Power::Off)],
                    ..Plan::default()
                },
            ),
            (
                "a powered-off head moves: the layout only",
                one(powered_off(output(0))),
                one(powered_off(output(1920))),
                Plan {
                    relayout: true,
                    ..Plan::default()
                },
            ),
            (
                "a powered-off head is powered on",
                one(powered_off(output(0))),
                one(output(0)),
                Plan {
                    power: vec![power(1, Power::On)],
                    ..Plan::default()
                },
            ),
            (
                "a disabled head stays disabled, whatever else changes",
                one(disabled(output(0))),
                one(disabled(hdr(in_mode(output(10), uhd_144)))),
                Plan::default(),
            ),
            (
                "a head is disabled: the disable and a new layout, nothing of its color",
                one(hdr(output(0))),
                one(disabled(hdr(output(0)))),
                Plan {
                    kms: vec![KmsStep::Disable(HeadId(1))],
                    relayout: true,
                    ..Plan::default()
                },
            ),
            (
                "two heads swap places: the layout only",
                outputs(&[(1, output(0)), (2, output(1920))]),
                outputs(&[(1, output(1920)), (2, output(0))]),
                Plan {
                    relayout: true,
                    ..Plan::default()
                },
            ),
            (
                "HDR at the rules' refresh itself is allowed",
                one(output(0)),
                one(hdr(output(0))),
                Plan {
                    color: vec![color(1, hdr(output(0)).color)],
                    ..Plan::default()
                },
            ),
            (
                "a head with a higher id turns off before one with a lower id turns on",
                outputs(&[(2, output(0))]),
                outputs(&[(1, output(0))]),
                Plan {
                    kms: vec![KmsStep::Disable(HeadId(2)), enable(1, fhd)],
                    color: vec![color(1, sdr)],
                    relayout: true,
                    power: vec![],
                    ..Plan::default()
                },
            ),
            (
                "a head turns on in HDR: its modeset, then its color",
                DesiredOutputs::default(),
                one(hdr(output(0))),
                Plan {
                    kms: vec![enable(1, fhd)],
                    color: vec![color(1, hdr(output(0)).color)],
                    relayout: true,
                    power: vec![],
                    ..Plan::default()
                },
            ),
        ];

        for (name, current, desired, expected) in rows {
            assert_eq!(plan(&current, &desired, &RULES), Ok(expected), "{name}");
        }
    }

    #[test]
    fn hdr_above_the_rules_refresh_is_refused() {
        let mut fast_hdr = output(0);
        fast_hdr.mode = mode(3840, 2160, 143_998);
        fast_hdr.color = DesiredColor::Hdr(ColorOverrides::default());

        assert_eq!(
            plan(
                &DesiredOutputs::default(),
                &outputs(&[(2, fast_hdr)]),
                &RULES
            ),
            Err(PlanError::HdrRefresh {
                head: HeadId(2),
                refresh_mhz: 143_998,
                max_mhz: 60_000
            })
        );
    }

    /// The rules refuse what is asked of a head (CP-M2-5): one shown in HDR above the
    /// refresh they allow (they were lowered since, by a reload of `config.toml`) is left as
    /// it is, and stops neither the other heads' changes (DPMS, a head that went) nor its
    /// own that ask nothing of its mode or color; another HDR of it above the refresh is
    /// refused.
    #[test]
    fn a_head_shown_in_hdr_above_lowered_rules_stops_no_other_change() {
        let fast_hdr = hdr(in_mode(output(0), mode(3840, 2160, 143_998)));
        let shown = outputs(&[(1, fast_hdr), (2, output(3840))]);
        let mut scaled = fast_hdr;
        scaled.scale = Scale120::from_wire(180).expect("a valid scale");
        let whiter = DesiredOutput {
            color: DesiredColor::Hdr(ColorOverrides {
                reference_white: Some(Nits::new(250.0).expect("a valid white")),
                ..ColorOverrides::default()
            }),
            ..fast_hdr
        };

        let dpms = plan(
            &shown,
            &outputs(&[(1, fast_hdr), (2, powered_off(output(3840)))]),
            &RULES,
        );
        let unplugged = plan(&shown, &outputs(&[(1, fast_hdr)]), &RULES);
        let rescaled = plan(&shown, &outputs(&[(1, scaled), (2, output(3840))]), &RULES);
        let rewhitened = plan(&shown, &outputs(&[(1, whiter), (2, output(3840))]), &RULES);

        assert_eq!(
            dpms,
            Ok(Plan {
                power: vec![power(2, Power::Off)],
                ..Plan::default()
            })
        );
        assert_eq!(
            unplugged,
            Ok(Plan {
                kms: vec![KmsStep::Disable(HeadId(2))],
                relayout: true,
                ..Plan::default()
            })
        );
        assert_eq!(
            rescaled,
            Ok(Plan {
                relayout: true,
                ..Plan::default()
            })
        );
        assert_eq!(
            rewhitened,
            Err(PlanError::HdrRefresh {
                head: HeadId(1),
                refresh_mhz: 143_998,
                max_mhz: 60_000
            })
        );
    }

    /// CP-M6-2 E1's reviewer's note (1): what a put-back plans from asks in SDR the HDR the
    /// rules refuse now where `plan` would ask it (head 1, made anew in SDR by a rollback, its
    /// HDR at 143.998 Hz allowed when it was shown), with the rules' refusal, and the rest as
    /// it was asked (its power, and head 2's); HDR that asks nothing of the rules (shown as
    /// asked) is left.
    #[test]
    fn hdr_the_rules_refuse_now_is_asked_in_sdr_with_their_refusal() {
        let fast = mode(3840, 2160, 143_998);
        let fast_hdr = hdr(in_mode(output(0), fast));
        let fast_sdr = in_mode(output(0), fast);
        let now = outputs(&[(1, fast_sdr), (2, output(3840))]);
        let before = outputs(&[(1, powered_off(fast_hdr)), (2, powered_off(output(3840)))]);

        let (target, refused) = hdr_within_rules(&now, &before, &RULES);

        assert_eq!(
            target,
            outputs(&[(1, powered_off(fast_sdr)), (2, powered_off(output(3840)))])
        );
        assert_eq!(
            refused,
            [PlanError::HdrRefresh {
                head: HeadId(1),
                refresh_mhz: 143_998,
                max_mhz: 60_000
            }]
        );
        assert!(plan(&now, &target, &RULES).is_ok());
        assert_eq!(
            hdr_within_rules(&before, &before, &RULES),
            (before.clone(), Vec::new()),
            "shown as asked"
        );
    }

    /// A mode's refresh may be off its nominal one by half a hertz (60 Hz is 59.951 or
    /// 60.020): HDR up to 60 Hz takes those, and the next mode above is refused.
    #[test]
    fn the_rules_refresh_takes_the_half_hertz_a_mode_is_off_by() {
        for (refresh_mhz, allowed) in [
            (59_940, true),
            (60_020, true),
            (60_500, true),
            (60_501, false),
            (75_000, false),
        ] {
            let wanted = hdr(in_mode(output(0), mode(1920, 1080, refresh_mhz)));

            let planned = plan(&DesiredOutputs::default(), &outputs(&[(1, wanted)]), &RULES);

            assert_eq!(planned.is_ok(), allowed, "{refresh_mhz} mHz: {planned:?}");
        }
    }

    /// The refusal says, for people, the refresh asked for and the limit, in hertz
    /// (m2-plan 3.24, O8).
    #[test]
    fn the_refusal_of_the_rules_names_the_refresh_and_the_limit_in_hertz() {
        let refusal = |refresh_mhz, max_mhz| {
            PlanError::HdrRefresh {
                head: HeadId(521),
                refresh_mhz,
                max_mhz,
            }
            .to_string()
        };

        assert_eq!(
            refusal(143_998, 60_000),
            "HDR at 143.998 Hz is above the 60 Hz the rules allow"
        );
        assert!(
            refusal(75_000, 59_940).contains("75 Hz is above the 59.94 Hz"),
            "{}",
            refusal(75_000, 59_940)
        );
    }
}
