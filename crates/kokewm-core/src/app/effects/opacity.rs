// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's alpha (m4-plan E15): Alt+Super and the wheel over a window change how opaque it
//! shows, down to `min_value` (0.1) and back up to whole, where it is drawn as it is again.

use crate::app::State;
use crate::app::focus::{FocusTarget, Hit};
use crate::input::AxisFrame;

/// Wayfire's `min_value`: the least opacity the wheel leaves a window.
const MIN_OPACITY: f64 = 0.1;

/// How much opacity a logical pixel of scroll takes (Wayfire's alpha: 0.003; 推論 from its
/// source, 0.045 a wheel click).
const PER_PIXEL: f64 = 0.003;

impl State {
    /// A scroll `frame`: with Alt and Super held (and neither Ctrl nor Shift) over a window,
    /// it changes the window's opacity and no client gets it (true); otherwise it is the
    /// clients' (false). Down takes opacity away, to [`MIN_OPACITY`]; up gives it back, to
    /// whole (Wayfire's: one past whole is whole).
    pub(crate) fn opacity_wheel(&mut self, frame: &AxisFrame) -> bool {
        let mods = self.seat.keyboard.modifier_state();
        if !(mods.alt && mods.logo) || mods.ctrl || mods.shift {
            return false;
        }
        if self.session_locked() || self.mode_owns_pointer() {
            return false;
        }
        let id = match self.hit(self.pointer_location()) {
            Some(Hit::Surface {
                target: FocusTarget::Window(id),
                ..
            })
            | Some(Hit::Decoration(id, _)) => id,
            _ => return false,
        };
        let delta = frame.value[1];
        if delta != 0.0 {
            let opacity = self.fx.opacity(id) - delta * PER_PIXEL;
            let opacity = if opacity >= 1.0 {
                1.0
            } else {
                opacity.max(MIN_OPACITY)
            };
            self.fx.set_opacity(id, opacity);
            self.redraw_moved();
        }
        true
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use crate::input::{AxisFrame, AxisSource, InputEvent};
    use crate::testkit::client::SeatEvent;
    use crate::testkit::fixture::Fixture;
    use crate::testkit::input_codes::{KEY_LEFTALT, KEY_LEFTMETA};
    use crate::wm::WindowId;

    /// One wheel click down (towards the user): 15 logical pixels.
    fn wheel(fixture: &mut Fixture, clicks: i32) {
        for _ in 0..clicks.abs() {
            fixture.inject(InputEvent::PointerAxis(AxisFrame {
                source: AxisSource::Wheel,
                relative_direction: [smithay::backend::input::AxisRelativeDirection::Identical; 2],
                value: [0.0, 15.0 * f64::from(clicks.signum())],
                v120: [0, 120 * clicks.signum()],
                stop: [false, false],
                time_us: 5_000,
            }));
        }
    }

    fn opacity(fixture: &mut Fixture, id: WindowId) -> f64 {
        fixture.state_mut().fx_mut().opacity(id)
    }

    /// m4-plan E15: Alt+Super+wheel over a window takes 0.003 of its opacity per pixel
    /// scrolled down (Wayfire's), down to 0.1; scrolled up, back to whole, where the window is
    /// its plain surfaces again. Its client gets none of those scrolls; without the
    /// modifiers it gets them.
    #[test]
    fn alt_super_and_the_wheel_change_a_windows_opacity_down_to_a_tenth() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let id = fixture.state().windows().focus().expect("the window");
        let output = fixture.output_id();
        fixture.pointer_at(10.0, 10.0);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.take_seat_events();

        fixture.key(KEY_LEFTALT, true);
        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, 1);
        assert!((opacity(&mut fixture, id) - (1.0 - 0.045)).abs() < 1e-9);
        wheel(&mut fixture, 100);
        assert_eq!(opacity(&mut fixture, id), 0.1, "it stops at min_value");
        let scene = fixture.state_mut().scene_for(output);
        assert_eq!(scene.windows[0].visual.as_ref().map(|v| v.alpha), Some(0.1));

        wheel(&mut fixture, -100);
        assert_eq!(opacity(&mut fixture, id), 1.0);
        let scene = fixture.state_mut().scene_for(output);
        assert!(scene.windows[0].visual.is_none(), "whole: drawn as it is");
        fixture.key(KEY_LEFTMETA, false);
        fixture.key(KEY_LEFTALT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            !client
                .seat_events()
                .iter()
                .any(|e| matches!(e, SeatEvent::Axis { .. })),
            "{:?}",
            client.seat_events()
        );

        fixture.key(KEY_LEFTALT, true);
        wheel(&mut fixture, 1);
        fixture.key(KEY_LEFTALT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        // (Super alone is the screen zoom's: m4-plan E18.)
        assert_eq!(opacity(&mut fixture, id), 1.0, "Alt alone is not alpha's");
        assert!(
            client
                .seat_events()
                .iter()
                .any(|e| matches!(e, SeatEvent::Axis { .. })),
            "{:?}",
            client.seat_events()
        );
    }
}
