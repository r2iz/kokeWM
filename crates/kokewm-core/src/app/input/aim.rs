// SPDX-License-Identifier: GPL-3.0-or-later
//! What a finger or a pen was put down on, as it comes to its turn (ADR-050 decision 5, ADR-043
//! decision 3): it may wait for the policy's answer, or for what its screen told with it.
//!
//! It is for what the user saw there. If the answer, or the input before it, puts something else
//! there, or its device on another output, it is taken back: nobody has it, until it comes down
//! again. What a finger itself does in its turn (a window it raises) takes back none that is down
//! beside it on the same screen, as long as that lies where it did: the fingers of a gesture are one
//! hand's. One that comes down in the frame the other goes up in takes over from it, whichever the
//! screen tells first, and is for what it was put down on alone.
//!
//! The pointer needs none of this: it is where it is, and a mouse presses what is there by then.

use koke_geom::{GlobalLogical, Point};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::mapping::Laid;
use super::tablet::ToolId;
use super::{State, tablet, touch};
use crate::app::focus::Hit;
use crate::decor::Part;
use crate::input::tablet::{Contact, ToolAction, ToolEvent};
use crate::input::touch::{FingerAction, TouchFrame, goes_up};
use crate::input::{DeviceId, InputEvent, OutputId};
use crate::wm::WindowId;

/// How a device lay on the desktop, and what was under it if it shows that.
#[derive(Debug, PartialEq)]
pub(super) struct Aim {
    laid: Laid,
    output: Option<OutputId>,
    on: Option<On>,
}

#[derive(Debug, PartialEq)]
enum On {
    Surface(WlSurface),
    Decoration(WindowId, Part),
    Cover,
}

impl Aim {
    /// Whether the device lies as it does for `other`, at a place on the same output.
    fn is_there_as(&self, other: &Self) -> bool {
        self.laid == other.laid && self.output == other.output
    }

    /// At what is at `at`, of a device that lies as `laid` says.
    pub(super) fn at(state: &State, laid: Laid, at: Point<f64, GlobalLogical>) -> Self {
        let on = state.hit_on(laid.desk, at).map(|hit| match hit {
            Hit::Surface { surface, .. } => On::Surface(surface),
            Hit::Decoration(window, part) => On::Decoration(window, part),
            Hit::Cover => On::Cover,
        });
        Self {
            output: state.output_at(laid.desk, at),
            laid,
            on,
        }
    }

    /// Of a device that does not show what is under it, and lies as `laid` says.
    pub(super) fn unseen(laid: Laid) -> Self {
        Self {
            laid,
            output: None,
            on: None,
        }
    }
}

/// What each press of a held event is for, by its place among the event's changes; none if that
/// does not matter to it.
#[derive(Debug, Default)]
pub(super) struct Aims(Vec<(usize, Option<Aim>)>);

impl Aims {
    /// Of the presses of `event`, as things are now.
    pub(super) fn of(state: &State, event: &InputEvent) -> Self {
        Self(match event {
            InputEvent::Touch(frame) => {
                let changes = frame.changes.iter().enumerate();
                let downs = changes.filter_map(|(nth, change)| match change.action {
                    FingerAction::Down(at) => Some((nth, touch::aim(state, frame.screen, at))),
                    _ => None,
                });
                downs.collect()
            }
            InputEvent::Tablet(event) if event.presses() => vec![(0, tablet::aim(state, event))],
            _ => Vec::new(),
        })
    }

    /// Whether the press at `nth` is for what it is for `now`. One `of_a_hand` that changed that is,
    /// from now on, if its device lies as it did.
    pub(super) fn holds(&mut self, nth: usize, now: Option<Aim>, of_a_hand: bool) -> bool {
        let Some((_, was)) = self.0.iter_mut().find(|(at, _)| *at == nth) else {
            return true;
        };
        let is_there =
            || (was.as_ref().zip(now.as_ref())).is_some_and(|(was, now)| was.is_there_as(now));
        let holds = *was == now || of_a_hand && is_there();
        if holds {
            *was = now;
        }
        holds
    }
}

/// What is down as a held event comes to its turn.
#[derive(Clone, Debug, PartialEq)]
enum Pressed {
    Finger(DeviceId, i32),
    /// What a tool touches or holds down.
    Tool(ToolId, Contact),
}

/// Takes the held presses back that are for something else by now. After an event of the fingers on
/// the screen `touched`, one that came down there beside others is for what is there now: they are
/// one hand's, and what the first of them did changed it.
pub(super) fn look(state: &mut State, touched: Option<DeviceId>) {
    if state.input.held.is_empty() {
        return;
    }
    let mut held = std::mem::take(&mut state.input.held);
    let fingers = state.input.touches.down();
    let tools = state.input.tablets.down();
    let mut down: Vec<_> = (fingers.map(|(screen, slot)| Pressed::Finger(screen, slot)))
        .chain(tools.map(|(tool, contact)| Pressed::Tool(tool.clone(), contact)))
        .collect();
    for (event, aims) in held.each_mut() {
        match event {
            InputEvent::Touch(frame) => {
                let by_hand = touched == Some(frame.screen);
                look_at_fingers(state, frame, aims, &mut down, by_hand);
            }
            InputEvent::Tablet(event) => look_at_tool(state, event, aims, &mut down),
            _ => {}
        }
    }
    state.input.held = held;
}

fn look_at_fingers(
    state: &State,
    frame: &mut TouchFrame,
    aims: &mut Aims,
    down: &mut Vec<Pressed>,
    by_hand: bool,
) {
    let told = frame.changes.clone();
    for (nth, change) in frame.changes.iter_mut().enumerate() {
        let finger = Pressed::Finger(frame.screen, change.slot);
        let at = match change.action {
            FingerAction::Motion(_) => continue,
            FingerAction::Down(at) => Some(at),
            FingerAction::Up | FingerAction::Cancel => None,
        };
        down.retain(|pressed| *pressed != finger);
        let Some(at) = at else {
            continue;
        };
        let is_beside = |pressed: &Pressed| {
            matches!(pressed, Pressed::Finger(on, slot)
                if *on == frame.screen && !goes_up(&told[nth..], *slot))
        };
        let of_a_hand = by_hand && down.iter().any(is_beside);
        if aims.holds(nth, touch::aim(state, frame.screen, at), of_a_hand) {
            down.push(finger);
        } else {
            tell_taken_back();
            change.action = FingerAction::Cancel;
        }
    }
}

fn look_at_tool(state: &State, event: &mut ToolEvent, aims: &mut Aims, down: &mut Vec<Pressed>) {
    let tool = tablet::identity(&event.tool, event.tablet);
    let is_its = |pressed: &Pressed| matches!(pressed, Pressed::Tool(of, _) if *of == tool);
    let Some((contact, presses)) = event.action.contact() else {
        if event.action == ToolAction::ProximityOut {
            down.retain(|pressed| !is_its(pressed));
        }
        return;
    };
    // What it touches already has the rest of its stroke.
    let has_it = down.iter().any(is_its);
    let press = Pressed::Tool(tool, contact);
    if !presses {
        down.retain(|pressed| *pressed != press);
    } else if has_it || aims.holds(0, tablet::aim(state, event), false) {
        down.push(press);
    } else {
        tell_taken_back();
        event.action = ToolAction::Axis;
    }
}

pub(super) fn tell_taken_back() {
    tracing::debug!("a press is taken back: something else is there by its turn");
}
