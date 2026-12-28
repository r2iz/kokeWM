// SPDX-License-Identifier: GPL-3.0-or-later
//! The input held while the policy decides a binding (m2-plan 3.2): raw events, before
//! Smithay's keyboard sees them, so that xkb's state moves only when they are let go and
//! the modifiers they are delivered with are right.

use std::collections::VecDeque;

use koke_geom::Point;
use smithay::input::keyboard::Keycode;

use super::{DeviceId, InputEvent, KeySource};

/// How many events are held at most.
pub(crate) const HOLD_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Backend,
    VirtualPointer,
}

/// Holds input events in order, [`HOLD_CAPACITY`] at most. A pointer motion that follows a
/// held motion of the same kind (a device's, a relative one that does not move the pointer,
/// an absolute one on the same output) joins it instead of taking a place, and so does a
/// tablet's tool or the fingers on a touch screen that only move on (`ToolEvent::absorb`,
/// `TouchFrame::absorb`), unless one of the held events has a finger come down.
///
/// Each is held with the caller's note `N` of it; nothing that is noted ever joins another.
#[derive(Debug, Default)]
pub(crate) struct HoldQueue<N> {
    events: VecDeque<Held<N>>,
}

#[derive(Debug)]
struct Held<N> {
    event: InputEvent,
    origin: Origin,
    note: N,
}

#[cfg(test)]
impl HoldQueue<()> {
    fn push(&mut self, ev: InputEvent) -> Result<(), InputEvent> {
        self.push_from(ev, Origin::Backend, ())
    }

    /// Lets the held events go, in order.
    fn drain(&mut self) -> impl Iterator<Item = (InputEvent, Origin)> + '_ {
        self.events.drain(..).map(|held| (held.event, held.origin))
    }
}

impl<N> HoldQueue<N> {
    /// Holds `ev`, with a `note` of it if it takes a place. A full queue gives it back: the
    /// caller then lets the held events go ([`Self::pop`]) and handles `ev` after them.
    pub(crate) fn push_from(
        &mut self,
        ev: InputEvent,
        origin: Origin,
        note: N,
    ) -> Result<(), InputEvent> {
        match self.join(ev, origin) {
            Some(ev) => self.push_apart(ev, origin, note),
            None => Ok(()),
        }
    }

    /// Holds `ev` as [`Self::push_from`] does, but joins it to nothing: whoever gets it needs
    /// the whole way.
    pub(crate) fn push_apart(
        &mut self,
        event: InputEvent,
        origin: Origin,
        note: N,
    ) -> Result<(), InputEvent> {
        if self.events.len() == HOLD_CAPACITY {
            return Err(event);
        }
        self.events.push_back(Held {
            event,
            origin,
            note,
        });
        Ok(())
    }

    /// Joins `ev` to the last held event, if both are one motion: else gives it back.
    fn join(&mut self, ev: InputEvent, origin: Origin) -> Option<InputEvent> {
        // How far a finger went decides what it does, and one that came down did not begin yet.
        let lands =
            |held: &Held<N>| matches!(&held.event, InputEvent::Touch(frame) if frame.presses());
        let may_begin = matches!(ev, InputEvent::Touch(_)) && self.events.iter().any(lands);
        let last = self
            .events
            .back_mut()
            .filter(|held| held.origin == origin && !may_begin)
            .map(|held| &mut held.event);
        match (last, ev) {
            (
                Some(InputEvent::PointerMotion {
                    delta,
                    unaccel,
                    time_us,
                }),
                InputEvent::PointerMotion {
                    delta: more,
                    unaccel: more_unaccel,
                    time_us: later,
                },
            )
            | (
                Some(InputEvent::PointerRelative {
                    delta,
                    unaccel,
                    time_us,
                }),
                InputEvent::PointerRelative {
                    delta: more,
                    unaccel: more_unaccel,
                    time_us: later,
                },
            ) => {
                *delta = Point::new(delta.x() + more.x(), delta.y() + more.y());
                *unaccel = Point::new(
                    unaccel.x() + more_unaccel.x(),
                    unaccel.y() + more_unaccel.y(),
                );
                *time_us = later;
                None
            }
            (
                Some(last @ InputEvent::PointerMotionAbsolute { .. }),
                ev @ InputEvent::PointerMotionAbsolute { .. },
            ) if same_output(last, &ev) => {
                *last = ev;
                None
            }
            (Some(InputEvent::Tablet(last)), InputEvent::Tablet(next)) => {
                (!last.absorb(&next)).then_some(InputEvent::Tablet(next))
            }
            (Some(InputEvent::Touch(last)), InputEvent::Touch(next)) => {
                (!last.absorb(&next)).then_some(InputEvent::Touch(next))
            }
            (_, ev) => Some(ev),
        }
    }

    /// Lets the first held event go.
    pub(crate) fn pop(&mut self) -> Option<(InputEvent, Origin)> {
        let held = self.events.pop_front()?;
        Some((held.event, held.origin))
    }

    /// The held events with their notes, in order.
    pub(crate) fn each_mut(&mut self) -> impl Iterator<Item = (&mut InputEvent, &mut N)> {
        (self.events.iter_mut()).map(|held| (&mut held.event, &mut held.note))
    }

    pub(crate) fn pointer_motion_pending(&self) -> bool {
        self.events.iter().any(|held| {
            matches!(
                held.event,
                InputEvent::PointerMotion { .. }
                    | InputEvent::PointerMotionAbsolute { .. }
                    | InputEvent::Tablet(_)
                    | InputEvent::Touch(_)
            )
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Whether an event of a tool on tablet `device`, or of the fingers on that touch screen, is
    /// held.
    pub(crate) fn has_touches_of(&self, device: DeviceId) -> bool {
        self.events.iter().any(|held| match &held.event {
            InputEvent::Tablet(event) => event.tablet == device,
            InputEvent::Touch(frame) => frame.screen == device,
            _ => false,
        })
    }

    /// Drops the held events that `goes` holds for. The others keep their order.
    pub(crate) fn discard(&mut self, goes: impl Fn(&InputEvent) -> bool) {
        self.events.retain(|held| !goes(&held.event));
    }

    /// The keys of the seat's keyboard down once the held input goes on: `down` (those down
    /// now) with the held presses and releases, in order.
    pub(crate) fn keys_down(&self, down: impl IntoIterator<Item = Keycode>) -> Vec<Keycode> {
        let mut down = Vec::from_iter(down);
        for held in &self.events {
            match &held.event {
                InputEvent::Key {
                    code,
                    pressed,
                    source: KeySource::Physical,
                    ..
                } => {
                    down.retain(|key| key != code);
                    if *pressed {
                        down.push(*code);
                    }
                }
                InputEvent::KeyboardReset { held } => down.clone_from(held),
                _ => {}
            }
        }
        down
    }
}

/// Whether two absolute motions are on the same output.
fn same_output(a: &InputEvent, b: &InputEvent) -> bool {
    matches!(
        (a, b),
        (
            InputEvent::PointerMotionAbsolute { output: x, .. },
            InputEvent::PointerMotionAbsolute { output: y, .. },
        ) if x == y
    )
}

#[cfg(test)]
mod tests {
    use koke_geom::Point;
    use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};
    use smithay::input::keyboard::Keycode;

    use super::{HOLD_CAPACITY, HoldQueue, Origin};
    use crate::input::tablet::{ToolAction, ToolAxes, ToolEvent};
    use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
    use crate::input::{DeviceId, InputEvent, KeySource, OutputId};

    fn key(n: u32, pressed: bool) -> InputEvent {
        InputEvent::Key {
            code: Keycode::new(n),
            pressed,
            time_us: u64::from(n),
            source: KeySource::Physical,
        }
    }

    fn motion(dx: f64, dy: f64, time_us: u64) -> InputEvent {
        InputEvent::PointerMotion {
            delta: Point::new(dx, dy),
            unaccel: Point::new(dx / 2.0, dy / 2.0),
            time_us,
        }
    }

    fn absolute(output: u32, x: f64, time_us: u64) -> InputEvent {
        InputEvent::PointerMotionAbsolute {
            output: OutputId(output),
            at: Point::new(x, 0.0),
            time_us,
        }
    }

    fn tool(action: ToolAction, time_us: u64) -> InputEvent {
        InputEvent::Tablet(Box::new(ToolEvent {
            tablet: DeviceId(1),
            tool: TabletToolDescriptor {
                tool_type: TabletToolType::Pen,
                hardware_serial: 1,
                hardware_id_wacom: 0,
                capabilities: TabletToolCapabilities::PRESSURE,
            },
            action,
            at: [0.5, 0.5],
            delta: [0.0, 0.0],
            axes: ToolAxes::default(),
            wheel: (0.0, 0),
            time_us,
        }))
    }

    #[test]
    fn a_tool_that_moves_on_takes_one_place_and_what_it_touches_its_own() {
        let mut queue = HoldQueue::default();
        queue.push(tool(ToolAction::Tip(true), 0)).expect("room");
        for time_us in 1..=(HOLD_CAPACITY as u64 + 1) {
            queue.push(tool(ToolAction::Axis, time_us)).expect("room");
        }
        assert!(queue.pointer_motion_pending());
        queue
            .push(tool(ToolAction::Tip(false), 9999))
            .expect("room");
        let held: Vec<InputEvent> = queue.drain().map(|(event, _)| event).collect();
        assert_eq!(
            held,
            [
                tool(ToolAction::Tip(true), 0),
                tool(ToolAction::Axis, HOLD_CAPACITY as u64 + 1),
                tool(ToolAction::Tip(false), 9999)
            ]
        );
    }

    #[test]
    fn what_touches_a_device_is_told_and_dropped_out_of_the_others() {
        let mut queue = HoldQueue::default();
        for event in [
            key(30, true),
            tool(ToolAction::Tip(true), 1),
            fingers(2, &[(0, FingerAction::Up)], 2),
            key(30, false),
        ] {
            queue.push(event).expect("room");
        }
        let of = |queue: &HoldQueue<()>| [1, 2, 3].map(|id| queue.has_touches_of(DeviceId(id)));
        assert_eq!(of(&queue), [true, true, false]);
        queue.discard(|event| matches!(event, InputEvent::Tablet(_)));
        assert_eq!(of(&queue), [false, true, false]);
        queue.discard(|event| matches!(event, InputEvent::Touch(_)));
        let held: Vec<InputEvent> = queue.drain().map(|(event, _)| event).collect();
        assert_eq!(held, [key(30, true), key(30, false)]);
    }

    fn fingers(screen: u64, changes: &[(i32, FingerAction)], time_us: u64) -> InputEvent {
        let change = |&(slot, action)| FingerChange { slot, action };
        InputEvent::Touch(TouchFrame {
            screen: DeviceId(screen),
            changes: changes.iter().map(change).collect(),
            time_us,
        })
    }

    #[test]
    fn fingers_that_move_on_take_one_place() {
        let at = |x: f64| [x, 0.5];
        let mut queue = HoldQueue::default();
        for (slot, x, time_us) in [(0, 0.3, 1), (1, 0.4, 2), (0, 0.5, 3)] {
            let moves = fingers(1, &[(slot, FingerAction::Motion(at(x)))], time_us);
            queue.push(moves).expect("room");
        }
        let elsewhere = fingers(2, &[(0, FingerAction::Motion(at(0.9)))], 4);
        queue.push(elsewhere.clone()).expect("room");
        let up = fingers(
            1,
            &[(0, FingerAction::Up), (1, FingerAction::Motion(at(0.6)))],
            5,
        );
        queue.push(up.clone()).expect("room");
        assert!(queue.pointer_motion_pending());

        let held: Vec<InputEvent> = queue.drain().map(|(event, _)| event).collect();

        let moved = fingers(
            1,
            &[
                (0, FingerAction::Motion(at(0.5))),
                (1, FingerAction::Motion(at(0.4))),
            ],
            3,
        );
        assert_eq!(held, [moved, elsewhere, up]);
    }

    /// Whether they drag, scroll or tap shows only from their whole way.
    #[test]
    fn fingers_that_come_down_are_told_of_wherever_they_go() {
        let at = |x: f64| [x, 0.5];
        let there = |x: f64, time_us| fingers(1, &[(0, FingerAction::Motion(at(x)))], time_us);
        let told =
            |queue: &mut HoldQueue<()>| Vec::from_iter(queue.drain().map(|(event, _)| event));
        let mut queue = HoldQueue::default();
        let down = fingers(1, &[(0, FingerAction::Down(at(0.1)))], 0);
        let all = [down, there(0.3, 1), there(0.1, 2)];
        for event in &all {
            queue.push(event.clone()).expect("room");
        }
        assert_eq!(told(&mut queue), all);

        // One that came down before the wait, as whoever has it says.
        for event in &all[1..] {
            queue
                .push_apart(event.clone(), Origin::Backend, ())
                .expect("room");
        }
        assert_eq!(told(&mut queue), all[1..]);
    }

    #[test]
    fn keys_and_buttons_are_let_go_in_order() {
        let mut queue = HoldQueue::default();
        let button = InputEvent::PointerButton {
            button: 0x110,
            pressed: true,
            time_us: 5,
        };
        for ev in [key(50, true), button.clone(), key(38, true), key(50, false)] {
            queue.push(ev).expect("room");
        }

        let held: Vec<InputEvent> = queue.drain().map(|(event, _)| event).collect();

        assert_eq!(held, [key(50, true), button, key(38, true), key(50, false)]);
        assert!(queue.is_empty());
    }

    #[test]
    fn pop_lets_the_first_held_event_go() {
        let mut queue = HoldQueue::default();
        queue.push(key(50, true)).expect("room");
        queue.push(key(38, true)).expect("room");

        assert_eq!(queue.pop(), Some((key(50, true), super::Origin::Backend)));
        assert_eq!(queue.pop(), Some((key(38, true), super::Origin::Backend)));
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn a_virtual_motion_cannot_merge_with_a_physical_one() {
        let mut queue = HoldQueue::default();
        let first = motion(20., 2., 1);
        let second = motion(1., 1., 2);
        queue
            .push_from(first.clone(), super::Origin::VirtualPointer, ())
            .unwrap();
        queue.push(second.clone()).unwrap();
        assert_eq!(queue.pop(), Some((first, super::Origin::VirtualPointer)));
        assert_eq!(queue.pop(), Some((second, super::Origin::Backend)));
    }

    #[test]
    fn motions_in_a_row_join() {
        let mut queue = HoldQueue::default();
        for ev in [
            motion(1.0, 2.0, 1),
            motion(3.0, -1.0, 2),
            key(38, true),
            motion(1.0, 1.0, 3),
            absolute(0, 10.0, 4),
            absolute(0, 20.0, 5),
            absolute(1, 30.0, 6),
        ] {
            queue.push(ev).expect("room");
        }

        let held: Vec<InputEvent> = queue.drain().map(|(event, _)| event).collect();

        assert_eq!(
            held,
            [
                InputEvent::PointerMotion {
                    delta: Point::new(4.0, 1.0),
                    unaccel: Point::new(2.0, 0.5),
                    time_us: 2,
                },
                key(38, true),
                motion(1.0, 1.0, 3),
                absolute(0, 20.0, 5),
                absolute(1, 30.0, 6),
            ]
        );
    }

    fn relative(dx: f64, dy: f64, time_us: u64) -> InputEvent {
        InputEvent::PointerRelative {
            delta: Point::new(dx, dy),
            unaccel: Point::new(dx * 2.0, dy * 2.0),
            time_us,
        }
    }

    /// D5: the nested host's relative motions join as the device's motions do, but not
    /// with them (each kind moves the pointer its own way).
    #[test]
    fn relative_motions_in_a_row_join() {
        let mut queue = HoldQueue::default();
        for ev in [
            relative(1.0, 2.0, 1),
            relative(3.0, -1.0, 2),
            motion(1.0, 1.0, 3),
            relative(1.0, 1.0, 4),
            key(38, true),
            relative(2.0, 0.0, 5),
        ] {
            queue.push(ev).expect("room");
        }

        let held: Vec<InputEvent> = queue.drain().map(|(event, _)| event).collect();

        assert_eq!(
            held,
            [
                InputEvent::PointerRelative {
                    delta: Point::new(4.0, 1.0),
                    unaccel: Point::new(8.0, 2.0),
                    time_us: 2,
                },
                motion(1.0, 1.0, 3),
                relative(1.0, 1.0, 4),
                key(38, true),
                relative(2.0, 0.0, 5),
            ]
        );
    }

    /// The keys down once the held input goes on: those down now, with the held presses
    /// and releases of the seat's keyboard in order (a virtual keyboard's keys are not its).
    #[test]
    fn the_keys_down_after_the_held_input() {
        let mut queue = HoldQueue::default();
        for ev in [
            key(37, true),
            key(50, false),
            InputEvent::Key {
                code: Keycode::new(64),
                pressed: true,
                time_us: 1,
                source: KeySource::Auxiliary(1),
            },
            key(64, true),
            key(64, false),
            key(133, true),
        ] {
            queue.push(ev).expect("room");
        }

        let mut down = queue.keys_down([Keycode::new(50), Keycode::new(105)]);
        down.sort_by_key(|code| code.raw());

        assert_eq!(
            down,
            [37, 105, 133].map(Keycode::new),
            "50 went up, 64 went down and up"
        );
        assert_eq!(
            HoldQueue::<()>::default().keys_down([Keycode::new(50)]),
            [Keycode::new(50)]
        );

        let mut reset = HoldQueue::default();
        reset.push(key(37, true)).expect("room");
        reset
            .push(InputEvent::KeyboardReset {
                held: vec![Keycode::new(64)],
            })
            .expect("room");
        assert_eq!(
            reset.keys_down([Keycode::new(50)]),
            [Keycode::new(64)],
            "a reset leaves its keys"
        );
    }

    #[test]
    fn a_full_queue_gives_the_event_back_but_motions_still_join() {
        let mut queue = HoldQueue::default();
        for n in 0..HOLD_CAPACITY as u32 - 1 {
            queue.push(key(n, true)).expect("room");
        }
        queue.push(motion(1.0, 0.0, 1)).expect("the last place");
        queue
            .push(motion(1.0, 0.0, 2))
            .expect("joins the last motion");

        assert_eq!(queue.push(key(99, true)), Err(key(99, true)));
        assert_eq!(queue.drain().count(), HOLD_CAPACITY);
    }
}
