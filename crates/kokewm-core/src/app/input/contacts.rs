// SPDX-License-Identifier: GPL-3.0-or-later
//! Which drawing tablets and touch screens something touches, from the moment their events
//! arrive.
//!
//! A touch has one set of settings from its beginning to its end (ADR-049, ADR-050): the app's
//! own and libinput's. Its events may wait for the policy's answer meanwhile, made by the old
//! settings, so that what was delivered does not tell. A device's settings wait while
//! something touches it, or an event of it waits ([`State::is_touched`]).
//!
//! What touches is forgotten where nobody may tell when it ends: with its device, at a reset
//! (the session's pause), and around a sleep.

use std::collections::{BTreeMap, HashSet};

use super::{State, tablet};
use crate::input::tablet::{Contact, ToolAction, ToolEvent};
use crate::input::touch::{FingerAction, TouchFrame};
use crate::input::{DeviceId, InputEvent};

/// What touches each device.
#[derive(Default)]
pub(super) struct Contacts {
    down: BTreeMap<DeviceId, HashSet<Touching>>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Touching {
    Tool(tablet::ToolId, Contact),
    /// By the screen's number for it.
    Finger(i32),
}

impl Contacts {
    /// Takes in `event`, as it arrives.
    pub(super) fn follow(&mut self, event: &InputEvent) {
        match event {
            InputEvent::Tablet(event) => self.tool(event),
            InputEvent::Touch(frame) => self.fingers(frame),
            InputEvent::DeviceRemoved(id) => {
                self.down.remove(id);
            }
            InputEvent::PointerReset | InputEvent::PointerLeft => self.forget(),
            _ => {}
        }
        self.down.retain(|_, touching| !touching.is_empty());
    }

    fn tool(&mut self, event: &ToolEvent) {
        let tool = tablet::identity(&event.tool, event.tablet);
        let gone = event.action == ToolAction::ProximityOut;
        for (tablet, touching) in &mut self.down {
            // A tool is near one tablet at a time.
            if gone == (*tablet == event.tablet) {
                touching.retain(|t| !matches!(t, Touching::Tool(of, _) if *of == tool));
            }
        }
        if let Some((contact, down)) = event.action.contact() {
            self.touch(event.tablet, Touching::Tool(tool, contact), down);
        }
    }

    fn fingers(&mut self, frame: &TouchFrame) {
        for change in &frame.changes {
            let down = match change.action {
                FingerAction::Down(_) => true,
                FingerAction::Motion(_) => continue,
                FingerAction::Up | FingerAction::Cancel => false,
            };
            self.touch(frame.screen, Touching::Finger(change.slot), down);
        }
    }

    fn touch(&mut self, device: DeviceId, what: Touching, down: bool) {
        let touching = self.down.entry(device).or_default();
        if down {
            touching.insert(what);
        } else {
            touching.remove(&what);
        }
    }

    fn are_on(&self, device: DeviceId) -> bool {
        self.down.contains_key(&device)
    }

    /// Nobody may tell when what touches the devices goes.
    pub(super) fn forget(&mut self) {
        self.down.clear();
    }
}

impl State {
    /// Whether something touches device `id`, or did in input that waits for the policy's
    /// answer: its settings stay as they are.
    pub(crate) fn is_touched(&self, id: DeviceId) -> bool {
        self.input.contacts.are_on(id) || self.input.held.has_touches_of(id)
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};

    use super::Contacts;
    use crate::input::tablet::{ToolAction, ToolAxes, ToolEvent};
    use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
    use crate::input::{DeviceId, InputEvent};

    const ONE: DeviceId = DeviceId(1);
    const TWO: DeviceId = DeviceId(2);

    fn tool(tablet: DeviceId, serial: u64, action: ToolAction) -> InputEvent {
        InputEvent::Tablet(Box::new(ToolEvent {
            tablet,
            tool: TabletToolDescriptor {
                tool_type: TabletToolType::Pen,
                hardware_serial: serial,
                hardware_id_wacom: 0,
                capabilities: TabletToolCapabilities::PRESSURE,
            },
            action,
            at: [0.5, 0.5],
            delta: [0.0, 0.0],
            axes: ToolAxes::default(),
            wheel: (0.0, 0),
            time_us: 0,
        }))
    }

    fn fingers(screen: DeviceId, changes: &[(i32, FingerAction)]) -> InputEvent {
        let change = |&(slot, action)| FingerChange { slot, action };
        InputEvent::Touch(TouchFrame {
            screen,
            changes: changes.iter().map(change).collect(),
            time_us: 0,
        })
    }

    /// The devices of the two that something touches after `events`.
    fn touched(events: &[InputEvent]) -> [bool; 2] {
        let mut contacts = Contacts::default();
        for event in events {
            contacts.follow(event);
        }
        [ONE, TWO].map(|id| contacts.are_on(id))
    }

    #[test]
    fn a_tablet_is_touched_until_the_tip_and_every_button_are_up_or_the_tool_goes() {
        let (tip, button) = (ToolAction::Tip, |down| ToolAction::Button(0x14b, down));
        let mut events = vec![tool(ONE, 7, ToolAction::ProximityIn)];
        assert_eq!(touched(&events), [false; 2], "near is no touch");
        events.extend([tool(ONE, 7, tip(true)), tool(ONE, 7, button(true))]);
        events.push(tool(ONE, 7, tip(false)));
        assert_eq!(touched(&events), [true, false], "a button is down");
        let with = |last: InputEvent| {
            let mut events = events.clone();
            events.push(last);
            touched(&events)
        };
        assert_eq!(with(tool(ONE, 7, button(false))), [false; 2]);
        assert_eq!(with(tool(ONE, 7, ToolAction::ProximityOut)), [false; 2]);
        assert_eq!(with(tool(ONE, 8, ToolAction::ProximityOut)), [true, false]);
        assert_eq!(with(tool(TWO, 7, ToolAction::ProximityIn)), [false; 2]);
        assert_eq!(with(tool(TWO, 7, tip(true))), [false, true]);
        assert_eq!(with(InputEvent::DeviceRemoved(TWO)), [true, false]);
        assert_eq!(with(InputEvent::DeviceRemoved(ONE)), [false; 2]);
        assert_eq!(with(InputEvent::PointerReset), [false; 2]);
    }

    #[test]
    fn a_screen_is_touched_until_every_finger_is_up_or_taken_back() {
        let at = [0.5, 0.5];
        let down = |slot| (slot, FingerAction::Down(at));
        let both = fingers(ONE, &[down(0), down(1)]);
        assert_eq!(touched(std::slice::from_ref(&both)), [true, false]);
        let ends = [(0, FingerAction::Up), (1, FingerAction::Cancel)];
        for end in ends {
            let events = [both.clone(), fingers(ONE, &[end])];
            assert_eq!(touched(&events), [true, false], "{end:?}");
        }
        let gone = [both.clone(), fingers(ONE, &ends)];
        assert_eq!(touched(&gone), [false; 2]);
        let moves = fingers(TWO, &[(0, FingerAction::Motion(at))]);
        assert_eq!(touched(&[moves]), [false; 2], "it never came down");
        let again = [both, fingers(ONE, &[(0, FingerAction::Up), down(0)])];
        assert_eq!(touched(&again), [true, false], "in one frame");
    }
}
