// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing tablets as the input path sees them (ADR-043): what a tablet is, what a tool did
//! on it ([`ToolEvent`]), its axes, which pointer button stands for each of its contacts,
//! and where a point of the tablet is on the desktop (`mapping`). Pure.
//!
//! Every event carries all the axes its tool has, as libinput gives them: who delivers them
//! compares them with what it sent last.

pub(crate) mod mapping;

use std::path::PathBuf;

use smithay::backend::input::TabletToolDescriptor;

use super::DeviceId;

const BTN_LEFT: u32 = 0x110;
/// The first of a mouse's buttons that are no button of a pen, and the last.
const MOUSE_BUTTONS: std::ops::RangeInclusive<u32> = BTN_LEFT..=0x117;
const BTN_STYLUS: u32 = 0x14b;
const BTN_STYLUS2: u32 = 0x14c;
const BTN_STYLUS3: u32 = 0x149;

/// A wheel's click in `wl_pointer`'s high resolution scroll.
const V120: i32 = 120;

/// What a tablet is, besides an input device.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TabletInfo {
    /// The size of its active area in millimetres, if it says.
    pub(crate) size_mm: Option<[f64; 2]>,
    /// Its USB vendor and product.
    pub(crate) usb_id: Option<(u32, u32)>,
    pub(crate) syspath: Option<PathBuf>,
    /// The tool touches the picture (a pen display), which turns with its output.
    pub(crate) display: bool,
}

/// What a tool did.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ToolAction {
    ProximityIn,
    ProximityOut,
    /// It moved, or an axis changed.
    Axis,
    /// Its tip touches the tablet (`true`), or no longer does.
    Tip(bool),
    /// A button, by its evdev code, went down (`true`) or up.
    Button(u32, bool),
}

impl ToolAction {
    /// What it touched (`true`) or let go of, if it did.
    pub(crate) fn contact(self) -> Option<(Contact, bool)> {
        match self {
            Self::Tip(down) => Some((Contact::Tip, down)),
            Self::Button(button, down) => Some((Contact::Button(button), down)),
            Self::ProximityIn | Self::ProximityOut | Self::Axis => None,
        }
    }
}

/// The axes a tool has: `None` for those it does not.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct ToolAxes {
    /// 0 to 1.
    pub(crate) pressure: Option<f64>,
    /// 0 to 1.
    pub(crate) distance: Option<f64>,
    /// Degrees off the tablet's normal, to the right and towards the user.
    pub(crate) tilt: Option<[f64; 2]>,
    /// Degrees clockwise from the tool's natural position.
    pub(crate) rotation: Option<f64>,
    /// -1 to 1.
    pub(crate) slider: Option<f64>,
}

impl ToolAxes {
    /// These axes without those that are as in `before`.
    pub(crate) fn since(&self, before: &Self) -> Self {
        fn new<T: PartialEq>(now: Option<T>, before: Option<T>) -> Option<T> {
            if now == before { None } else { now }
        }
        Self {
            pressure: new(self.pressure, before.pressure),
            distance: new(self.distance, before.distance),
            tilt: new(self.tilt, before.tilt),
            rotation: new(self.rotation, before.rotation),
            slider: new(self.slider, before.slider),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// These axes within the ranges the protocol gives them: a device may report anything.
    pub(crate) fn sane(self) -> Self {
        let within = |v: Option<f64>, low: f64, high: f64| {
            v.map(|v| {
                if v.is_finite() {
                    v.clamp(low, high)
                } else {
                    0.0
                }
            })
        };
        Self {
            pressure: within(self.pressure, 0.0, 1.0),
            distance: within(self.distance, 0.0, 1.0),
            tilt: self
                .tilt
                .map(|tilt| tilt.map(|v| within(Some(v), -90.0, 90.0).unwrap_or(0.0))),
            rotation: self.rotation.map(|v| {
                if v.is_finite() {
                    v.rem_euclid(360.0)
                } else {
                    0.0
                }
            }),
            slider: within(self.slider, -1.0, 1.0),
        }
    }
}

/// One event of a tool.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolEvent {
    pub(crate) tablet: DeviceId,
    pub(crate) tool: TabletToolDescriptor,
    pub(crate) action: ToolAction,
    /// Where it is, as fractions of the tablet's width and height.
    pub(crate) at: [f64; 2],
    /// How it moved since its last event, in the pixels a mouse would have moved.
    pub(crate) delta: [f64; 2],
    pub(crate) axes: ToolAxes,
    /// How its wheel turned since its last event: degrees and clicks.
    pub(crate) wheel: (f64, i32),
    pub(crate) time_us: u64,
}

impl ToolEvent {
    /// Whether it presses something: the tip or a button.
    pub(crate) fn presses(&self) -> bool {
        matches!(self.action.contact(), Some((_, true)))
    }

    /// Whether it does nothing but move the tool or its axes: a wheel that turns is more.
    pub(crate) fn only_moves(&self) -> bool {
        self.action == ToolAction::Axis && self.wheel == (0.0, 0)
    }

    /// Takes `next`, of the same tool, in if this one only moved the tool or its axes and
    /// `next` does no more than turn the wheel as well: whether it did. A turn stays where it
    /// was made.
    pub(crate) fn absorb(&mut self, next: &Self) -> bool {
        if !self.only_moves()
            || next.action != ToolAction::Axis
            || self.tablet != next.tablet
            || self.tool != next.tool
        {
            return false;
        }
        let delta = [self.delta[0] + next.delta[0], self.delta[1] + next.delta[1]];
        *self = Self {
            delta,
            ..next.clone()
        };
        true
    }

    /// The clicks of its wheel times 120.
    pub(crate) fn wheel_v120(&self) -> i32 {
        self.wheel.1.saturating_mul(V120)
    }
}

/// What a tool touches or holds down.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Contact {
    Tip,
    /// By its evdev code.
    Button(u32),
}

/// The pointer buttons (evdev codes) a pen's first, second and third button stand for.
pub(crate) type PenButtons = [Option<u32>; 3];

/// The pointer button `contact` stands for: the left one for the tip, `pen`'s for a pen's
/// buttons, its own for a mouse's on the tablet, none for any other.
pub(crate) fn pointer_button(contact: Contact, pen: &PenButtons) -> Option<u32> {
    match contact {
        Contact::Tip => Some(BTN_LEFT),
        Contact::Button(BTN_STYLUS) => pen[0],
        Contact::Button(BTN_STYLUS2) => pen[1],
        Contact::Button(BTN_STYLUS3) => pen[2],
        Contact::Button(code) => MOUSE_BUTTONS.contains(&code).then_some(code),
    }
}

/// The pressure `raw` (0 to 1) with the tablet's range `low` to `high` spread over all of it.
pub(crate) fn pressure_in(raw: f64, [low, high]: [f64; 2]) -> f64 {
    ((raw - low) / (high - low)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use smithay::backend::input::{TabletToolCapabilities, TabletToolType};

    use super::*;

    fn event(action: ToolAction, x: f64, time_us: u64) -> ToolEvent {
        ToolEvent {
            tablet: DeviceId(1),
            tool: TabletToolDescriptor {
                tool_type: TabletToolType::Pen,
                hardware_serial: 7,
                hardware_id_wacom: 0,
                capabilities: TabletToolCapabilities::PRESSURE,
            },
            action,
            at: [x, 0.5],
            delta: [1.0, 2.0],
            axes: ToolAxes {
                pressure: Some(x),
                ..ToolAxes::default()
            },
            wheel: (0.0, 0),
            time_us,
        }
    }

    #[test]
    fn a_tool_that_only_moves_absorbs_its_next_move() {
        let mut held = event(ToolAction::Axis, 0.1, 1);
        let turns = ToolEvent {
            wheel: (30.0, 2),
            ..event(ToolAction::Axis, 0.2, 2)
        };
        assert!(held.only_moves() && held.absorb(&turns));
        let both = ToolEvent {
            delta: [2.0, 4.0],
            ..turns
        };
        assert_eq!(held, both);
        assert_eq!(held.wheel_v120(), 240);
        assert!(!held.only_moves(), "it scrolls");
        assert!(!held.absorb(&event(ToolAction::Axis, 0.3, 3)), "and there");
    }

    #[test]
    fn contacts_proximity_and_other_tools_are_never_absorbed() {
        let edges = [
            ToolAction::ProximityIn,
            ToolAction::ProximityOut,
            ToolAction::Tip(true),
            ToolAction::Tip(false),
            ToolAction::Button(BTN_STYLUS, true),
        ];
        for edge in edges {
            let mut held = event(ToolAction::Axis, 0.1, 1);
            assert!(!held.absorb(&event(edge, 0.2, 2)), "{edge:?}");
            let mut held = event(edge, 0.1, 1);
            assert!(!held.absorb(&event(ToolAction::Axis, 0.2, 2)));
        }
        let mut other = event(ToolAction::Axis, 0.2, 2);
        other.tool.hardware_serial = 8;
        assert!(!event(ToolAction::Axis, 0.1, 1).absorb(&other));
        let mut elsewhere = event(ToolAction::Axis, 0.2, 2);
        elsewhere.tablet = DeviceId(2);
        assert!(!event(ToolAction::Axis, 0.1, 1).absorb(&elsewhere));
    }

    #[test]
    fn only_the_changed_axes_are_since() {
        let before = ToolAxes {
            pressure: Some(0.5),
            tilt: Some([1.0, 2.0]),
            ..ToolAxes::default()
        };
        let now = ToolAxes {
            tilt: Some([1.0, 3.0]),
            ..before
        };
        assert_eq!(
            now.since(&before),
            ToolAxes {
                tilt: Some([1.0, 3.0]),
                ..ToolAxes::default()
            }
        );
        assert!(now.since(&now).is_empty());
        assert_eq!(now.since(&ToolAxes::default()), now);
    }

    #[test]
    fn odd_axes_come_into_the_protocols_ranges() {
        let odd = ToolAxes {
            pressure: Some(f64::NAN),
            distance: Some(4.0),
            tilt: Some([f64::INFINITY, -120.0]),
            rotation: Some(-90.0),
            slider: Some(-3.0),
        };
        assert_eq!(
            odd.sane(),
            ToolAxes {
                pressure: Some(0.0),
                distance: Some(1.0),
                tilt: Some([0.0, -90.0]),
                rotation: Some(270.0),
                slider: Some(-1.0),
            }
        );
        assert_eq!(ToolAxes::default().sane(), ToolAxes::default());
    }

    #[test]
    fn contacts_stand_for_pointer_buttons() {
        let pen = [Some(0x111), Some(0x112), None];
        let button = |contact| pointer_button(contact, &pen);
        assert_eq!(button(Contact::Tip), Some(0x110));
        assert_eq!(button(Contact::Button(BTN_STYLUS)), Some(0x111));
        assert_eq!(button(Contact::Button(BTN_STYLUS2)), Some(0x112));
        assert_eq!(button(Contact::Button(BTN_STYLUS3)), None);
        assert_eq!(button(Contact::Button(0x113)), Some(0x113), "a mouse's");
        assert_eq!(button(Contact::Button(0x100)), None, "a pad's");
    }

    #[test]
    fn the_pressure_range_is_spread_and_cut() {
        assert_eq!(pressure_in(0.3, [0.0, 1.0]), 0.3);
        assert_eq!(pressure_in(0.05, [0.1, 0.5]), 0.0);
        assert!((pressure_in(0.3, [0.1, 0.5]) - 0.5).abs() < 1e-9);
        assert_eq!(pressure_in(0.9, [0.1, 0.5]), 1.0);
    }
}
