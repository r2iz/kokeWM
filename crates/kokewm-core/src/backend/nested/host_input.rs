// SPDX-License-Identifier: GPL-3.0-or-later
//! The host seat's input as kokeWM's own [`InputEvent`]s (m2-plan 3.1, 4.10). Pure: the
//! protocol layer (`host.rs`) decodes the host's keyboard, pointer and gesture events and
//! hands them over here.
//!
//! - Keys keep their evdev codes (as xkb keycodes, + 8); kokeWM reads them with its own xkb
//!   configuration, so the host's keymap and modifiers are not used.
//! - The keyboard's `enter` is [`InputEvent::KeyboardReset`] with the keys held, and its
//!   `leave` the same with none; the pointer's `enter` is a motion to its position, and its
//!   `leave` [`InputEvent::PointerLeft`]. A leave without a focus is nothing, so the second
//!   `leave` sway sends for the same surface when a device goes is harmless.
//! - A pointer frame's scroll becomes one [`InputEvent::PointerAxis`] at the frame's end.
//! - The host's relative motions (zwp_relative_pointer_v1, which comes before its
//!   `wl_pointer.motion`) are [`InputEvent::PointerRelative`]: they tell kokeWM's clients how
//!   the device moved, the position coming with the motion. Mapped like positions, without
//!   the offset.

use koke_geom::{GlobalLogical, OutputLogical, Point, Scale120};
use smithay::backend::input::AxisRelativeDirection;
use smithay::input::keyboard::Keycode;

use super::geometry::HostGeometry;
use crate::input::{AxisFrame, AxisSource, GestureEvent, InputEvent, KeySource, OutputId};

/// The difference between an evdev code and an xkb keycode.
const XKB_KEYCODE_OFFSET: u32 = 8;

/// Where the host window's surface positions are on kokeWM's output: the host window shows
/// the whole output, scaled into its logical size by the viewport.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct PointerSpace {
    output: OutputId,
    /// The output's size in physical pixels (the host buffer's), per axis.
    buffer_px: [f64; 2],
    /// The window's logical size times the output scale, per axis: a surface-local
    /// position times `buffer_px / window_px` is an output logical position.
    window_px: [f64; 2],
}

impl PointerSpace {
    /// The space of `output`, whose buffer is shown in the host window of `host` and whose
    /// scale is `output_scale`.
    pub(crate) fn new(output: OutputId, host: &HostGeometry, output_scale: Scale120) -> Self {
        let scale = output_scale.as_f64();
        Self {
            output,
            buffer_px: [host.buffer_px.w(), host.buffer_px.h()].map(f64::from),
            window_px: [host.host_logical.w(), host.host_logical.h()]
                .map(|edge| f64::from(edge) * scale),
        }
    }

    /// The output position of the surface-local position (`x`, `y`).
    fn map(&self, x: f64, y: f64) -> Point<f64, OutputLogical> {
        let axis = |v: f64, i: usize| v * self.buffer_px[i] / self.window_px[i];
        Point::new(axis(x, 0), axis(y, 1))
    }

    fn delta(&self, dx: f64, dy: f64) -> Point<f64, GlobalLogical> {
        let delta = self.map(dx, dy);
        Point::new(delta.x(), delta.y())
    }
}

/// The host protocol permits just one gesture at a time on a pointer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum HostGesture {
    Swipe,
    Pinch,
    Hold,
}

/// A scroll axis, as the host names it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScrollAxis {
    Horizontal,
    Vertical,
}

impl ScrollAxis {
    /// The axis's place in [`AxisFrame`]'s pairs (horizontal first).
    fn index(self) -> usize {
        match self {
            Self::Horizontal => 0,
            Self::Vertical => 1,
        }
    }
}

/// The scroll of the pointer frame that has not ended yet.
#[derive(Clone, Debug, Default, PartialEq)]
struct PendingScroll {
    source: Option<AxisSource>,
    relative_direction: [Option<AxisRelativeDirection>; 2],
    value: [f64; 2],
    v120: [i32; 2],
    stop: [bool; 2],
    time_us: Option<u64>,
}

impl PendingScroll {
    /// The frame of this scroll; without a source, wheel steps make it a wheel's.
    fn into_frame(self, fallback_time_us: u64) -> AxisFrame {
        let stepped = self.v120 != [0, 0];
        AxisFrame {
            source: self.source.unwrap_or(if stepped {
                AxisSource::Wheel
            } else {
                AxisSource::Continuous
            }),
            relative_direction: self
                .relative_direction
                .map(|d| d.unwrap_or(AxisRelativeDirection::Identical)),
            value: self.value,
            v120: self.v120,
            stop: self.stop,
            time_us: self.time_us.unwrap_or(fallback_time_us),
        }
    }
}

/// The host seat's input, translated and queued until the app takes it.
#[derive(Debug, Default)]
pub(crate) struct HostInput {
    events: Vec<InputEvent>,
    space: Option<PointerSpace>,
    keyboard_focused: bool,
    pointer_focused: bool,
    gesture: Option<HostGesture>,
    scroll: Option<PendingScroll>,
    /// The host's latest event time, for the events that come without one (`enter`).
    last_time_us: u64,
}

impl HostInput {
    /// Where pointer positions go from now on. Until it is set, positions are dropped.
    pub(crate) fn set_pointer_space(&mut self, space: PointerSpace) {
        self.space = Some(space);
    }

    /// Takes the queued input.
    pub(crate) fn drain(&mut self) -> std::vec::Drain<'_, InputEvent> {
        self.events.drain(..)
    }

    /// Input is queued.
    pub(crate) fn has_pending(&self) -> bool {
        !self.events.is_empty()
    }

    /// The keyboard entered the window with `keys` (evdev codes) held.
    pub(crate) fn keyboard_entered(&mut self, keys: &[u32]) {
        self.keyboard_focused = true;
        let held = keys.iter().filter_map(|&key| keycode(key)).collect();
        self.events.push(InputEvent::KeyboardReset { held });
    }

    /// The keyboard left the window, or went away while it was there.
    pub(crate) fn keyboard_left(&mut self) {
        if std::mem::take(&mut self.keyboard_focused) {
            self.events
                .push(InputEvent::KeyboardReset { held: Vec::new() });
        }
    }

    /// A key (evdev code) was pressed or released at `time_ms` (the host's clock).
    pub(crate) fn key(&mut self, time_ms: u32, key: u32, pressed: bool) {
        let time_us = self.time(time_ms);
        let Some(code) = keycode(key).filter(|_| self.keyboard_focused) else {
            return;
        };
        self.events.push(InputEvent::Key {
            code,
            pressed,
            time_us,
            source: KeySource::Physical,
        });
    }

    /// The pointer entered the window at the surface-local (`x`, `y`).
    pub(crate) fn pointer_entered(&mut self, x: f64, y: f64) {
        self.pointer_focused = true;
        self.scroll = None;
        let time_us = self.last_time_us;
        self.move_to(x, y, time_us);
    }

    /// The pointer left the window, or went away while it was there.
    pub(crate) fn pointer_left(&mut self) {
        self.scroll = None;
        self.finish_gesture(true, self.last_time_us);
        if std::mem::take(&mut self.pointer_focused) {
            self.events.push(InputEvent::PointerLeft);
        }
    }

    /// The device moved by the surface-local (`dx`, `dy`), (`dx_unaccel`, `dy_unaccel`)
    /// before the host's acceleration, at `time_us` (the host's clock).
    pub(crate) fn relative_motion(
        &mut self,
        time_us: u64,
        dx: f64,
        dy: f64,
        dx_unaccel: f64,
        dy_unaccel: f64,
    ) {
        self.last_time_us = time_us;
        let Some(space) = self.space.filter(|_| self.pointer_focused) else {
            return;
        };
        self.events.push(InputEvent::PointerRelative {
            delta: space.delta(dx, dy),
            unaccel: space.delta(dx_unaccel, dy_unaccel),
            time_us,
        });
    }

    pub(super) fn gesture_begin(&mut self, kind: HostGesture, time_ms: u32, fingers: u32) {
        if !self.pointer_focused || self.space.is_none() {
            return;
        }
        let time_us = self.time(time_ms);
        self.finish_gesture(true, time_us);
        self.gesture = Some(kind);
        self.events.push(InputEvent::Gesture(match kind {
            HostGesture::Swipe => GestureEvent::SwipeBegin { fingers, time_us },
            HostGesture::Pinch => GestureEvent::PinchBegin { fingers, time_us },
            HostGesture::Hold => GestureEvent::HoldBegin { fingers, time_us },
        }));
    }

    pub(super) fn swipe_update(&mut self, time_ms: u32, dx: f64, dy: f64) {
        if let (Some(HostGesture::Swipe), Some(space)) = (self.gesture, self.space) {
            let time_us = self.time(time_ms);
            self.events
                .push(InputEvent::Gesture(GestureEvent::SwipeUpdate {
                    delta: space.delta(dx, dy),
                    time_us,
                }));
        }
    }

    pub(super) fn pinch_update(
        &mut self,
        time_ms: u32,
        dx: f64,
        dy: f64,
        scale: f64,
        rotation: f64,
    ) {
        if let (Some(HostGesture::Pinch), Some(space)) = (self.gesture, self.space) {
            let time_us = self.time(time_ms);
            self.events
                .push(InputEvent::Gesture(GestureEvent::PinchUpdate {
                    delta: space.delta(dx, dy),
                    scale,
                    rotation,
                    time_us,
                }));
        }
    }

    pub(super) fn gesture_end(&mut self, kind: HostGesture, time_ms: u32, cancelled: bool) {
        if self.gesture == Some(kind) {
            let time_us = self.time(time_ms);
            self.finish_gesture(cancelled, time_us);
        }
    }

    fn finish_gesture(&mut self, cancelled: bool, time_us: u64) {
        let Some(kind) = self.gesture.take() else {
            return;
        };
        self.events.push(InputEvent::Gesture(match kind {
            HostGesture::Swipe => GestureEvent::SwipeEnd { cancelled, time_us },
            HostGesture::Pinch => GestureEvent::PinchEnd { cancelled, time_us },
            HostGesture::Hold => GestureEvent::HoldEnd { cancelled, time_us },
        }));
    }

    /// The pointer moved to the surface-local (`x`, `y`).
    pub(crate) fn motion(&mut self, time_ms: u32, x: f64, y: f64) {
        let time_us = self.time(time_ms);
        if self.pointer_focused {
            self.move_to(x, y, time_us);
        }
    }

    /// A button (evdev code) was pressed or released.
    pub(crate) fn button(&mut self, time_ms: u32, button: u32, pressed: bool) {
        let time_us = self.time(time_ms);
        if self.pointer_focused {
            self.events.push(InputEvent::PointerButton {
                button,
                pressed,
                time_us,
            });
        }
    }

    /// The source of this frame's scroll.
    pub(crate) fn axis_source(&mut self, source: AxisSource) {
        if let Some(scroll) = self.scroll_mut() {
            scroll.source = Some(source);
        }
    }

    /// Physical motion relative to the next scroll on this axis.
    pub(crate) fn axis_direction(&mut self, axis: ScrollAxis, direction: AxisRelativeDirection) {
        if let Some(scroll) = self.scroll_mut() {
            scroll.relative_direction[axis.index()] = Some(direction);
        }
    }

    /// This frame scrolls `axis` by `value` logical pixels.
    pub(crate) fn axis(&mut self, time_ms: u32, axis: ScrollAxis, value: f64) {
        let time_us = self.time(time_ms);
        if let Some(scroll) = self.scroll_mut() {
            scroll.value[axis.index()] += value;
            scroll.time_us = Some(time_us);
        }
    }

    /// This frame scrolls `axis` by `v120` 120ths of a wheel step (`axis_value120`, or
    /// `axis_discrete` times 120).
    pub(crate) fn axis_v120(&mut self, axis: ScrollAxis, v120: i32) {
        if let Some(scroll) = self.scroll_mut() {
            let total = &mut scroll.v120[axis.index()];
            *total = total.saturating_add(v120);
        }
    }

    /// The scroll on `axis` stopped.
    pub(crate) fn axis_stop(&mut self, time_ms: u32, axis: ScrollAxis) {
        let time_us = self.time(time_ms);
        if let Some(scroll) = self.scroll_mut() {
            scroll.stop[axis.index()] = true;
            scroll.time_us = Some(time_us);
        }
    }

    /// The pointer frame ended: its scroll, if any, is one event.
    pub(crate) fn frame(&mut self) {
        if let Some(scroll) = self.scroll.take() {
            let frame = scroll.into_frame(self.last_time_us);
            self.events.push(InputEvent::PointerAxis(frame));
        }
    }

    /// The scroll of the current frame, while the pointer is on the window.
    fn scroll_mut(&mut self) -> Option<&mut PendingScroll> {
        self.pointer_focused
            .then(|| self.scroll.get_or_insert_default())
    }

    fn move_to(&mut self, x: f64, y: f64, time_us: u64) {
        let Some(space) = self.space else {
            tracing::debug!("a host pointer position before the output exists; dropped");
            return;
        };
        self.events.push(InputEvent::PointerMotionAbsolute {
            output: space.output,
            at: space.map(x, y),
            time_us,
        });
    }

    /// The host's `time_ms` in microseconds, which becomes the latest time.
    fn time(&mut self, time_ms: u32) -> u64 {
        self.last_time_us = u64::from(time_ms) * 1000;
        self.last_time_us
    }
}

/// The xkb keycode of the evdev code `key`; none for a code too large to be one.
fn keycode(key: u32) -> Option<Keycode> {
    key.checked_add(XKB_KEYCODE_OFFSET).map(Keycode::new)
}

#[cfg(test)]
mod tests {
    use koke_geom::{OutputLogical, Point, Scale120, Size};

    use super::{HostInput, PointerSpace, ScrollAxis};
    use crate::backend::nested::geometry::HostGeometry;
    use crate::input::{AxisFrame, AxisSource, InputEvent, OutputId};

    const OUTPUT: OutputId = OutputId(3);

    fn geometry(w: i32, h: i32, scale: u32) -> HostGeometry {
        HostGeometry::derive(
            Size::<i32, OutputLogical>::new(w, h).unwrap(),
            Scale120::from_wire(scale).unwrap(),
            8192,
        )
        .unwrap()
    }

    fn entered(space: PointerSpace) -> HostInput {
        let mut input = HostInput::default();
        input.set_pointer_space(space);
        input.pointer_entered(0.0, 0.0);
        input.drain();
        input
    }

    fn moved_to(space: PointerSpace, x: f64, y: f64) -> Point<f64, OutputLogical> {
        let mut input = entered(space);
        input.motion(1, x, y);
        match input.drain().collect::<Vec<_>>()[..] {
            [InputEvent::PointerMotionAbsolute { output, at, .. }] => {
                assert_eq!(output, OUTPUT);
                at
            }
            ref other => panic!("one motion expected, got {other:?}"),
        }
    }

    #[test]
    fn following_the_host_scale_the_window_and_the_output_share_their_positions() {
        let space = PointerSpace::new(
            OUTPUT,
            &geometry(1280, 720, 180),
            Scale120::from_wire(180).unwrap(),
        );
        assert_eq!(moved_to(space, 640.5, 360.25), Point::new(640.5, 360.25));
    }

    #[test]
    fn a_fixed_scale_spreads_or_shrinks_the_positions() {
        let host = geometry(1280, 720, 180);
        let at_one = PointerSpace::new(OUTPUT, &host, Scale120::ONE);
        assert_eq!(moved_to(at_one, 100.0, 10.0), Point::new(150.0, 15.0));
        let at_three = PointerSpace::new(OUTPUT, &host, Scale120::from_wire(360).unwrap());
        assert_eq!(moved_to(at_three, 100.0, 10.0), Point::new(50.0, 5.0));
    }

    #[test]
    fn a_window_too_large_for_its_buffer_maps_through_the_buffer() {
        // 6000x10 at 2.0 is 12000x20 px, fitted into 8192x14: the output is that buffer.
        let space = PointerSpace::new(OUTPUT, &geometry(6000, 10, 240), Scale120::ONE);
        let at = moved_to(space, 6000.0, 10.0);
        assert_eq!(at, Point::new(8192.0, 14.0));
    }

    #[test]
    fn a_relative_motion_spreads_like_the_positions_and_needs_the_pointer_on_the_window() {
        let host = geometry(1280, 720, 180);
        let mut input = entered(PointerSpace::new(OUTPUT, &host, Scale120::ONE));
        input.relative_motion(5_000_123, 10.0, -4.0, 8.0, -2.0);
        assert_eq!(
            input.drain().collect::<Vec<_>>(),
            [InputEvent::PointerRelative {
                delta: Point::new(15.0, -6.0),
                unaccel: Point::new(12.0, -3.0),
                time_us: 5_000_123,
            }]
        );

        input.pointer_left();
        input.drain();
        input.relative_motion(5_000_200, 1.0, 1.0, 1.0, 1.0);
        assert_eq!(input.drain().collect::<Vec<_>>(), []);
    }

    #[test]
    fn positions_before_the_output_exists_are_dropped() {
        let mut input = HostInput::default();
        input.pointer_entered(1.0, 1.0);
        input.motion(2, 3.0, 3.0);
        input.button(3, 272, true);
        assert_eq!(
            input.drain().collect::<Vec<_>>(),
            [InputEvent::PointerButton {
                button: 272,
                pressed: true,
                time_us: 3_000
            }]
        );
    }

    #[test]
    fn a_frame_with_only_a_stop_ends_a_finger_scroll() {
        let space = PointerSpace::new(OUTPUT, &geometry(100, 100, 120), Scale120::ONE);
        let mut input = entered(space);
        input.axis_source(AxisSource::Finger);
        input.axis_stop(42, ScrollAxis::Vertical);
        input.frame();
        input.frame();
        assert_eq!(
            input.drain().collect::<Vec<_>>(),
            [InputEvent::PointerAxis(AxisFrame {
                source: AxisSource::Finger,
                relative_direction: [super::AxisRelativeDirection::Identical; 2],
                value: [0.0, 0.0],
                v120: [0, 0],
                stop: [false, true],
                time_us: 42_000,
            })],
            "one event per frame with a scroll"
        );
    }

    #[test]
    fn input_outside_the_window_is_dropped() {
        let mut input = HostInput::default();
        input.key(1, 30, true);
        input.button(2, 272, true);
        input.axis(3, ScrollAxis::Vertical, 15.0);
        input.frame();
        input.keyboard_left();
        input.pointer_left();
        assert_eq!(input.drain().collect::<Vec<_>>(), []);
    }

    #[test]
    fn a_key_code_too_large_for_xkb_is_dropped() {
        let mut input = HostInput::default();
        input.keyboard_entered(&[u32::MAX, 30]);
        input.key(1, u32::MAX - 1, true);
        assert_eq!(
            input.drain().collect::<Vec<_>>(),
            [InputEvent::KeyboardReset {
                held: vec![smithay::input::keyboard::Keycode::new(38)]
            }]
        );
    }
}
