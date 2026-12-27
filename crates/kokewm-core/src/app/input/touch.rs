// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers on the touch screens (ADR-050).
//!
//! - The seat has fingers while a touch screen that is used is plugged in.
//! - A finger is its client's from when it comes down on one of the client's surfaces until
//!   it goes up, wherever it goes and whatever moves, if the client takes the fingers
//!   (wl_touch). A surface that goes leaves its finger to nobody.
//! - A finger's place is that on the screen's own output, or what `[input.touch]` says, as the
//!   screen lay when the finger came down.
//! - What ends a touch early ([`cancel`], [`reset`]) takes the fingers back from every client
//!   at once. A finger that is still there does nothing more: only one that comes down is
//!   anybody's.

mod client;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point};
use koke_time::Clock;
use smithay::reexports::wayland_server::Resource;

use self::client::{Held, Unframed};
use super::mapping::{OwnScreen, Span, Why, screen_of};
use super::report::PlaceReport;
use super::{State, micros};
use crate::app::client::{UserAction, note_user_action};
use crate::config::touch::TouchConfig;
use crate::input::constraint::onto_desktop;
use crate::input::tablet::mapping::{Fit, Space};
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
use crate::input::{DeviceId, DeviceInfo};

/// The touch screens plugged in, and the fingers on them.
#[derive(Default)]
pub(super) struct Touches {
    screens: BTreeMap<DeviceId, Screen>,
    /// In the order they came down.
    fingers: Vec<Finger>,
    unframed: Unframed,
}

struct Screen {
    info: DeviceInfo,
    /// What the configuration says of it.
    settings: TouchConfig,
    /// Its monitor among those connected.
    own: OwnScreen,
}

/// A finger as its screen has it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Name {
    screen: DeviceId,
    slot: i32,
}

/// A finger that is down.
struct Finger {
    name: Name,
    /// Its number for the clients: no other finger's.
    id: u32,
    /// Where its screen lay on the desktop as it came down.
    laid: Space,
    /// What a client holds of it.
    held: Option<Held>,
}

impl Touches {
    /// Whether a finger is down.
    pub(super) fn touches(&self) -> bool {
        !self.fingers.is_empty()
    }

    fn finger_mut(&mut self, name: Name) -> Option<&mut Finger> {
        self.fingers.iter_mut().find(|finger| finger.name == name)
    }

    fn free_id(&self) -> u32 {
        let taken =
            |id: u32| self.unframed.lifted(id) || self.fingers.iter().any(|finger| finger.id == id);
        (0..).find(|&id| !taken(id)).unwrap_or(u32::MAX)
    }
}

/// Device `info` was plugged in, if it is a touch screen.
pub(super) fn plugged(state: &mut State, info: &DeviceInfo) {
    if !info.touch {
        return;
    }
    let screen = Screen {
        info: info.clone(),
        settings: state.config().input.touch_settings(info),
        own: screen_of(state, info),
    };
    state.input.touches.screens.insert(info.id, screen);
    offer_or_withdraw(state);
}

/// The seat has fingers while a touch screen that is used is there.
fn offer_or_withdraw(state: &mut State) {
    let screens = &state.input.touches.screens;
    let used = screens.values().any(|screen| screen.settings.enabled);
    match (used, state.seat.seat.get_touch().is_some()) {
        (true, false) => client::offer(state),
        (false, true) => client::withdraw(state),
        _ => {}
    }
}

/// The configuration changed: each screen follows it from the next finger on, and the fingers
/// on one that is no longer used are taken back.
pub(super) fn configured(state: &mut State) {
    let mut screens = std::mem::take(&mut state.input.touches.screens);
    for screen in screens.values_mut() {
        screen.settings = state.config().input.touch_settings(&screen.info);
    }
    let unused: Vec<DeviceId> = (screens.iter())
        .filter(|(_, screen)| !screen.settings.enabled)
        .map(|(id, _)| *id)
        .collect();
    state.input.touches.screens = screens;
    for id in unused {
        forget_fingers_on(state, id);
    }
    offer_or_withdraw(state);
}

/// Takes the fingers back if one is on `screen`, whose fingers nobody hears of any more.
fn forget_fingers_on(state: &mut State, screen: DeviceId) {
    let on = |finger: &Finger| finger.name.screen == screen;
    if state.input.touches.fingers.iter().any(on) {
        cancel(state);
        state.input.touches.fingers.retain(|finger| !on(finger));
    }
}

/// Device `id` went, with the fingers on it.
pub(super) fn unplugged(state: &mut State, id: DeviceId) {
    if !state.input.touches.screens.contains_key(&id) {
        return;
    }
    forget_fingers_on(state, id);
    state.input.touches.screens.remove(&id);
    offer_or_withdraw(state);
}

/// The connected monitors changed: a screen may have found its own, or lost it.
pub(super) fn monitors_changed(state: &mut State) {
    let mut screens = std::mem::take(&mut state.input.touches.screens);
    for screen in screens.values_mut() {
        screen.own = screen_of(state, &screen.info);
    }
    state.input.touches.screens = screens;
}

/// Whether the fingers on `screen` are used: if not, they are no input of the user's.
pub(super) fn uses(state: &State, screen: DeviceId) -> bool {
    let screen = state.input.touches.screens.get(&screen);
    screen.is_some_and(|screen| screen.settings.enabled)
}

/// Handles `frame`: see the module documentation.
pub(super) fn handle(state: &mut State, frame: &TouchFrame) {
    let (screen, time_us) = (frame.screen, frame.time_us);
    if !uses(state, screen) {
        return;
    }
    for &FingerChange { slot, action } in &frame.changes {
        let name = Name { screen, slot };
        match action {
            FingerAction::Down(at) => {
                // The screen lost that the one before it went up.
                lifted(state, name, time_us);
                down(state, name, at, time_us);
            }
            FingerAction::Motion(at) => moved(state, name, at, time_us),
            FingerAction::Up => lifted(state, name, time_us),
            FingerAction::Cancel => {
                if state.input.touches.finger_mut(name).is_some() {
                    cancel(state);
                    lifted(state, name, time_us);
                }
            }
        }
    }
    client::frame(state);
}

fn down(state: &mut State, name: Name, at: [f64; 2], time_us: u64) {
    let Some((laid, connector)) = laid(state, name.screen) else {
        return;
    };
    let Some(at) = place(state, &laid, at) else {
        return;
    };
    if connector.is_none() && is_dark(state, at) {
        return;
    }
    let id = state.input.touches.free_id();
    let held = land(state, id, at, time_us);
    let finger = Finger {
        name,
        id,
        laid,
        held,
    };
    state.input.touches.fingers.push(finger);
}

/// Whether the output at `at` shows nothing.
fn is_dark(state: &State, at: Point<f64, GlobalLogical>) -> bool {
    let mut dark = state.outputs.iter().filter(|(_, entry)| !entry.lit);
    dark.any(|(_, entry)| entry.frame.logical_rect().to_f64().contains_point(at))
}

/// Gives finger `id`, which comes down at `at`, to the client there if it takes fingers.
fn land(state: &mut State, id: u32, at: Point<f64, GlobalLogical>, time_us: u64) -> Option<Held> {
    let hit = state.hit(at)?;
    let (surface, origin) = hit.pointer_focus()?;
    if !client::takes_fingers(state, surface) {
        return None;
    }
    let turned = state.turned_motion_origin(Some(&hit), at);
    let place = (surface.clone(), turned.unwrap_or(origin));
    state.agent_before_user_enter(&place.0);
    let (held, serial) = client::down(state, id, place, at, time_us);
    note_user_action(&held.surface, UserAction::ButtonPress, serial);
    Some(held)
}

fn moved(state: &mut State, name: Name, at: [f64; 2], time_us: u64) {
    let Some(finger) = state.input.touches.finger_mut(name) else {
        return;
    };
    let (id, laid) = (finger.id, finger.laid);
    let Some(mut held) = finger.held.take() else {
        return;
    };
    if held.surface.is_alive()
        && let Some(at) = place(state, &laid, at)
    {
        let origin = state.touched_origin(&held.surface, at);
        client::moved(state, id, &mut held, at, origin, time_us);
    }
    if let Some(finger) = state.input.touches.finger_mut(name) {
        finger.held = Some(held);
    }
}

/// Finger `name` is no longer there.
fn lifted(state: &mut State, name: Name, time_us: u64) {
    let fingers = &mut state.input.touches.fingers;
    let Some(at) = fingers.iter().position(|finger| finger.name == name) else {
        return;
    };
    let finger = fingers.remove(at);
    // Of a surface that went as well: its client still counts the finger.
    if finger.held.is_some() {
        client::up(state, finger.id, time_us);
    }
}

/// Takes the fingers back from every client that has some: what they do until they go up is
/// nobody's.
pub(super) fn cancel(state: &mut State) {
    let time_us = micros(state.clock.now());
    let fingers = state.input.touches.fingers.iter_mut();
    let held: Vec<_> = fingers
        .filter_map(|finger| Some((finger.id, finger.held.take()?)))
        .collect();
    client::cancel(state, &held, time_us);
}

/// Takes the fingers back, and forgets them: nobody may tell when they go up.
pub(super) fn forget(state: &mut State) {
    if state.input.touches.touches() {
        cancel(state);
        state.input.touches.fingers.clear();
    }
}

/// Forgets the fingers: nobody will tell when they go up (the session pauses, the input goes
/// elsewhere).
pub(super) fn reset(state: &mut State) {
    cancel(state);
    state.input.touches.fingers.clear();
}

impl Screen {
    fn span<'a>(&self, state: &'a State) -> (Option<Span<'a>>, Why) {
        Span::of_touch_screen(state, &self.settings.output, &self.own)
    }
}

/// Where `screen` is on the desktop now, as its settings say, and the connector of the output
/// it is on if it is on one: none without an output.
fn laid(state: &State, screen: DeviceId) -> Option<(Space, Option<String>)> {
    let screen = state.input.touches.screens.get(&screen)?;
    let span = screen.span(state).0?;
    let laid = span.space(state, Fit::WHOLE, screen.info.size_mm, true)?;
    Some((laid, span.connector().map(ToOwned::to_owned)))
}

/// What `kokectl input-devices` tells of touch screen `id`: what it spans, and its settings.
pub(super) fn report(state: &State, id: DeviceId) -> Option<PlaceReport> {
    let screen = state.input.touches.screens.get(&id)?;
    let (span, why) = screen.span(state);
    Some(PlaceReport {
        output: span.and_then(|span| span.connector()).map(Into::into),
        why: why.word(),
        settings: screen.settings.written(),
    })
}

/// Where a finger at `at` of a screen that lies at `laid` is, on what the outputs show.
fn place(state: &State, laid: &Space, at: [f64; 2]) -> Option<Point<f64, GlobalLogical>> {
    onto_desktop(laid.place(at)?, &state.desktop())
}
