// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's wrot in 2D (m4-plan E16): Ctrl+Super and the right button on a window turn it
//! about its middle as the pointer goes around that middle; the pointer within
//! `reset_radius` (25 logical pixels) of the middle straightens it. Ctrl+Super+R straightens
//! every window; `"wrot-reset-one"` the focused one, on no keys by default: Wayfire's Super+R
//! is the launcher's Mod+R here (J-1167; bindings of `config::bindings`). A straight window
//! is drawn as it is again (ADR-027 decision 2); a turned one is still hit where its frame
//! rests (decision 5).
//!
//! Wayfire's `sensitivity` (24) is the 3D mode's (Shift+Super, E16b): the 2D turn follows
//! the pointer's angle as it is (推論 from its behaviour; J-1166).

use koke_geom::{GlobalLogical, Point, Rect};

use crate::app::State;
use crate::app::focus::{FocusTarget, Hit};
use crate::wm::WindowId;

/// The right button (linux/input-event-codes.h): with Ctrl and Super, it turns a window.
const BTN_RIGHT: u32 = 0x111;

/// Wayfire's `reset_radius`: within it of a turned window's middle, the pointer straightens
/// the window.
pub(super) const RESET_RADIUS: f64 = 25.0;

/// One drag of wrot: the window it turns and where the pointer was.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Turn {
    pub(crate) window: WindowId,
    pub(crate) last: Point<f64, GlobalLogical>,
}

/// The rotation of a window whose frame rests at `rest` and is turned by `rotation`, after
/// the pointer went from `from` to `to`: turned on by the angle the pointer swept about the
/// frame's middle (clockwise positive), or straight within [`RESET_RADIUS`] of the middle.
pub(super) fn turned(
    rotation: f64,
    rest: Rect<f64, GlobalLogical>,
    from: Point<f64, GlobalLogical>,
    to: Point<f64, GlobalLogical>,
) -> f64 {
    let middle = (
        rest.left() + rest.width() / 2.0,
        rest.top() + rest.height() / 2.0,
    );
    let (bx, by) = (to.x() - middle.0, to.y() - middle.1);
    if bx.hypot(by) < RESET_RADIUS {
        return 0.0;
    }
    let (ax, ay) = (from.x() - middle.0, from.y() - middle.1);
    if ax == 0.0 && ay == 0.0 {
        return rotation;
    }
    rotation + (ax * by - ay * bx).atan2(ax * bx + ay * by)
}

impl State {
    /// The press of `button`: the right one with Ctrl and Super held (and neither Alt nor
    /// Shift) on a window starts turning it; anything else is no turn.
    pub(super) fn begin_turn(&mut self, button: u32) -> Option<Turn> {
        let mods = self.seat.keyboard.modifier_state();
        if button != BTN_RIGHT || !(mods.ctrl && mods.logo) || mods.alt || mods.shift {
            return None;
        }
        Some(Turn {
            window: self.window_under_pointer()?,
            last: self.pointer_location(),
        })
    }

    /// The pointer of `turn` went to `at`: the window turns on. Whether it still exists.
    pub(super) fn turn_to(&mut self, turn: &mut Turn, at: Point<f64, GlobalLogical>) -> bool {
        let Some(rest) = self.windows.rect(turn.window) else {
            return false;
        };
        let rotation = turned(self.fx.rotation(turn.window), rest, turn.last, at);
        turn.last = at;
        if rotation != self.fx.rotation(turn.window) {
            self.fx.set_rotation(turn.window, rotation);
            self.redraw_moved();
        }
        true
    }

    /// wrot's reset: every window (`all`) or the focused one is straight again.
    pub(crate) fn straighten(&mut self, all: bool) {
        if all {
            self.fx.straighten_all();
        } else if let Some(id) = self.windows.focus() {
            self.fx.set_rotation(id, 0.0);
        }
        self.redraw_moved();
    }

    /// The window under the pointer, if any (its surfaces or its decoration).
    fn window_under_pointer(&self) -> Option<WindowId> {
        match self.hit(self.pointer_location()) {
            Some(Hit::Surface {
                target: FocusTarget::Window(id),
                ..
            })
            | Some(Hit::Decoration(id, _)) => Some(id),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, PI};

    use koke_geom::{GlobalLogical, Point, Rect, Size};

    use super::turned;

    fn rest() -> Rect<f64, GlobalLogical> {
        Rect::new(
            Point::new(100.0, 100.0),
            Size::new(200.0, 100.0).expect("a size"),
        )
        .expect("a rect")
    }

    fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
        Point::new(x, y)
    }

    /// The frame's middle is (200, 150): a quarter turn of the pointer around it, clockwise
    /// on the screen, turns the window by π/2; back, by −π/2; on from a turned window, on.
    #[test]
    fn the_pointers_sweep_about_the_middle_turns_the_window() {
        let quarter = turned(0.0, rest(), at(300.0, 150.0), at(200.0, 250.0));
        assert!((quarter - FRAC_PI_2).abs() < 1e-12, "{quarter}");
        let back = turned(0.0, rest(), at(200.0, 250.0), at(300.0, 150.0));
        assert!((back + FRAC_PI_2).abs() < 1e-12, "{back}");
        let on = turned(1.0, rest(), at(300.0, 150.0), at(300.0, 250.0));
        assert!((on - (1.0 + PI / 4.0)).abs() < 1e-12, "{on}");
    }

    /// Within 25 logical pixels of the middle the window is straight; from there the pointer
    /// turns it again from straight.
    #[test]
    fn the_pointer_near_the_middle_straightens_the_window() {
        assert_eq!(turned(2.0, rest(), at(300.0, 150.0), at(215.0, 160.0)), 0.0);
        assert_eq!(turned(2.0, rest(), at(300.0, 150.0), at(224.9, 150.0)), 0.0);
        let again = turned(0.0, rest(), at(210.0, 150.0), at(200.0, 260.0));
        assert!((again - FRAC_PI_2).abs() < 1e-12, "{again}");
    }

    /// A pointer that starts on the middle sweeps no angle.
    #[test]
    fn a_sweep_from_the_middle_is_no_turn() {
        assert_eq!(turned(0.5, rest(), at(200.0, 150.0), at(300.0, 150.0)), 0.5);
    }
}

#[cfg(all(test, feature = "testkit"))]
mod l2_tests {
    use std::f64::consts::{FRAC_PI_2, PI};

    use crate::app::policy::bridge::Effect;
    use crate::config::ModContext;
    use crate::input::binding::ModKey;
    use crate::testkit::client::{SeatEvent, ShmContents, TestClient};
    use crate::testkit::fixture::Fixture;
    use crate::testkit::input_codes::{BTN_RIGHT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_R};
    use crate::wm::WindowId;
    use crate::wm::ops::WmOp;
    use koke_geom::{GlobalLogical, Point, Rect, Size};

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    /// A fixture with a window of `client` at (100, 100), 200x100 (its middle at (200, 150)).
    fn window_at_100(fixture: &mut Fixture, client: &mut TestClient) -> WindowId {
        fixture
            .map_toplevel_with(
                client,
                ShmContents::White {
                    width: 200,
                    height: 100,
                },
                |_, _| Ok(()),
            )
            .expect("a toplevel");
        let id = fixture.state().windows().focus().expect("the window");
        fixture.state_mut().apply_effect(Effect::Wm(WmOp::Place(
            id,
            rect(100.0, 100.0, 200.0, 100.0),
        )));
        fixture.roundtrip(client).expect("a roundtrip");
        client.take_seat_events();
        id
    }

    fn rotation(fixture: &mut Fixture, id: WindowId) -> f64 {
        fixture.state_mut().fx_mut().rotation(id)
    }

    fn scene_rotation(fixture: &mut Fixture) -> Option<f64> {
        let output = fixture.output_id();
        let scene = fixture.state_mut().scene_for(output);
        scene.windows[0].visual.as_ref().map(|v| v.rotation)
    }

    fn buttons(client: &TestClient) -> usize {
        client
            .seat_events()
            .iter()
            .filter(|e| matches!(e, SeatEvent::Button { .. }))
            .count()
    }

    /// m4-plan E16: Ctrl+Super and the right button on a window turn it about its middle as
    /// the pointer goes around it, a quarter turn clockwise for a quarter of the pointer's;
    /// the window stays where and as large as it was (no resize: Mod+right's), its client
    /// gets none of the drag's buttons, and the turn stops with the button. Ctrl+Super+R
    /// straightens it, and it is drawn as it is again.
    #[test]
    fn ctrl_super_and_the_right_button_turn_a_window_about_its_middle() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let id = window_at_100(&mut fixture, &mut client);

        fixture.pointer_at(290.0, 150.0);
        fixture.key(KEY_LEFTCTRL, true);
        fixture.key(KEY_LEFTMETA, true);
        fixture.button(BTN_RIGHT, true);
        fixture.pointer_at(270.0, 220.0);
        fixture.pointer_at(200.0, 250.0);
        let quarter = rotation(&mut fixture, id);
        assert!((quarter - FRAC_PI_2).abs() < 1e-9, "{quarter}");
        let drawn = scene_rotation(&mut fixture).expect("turned");
        assert!((drawn - FRAC_PI_2).abs() < 1e-9, "{drawn}");
        assert_eq!(
            fixture.state().windows().rect(id),
            Some(rect(100.0, 100.0, 200.0, 100.0)),
            "neither moved nor resized"
        );

        fixture.button(BTN_RIGHT, false);
        fixture.pointer_at(100.0, 150.0);
        let kept = rotation(&mut fixture, id);
        assert!((kept - FRAC_PI_2).abs() < 1e-9, "the turn ended: {kept}");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(buttons(&client), 0, "{:?}", client.seat_events());

        fixture.key(KEY_R, true);
        fixture.key(KEY_R, false);
        assert_eq!(rotation(&mut fixture, id), 0.0);
        assert_eq!(
            scene_rotation(&mut fixture),
            None,
            "straight: drawn as it is"
        );
        fixture.key(KEY_LEFTMETA, false);
        fixture.key(KEY_LEFTCTRL, false);
    }

    /// m4-plan E16: the pointer within reset_radius (25) of the middle straightens the
    /// window while it turns, and a turn on from there starts from straight; a drag that
    /// starts on no window turns nothing.
    #[test]
    fn the_pointer_near_the_middle_straightens_a_turning_window() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let id = window_at_100(&mut fixture, &mut client);

        fixture.pointer_at(290.0, 150.0);
        fixture.key(KEY_LEFTCTRL, true);
        fixture.key(KEY_LEFTMETA, true);
        fixture.button(BTN_RIGHT, true);
        fixture.pointer_at(200.0, 250.0);
        fixture.pointer_at(210.0, 150.0);
        assert_eq!(rotation(&mut fixture, id), 0.0, "within 25 of the middle");
        fixture.pointer_at(110.0, 150.0);
        let half = rotation(&mut fixture, id);
        assert!((half.abs() - PI).abs() < 1e-9, "{half}");
        fixture.button(BTN_RIGHT, false);

        fixture.state_mut().fx_mut().set_rotation(id, 0.0);
        fixture.pointer_at(600.0, 600.0);
        fixture.button(BTN_RIGHT, true);
        fixture.pointer_at(200.0, 250.0);
        fixture.button(BTN_RIGHT, false);
        assert_eq!(rotation(&mut fixture, id), 0.0, "pressed on no window");
        fixture.key(KEY_LEFTMETA, false);
        fixture.key(KEY_LEFTCTRL, false);
    }

    /// m4-plan E16: `"wrot-reset-one"` straightens the focused window only. By default
    /// Super+R is the launcher's (Mod+R with Mod as Super) and straightens nothing; bound to
    /// it (with Mod as Alt), it straightens (J-1167).
    #[test]
    fn wrots_reset_one_straightens_the_focused_window() {
        for (mod_key, straightens) in [(ModKey::Alt, true), (ModKey::Super, false)] {
            let dir = tempfile::tempdir().expect("a directory");
            if straightens {
                std::fs::write(
                    dir.path().join("config.toml"),
                    "[bindings]\nmod = \"alt\"\n\"Super+R\" = \"wrot-reset-one\"\n",
                )
                .expect("a configuration");
            }
            let mut fixture = Fixture::new().expect("a fixture");
            fixture.state_mut().start_config(
                Some(dir.path().to_owned()),
                ModContext::Nested { host_mod: mod_key },
            );
            let mut client = fixture.connect().expect("a client");
            let behind = window_at_100(&mut fixture, &mut client);
            let focused = window_at_100(&mut fixture, &mut client);
            assert_eq!(fixture.state().windows().focus(), Some(focused));
            for id in [behind, focused] {
                fixture.state_mut().fx_mut().set_rotation(id, 1.0);
            }

            fixture.key(KEY_LEFTMETA, true);
            fixture.key(KEY_R, true);
            fixture.key(KEY_R, false);
            fixture.key(KEY_LEFTMETA, false);
            let expected = if straightens { 0.0 } else { 1.0 };
            assert_eq!(rotation(&mut fixture, focused), expected, "{mod_key:?}");
            assert_eq!(rotation(&mut fixture, behind), 1.0, "{mod_key:?}");
        }
    }
}
