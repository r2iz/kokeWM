// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers on the touch screens (ADR-050).
//!
//! - The seat has fingers while a touch screen that is used is plugged in.
//! - A finger is its client's from when it comes down on one of the client's surfaces until
//!   it goes up, wherever it goes and whatever moves, if the client takes the fingers
//!   (wl_touch). A surface that goes leaves its finger to nobody.
//! - A finger's place is that on the screen's own output, or what `[input.touch]` says, as the
//!   screen lay when the finger came down.
//! - The first finger leads the pointer, and stands in for a mouse where nobody takes the
//!   fingers ([`hand`]).
//! - What ends a touch early ([`cancel`], [`leave_clients`], [`forget`]) takes the fingers back
//!   from every client at once. A finger that is still there does nothing more: only one that
//!   comes down is anybody's.
//! - A finger beside a pen on the same screen is the palm of its hand: nobody's.
//! - Three fingers and more may make a gesture of the desktop ([`together`]).

mod client;
mod hand;
#[cfg(all(test, feature = "testkit"))]
mod tests;
mod together;

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point};
use koke_time::Clock;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::Serial;

use self::client::{Held, PointerFocus, Unframed};
use self::hand::Hand;
pub(super) use self::hand::gives_lead;
use self::together::Together;
use super::aim::{Aim, Aims, tell_taken_back};
use super::control::{Stage, pressed_by_touch};
use super::mapping::{Laid, OwnScreen, Span, Why};
use super::report::PlaceReport;
use super::{State, micros, tablet};
use crate::app::activation::PressKind;
use crate::app::client::{UserAction, note_user_action};
use crate::config::gestures::ScreenGestures;
use crate::config::touch::TouchConfig;
use crate::input::constraint::onto_desktop;
use crate::input::tablet::mapping::Fit;
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
use crate::input::{DeviceId, DeviceInfo, InputEvent};

/// The touch screens plugged in, and the fingers on them.
#[derive(Default)]
pub(super) struct Touches {
    screens: BTreeMap<DeviceId, Screen>,
    /// In the order they came down.
    fingers: Vec<Finger>,
    unframed: Unframed,
    /// The finger that leads the pointer.
    hand: Option<Hand>,
    /// The pointer is where a finger left it, on nothing.
    rests: bool,
    together: Option<Together>,
    /// The latest finger's.
    landing: Landing,
}

struct Screen {
    info: DeviceInfo,
    /// What the configuration says of it, and of the gestures on every screen: both as it was when
    /// nothing touched it last.
    settings: TouchConfig,
    gestures: ScreenGestures,
    /// Its monitor among those connected.
    own: OwnScreen,
}

/// A finger as its screen has it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Name {
    screen: DeviceId,
    slot: i32,
}

/// One coming down of a finger, on whichever screen: no other has its number.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct Landing(u64);

/// A finger that is down.
struct Finger {
    name: Name,
    landing: Landing,
    /// Its number for the clients: no other finger's.
    id: u32,
    /// Where its screen lay on the desktop as it came down.
    laid: Laid,
    at: Point<f64, GlobalLogical>,
    /// What a client holds of it.
    held: Option<Held>,
    /// It was taken back.
    over: bool,
}

impl Touches {
    /// Whether a finger is down.
    pub(super) fn touches(&self) -> bool {
        !self.fingers.is_empty()
    }

    /// The fingers that are down: each by its screen and its slot there.
    pub(super) fn down(&self) -> impl Iterator<Item = (DeviceId, i32)> {
        (self.fingers.iter()).map(|finger| (finger.name.screen, finger.name.slot))
    }

    fn is_down(&self, name: Name) -> bool {
        self.fingers.iter().any(|finger| finger.name == name)
    }

    /// The gestures of the fingers on `screen`, while it is plugged in.
    fn gestures(&self, screen: DeviceId) -> Option<&ScreenGestures> {
        Some(&self.screens.get(&screen)?.gestures)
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
        gestures: state.config().input.touch_gestures.clone(),
        own: OwnScreen::of_touch_screen(state, info),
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

/// Sets each screen that nothing touches as the configuration says now: whether that was
/// every one.
pub(super) fn follow_config(state: &mut State) -> bool {
    let mut screens = std::mem::take(&mut state.input.touches.screens);
    let mut every = true;
    for (id, screen) in &mut screens {
        if state.is_touched(*id) {
            every = false;
        } else {
            let config = &state.config().input;
            screen.settings = config.touch_settings(&screen.info);
            screen.gestures.clone_from(&config.touch_gestures);
        }
    }
    state.input.touches.screens = screens;
    offer_or_withdraw(state);
    every
}

/// Puts the screens out of use that the configuration no longer has in use, touched or not:
/// the fingers on them are taken back, and those that wait for the policy's answer are none.
pub(super) fn put_out_of_use(state: &mut State) {
    let input = &state.config().input;
    let screens = &state.input.touches.screens;
    let unused: Vec<(DeviceId, TouchConfig)> = (screens.iter())
        .filter(|(_, screen)| screen.settings.enabled)
        .map(|(id, screen)| (*id, input.touch_settings(&screen.info)))
        .filter(|(_, settings)| !settings.enabled)
        .collect();
    for (id, settings) in unused {
        if let Some(screen) = state.input.touches.screens.get_mut(&id) {
            screen.settings = settings;
        }
        let waits = |event: &InputEvent| matches!(event, InputEvent::Touch(f) if f.screen == id);
        state.input.held.discard(waits);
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
        screen.own.look(state, &screen.info);
        screen.own.tell_doubt(&screen.info, &screen.settings.output);
    }
    state.input.touches.screens = screens;
}

/// Whether the fingers on `screen` are used: if not, they are no input of the user's.
pub(super) fn uses(state: &State, screen: DeviceId) -> bool {
    let screen = state.input.touches.screens.get(&screen);
    screen.is_some_and(|screen| screen.settings.enabled)
}

/// Leaves out of `frame`, which arrives, the fingers that come down where the screen's output
/// shows nothing: they wake it, but are nobody's, whatever it shows by the time the frame is
/// handled. One that was in the slot of such a finger is taken back.
pub(super) fn leave_out_unseen(state: &State, frame: &mut TouchFrame) {
    for change in &mut frame.changes {
        if let FingerAction::Down(at) = change.action
            && lands(state, frame.screen, at).is_none()
        {
            change.action = FingerAction::Cancel;
        }
    }
}

/// Handles `frame`, whose fingers came down for `aims`: see the module documentation.
pub(super) fn handle(state: &mut State, frame: &TouchFrame, mut aims: Aims, stage: Stage) {
    let (screen, time_us) = (frame.screen, frame.time_us);
    if !uses(state, screen) {
        return;
    }
    for (nth, &FingerChange { slot, action }) in frame.changes.iter().enumerate() {
        let name = Name { screen, slot };
        match action {
            FingerAction::Down(at) => {
                // The screen lost what became of the one before it.
                taken_back(state, name, stage, time_us);
                // What the frame told before it may have changed what is there.
                let of_a_hand = state.input.touches.down().any(|(on, _)| on == screen);
                if !aims.holds(nth, aim(state, screen, at), of_a_hand) {
                    tell_taken_back();
                    continue;
                }
                let leads = may_lead(state, screen, &frame.changes[nth..], stage, time_us);
                down(state, name, at, leads, stage, time_us);
            }
            FingerAction::Motion(at) => moved(state, name, at, time_us),
            FingerAction::Up => lifted(state, name, stage, time_us),
            FingerAction::Cancel => taken_back(state, name, stage, time_us),
        }
    }
    client::frame(state);
    follow_lead(state, stage, time_us);
    together::follow(state, screen, time_us);
}

/// The screen takes finger `name` back, if it is down: all of them are, and it is gone.
fn taken_back(state: &mut State, name: Name, stage: Stage, time_us: u64) {
    if state.input.touches.is_down(name) {
        follow_lead(state, stage, time_us);
        cancel(state);
        lifted(state, name, stage, time_us);
    }
}

/// Whether the finger that comes down now, the first of the `rest` of a frame of `screen`, may
/// lead the pointer. One that goes up in that rest leads no more, though its client is told
/// only in its turn: two thumbs that type.
fn may_lead(
    state: &mut State,
    screen: DeviceId,
    rest: &[FingerChange],
    stage: Stage,
    time_us: u64,
) -> bool {
    follow_lead(state, stage, time_us);
    let touches = &state.input.touches;
    // One taken back has all of them taken back.
    let mut before = rest.split(|change| change.action == FingerAction::Cancel);
    let sure = before.next().unwrap_or_default();
    let goes = |finger: &Finger| {
        let mut its = sure.iter().filter(|c| c.slot == finger.name.slot);
        finger.name.screen == screen && its.next().is_some_and(|c| c.action == FingerAction::Up)
    };
    if !touches.fingers.iter().all(goes) {
        return false;
    }
    if let Some(name) = touches.hand.as_ref().map(Hand::finger) {
        hand::lifted(state, name, stage, time_us);
    }
    !hand::another_holds(state)
}

fn down(state: &mut State, name: Name, at: [f64; 2], leads: bool, stage: Stage, time_us: u64) {
    let Some((laid, at)) = lands(state, name.screen, at) else {
        return;
    };
    if tablet::pen_is_near(state, laid.connector.as_deref()) {
        return;
    }
    let touches = &mut state.input.touches;
    if let Some(screen) = touches.screens.get_mut(&name.screen) {
        screen.own.worked(laid.connector.as_deref());
    }
    let id = touches.free_id();
    touches.landing = Landing(touches.landing.0 + 1);
    touches.fingers.push(Finger {
        name,
        landing: touches.landing,
        id,
        laid,
        at,
        held: None,
        over: false,
    });
    if state.input.touches.desktop_has_them() {
        return;
    }
    if leads && !hand::leads(state, name, at, stage, time_us) {
        return;
    }
    let landed = land(state, id, at, time_us);
    let (held, landed) = landed
        .map(|(held, focus, serial)| (held, (focus, serial)))
        .unzip();
    if held.is_none() && !leads {
        hand::joined(state, name, at);
    }
    if let Some(finger) = state.input.touches.finger_mut(name) {
        finger.held = held;
    }
    if leads {
        hand::landed(state, landed);
    }
}

/// Where a finger that comes down at `at` of `screen` is, and how the screen lies: none where
/// it shows nothing.
fn lands(
    state: &State,
    screen: DeviceId,
    at: [f64; 2],
) -> Option<(Laid, Point<f64, GlobalLogical>)> {
    let laid = laid(state, screen)?;
    let at = place(state, &laid, at)?;
    let dark = laid.connector.is_none() && is_dark(state, at);
    (!dark).then_some((laid, at))
}

/// What a finger that comes down at `at` of `screen` now is for: none where it shows nothing.
pub(super) fn aim(state: &State, screen: DeviceId, at: [f64; 2]) -> Option<Aim> {
    let (laid, at) = lands(state, screen, at)?;
    Some(Aim::at(state, laid, hand::takes(state, at)))
}

/// Whether the output at `at` shows nothing.
fn is_dark(state: &State, at: Point<f64, GlobalLogical>) -> bool {
    let on = state.output_at(at).and_then(|id| state.outputs.get(id));
    on.is_some_and(|entry| !entry.lit)
}

/// Gives finger `id`, which comes down at `at`, to the client there if it takes fingers.
fn land(
    state: &mut State,
    id: u32,
    at: Point<f64, GlobalLogical>,
    time_us: u64,
) -> Option<(Held, PointerFocus, Serial)> {
    let hit = state.hit(at)?;
    let (surface, origin) = hit.pointer_focus()?;
    if !client::takes_fingers(state, surface) {
        return None;
    }
    let turned = state.turned_motion_origin(Some(&hit), at);
    let place = (surface.clone(), turned.unwrap_or(origin));
    state.agent_before_user_enter(&place.0);
    let (held, focus, serial) = client::down(state, id, place, at, time_us);
    note_user_action(&held.surface, UserAction::ButtonPress, serial);
    state.activation_pressed(Some(&held.surface), serial, PressKind::Touch, at);
    Some((held, focus, serial))
}

fn moved(state: &mut State, name: Name, at: [f64; 2], time_us: u64) {
    let mut fingers = state.input.touches.fingers.iter();
    let Some(finger) = fingers.find(|finger| finger.name == name) else {
        return;
    };
    let Some(at) = place(state, &finger.laid, at) else {
        return;
    };
    if let Some(finger) = state.input.touches.finger_mut(name) {
        finger.at = at;
    }
    hand::moved(state, name, at, time_us);
    let finger = state.input.touches.finger_mut(name);
    let Some((id, mut held)) = finger.and_then(|f| Some((f.id, f.held.take()?))) else {
        return;
    };
    if held.surface.is_alive() {
        let origin = state.touched_origin(&held.surface, at);
        client::moved(state, id, &mut held, at, origin, time_us);
    }
    if let Some(finger) = state.input.touches.finger_mut(name) {
        finger.held = Some(held);
    }
}

/// Finger `name` is no longer there.
fn lifted(state: &mut State, name: Name, stage: Stage, time_us: u64) {
    hand::look(state);
    let fingers = &mut state.input.touches.fingers;
    let Some(at) = fingers.iter().position(|finger| finger.name == name) else {
        return;
    };
    let finger = fingers.remove(at);
    // Of a surface that went as well: its client still counts the finger.
    if finger.held.is_some() {
        client::up(state, finger.id, time_us);
        if hand::is_led_by(state, name) {
            // The client has the whole frame before what this does to the pointer.
            return;
        }
    }
    hand::lifted(state, name, stage, time_us);
}

/// The pointer follows the finger that led it, if that went up.
fn follow_lead(state: &mut State, stage: Stage, time_us: u64) {
    let touches = &state.input.touches;
    let lead = touches.hand.as_ref().map(Hand::finger);
    if let Some(name) = lead.filter(|name| !touches.is_down(*name)) {
        hand::lifted(state, name, stage, time_us);
    }
}

/// Takes the fingers back: what they do until they go up is nobody's, and what they pressed
/// goes up without a click.
pub(super) fn cancel(state: &mut State) {
    are_over(state);
    hand::taken_back(state, micros(state.clock.now()));
}

/// Takes the fingers from the clients, as something else is about to have the pointer. What
/// the finger that leads pressed goes up with it.
pub(super) fn leave_clients(state: &mut State) {
    are_over(state);
    hand::spent(state);
}

/// The fingers that are down do nothing more by themselves.
fn are_over(state: &mut State) {
    take_from_clients(state);
    together::taken_back(state);
    for finger in &mut state.input.touches.fingers {
        finger.over = true;
    }
}

fn take_from_clients(state: &mut State) {
    let time_us = micros(state.clock.now());
    let fingers = state.input.touches.fingers.iter_mut();
    let held: Vec<_> = fingers
        .filter_map(|finger| Some((finger.id, finger.held.take()?)))
        .collect();
    client::cancel(state, &held, time_us);
}

/// Takes the fingers back, and forgets them: nobody may tell when they go up (the session
/// pauses, the machine sleeps, the input goes elsewhere).
pub(super) fn forget(state: &mut State) {
    if state.input.touches.touches() {
        cancel(state);
        state.input.touches.fingers.clear();
        state.settle_pointer();
    }
}

/// A pen came near the display that shows output `connector`, or that may show any: the
/// fingers there are the palm of its hand.
pub(super) fn pen_comes(state: &mut State, connector: Option<&str>) {
    let mut fingers = state.input.touches.fingers.iter();
    if fingers.any(|finger| same_output(connector, finger.laid.connector.as_deref())) {
        cancel(state);
    }
}

/// Whether two devices with a picture may show the same output, as far as each knows its own.
pub(super) fn same_output(one: Option<&str>, other: Option<&str>) -> bool {
    one.is_none() || other.is_none() || one == other
}

/// A mouse is used: it has the pointer again, unless a finger holds it. `presses`: a button
/// goes down.
pub(super) fn mouse_used(state: &mut State, presses: bool) {
    if presses {
        hand::mouse_presses(state);
    }
    if gives_lead(state) {
        state.refresh_pointer();
    }
}

/// Whether a finger that only moves may press or open something.
pub(super) fn may_begin(state: &State) -> bool {
    let touches = &state.input.touches;
    touches.are_watched() || touches.hand.as_ref().is_some_and(Hand::waits)
}

/// What is under the pointer may have changed: whether a finger keeps the pointer off it.
pub(super) fn refresh(state: &mut State) -> bool {
    hand::refresh(state)
}

/// When [`stays`] has something to do, in the time of the events.
pub(super) fn stays_until_us(state: &State) -> Option<u64> {
    hand::stays_until_us(state)
}

/// It is `now_us`: a finger that stayed long enough does what that does, if one did.
pub(super) fn stays(state: &mut State, now_us: u64) -> bool {
    hand::passes(state, now_us)
}

/// Whether `frame`, before which no motion waits, is one finger that touches an agent's panel,
/// or goes from it: it does not wait for the policy's answer, as a mouse's button does not
/// (`control::intercept`).
pub(super) fn touches_panel(state: &State, frame: &TouchFrame) -> bool {
    let [FingerChange { slot, action }] = frame.changes[..] else {
        return false;
    };
    if state.session_locked()
        || !state.agent_pointer_checks()
        || state.input.held.pointer_motion_pending()
    {
        return false;
    }
    let screen = frame.screen;
    match action {
        FingerAction::Down(at) => {
            let lands = lands(state, screen, at);
            hand::is_free(state) && lands.is_some_and(|(_, at)| state.pointer_over_panel(at))
        }
        FingerAction::Up => {
            hand::is_led_by(state, Name { screen, slot }) && pressed_by_touch(state)
        }
        FingerAction::Motion(_) | FingerAction::Cancel => false,
    }
}

impl State {
    /// Whether a finger is on a surface of `client`, which has it.
    pub(in crate::app) fn touched(&self, client: &Client) -> bool {
        let fingers = self.input.touches.fingers.iter();
        let mut held = fingers.filter_map(|finger| finger.held.as_ref()?.surface.client());
        held.any(|of| of.id() == client.id())
    }
}

impl Screen {
    fn span<'a>(&self, state: &'a State) -> (Option<Span<'a>>, Why) {
        Span::of_touch_screen(state, &self.settings.output, &self.own)
    }
}

/// Where `screen` is on the desktop now, as its settings say: none without an output.
fn laid(state: &State, screen: DeviceId) -> Option<Laid> {
    let screen = state.input.touches.screens.get(&screen)?;
    let span = screen.span(state).0?;
    span.lay(state, Fit::WHOLE, screen.info.size_mm, true)
}

/// What `kokectl input-devices` tells of touch screen `id`: what it spans, and its settings.
pub(super) fn report(state: &State, id: DeviceId) -> Option<PlaceReport> {
    let screen = state.input.touches.screens.get(&id)?;
    let (span, why) = screen.span(state);
    Some(PlaceReport {
        output: span.and_then(|span| span.connector()).map(Into::into),
        why: why.word(),
        settings: screen.settings.written(),
        waits: screen.settings != state.config().input.touch_settings(&screen.info)
            || screen.gestures != state.config().input.touch_gestures,
    })
}

/// Where a finger at `at` of a screen that lies at `laid` is, on what the outputs show.
fn place(state: &State, laid: &Laid, at: [f64; 2]) -> Option<Point<f64, GlobalLogical>> {
    onto_desktop(laid.space.place(at)?, &state.desktop())
}
