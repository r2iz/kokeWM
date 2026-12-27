// SPDX-License-Identifier: GPL-3.0-or-later
//! Decide ownership once a direction emerges. A client gets the complete buffered prefix
//! or none of it. Never send a delayed begin to a different surface.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use super::{State, pointer, run};
use crate::config::gestures::{Action, Binding, Follow, Gesture};
use crate::input::{DeviceId, GestureEvent as Event, OutputId, gesture::Travel};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Swipe,
    Pinch,
    Hold,
}

impl Kind {
    fn of(gesture: Gesture) -> Self {
        match gesture {
            Gesture::Hold => Self::Hold,
            Gesture::PinchIn | Gesture::PinchOut => Self::Pinch,
            _ => Self::Swipe,
        }
    }

    fn cancel(self, time_us: u64) -> Event {
        match self {
            Self::Swipe => Event::SwipeEnd {
                cancelled: true,
                time_us,
            },
            Self::Pinch => Event::PinchEnd {
                cancelled: true,
                time_us,
            },
            Self::Hold => Event::HoldEnd {
                cancelled: true,
                time_us,
            },
        }
    }
}

/// How far the fingers went together, in steps of the gesture.
#[derive(Default)]
pub(super) struct Motion {
    pub(super) x: f64,
    pub(super) y: f64,
    /// The doublings of the distance between them.
    pub(super) spread: f64,
}

impl Motion {
    fn add(&mut self, event: &Event, distance: f64) {
        match event {
            Event::SwipeUpdate { delta, .. } | Event::PinchUpdate { delta, .. } => {
                self.x += delta.x() / distance;
                self.y += delta.y() / distance;
            }
            _ => {}
        }
        if let Event::PinchUpdate { scale, .. } = event {
            self.spread = scale.clamp(0.01, 100.).log2();
        }
    }

    pub(super) fn direction(&self, kind: Kind) -> Option<Gesture> {
        match kind {
            Kind::Swipe if self.x.abs().max(self.y.abs()) < 0.025 => None,
            Kind::Swipe if self.x.abs() > self.y.abs() => Some(if self.x < 0. {
                Gesture::SwipeLeft
            } else {
                Gesture::SwipeRight
            }),
            Kind::Swipe => Some(if self.y < 0. {
                Gesture::SwipeUp
            } else {
                Gesture::SwipeDown
            }),
            Kind::Pinch if self.spread.abs() < 0.025 => None,
            Kind::Pinch => Some(if self.spread < 0. {
                Gesture::PinchIn
            } else {
                Gesture::PinchOut
            }),
            Kind::Hold => None,
        }
    }

    fn progress(&self, gesture: Gesture) -> f64 {
        match gesture {
            Gesture::SwipeLeft => -self.x,
            Gesture::SwipeRight => self.x,
            Gesture::SwipeUp => -self.y,
            Gesture::SwipeDown => self.y,
            Gesture::PinchIn => -self.spread,
            Gesture::PinchOut => self.spread,
            Gesture::Hold => 1.,
        }
    }
}

struct Drive {
    binding: Binding,
    travel: Travel,
}

impl Drive {
    fn start(state: &mut State, binding: Binding, start_us: u64, inertia_ms: u16) -> Option<Self> {
        let opened = match &binding.action {
            Action::Follow(Follow::Expo) => state.begin_pad_expo(),
            Action::Follow(Follow::Cube | Follow::PreviousGroup | Follow::NextGroup) => {
                state.begin_pad_cube()
            }
            Action::Once(_) => true,
        };
        opened.then(|| Self {
            binding,
            travel: Travel::new(start_us, inertia_ms),
        })
    }

    /// Whether it goes several steps, either way.
    fn turns_freely(&self) -> bool {
        self.binding.action == Action::Follow(Follow::Cube)
    }

    fn update(&mut self, state: &mut State, motion: &Motion, time_us: u64) {
        let mut progress = motion.progress(self.binding.gesture).clamp(-32., 32.);
        if self.turns_freely() {
            if matches!(
                self.binding.gesture,
                Gesture::SwipeRight | Gesture::SwipeDown | Gesture::PinchIn
            ) {
                progress = -progress;
            }
            self.travel.update(progress, time_us);
        } else {
            progress = self.travel.one_way(progress, time_us);
        }
        match &self.binding.action {
            Action::Follow(Follow::Expo) => state.update_pad_expo(progress),
            Action::Follow(Follow::Cube) => state.update_pad_cube(
                progress,
                -motion.y.clamp(-1., 1.) * 0.4,
                -motion.spread.clamp(-1., 1.),
            ),
            Action::Follow(Follow::NextGroup) => state.update_pad_cube(progress, 0., 0.),
            Action::Follow(Follow::PreviousGroup) => state.update_pad_cube(-progress, 0., 0.),
            Action::Once(_) => {}
        }
    }

    fn finish(self, state: &mut State, cancelled: bool, time_us: u64) {
        let target = self.travel.target(time_us, cancelled, self.turns_freely());
        match self.binding.action {
            Action::Follow(Follow::Expo) => state.end_pad_expo(target.is_some()),
            Action::Follow(Follow::PreviousGroup) => state.end_pad_cube(target.map(|step| -step)),
            Action::Follow(Follow::Cube | Follow::NextGroup) => state.end_pad_cube(target),
            Action::Once(action) => {
                if target.is_some() {
                    state.activation_gesture_acted();
                    run(state, action);
                }
            }
        }
    }
}

struct Candidate {
    bindings: Vec<Binding>,
    focus: Option<WlSurface>,
    output: OutputId,
    distance: f64,
    inertia_ms: u16,
    start_us: u64,
    prefix: Vec<Event>,
}

enum Owner {
    Client,
    Pending(Candidate),
    Desktop(Drive, f64),
}

pub(super) struct Stream {
    pub(super) source: Option<DeviceId>,
    kind: Kind,
    motion: Motion,
    last_us: u64,
    owner: Owner,
}

fn can_start(state: &State) -> bool {
    !state.session_locked()
        && !state.mode_owns_pointer()
        && state.input.buttons.is_empty()
        && !state.seat.pointer.is_grabbed()
        && !state.pointer_constrained()
}

/// The fingers on touch screen `screen` do the gesture of `binding` since `start_us`, and went
/// as far as `motion` by `time_us`: whether the desktop has them from now on.
pub(super) fn begin_on_screen(
    state: &mut State,
    screen: DeviceId,
    (binding, inertia_ms): (Binding, u16),
    motion: Motion,
    (start_us, time_us): (u64, u64),
) -> bool {
    cancel(state);
    if !can_start(state) {
        return false;
    }
    let kind = Kind::of(binding.gesture);
    let Some(mut drive) = Drive::start(state, binding, start_us, inertia_ms) else {
        return false;
    };
    drive.update(state, &motion, time_us);
    state.input.gesture = Some(Stream {
        source: Some(screen),
        kind,
        motion,
        last_us: time_us,
        owner: Owner::Desktop(drive, 1.0),
    });
    true
}

/// Whether [`begin_on_screen`] can begin the gesture of `binding` for fingers on `output`, once
/// they are taken from what they do and nothing else has the pointer.
pub(super) fn could_begin_on_screen(
    state: &mut State,
    binding: &Binding,
    output: OutputId,
) -> bool {
    match &binding.action {
        Action::Follow(Follow::Expo) => state.pad_expo_could_open(output),
        Action::Follow(Follow::Cube | Follow::PreviousGroup | Follow::NextGroup) => {
            state.pad_cube_could_open(output)
        }
        Action::Once(_) => true,
    }
}

/// Ends the gesture that the desktop has of `screen`'s fingers without what it does.
pub(super) fn cancel_on_screen(state: &mut State, screen: DeviceId) {
    let stream = state.input.gesture.as_ref();
    if stream.is_some_and(|stream| stream.source == Some(screen)) {
        cancel(state);
    }
}

/// The fingers of the gesture that `screen` has are where `motion` says; none: one went up.
pub(super) fn go_on_on_screen(
    state: &mut State,
    screen: DeviceId,
    motion: Option<Motion>,
    time_us: u64,
) {
    let stream = &state.input.gesture;
    if !stream
        .as_ref()
        .is_some_and(|stream| stream.source == Some(screen))
    {
        return;
    }
    let Some(mut stream) = state.input.gesture.take() else {
        return;
    };
    let Owner::Desktop(drive, _) = &mut stream.owner else {
        return;
    };
    match motion {
        Some(motion) if !interrupted(state, drive) => {
            drive.update(state, &motion, time_us);
            (stream.motion, stream.last_us) = (motion, time_us);
            state.input.gesture = Some(stream);
        }
        motion => {
            let cancelled = motion.is_some() || interrupted(state, drive);
            if let Owner::Desktop(drive, _) = stream.owner {
                drive.finish(state, cancelled, time_us);
            }
        }
    }
}

/// Whether something ends the gesture that the desktop has before its fingers lift.
fn interrupted(state: &State, drive: &Drive) -> bool {
    state.session_locked() || state.seat.pointer.is_grabbed() || !is_allowed(state, &drive.binding)
}

/// Whether the desktop may take `binding`'s gesture as far as the shortcuts go.
pub(super) fn is_allowed(state: &State, binding: &Binding) -> bool {
    binding.when_inhibited || !state.shortcuts_inhibited()
}

fn candidate(state: &State, kind: Kind, fingers: u32, start_us: u64) -> Option<Candidate> {
    let config = &state.config().input.gestures;
    let bindings: Vec<_> = config
        .bindings
        .iter()
        .filter(|b| b.fingers == fingers && Kind::of(b.gesture) == kind && is_allowed(state, b))
        .cloned()
        .collect();
    if bindings.is_empty() || !can_start(state) {
        return None;
    }
    Some(Candidate {
        bindings,
        start_us,
        distance: f64::from(config.distance),
        inertia_ms: config.inertia_ms,
        focus: state.seat.pointer.current_focus(),
        output: state.pointer_output()?,
        prefix: Vec::new(),
    })
}

pub(super) fn interrupt_desktop(state: &mut State) {
    if let Some(stream) = &state.input.gesture
        && !matches!(stream.owner, Owner::Client)
    {
        cancel(state);
    }
}

pub(super) fn cancel(state: &mut State) {
    if let Some(stream) = state.input.gesture.take() {
        match stream.owner {
            Owner::Desktop(drive, _) => drive.finish(state, true, stream.last_us),
            Owner::Client => pointer::gesture(state, stream.kind.cancel(stream.last_us)),
            Owner::Pending(_) => {}
        }
    }
}

pub(super) fn handle(state: &mut State, source: Option<DeviceId>, event: Event) {
    use Event::*;
    let (kind, time_us, begin, end) = match event {
        SwipeBegin { fingers, time_us } => (Kind::Swipe, time_us, Some(fingers), None),
        SwipeUpdate { time_us, .. } => (Kind::Swipe, time_us, None, None),
        SwipeEnd { cancelled, time_us } => (Kind::Swipe, time_us, None, Some(cancelled)),
        PinchBegin { fingers, time_us } => (Kind::Pinch, time_us, Some(fingers), None),
        PinchUpdate { time_us, .. } => (Kind::Pinch, time_us, None, None),
        PinchEnd { cancelled, time_us } => (Kind::Pinch, time_us, None, Some(cancelled)),
        HoldBegin { fingers, time_us } => (Kind::Hold, time_us, Some(fingers), None),
        HoldEnd { cancelled, time_us } => (Kind::Hold, time_us, None, Some(cancelled)),
    };
    if let Some(fingers) = begin {
        cancel(state);
        let owner = match candidate(state, kind, fingers, time_us) {
            Some(mut pending) if kind != Kind::Hold => {
                pending.prefix.push(event);
                Owner::Pending(pending)
            }
            // Holds have no updates. Decide now so a client can react while fingers are down.
            Some(pending)
                if let Some(mut drive) = Drive::start(
                    state,
                    pending.bindings[0].clone(),
                    time_us,
                    pending.inertia_ms,
                ) =>
            {
                drive.update(state, &Motion::default(), time_us);
                Owner::Desktop(drive, pending.distance)
            }
            _ => {
                pointer::gesture(state, event);
                Owner::Client
            }
        };
        state.input.gesture = Some(Stream {
            source,
            kind,
            last_us: time_us,
            motion: Motion::default(),
            owner,
        });
        return;
    }
    let Some(mut stream) = state.input.gesture.take() else {
        return;
    };
    if stream.source != source || stream.kind != kind {
        state.input.gesture = Some(stream);
        return;
    }
    stream.last_us = time_us;
    match stream.owner {
        Owner::Client => pointer::gesture(state, event),
        Owner::Pending(mut pending) => {
            if pending.focus != state.seat.pointer.current_focus()
                || state.pointer_output() != Some(pending.output)
            {
                return;
            }
            stream.motion.add(&event, pending.distance);
            pending.prefix.push(event);
            let direction = stream.motion.direction(kind);
            if direction.is_none()
                && end.is_none()
                && pending.prefix.len() < 16
                && time_us.saturating_sub(pending.start_us) < 80_000
            {
                stream.owner = Owner::Pending(pending);
            } else if end.is_none()
                && can_start(state)
                && let Some(binding) = pending
                    .bindings
                    .iter()
                    .find(|b| Some(b.gesture) == direction && is_allowed(state, b))
                && let Some(mut drive) =
                    Drive::start(state, binding.clone(), pending.start_us, pending.inertia_ms)
            {
                drive.update(state, &stream.motion, time_us);
                stream.owner = Owner::Desktop(drive, pending.distance);
            } else {
                for step in pending.prefix {
                    pointer::gesture(state, step);
                }
                stream.owner = Owner::Client;
            }
        }
        Owner::Desktop(mut drive, distance) => {
            if interrupted(state, &drive) {
                drive.finish(state, true, time_us);
                return;
            }
            if let Some(cancelled) = end {
                drive.finish(state, cancelled, time_us);
                return;
            }
            stream.motion.add(&event, distance);
            drive.update(state, &stream.motion, time_us);
            stream.owner = Owner::Desktop(drive, distance);
        }
    }
    if end.is_none() {
        state.input.gesture = Some(stream);
    }
}
