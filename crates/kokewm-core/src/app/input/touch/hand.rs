// SPDX-License-Identifier: GPL-3.0-or-later
//! The finger that leads the pointer: the first that comes down, while nothing else of the
//! user's holds it.
//!
//! - It is the press of the left button for all that a press does: the focus and the raise, the
//!   moves and resizes, the decorations, the modes, the agents' controls.
//! - A client that has the finger itself hears nothing of the pointer. The pointer's grab
//!   [`ToolGrab`] stands for the press, for what the client asks on it. Once something else
//!   takes the pointer from that (a drag, a move), the client loses the fingers and the rest of
//!   the touch is the pointer's.
//! - On a client that takes no fingers they stand in for a mouse ([`StandIn`]).
//! - A finger that goes up leaves the pointer where it is, on nothing ([`rest`]): there is no
//!   hover without a finger. A mouse or a tool that is used has it again.

use koke_geom::{GlobalLogical, Point};
use koke_time::Clock;
use smithay::backend::input::AxisRelativeDirection;
use smithay::desktop::PopupPointerGrab;
use smithay::input::pointer::{ClickGrab, Focus, GrabStartData};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{SERIAL_COUNTER, Serial};

use super::client::{self, PointerFocus};
use super::{Name, Touches};
use crate::app::State;
use crate::app::focus::Hit;
use crate::app::input::control::{self, Stage};
use crate::app::input::tablet::{self, ToolGrab};
use crate::app::input::{Origin, TOUCH, micros, pointer};
use crate::decor::Part;
use crate::elements::scene::SceneLayer;
use crate::input::constraint::Motion;
use crate::input::touch::stand_in::{Deed, StandIn, Which};
use crate::input::{AxisFrame, AxisSource, OutputId};
use crate::wm::Desk;

const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
/// How far off a window's edge a finger still takes it, in logical pixels: the edges are made
/// for a mouse.
const EDGE_REACH: f64 = 16.0;

type At = Point<f64, GlobalLogical>;

/// The finger that leads the pointer, and what it does.
pub(super) struct Hand {
    finger: Name,
    /// The desk its screen is on.
    desk: Desk,
    does: Does,
}

enum Does {
    /// A client has the finger; [`ToolGrab`] stands for the left button, once it `stands`.
    Client { stands: bool },
    /// It is a mouse whose left button is down, this far from the finger.
    Pointer { off: [f64; 2] },
    /// It stands in for a mouse on what it came down on, with the second finger that came down
    /// for it.
    StandsIn(StandIn, Target, Option<Name>),
    /// The left button is down, but something else has the pointer: nothing, until it goes up.
    Spent,
}

const WHERE_IT_IS: Does = Does::Pointer { off: [0.0; 2] };

/// The surface and the output at a place.
#[derive(PartialEq)]
struct Target {
    surface: WlSurface,
    output: Option<OutputId>,
}

impl Target {
    fn at(state: &State, desk: Desk, at: At) -> Option<Self> {
        let hit = state.hit_on(desk, at)?;
        let (surface, _) = hit.pointer_focus()?;
        Some(Self {
            surface: surface.clone(),
            output: state.output_at(desk, at),
        })
    }
}

impl Hand {
    pub(super) fn finger(&self) -> Name {
        self.finger
    }

    /// Whether the finger may yet press something as it moves.
    pub(super) fn waits(&self) -> bool {
        matches!(&self.does, Does::StandsIn(fingers, ..) if !fingers.holds())
    }

    fn holds(&self) -> bool {
        match &self.does {
            Does::StandsIn(fingers, ..) => fingers.holds(),
            Does::Client { .. } | Does::Pointer { .. } | Does::Spent => true,
        }
    }
}

impl Touches {
    /// Whether the pointer is a finger's: nobody else moves it.
    pub(in crate::app::input) fn hold_pointer(&self) -> bool {
        self.hand.as_ref().is_some_and(Hand::holds)
    }

    /// Whether the pointer is where a finger left it: on nothing, whatever is there.
    pub(in crate::app::input) fn pointer_rests(&self) -> bool {
        self.rests
    }

    /// Whether what is under the pointer gets nothing of it: a finger left it there, or is the
    /// client's own.
    pub(in crate::app::input) fn keep_pointer_off(&self) -> bool {
        let does = self.hand.as_ref().map(|hand| &hand.does);
        self.rests || matches!(does, Some(Does::Client { .. } | Does::Spent))
    }
}

/// Where a finger at `at` of `desk` presses: at the edge of a window it is near, or where it is.
pub(super) fn takes(state: &State, desk: Desk, at: At) -> At {
    near_edge(state, desk, at).unwrap_or(at)
}

/// Whether something else of the user's holds the pointer: a mouse's button, a tool, or what
/// goes on by one. A remote pointer's button does not, as it keeps no mouse away.
pub(super) fn another_holds(state: &State) -> bool {
    let input = &state.input;
    input.tablets.touches()
        || (input.button_sources.iter()).any(|&(source, _)| source.is_none())
        || input.control.moving.is_some()
        || state.interactive.is_active()
        || state.drag.is_some()
}

/// Whether the finger that leads drags something in a mouse's stead.
pub(super) fn drags(state: &State) -> bool {
    let hand = state.input.touches.hand.as_ref();
    hand.is_some_and(|hand| matches!(&hand.does, Does::StandsIn(fingers, ..) if fingers.drags()))
}

/// Whether a finger that comes down now is to lead the pointer.
pub(super) fn is_free(state: &State) -> bool {
    !state.input.touches.touches() && !another_holds(state)
}

/// Finger `name` comes down at `at` of `desk` and leads the pointer. Returns whether the client
/// there is to have it, if it takes fingers.
pub(super) fn leads(
    state: &mut State,
    name: Name,
    (at, desk): (At, Desk),
    stage: Stage,
    time_us: u64,
) -> bool {
    if state.pointer_constrained() {
        // Another window may have been meant: its focus ends the constraint.
        focus_there(state, desk, at);
        state.settle_constraint(state.pointer_location());
        if state.pointer_constrained() {
            return true;
        }
    }
    let onto = takes(state, desk, at);
    let hit = state.hit_on(desk, onto);
    let surface = hit.as_ref().and_then(Hit::pointer_focus);
    if let Some((surface, _)) = surface
        && state.popup_grab_focus().is_some()
        && client::takes_fingers(state, surface)
        && !state.pointer_free_for(surface)
    {
        // Another client's menu, which a press beside it closes.
        state.close_popup_grab();
    }
    let does = match surface {
        Some((surface, _)) if !client::takes_fingers(state, surface) => {
            let on = Target {
                surface: surface.clone(),
                output: state.output_at(desk, at),
            };
            state.input.touches.hand = Some(Hand {
                finger: name,
                desk,
                does: Does::StandsIn(StandIn::new(at, time_us), on, None),
            });
            // Whatever it becomes, no mouse has the pointer any more.
            rests_at(state, (at, desk), time_us);
            return false;
        }
        Some((surface, _)) if state.pointer_free_for(surface) => {
            if state.popup_grab_focus().is_some() {
                // The client's own menu: a press of the pointer, which is on none of its
                // surfaces, would close it.
                focus_there(state, desk, at);
                return true;
            }
            Does::Client { stands: false }
        }
        _ => Does::Pointer {
            off: [onto.x() - at.x(), onto.y() - at.y()],
        },
    };
    let native = matches!(does, Does::Client { .. });
    state.input.touches.hand = Some(Hand {
        finger: name,
        desk,
        does,
    });
    goes(state, onto, time_us);
    takes_hold(state, stage, time_us);
    if !native {
        return false;
    }
    let clicks = (state.seat.pointer).with_grab(|_, grab| grab.is::<ClickGrab<State>>());
    let clients = is_clients(state) && clicks == Some(true);
    if !clients {
        // kokeWM took the press.
        is_pointers(state);
    }
    clients
}

/// The left button goes down where the pointer is. What takes the pointer within that has the
/// finger from there: a mode that is turned by the press, say.
fn takes_hold(state: &mut State, stage: Stage, time_us: u64) {
    press(state, LEFT, true, stage, time_us);
    let does = state.input.touches.hand.as_ref().map(|hand| &hand.does);
    if matches!(does, Some(Does::Spent)) {
        is_pointers(state);
    }
}

/// The rest of the touch is the pointer's.
fn is_pointers(state: &mut State) {
    if let Some(hand) = &mut state.input.touches.hand {
        hand.does = WHERE_IT_IS;
    }
}

/// Whether a client has the finger that leads the pointer.
fn is_clients(state: &State) -> bool {
    let hand = state.input.touches.hand.as_ref();
    hand.is_some_and(|hand| matches!(hand.does, Does::Client { .. }))
}

/// Whether finger `name` leads the pointer.
pub(super) fn is_led_by(state: &State, name: Name) -> bool {
    let hand = state.input.touches.hand.as_ref();
    hand.is_some_and(|hand| hand.finger == name)
}

/// The finger that leads came down on the client's surface of `focus`, as `serial`, if it did
/// on one.
pub(super) fn landed(state: &mut State, landed: Option<(PointerFocus, Serial)>) {
    if !is_clients(state) {
        return;
    }
    match landed {
        Some((focus, serial)) => stands(state, Some(focus), serial),
        None => is_pointers(state),
    }
}

/// The pointer's grab stands for the press on `focus`.
fn stands(state: &mut State, focus: Option<PointerFocus>, serial: Serial) {
    if let Some(hand) = &mut state.input.touches.hand {
        hand.does = Does::Client { stands: true };
    }
    let pointer = state.seat.pointer.clone();
    let start = GrabStartData {
        focus,
        button: LEFT,
        location: pointer.current_location(),
    };
    pointer.set_grab(state, ToolGrab { start }, serial, Focus::Keep);
}

/// Finger `name` is at `at` now.
pub(super) fn moved(state: &mut State, name: Name, at: At, time_us: u64) {
    look(state);
    let Some(hand) = &mut state.input.touches.hand else {
        return;
    };
    let leads = hand.finger == name;
    match &mut hand.does {
        Does::Client { .. } if leads => goes(state, at, time_us),
        Does::Pointer { off: [x, y] } if leads => {
            let to = Point::new(at.x() + *x, at.y() + *y);
            goes(state, to, time_us);
        }
        Does::StandsIn(fingers, _, second) => {
            let which = match second {
                _ if leads => Which::First,
                Some(second) if *second == name => Which::Second,
                _ => return,
            };
            for deed in fingers.moved(which, at) {
                if !carry_out(state, deed, time_us) {
                    return;
                }
            }
        }
        Does::Client { .. } | Does::Pointer { .. } | Does::Spent => {}
    }
}

/// Another finger came down at `at` where nobody takes it: the one that leads may take it
/// along, if it is on the same screen.
pub(super) fn joined(state: &mut State, name: Name, at: At) {
    let Touches { hand, fingers, .. } = &mut state.input.touches;
    if let Some(hand) = hand
        && hand.finger.screen == name.screen
        && let Does::StandsIn(stand_in, _, second) = &mut hand.does
        && let Some(first) = fingers.iter().find(|finger| finger.name == hand.finger)
        && stand_in.second(first.at, at)
    {
        *second = Some(name);
    }
}

/// Finger `name`, which was down, went up.
pub(super) fn lifted(state: &mut State, name: Name, stage: Stage, time_us: u64) {
    let touches = &mut state.input.touches;
    let Some(hand) = &mut touches.hand else {
        return;
    };
    let leads = hand.finger == name;
    if let Does::StandsIn(fingers, _, second) = &mut hand.does {
        let which = if leads {
            Which::First
        } else if *second == Some(name) {
            *second = None;
            Which::Second
        } else {
            return;
        };
        let deed = fingers.lifted(which, time_us);
        if let Some(deed) = deed {
            carry_out(state, deed, time_us);
        }
        if leads {
            state.input.touches.hand = None;
        }
    } else if leads {
        touches.hand = None;
        lets_go(state, stage, time_us);
    }
}

/// When a finger that stays has something to do. While input waits for the policy it may have
/// gone up in what waits.
pub(super) fn stays_until_us(state: &State) -> Option<u64> {
    if state.input_waits() || !state.input.held.is_empty() {
        return None;
    }
    match &state.input.touches.hand.as_ref()?.does {
        Does::StandsIn(fingers, ..) => fingers.stays_until_us(),
        Does::Client { .. } | Does::Pointer { .. } | Does::Spent => None,
    }
}

/// It is `now_us`: does what is due by then, if something is.
pub(super) fn passes(state: &mut State, now_us: u64) -> bool {
    if stays_until_us(state).is_none_or(|due| due > now_us) {
        return false;
    }
    if let Some(hand) = &mut state.input.touches.hand
        && let Does::StandsIn(fingers, ..) = &mut hand.does
        && let Some(deed) = fingers.passes(now_us)
    {
        carry_out(state, deed, now_us);
    }
    true
}

/// Does what the fingers stand in for, unless something else has the pointer by now, or what
/// they came down on is no longer there: they do nothing more then. Returns whether it did.
fn carry_out(state: &mut State, deed: Deed, time_us: u64) -> bool {
    if let Deed::Press(at) | Deed::Click(at) | Deed::RightClick(at) | Deed::Aim(at) = deed
        && (another_holds(state) || !is_still_there(state, at))
    {
        state.input.touches.hand = None;
        return false;
    }
    match deed {
        Deed::Press(at) => {
            goes(state, at, time_us);
            takes_hold(state, Stage::Dispatch, time_us);
        }
        Deed::Drag(to) => goes(state, to, time_us),
        Deed::Release => lets_go(state, Stage::Dispatch, time_us),
        Deed::TakeBack => withdraw(state, time_us),
        Deed::Click(at) => clicks(state, at, LEFT, time_us),
        Deed::RightClick(at) => clicks(state, at, RIGHT, time_us),
        Deed::Aim(at) => goes(state, at, time_us),
        // The view goes the other way than what it shows.
        Deed::Scroll([x, y]) => scroll(state, [-x, -y], false, time_us),
        Deed::ScrollEnds => {
            scroll(state, [0.0; 2], true, time_us);
            rest(state);
        }
    }
    true
}

/// Whether what the finger that stands in for a mouse came down on is at `at` still: what is
/// there instead was not meant.
fn is_still_there(state: &State, at: At) -> bool {
    let Some(hand) = &state.input.touches.hand else {
        return true;
    };
    let Does::StandsIn(_, on, _) = &hand.does else {
        return true;
    };
    Target::at(state, hand.desk, at).as_ref() == Some(on)
}

fn clicks(state: &mut State, at: At, button: u32, time_us: u64) {
    goes(state, at, time_us);
    press(state, button, true, Stage::Dispatch, time_us);
    release(state, button, Stage::Dispatch, time_us);
}

fn scroll(state: &mut State, value: [f64; 2], ends: bool, time_us: u64) {
    let frame = AxisFrame {
        source: AxisSource::Finger,
        relative_direction: [AxisRelativeDirection::Identical; 2],
        value,
        v120: [0; 2],
        stop: [ends; 2],
        time_us,
    };
    if !state.pointer_blocked() {
        pointer::axis(state, frame);
    }
}

/// The pointer goes to `at` with the finger.
fn goes(state: &mut State, at: At, time_us: u64) {
    if let Some(desk) = state.input.touches.hand.as_ref().map(|hand| hand.desk) {
        goes_and(state, false, (at, desk), time_us);
    }
}

/// The pointer goes to `to`, and rests there on nothing.
pub(super) fn rests_at(state: &mut State, to: (At, Desk), time_us: u64) {
    goes_and(state, true, to, time_us);
}

fn goes_and(state: &mut State, rests: bool, (at, desk): (At, Desk), time_us: u64) {
    tablet::gives_lead(state);
    state.input.touches.rests = rests;
    state.touch_cursor(true);
    pointer::moved(Origin::Backend, state, (Motion::To(at), desk), time_us);
}

/// `button` goes down or up as a mouse's: an agent's controls may take it first.
fn press(state: &mut State, button: u32, pressed: bool, stage: Stage, time_us: u64) {
    if !control::takes_button(state, TOUCH, button, pressed, stage) {
        pointer::button(state, TOUCH, button, pressed, time_us);
    }
}

fn lets_go(state: &mut State, stage: Stage, time_us: u64) {
    release(state, LEFT, stage, time_us);
}

/// `button` goes up where the pointer is, which is on nothing from then on.
fn release(state: &mut State, button: u32, stage: Stage, time_us: u64) {
    if !control::takes_button(state, TOUCH, button, false, stage) {
        // Before the release, whose end looks at what is under the pointer.
        state.input.touches.rests = true;
        pointer::button(state, TOUCH, button, false, time_us);
    }
    rest(state);
}

/// The pointer is on nothing where it is, until something else has it: at once, if a mouse's
/// button is down.
fn rest(state: &mut State) {
    state.input.touches.rests = true;
    let mut sources = state.input.button_sources.iter();
    if sources.any(|&(source, _)| source.is_none()) {
        gives_lead(state);
    }
    state.repoint();
}

/// A mouse or a tool has the pointer from now on, unless a finger holds it: whether it was
/// left on nothing.
pub(in crate::app::input) fn gives_lead(state: &mut State) -> bool {
    if !std::mem::take(&mut state.input.touches.rests) {
        return false;
    }
    state.touch_cursor(false);
    true
}

/// A mouse's button went down: fingers that stand in for a mouse do nothing more, unless they
/// have a button down.
pub(super) fn mouse_presses(state: &mut State) {
    let time_us = micros(state.clock.now());
    let hand = state.input.touches.hand.as_ref();
    if let Some(Does::StandsIn(fingers, ..)) = hand.map(|hand| &hand.does)
        && !fingers.drags()
    {
        taken_back(state, time_us);
    }
}

/// Looks at whether the client that has the finger that leads still holds it: something may
/// have taken the pointer from the grab that stands for the press, and the surface may have
/// gone.
pub(super) fn look(state: &mut State) {
    let does = state.input.touches.hand.as_ref().map(|hand| &hand.does);
    if !matches!(does, Some(Does::Client { stands: true })) {
        return;
    }
    // None: the client's own menu closed, and took its grab along.
    let (taken, gone) = (state.seat.pointer)
        .with_grab(|_, grab| {
            let focus = grab.start_data().focus.as_ref();
            (
                !grab.is::<ToolGrab>() && !grab.is::<PopupPointerGrab<State>>(),
                focus.is_some_and(|(surface, _)| !surface.is_alive()),
            )
        })
        .unwrap_or((false, true));
    if taken {
        is_pointers(state);
        super::take_from_clients(state);
    } else if gone {
        // Smithay drops the grab of a surface that died at the pointer's next motion, and
        // gives that motion to what is below.
        stands(state, None, SERIAL_COUNTER.next_serial());
    }
}

/// What is under the pointer may have changed: whether the finger that leads, or led, keeps
/// the pointer off it.
pub(super) fn refresh(state: &mut State) -> bool {
    look(state);
    let on_something = || {
        let input = &state.input;
        state.seat.pointer.current_focus().is_some() || input.decoration_given.is_some()
    };
    let keeps = state.input.touches.keep_pointer_off();
    if keeps && on_something() {
        state.repoint();
    }
    keeps
}

/// Something else takes the pointer (a mode, the lock): the finger that leads does nothing more
/// until it goes up, and nothing at all if it had no button down.
pub(super) fn spent(state: &mut State) {
    let Some(hand) = &mut state.input.touches.hand else {
        return;
    };
    let undone = match &hand.does {
        Does::StandsIn(fingers, ..) => fingers.clone().cancelled(),
        Does::Client { .. } | Does::Pointer { .. } | Does::Spent => Some(Deed::TakeBack),
    };
    if undone == Some(Deed::TakeBack) {
        hand.does = Does::Spent;
        return;
    }
    state.input.touches.hand = None;
    if undone.is_some() {
        let time_us = micros(state.clock.now());
        scroll(state, [0.0; 2], true, time_us);
        state.input.touches.rests = true;
    }
}

/// The finger that leads is taken back: what it pressed goes up, and clicks nothing.
pub(super) fn taken_back(state: &mut State, time_us: u64) {
    let Some(hand) = state.input.touches.hand.take() else {
        return;
    };
    let undone = match hand.does {
        Does::StandsIn(fingers, ..) => fingers.cancelled(),
        Does::Client { .. } | Does::Pointer { .. } | Does::Spent => Some(Deed::TakeBack),
    };
    if let Some(deed) = undone {
        carry_out(state, deed, time_us);
    }
}

/// The left button goes up and clicks nothing.
fn withdraw(state: &mut State, time_us: u64) {
    state.input.touches.rests = true;
    if !control::forget_button(state, TOUCH, LEFT) {
        pointer::take_back(state, TOUCH, LEFT, time_us);
    }
    rest(state);
}

/// Focuses and raises what is at `at` of `desk`, as a press there does, for a touch the pointer
/// does not get.
fn focus_there(state: &mut State, desk: Desk, at: At) {
    let hit = state.hit_on(desk, at);
    state.layers_pressed(hit.as_ref());
    if let Some(window) = hit.and_then(pointer::window_of) {
        state.focus_and_raise(window);
    }
}

/// Where the edge is that a finger at `at` beside a window takes to resize it, if it is on the
/// same output and nothing but the desktop's background is at the finger.
fn near_edge(state: &State, desk: Desk, at: At) -> Option<At> {
    let behind = [SceneLayer::Bottom, SceneLayer::Background];
    let desktop = match state.hit_on(desk, at) {
        None => true,
        hit @ Some(Hit::Surface { .. }) => behind
            .into_iter()
            .any(|layer| state.layer_hit(layer, desk, at) == hit),
        Some(Hit::Decoration(..) | Hit::Cover) => false,
    };
    if !desktop {
        return None;
    }
    let output = state.output_at(desk, at)?;
    state.windows.shown().find_map(|(id, ..)| {
        if state.window_projection(id).is_some() {
            return None;
        }
        let frame = state.shown_frame(id)?;
        let inside = |at: f64, from: f64, to: f64| at.clamp(from, (to - 1.0).max(from));
        let edge = Point::new(
            inside(at.x(), frame.left(), frame.right()),
            inside(at.y(), frame.top(), frame.bottom()),
        );
        let near = (at.x() - edge.x()).hypot(at.y() - edge.y()) <= EDGE_REACH
            && state.output_at(desk, edge) == Some(output);
        let takes =
            || matches!(state.hit_on(desk, edge), Some(Hit::Decoration(of, Part::Edge(_))) if of == id);
        (near && takes()).then_some(edge)
    })
}
