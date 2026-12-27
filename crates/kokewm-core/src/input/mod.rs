// SPDX-License-Identifier: GPL-3.0-or-later
//! Input as kokeWM handles it, whatever its source (m2-plan 3.1, 3.2, 3.5, 4.2): libinput,
//! the nested host's seat and the testkit all hand over [`InputEvent`]s, which go through
//! one path in the app. Pure: the bindings (`binding`, `table`, `emergency`), the routing
//! of keys with the presses it took, the virtual keyboards' among them, and the repeat of
//! bindings (`keys`, `repeat`), the keys of the applications' global shortcuts
//! (`shortcut_keys`), the queue that holds input while the policy decides a
//! binding (`hold`), the exit binding's confirmation (`exit`), what tells the devices apart
//! (`identity`), what each is set to (`device`) and which monitor is its own (`own_screen`),
//! what a motion does while a client constrains the pointer (`constraint`), the keysyms of a
//! virtual keyboard's own keymap (`own_keymap`) and which changes of the window under the
//! pointer the policy is told of (`hover`), the drawing tablets' tools (`tablet`) and the
//! fingers on the touch screens (`touch`).
//!
//! Dependencies go one way: the backends make these events, the app consumes them, and this
//! module knows neither.

pub(crate) mod accel;
mod axis;
pub(crate) mod barrier;
pub(crate) mod binding;
pub(crate) mod captured_keys;
pub(crate) mod constraint;
pub(crate) mod device;
pub(crate) mod emergency;
pub(crate) mod exit;
pub(crate) mod gesture;
pub(crate) mod hold;
pub(crate) mod hover;
mod identity;
pub(crate) mod keys;
pub(crate) mod own_keymap;
pub(crate) mod own_screen;
pub(crate) mod repeat;
pub(crate) mod shortcut_keys;
pub(crate) mod switch;
pub(crate) mod table;
pub(crate) mod tablet;
pub(crate) mod touch;

use koke_geom::{GlobalLogical, OutputLogical, Point};
use koke_time::MonoTime;
use smithay::backend::input::AxisRelativeDirection;
use smithay::input::keyboard::{Keycode, Keysym};

use binding::Mods;
pub(crate) use identity::{DeviceInfo, DeviceKind, Integration};

/// Identifies one output while it shows windows (`app::outputs` hands them out; never
/// reused). Defined here, below the app, because input events name outputs.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct OutputId(pub(crate) u32);

/// Identifies one input device while it is plugged in.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct DeviceId(pub(crate) u64);

/// Where a key comes from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum KeySource {
    /// A keyboard of the backend (libinput's, the nested host's, the testkit's).
    Physical,
    /// A remote keyboard using the seat's normal routing.
    Remote(u64),
    /// The input method's virtual keyboard, bypassing the grab.
    Auxiliary(u64),
}

/// How a scroll was made.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AxisSource {
    /// A wheel's clicks.
    Wheel,
    /// Fingers on a touchpad.
    Finger,
    /// A continuous device (a trackpoint's scroll, say).
    Continuous,
    /// A wheel tilted sideways.
    WheelTilt,
}

/// One scroll: what a pointer frame says about both axes, horizontal first.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct AxisFrame {
    pub(crate) source: AxisSource,
    /// Physical movement relative to the reported scroll on each axis.
    pub(crate) relative_direction: [AxisRelativeDirection; 2],
    /// In logical pixels.
    pub(crate) value: [f64; 2],
    /// Wheel clicks times 120 (0 without clicks).
    pub(crate) v120: [i32; 2],
    /// The scroll on this axis stopped (kinetic scrolling may start).
    pub(crate) stop: [bool; 2],
    pub(crate) time_us: u64,
}

/// A touchpad gesture, as libinput recognizes it: a swipe or a pinch with its updates, or
/// a hold, each of `fingers` fingers until it ends (or is cancelled).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GestureEvent {
    SwipeBegin {
        fingers: u32,
        time_us: u64,
    },
    /// The swipe's center moved by `delta`.
    SwipeUpdate {
        delta: Point<f64, GlobalLogical>,
        time_us: u64,
    },
    SwipeEnd {
        cancelled: bool,
        time_us: u64,
    },
    PinchBegin {
        fingers: u32,
        time_us: u64,
    },
    /// The pinch's center moved by `delta`; its `scale` is relative to its begin, and its
    /// `rotation` in degrees clockwise since the last update.
    PinchUpdate {
        delta: Point<f64, GlobalLogical>,
        scale: f64,
        rotation: f64,
        time_us: u64,
    },
    PinchEnd {
        cancelled: bool,
        time_us: u64,
    },
    HoldBegin {
        fingers: u32,
        time_us: u64,
    },
    HoldEnd {
        cancelled: bool,
        time_us: u64,
    },
}

/// One input event, from any backend.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InputEvent {
    /// A key, by its xkb keycode (evdev + 8).
    Key {
        code: Keycode,
        pressed: bool,
        time_us: u64,
        source: KeySource,
    },
    /// The pointer moved by `delta` (accelerated) and `unaccel` (as the device moved).
    PointerMotion {
        delta: Point<f64, GlobalLogical>,
        unaccel: Point<f64, GlobalLogical>,
        time_us: u64,
    },
    /// The device moved by `delta` (accelerated) and `unaccel` without moving the pointer:
    /// the position comes with an absolute motion of its own (the nested host's relative
    /// pointer, whose `wl_pointer.motion` follows).
    PointerRelative {
        delta: Point<f64, GlobalLogical>,
        unaccel: Point<f64, GlobalLogical>,
        time_us: u64,
    },
    /// The pointer is at `at` on `output` (a tablet, the nested host's window).
    PointerMotionAbsolute {
        output: OutputId,
        at: Point<f64, OutputLogical>,
        time_us: u64,
    },
    /// A button, by its evdev code.
    PointerButton {
        button: u32,
        pressed: bool,
        time_us: u64,
    },
    /// A virtual button keeps its source while queued behind a policy decision.
    VirtualButton {
        pointer: u64,
        button: u32,
        pressed: bool,
        time_us: u64,
    },
    PointerAxis(AxisFrame),
    /// A drawing tablet's tool.
    Tablet(Box<tablet::ToolEvent>),
    /// The fingers on a touch screen.
    Touch(touch::TouchFrame),
    /// A seat-wide gesture, as received from a nested host.
    Gesture(GestureEvent),
    /// A physical touchpad's gesture. Two devices can overlap on the same seat.
    DeviceGesture(DeviceId, GestureEvent),
    /// The keyboard's pressed keys are now exactly `held` (the nested host's keyboard
    /// entered with them, or left with none).
    KeyboardReset {
        held: Vec<Keycode>,
    },
    /// Every button of the pointer is up now (the session paused: their own releases may
    /// never come); the pointer stays where it is.
    PointerReset,
    /// The pointer left every output (the nested host's pointer left the window).
    PointerLeft,
    DeviceAdded(DeviceInfo),
    DeviceRemoved(DeviceId),
    /// The lid of a laptop closed, say. The backend keeps the switches.
    Switch(switch::SwitchTurned),
}

/// One key as the keyboard filter sees it, after xkb took it into account.
#[derive(Copy, Clone, Debug)]
pub(crate) struct KeyInput<'a> {
    pub(crate) code: Keycode,
    pub(crate) pressed: bool,
    /// The modifiers held (before this key, for a modifier key itself).
    pub(crate) mods: Mods,
    /// The keysyms with the held modifiers applied.
    pub(crate) syms: &'a [Keysym],
    /// The keysyms of the first shift level.
    pub(crate) raw_syms: &'a [Keysym],
    /// When the app handled it: the repeat of a binding counts from its press.
    pub(crate) time: MonoTime,
}
