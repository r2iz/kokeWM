// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's wrot (m4-plan E16, E16b). Ctrl+Super and the right button turn a window about
//! its middle. Moving within 25 logical pixels of the middle resets only the 2D angle.
//! Shift+Super and the right button tilt it by the pointer's horizontal and vertical travel.
//! The press chooses the mode for the whole drag.
//!
//! Ctrl+Super+R (`"wrot-reset-one"`) clears both rotations for the focused window.
//! `"wrot-reset"` clears them for every window. Pointer hits follow both turns (ADR-027 decision 5).

use koke_geom::{GlobalLogical, Point, Rect};

use crate::app::State;
use crate::app::focus::{FocusTarget, Hit};
use crate::wm::WindowId;

/// The right button (linux/input-event-codes.h).
const BTN_RIGHT: u32 = 0x111;

const TILT_DEGREES_PER_PIXEL: f64 = 0.4;

/// Wayfire's `reset_radius` for the 2D angle, in logical pixels.
pub(super) const RESET_RADIUS: f64 = 25.0;

#[derive(Copy, Clone, Debug, PartialEq)]
enum TurnMode {
    Rotate,
    Tilt,
}

/// One drag of wrot.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Turn {
    window: WindowId,
    mode: TurnMode,
    last: Point<f64, GlobalLogical>,
}

impl Turn {
    /// Whether it turns window `id`.
    pub(super) fn is_of(&self, id: WindowId) -> bool {
        self.window == id
    }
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
    /// Super and exactly one of Ctrl and Shift select the right button's turn.
    pub(super) fn begin_turn(&mut self, button: u32) -> Option<Turn> {
        let mods = self.seat.keyboard.modifier_state();
        if button != BTN_RIGHT || !mods.logo || mods.alt {
            return None;
        }
        let mode = match (mods.ctrl, mods.shift) {
            (true, false) => TurnMode::Rotate,
            (false, true) => TurnMode::Tilt,
            _ => return None,
        };
        Some(Turn {
            window: self.window_under_pointer()?,
            mode,
            last: self.pointer_location(),
        })
    }

    /// The pointer of `turn` went to `at`: the window turns on. Whether it still exists.
    pub(super) fn turn_to(
        &mut self,
        turn: &mut Turn,
        at: Point<f64, GlobalLogical>,
        delta: Option<Point<f64, GlobalLogical>>,
    ) -> bool {
        let Some(rest) = self.windows.rect(turn.window) else {
            return false;
        };
        let from = std::mem::replace(&mut turn.last, at);
        match turn.mode {
            TurnMode::Rotate => {
                let before = self.fx.rotation(turn.window);
                let rotation = turned(before, rest, from, at);
                if rotation == before {
                    return true;
                }
                self.fx.set_rotation(turn.window, rotation);
            }
            TurnMode::Tilt => {
                let before = self.fx.tilt(turn.window);
                let delta =
                    delta.unwrap_or_else(|| Point::new(at.x() - from.x(), at.y() - from.y()));
                let yaw = delta.x() * TILT_DEGREES_PER_PIXEL;
                let pitch = -delta.y() * TILT_DEGREES_PER_PIXEL;
                let tilt = before.rotated(yaw.to_radians(), pitch.to_radians());
                if tilt == before {
                    return true;
                }
                self.fx.set_tilt(turn.window, tilt);
            }
        }
        self.redraw_moved();
        true
    }

    /// wrot's reset: every window (`all`) or the focused one is straight again, but for those
    /// an agent has.
    pub(crate) fn straighten(&mut self, all: bool) {
        let ids = if all {
            self.fx.turned()
        } else {
            self.windows.focus().into_iter().collect()
        };
        for id in ids {
            if !self.agent_blocked(id) {
                self.fx.straighten(id);
            }
        }
        self.straighten_resize();
        self.refresh_pointer();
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

    use crate::app::State;
    use crate::app::agent::{Action, Decision, Scope};
    use crate::app::policy::bridge::Effect;
    use crate::config::ModContext;
    use crate::fx::Tilt;
    use crate::input::binding::ModKey;
    use crate::testkit::client::{ClientToplevel, SeatEvent, ShmContents, TestClient};
    use crate::testkit::fixture::Fixture;
    use crate::testkit::input_codes::{
        BTN_LEFT, BTN_RIGHT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_R,
    };
    use crate::wm::WindowId;
    use crate::wm::ops::WmOp;
    use koke_geom::{GlobalLogical, Point, Rect, Size};

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    /// A fixture with a window of `client` at (100, 100), 200x100 (its middle at (200, 150)).
    fn window_at_100(fixture: &mut Fixture, client: &mut TestClient) -> WindowId {
        toplevel_at_100(fixture, client).1
    }

    /// [`window_at_100`], with its client's toplevel.
    fn toplevel_at_100(
        fixture: &mut Fixture,
        client: &mut TestClient,
    ) -> (ClientToplevel, WindowId) {
        let toplevel = fixture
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
        (toplevel, id)
    }

    fn rotation(fixture: &mut Fixture, id: WindowId) -> f64 {
        fixture.state_mut().fx_mut().rotation(id)
    }

    fn tilt(fixture: &mut Fixture, id: WindowId) -> Tilt {
        fixture.state_mut().fx_mut().tilt(id)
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

    #[test]
    fn a_tilted_window_delivers_perspective_correct_clicks_and_drags() {
        let mut fixture = Fixture::new().unwrap();
        let mut client = fixture.connect().unwrap();
        let id = window_at_100(&mut fixture, &mut client);
        let tilt = Tilt::default().rotated(PI / 3.0, 0.0);
        fixture.state_mut().fx_mut().set_tilt(id, tilt);
        let output = fixture.output_id();
        let scene = fixture.state_mut().scene_for(output);
        let plane = scene.windows[0].visual.as_ref().unwrap().projection();
        let at = plane.map(Point::new(120.0, 106.0)).unwrap();
        assert!(at.y() < 100.0, "the near edge extends past the old frame");
        fixture.pointer_at(at.x(), at.y());
        fixture.button(BTN_LEFT, true);
        fixture.roundtrip(&mut client).unwrap();
        assert_eq!(buttons(&client), 1);
        assert_local(&client, 20.0, 6.0);

        let out = plane.map(Point::new(320.0, 145.0)).unwrap();
        fixture.pointer_at(out.x(), out.y());
        fixture.roundtrip(&mut client).unwrap();
        assert_local(&client, 220.0, 45.0);
        // Past the vanishing line there is no point on the forward plane.
        fixture.pointer_at(620.0, 150.0);
        fixture.roundtrip(&mut client).unwrap();
        assert_local(&client, 220.0, 45.0);
        fixture.pointer_at(200.0, 150.0);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).unwrap();
        assert_local(&client, 100.0, 50.0);
        assert_eq!(buttons(&client), 2);
    }

    fn assert_local(client: &TestClient, x: f64, y: f64) {
        let (_, (u, v)) = client.pointer_position().expect("a pointer on the client");
        // Wayland coordinates have eight fractional bits.
        assert!(
            (x - u).abs() <= 1.0 / 256.0 && (y - v).abs() <= 1.0 / 256.0,
            "{u}, {v}"
        );
    }

    #[test]
    fn the_back_of_a_window_is_clickable_after_a_combined_turn() {
        let mut fixture = Fixture::new().unwrap();
        let mut client = fixture.connect().unwrap();
        let id = window_at_100(&mut fixture, &mut client);
        fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_2);
        fixture
            .state_mut()
            .fx_mut()
            .set_tilt(id, Tilt::default().rotated(PI, 0.0));
        fixture.click(190.0, 210.0);
        fixture.roundtrip(&mut client).unwrap();
        assert_local(&client, 40.0, 60.0);
        assert_eq!(buttons(&client), 2);
    }

    #[test]
    fn a_tilt_exposes_the_window_behind_it_even_at_the_edge_on_center() {
        let mut fixture = Fixture::new().unwrap();
        let mut back = fixture.connect().unwrap();
        let mut front = fixture.connect().unwrap();
        window_at_100(&mut fixture, &mut back);
        let id = window_at_100(&mut fixture, &mut front);
        fixture
            .state_mut()
            .fx_mut()
            .set_tilt(id, Tilt::default().rotated(PI / 3.0, 0.0));
        fixture.pointer_at(280.0, 150.0);
        fixture.roundtrip(&mut back).unwrap();
        assert_local(&back, 180.0, 50.0);
        fixture
            .state_mut()
            .fx_mut()
            .set_tilt(id, Tilt::default().rotated(FRAC_PI_2, 0.0));
        fixture.pointer_at(200.0, 150.0);
        fixture.roundtrip(&mut back).unwrap();
        assert_local(&back, 100.0, 50.0);
        fixture.state_mut().straighten(true);
        fixture.roundtrip(&mut front).unwrap();
        assert_local(&front, 100.0, 50.0);
    }

    #[test]
    fn a_turned_window_gets_local_motion_and_clicks_only_where_drawn() {
        let mut fixture = Fixture::new().unwrap();
        let mut back = fixture.connect().unwrap();
        let mut front = fixture.connect().unwrap();
        window_at_100(&mut fixture, &mut back);
        let id = window_at_100(&mut fixture, &mut front);
        fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_2);

        fixture.pointer_at(200.0, 210.0);
        fixture.button(BTN_LEFT, true);
        fixture.roundtrip(&mut front).unwrap();
        assert_eq!(front.pointer_position().unwrap().1, (160.0, 50.0));
        assert_eq!(buttons(&front), 1);

        fixture.pointer_at(215.5, 205.25);
        fixture.roundtrip(&mut front).unwrap();
        assert_eq!(front.pointer_position().unwrap().1, (155.25, 34.5));
        assert_eq!(
            fixture.state().pointer_location(),
            Point::new(215.5, 205.25)
        );

        fixture.pointer_at(120.0, 150.0);
        fixture.roundtrip(&mut front).unwrap();
        assert_eq!(front.pointer_position().unwrap().1, (100.0, 130.0));
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut front).unwrap();
        fixture.roundtrip(&mut back).unwrap();
        assert_eq!(buttons(&front), 2);
        assert_eq!(front.pointer_focus(), None);
        assert_eq!(back.pointer_position().unwrap().1, (20.0, 50.0));
    }

    /// 200 x 100 at (100, 100), a quarter turned, with an agent's seat for its input.
    fn turned_for_an_agent(scope: impl Fn(WindowId) -> Scope) -> (Fixture, TestClient, Scope) {
        let mut fixture = Fixture::new().unwrap();
        let state = fixture.state();
        (state.display).disable_global::<State>(state.seat.seat.global().unwrap());
        let mut client = fixture.connect().unwrap();
        let id = window_at_100(&mut fixture, &mut client);
        fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_2);
        let scope = scope(id);
        fixture.state_mut().agent_prepare(1, scope).unwrap();
        for _ in 0..3 {
            fixture.roundtrip(&mut client).unwrap();
        }
        (fixture, client, scope)
    }

    #[test]
    fn an_agents_desktop_point_lands_where_a_turned_window_shows_it() {
        let (mut fixture, mut client, scope) = turned_for_an_agent(|_| Scope::Desktop);
        let mut act = |action| {
            let done = fixture.state_mut().agent_deliver(1, scope, action);
            fixture.roundtrip(&mut client).unwrap();
            done.map(|_| client.pointer_position().unwrap().1)
        };
        let pressed = |pressed| Action::Button {
            button: BTN_LEFT,
            pressed,
        };
        assert_eq!(act(Action::Move { x: 200., y: 210. }), Ok((160., 50.)));
        act(pressed(true)).unwrap();
        let held = act(Action::Move {
            x: 215.5,
            y: 205.25,
        });
        assert_eq!(held, Ok((155.25, 34.5)));
        act(pressed(false)).unwrap();
        // Inside the window at rest, outside of it as it is drawn.
        assert!(act(Action::Move { x: 120., y: 150. }).is_err());
    }

    #[test]
    fn an_agents_window_point_is_the_windows_own_whatever_its_turn() {
        let (mut fixture, mut client, scope) = turned_for_an_agent(Scope::Window);
        for (x, y) in [(160., 50.), (10., 10.), (190., 90.)] {
            let action = Action::Move { x, y };
            (fixture.state_mut().agent_deliver(1, scope, action)).unwrap();
            fixture.roundtrip(&mut client).unwrap();
            assert_eq!(client.pointer_position().unwrap().1, (x, y));
        }
    }

    #[test]
    fn a_reset_leaves_a_delegated_window_turned() {
        let mut fixture = Fixture::new().unwrap();
        let mut client = fixture.connect().unwrap();
        let lent = window_at_100(&mut fixture, &mut client);
        let own = window_at_100(&mut fixture, &mut client);
        let state = fixture.state_mut();
        for id in [lent, own] {
            state.fx_mut().set_rotation(id, FRAC_PI_2);
        }
        let output = fixture.output_id();
        let state = fixture.state_mut();
        let peer = state.agent_connect(80).unwrap();
        state.agent_propose(peer, Scope::Window(lent)).unwrap();
        assert!(!state.agent_panels(output).is_empty());
        let frame = crate::output::FrameId(1);
        state.agent_submitted(output, frame);
        state.agent_shown(output, frame);
        state.agent_decide(state.agent_revision(), Decision::Allow);
        assert!(state.agent_blocked(lent));
        state.straighten(true);
        assert_eq!(state.fx_mut().rotation(own), 0.);
        assert_eq!(state.fx_mut().rotation(lent), FRAC_PI_2);
    }

    #[test]
    fn resetting_a_held_window_updates_the_client_before_release() {
        let mut fixture = Fixture::new().unwrap();
        let mut client = fixture.connect().unwrap();
        let id = window_at_100(&mut fixture, &mut client);
        fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_2);
        fixture.pointer_at(200.0, 210.0);
        fixture.button(BTN_LEFT, true);
        fixture.roundtrip(&mut client).unwrap();
        client.take_seat_events();
        fixture.state_mut().straighten(true);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).unwrap();
        let events = client.seat_events();
        let release = events
            .iter()
            .position(|event| matches!(event, SeatEvent::Button { pressed: false, .. }))
            .unwrap();
        assert!(events[..release].contains(&SeatEvent::Motion { x: 100.0, y: 110.0 }));
        assert_eq!(client.pointer_focus(), None);
    }

    #[test]
    fn clearing_a_turn_updates_the_point_under_a_still_pointer() {
        let mut fixture = Fixture::new().unwrap();
        let mut client = fixture.connect().unwrap();
        let id = window_at_100(&mut fixture, &mut client);
        fixture.state_mut().fx_mut().set_rotation(id, FRAC_PI_2);
        fixture.pointer_at(210.0, 170.0);
        fixture.roundtrip(&mut client).unwrap();
        assert_eq!(client.pointer_position().unwrap().1, (120.0, 40.0));
        fixture.state_mut().straighten(false);
        fixture.roundtrip(&mut client).unwrap();
        assert_eq!(client.pointer_position().unwrap().1, (110.0, 70.0));
    }

    #[test]
    fn shift_super_tilts_by_pointer_delta_and_keeps_the_mode_until_release() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let id = window_at_100(&mut fixture, &mut client);

        fixture.pointer_at(150.0, 175.0);
        fixture.key(KEY_LEFTMETA, true);
        fixture.key(KEY_LEFTSHIFT, true);
        fixture.button(BTN_RIGHT, true);
        fixture.pointer_at(200.0, 150.0);
        let first = Tilt::default().rotated(20f64.to_radians(), 10f64.to_radians());
        assert_eq!(
            tilt(&mut fixture, id),
            first,
            "the middle does not reset tilt"
        );
        fixture.key(KEY_LEFTSHIFT, false);
        fixture.key(KEY_LEFTCTRL, true);
        fixture.pointer_by(25.0, 10.0);
        fixture.button(BTN_RIGHT, false);
        fixture.pointer_at(260.0, 150.0);
        let expected = first.rotated(10f64.to_radians(), (-4f64).to_radians());
        assert_eq!(tilt(&mut fixture, id), expected);
        assert_eq!(rotation(&mut fixture, id), 0.0);
        let output = fixture.output_id();
        let scene = fixture.state_mut().scene_for(output);
        assert_eq!(
            scene.windows[0].visual.as_ref().expect("tilted").tilt,
            expected
        );
        assert_eq!(
            fixture.state().windows().rect(id),
            Some(rect(100.0, 100.0, 200.0, 100.0))
        );
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(buttons(&client), 0);

        fixture.button(BTN_RIGHT, true);
        fixture.pointer_at(200.0, 190.0);
        fixture.button(BTN_RIGHT, false);
        assert!((rotation(&mut fixture, id) - FRAC_PI_2).abs() < 1e-9);
        assert_eq!(tilt(&mut fixture, id), expected);

        fixture.key(KEY_R, true);
        fixture.key(KEY_R, false);
        assert_eq!(rotation(&mut fixture, id), 0.0);
        assert_eq!(tilt(&mut fixture, id), Tilt::default());
        assert_eq!(scene_rotation(&mut fixture), None);
        fixture.key(KEY_LEFTCTRL, false);
        fixture.key(KEY_LEFTMETA, false);
    }

    #[test]
    fn dragging_up_tilts_the_top_edge_away_without_taking_focus() {
        let mut fixture = Fixture::new().unwrap();
        let mut client = fixture.connect().unwrap();
        let behind = window_at_100(&mut fixture, &mut client);
        let focused = window_at_100(&mut fixture, &mut client);
        fixture.state_mut().apply_effect(Effect::Wm(WmOp::Place(
            focused,
            rect(400.0, 100.0, 200.0, 100.0),
        )));

        fixture.pointer_at(200.0, 175.0);
        fixture.key(KEY_LEFTMETA, true);
        fixture.key(KEY_LEFTSHIFT, true);
        fixture.button(BTN_RIGHT, true);
        fixture.pointer_by(0.0, -50.0);
        fixture.button(BTN_RIGHT, false);
        fixture.key(KEY_LEFTSHIFT, false);
        fixture.key(KEY_LEFTMETA, false);

        assert_eq!(fixture.state().windows().focus(), Some(focused));
        let frame = fixture.state().windows().rect(behind).unwrap();
        let turn = fixture.state_mut().fx_mut().window_turn(behind);
        let plane = turn.projection(frame);
        let top_right = plane.map(Point::new(300.0, 100.0)).unwrap();
        let bottom_right = plane.map(Point::new(300.0, 200.0)).unwrap();
        assert!(top_right.x() < 300.0 && bottom_right.x() > 300.0);
    }

    #[test]
    fn relative_motion_keeps_tilting_past_the_desktop_edge() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let id = window_at_100(&mut fixture, &mut client);
        fixture.pointer_at(150.0, 150.0);
        fixture.key(KEY_LEFTMETA, true);
        fixture.key(KEY_LEFTSHIFT, true);
        fixture.button(BTN_RIGHT, true);
        fixture.pointer_by(-450.0, 0.0);
        assert_eq!(tilt(&mut fixture, id), Tilt::default().rotated(-PI, 0.0));
        fixture.pointer_by(-450.0, 0.0);
        assert!(tilt(&mut fixture, id).is_flat());
        fixture.button(BTN_RIGHT, false);
    }

    #[test]
    fn shift_super_with_ctrl_or_alt_starts_neither_turn() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        window_at_100(&mut fixture, &mut client);
        fixture.pointer_at(150.0, 150.0);
        fixture.key(KEY_LEFTMETA, true);
        fixture.key(KEY_LEFTSHIFT, true);
        for extra in [KEY_LEFTCTRL, KEY_LEFTALT] {
            fixture.key(extra, true);
            assert!(fixture.state_mut().begin_turn(BTN_RIGHT).is_none());
            fixture.key(extra, false);
        }
        fixture.key(KEY_LEFTSHIFT, false);
        fixture.key(KEY_LEFTMETA, false);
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

    /// A window that its client unmaps from under the drag that turns it: the rest of that drag
    /// turns neither what is gone nor the window's next mapping, which is straight, wherever the
    /// pointer goes before and after it. The next drag turns that one.
    #[test]
    fn a_window_unmapped_as_it_is_turned_maps_again_straight() {
        let straight = (0.0, Tilt::default());
        for modifier in [KEY_LEFTCTRL, KEY_LEFTSHIFT] {
            for moves_between in [true, false] {
                let what = format!("modifier {modifier}, moves between: {moves_between}");
                let mut fixture = Fixture::new().expect("a fixture");
                let mut client = fixture.connect().expect("a client");
                let (toplevel, id) = toplevel_at_100(&mut fixture, &mut client);
                let turn = |fixture: &mut Fixture| (rotation(fixture, id), tilt(fixture, id));
                fixture.pointer_at(290.0, 150.0);
                fixture.key(KEY_LEFTMETA, true);
                fixture.key(modifier, true);
                fixture.button(BTN_RIGHT, true);
                fixture.pointer_at(250.0, 200.0);
                assert_ne!(turn(&mut fixture), straight, "{what}: the premise");

                client.unmap(toplevel).expect("unmapped");
                fixture.roundtrip(&mut client).expect("a roundtrip");
                assert!(!fixture.state().windows().is_mapped(id), "{what}");
                if moves_between {
                    fixture.pointer_at(210.0, 240.0);
                    assert_eq!(turn(&mut fixture), straight, "{what}: while it is gone");
                }
                let contents = ShmContents::White {
                    width: 200,
                    height: 100,
                };
                client
                    .ack_configure_and_attach_shm(toplevel, contents)
                    .expect("mapped again");
                fixture.roundtrip(&mut client).expect("a roundtrip");
                assert!(fixture.state().windows().is_mapped(id), "{what}");
                fixture.pointer_at(110.0, 170.0);
                assert_eq!(turn(&mut fixture), straight, "{what}: the drag goes on");
                fixture.button(BTN_RIGHT, false);

                let frame = fixture.state().windows().rect(id).expect("its frame");
                fixture.pointer_at(frame.right() - 5.0, frame.top() + 40.0);
                fixture.button(BTN_RIGHT, true);
                fixture.pointer_by(-20.0, 60.0);
                fixture.button(BTN_RIGHT, false);
                assert_ne!(turn(&mut fixture), straight, "{what}: a drag of its own");
                fixture.key(modifier, false);
                fixture.key(KEY_LEFTMETA, false);
            }
        }
    }

    #[test]
    fn rotation_reset_shortcuts_respect_focus_and_explicit_bindings() {
        for (mod_key, custom) in [(ModKey::Super, false), (ModKey::Alt, true)] {
            let dir = tempfile::tempdir().expect("a directory");
            if custom {
                std::fs::write(
                    dir.path().join("config.toml"),
                    r#"[bindings]
mod = "alt"
"Super+R" = "wrot-reset-one"
"Ctrl+Super+R" = "wrot-reset"
"#,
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
            let tilted = Tilt::default().rotated(0.5, -0.25);
            for id in [behind, focused] {
                fixture.state_mut().fx_mut().set_rotation(id, 1.0);
                fixture.state_mut().fx_mut().set_tilt(id, tilted);
            }

            fixture.key_combo(&[KEY_LEFTMETA, KEY_R]);
            let expected = if custom { 0.0 } else { 1.0 };
            assert_eq!(rotation(&mut fixture, focused), expected, "{mod_key:?}");
            assert_eq!(rotation(&mut fixture, behind), 1.0, "{mod_key:?}");
            let expected = if custom { Tilt::default() } else { tilted };
            assert_eq!(tilt(&mut fixture, focused), expected, "{mod_key:?}");
            assert_eq!(tilt(&mut fixture, behind), tilted, "{mod_key:?}");

            fixture.state_mut().fx_mut().set_rotation(focused, 1.0);
            fixture.state_mut().fx_mut().set_tilt(focused, tilted);
            fixture.key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_R]);
            assert_eq!(rotation(&mut fixture, focused), 0.0);
            assert_eq!(tilt(&mut fixture, focused), Tilt::default());
            assert_eq!(
                rotation(&mut fixture, behind),
                if custom { 0.0 } else { 1.0 }
            );
            assert_eq!(
                tilt(&mut fixture, behind),
                if custom { Tilt::default() } else { tilted }
            );
        }
    }
}
