// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{Point, Rect};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::*;
use crate::app::agent::{Action, Decision, SeatMode};
use crate::app::agent_delivery::Delivery;
use crate::app::overview::{End, Mode};
use crate::app::policy::bridge::Effect;
use crate::app::redraw::DamageCause;
use crate::output::FrameId;
use crate::testkit::client::{
    ClientToplevel, LayerSpec, PopupParent, PopupSpec, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_A};
use crate::wm::ops::WmOp;

const SEATS: [SeatMode; 2] = [SeatMode::Separate, SeatMode::Existing];
const HOME: (f64, f64) = (300., 300.);

/// A granted window in front of another client's, which starts elsewhere.
struct Rig {
    fixture: Fixture,
    client: TestClient,
    top: ClientToplevel,
    id: WindowId,
    below: WindowId,
    _below_client: TestClient,
    grant: Grant,
}

impl Rig {
    fn new(seat: SeatMode, desktop: bool) -> Self {
        let mut fixture = Fixture::new().unwrap();
        if seat == SeatMode::Separate {
            // TestClient binds the first seat it is told of.
            let state = fixture.state();
            state
                .display
                .disable_global::<State>(state.seat.seat.global().unwrap());
        }
        let mut below_client = fixture.connect().unwrap();
        fixture.map_toplevel(&mut below_client).unwrap();
        let below = fixture.state().windows.world().stack[0];
        let mut client = fixture.connect().unwrap();
        let top = fixture.map_toplevel(&mut client).unwrap();
        let id = fixture.state().windows.world().stack[0];
        place(&mut fixture, below, (800., 500.));
        place(&mut fixture, id, HOME);

        let scope = if desktop {
            Scope::Desktop
        } else {
            Scope::Window(id)
        };
        let output = fixture.output_id();
        let state = fixture.state_mut();
        let peer = state.agent_connect(200).unwrap();
        state.agent_propose(peer, scope).unwrap();
        assert!(!state.agent_panels(output).is_empty());
        state.agent_submitted(output, FrameId(1));
        state.agent_shown(output, FrameId(1));
        state.agent_decide(state.agent_revision(), Decision::Allow);
        let grant = state.agent_panel().active[0].clone();
        match seat {
            SeatMode::Separate => state.agent_prepare(grant.id, scope),
            SeatMode::Existing => state.agent_prepare_existing(grant.id, scope),
        }
        .unwrap();
        for _ in 0..3 {
            fixture.roundtrip(&mut client).unwrap();
        }
        Self {
            fixture,
            client,
            top,
            id,
            below,
            _below_client: below_client,
            grant,
        }
    }

    fn send(&mut self, action: Action) -> Delivery {
        let (id, scope) = (self.grant.id, self.grant.scope);
        self.fixture.state_mut().agent_deliver(id, scope, action)
    }

    /// `(x, y)` from the granted window's corner, as its scope counts.
    fn go(&mut self, x: f64, y: f64) -> Delivery {
        let to = match self.grant.scope {
            Scope::Window(_) => Point::new(x, y),
            Scope::Desktop => self.point(x, y),
        };
        self.send(Action::Move {
            x: to.x(),
            y: to.y(),
        })
    }

    fn press(&mut self, pressed: bool) -> Delivery {
        self.send(Action::Button {
            button: BTN_LEFT,
            pressed,
        })
    }

    fn point(&self, x: f64, y: f64) -> Position {
        let state = self.fixture.state();
        let window = state.windows.get(self.id).unwrap().window();
        let corner = state.geometry_corner(window, state.windows.shown_at(self.id).unwrap());
        Point::new(corner.x() + x, corner.y() + y)
    }

    fn cursor(&self) -> Option<(Position, bool)> {
        self.fixture.state().agent_cursor(&self.grant)
    }

    fn place(&mut self, id: WindowId, at: (f64, f64)) {
        place(&mut self.fixture, id, at);
    }

    /// Whether `act` asked for a redraw of the scanouts, and of nothing else.
    fn redraws(&mut self, act: impl FnOnce(&mut Self)) -> bool {
        self.fixture.state_mut().take_redraw();
        act(self);
        let causes = self.fixture.state_mut().take_redraw().causes();
        assert!(
            causes.is_empty() || causes == [DamageCause::Scanout].into(),
            "{causes:?}"
        );
        !causes.is_empty()
    }
}

fn place(fixture: &mut Fixture, id: WindowId, (x, y): (f64, f64)) {
    let state = fixture.state_mut();
    let size = state.windows.rect(id).unwrap().size();
    let rect = Rect::new(Point::new(x, y), size).unwrap();
    state.apply_effect(Effect::Wm(WmOp::Place(id, rect)));
}

#[test]
fn both_routes_show_the_hotspot_on_the_desktop_and_leave_the_user_pointer() {
    for seat in SEATS {
        for desktop in [false, true] {
            let mut rig = Rig::new(seat, desktop);
            let user = rig.fixture.state().pointer_location();
            assert_eq!(rig.cursor(), None, "not pointed yet");
            rig.go(10., 12.).unwrap();
            let at = rig.point(10., 12.);
            assert_eq!(rig.cursor(), Some((at, false)), "{seat:?} {desktop}");
            rig.press(true).unwrap();
            assert_eq!(rig.cursor(), Some((at, true)));
            rig.press(false).unwrap();
            assert_eq!(rig.cursor(), Some((at, false)));
            assert_eq!(rig.fixture.state().pointer_location(), user);
            let other = Grant {
                id: rig.grant.id + 1,
                ..rig.grant.clone()
            };
            assert_eq!(rig.fixture.state().agent_cursor(&other), None);
        }
    }
}

#[test]
fn a_window_carries_its_cursor_and_a_desktop_cursor_never_jumps_to_what_is_under_it() {
    for seat in SEATS {
        let mut rig = Rig::new(seat, false);
        rig.go(10., 12.).unwrap();
        rig.place(rig.id, (500., 400.));
        assert_eq!(rig.cursor(), Some((rig.point(10., 12.), false)));

        let mut rig = Rig::new(seat, true);
        rig.go(10., 12.).unwrap();
        let at = rig.point(10., 12.);
        rig.place(rig.below, HOME);
        assert_eq!(rig.cursor(), Some((at, false)), "the other is below");
        rig.place(rig.id, (500., 400.));
        assert_eq!(rig.cursor(), None, "{seat:?}: now over another window");
        rig.place(rig.id, HOME);
        assert_eq!(rig.cursor(), Some((at, false)));
    }
}

#[test]
fn a_window_in_front_hides_the_cursor_even_where_it_takes_no_input() {
    for seat in SEATS {
        let mut rig = Rig::new(seat, false);
        rig.go(10., 12.).unwrap();
        let mut other = rig.fixture.connect().unwrap();
        let front = rig.fixture.map_toplevel(&mut other).unwrap();
        let over = rig.fixture.state().windows.world().stack[0];
        rig.place(over, HOME);
        assert_eq!(rig.cursor(), None);
        other
            .set_input_region(front, [1000, 1000, 1, 1], &[])
            .unwrap();
        other.commit(front).unwrap();
        rig.fixture.roundtrip(&mut other).unwrap();
        assert_eq!(rig.cursor(), None, "{seat:?}: still drawn there");
        rig.place(over, (800., 200.));
        assert_eq!(rig.cursor(), Some((rig.point(10., 12.), false)));
    }
}

/// An input region off the surface.
const NOWHERE: [i32; 4] = [1000, 1000, 1, 1];

#[test]
fn a_click_through_panel_hides_the_cursor_only_from_in_front() {
    for seat in SEATS {
        for (layer, hides) in [
            (Layer::Overlay, true),
            (Layer::Top, true),
            (Layer::Bottom, false),
        ] {
            let mut rig = Rig::new(seat, false);
            rig.go(10., 12.).unwrap();
            let shown = Some((rig.point(10., 12.), false));
            let mut other = rig.fixture.connect().unwrap();
            let spec = LayerSpec {
                exclusive_zone: 0,
                ..LayerSpec::top_panel(layer, 700)
            };
            let panel = other.create_layer_surface(&spec).unwrap();
            other.commit_layer(panel).unwrap();
            rig.fixture.roundtrip(&mut other).unwrap();
            other.set_input_region(panel, NOWHERE, &[]).unwrap();
            other.ack_layer_and_attach(panel).unwrap();
            rig.fixture.roundtrip(&mut other).unwrap();
            let expected = if hides { None } else { shown };
            assert_eq!(rig.cursor(), expected, "{seat:?} {layer:?}");
            other.unmap_layer(panel).unwrap();
            rig.fixture.roundtrip(&mut other).unwrap();
            assert_eq!(rig.cursor(), shown);
        }
    }
}

#[test]
fn click_through_surfaces_past_a_window_in_front_hide_the_cursor() {
    for seat in SEATS {
        let mut rig = Rig::new(seat, false);
        rig.go(10., 12.).unwrap();
        let shown = Some((rig.point(10., 12.), false));
        let mut other = rig.fixture.connect().unwrap();
        let front = rig.fixture.map_toplevel(&mut other).unwrap();
        let over = rig.fixture.state().windows.world().stack[0];
        rig.place(over, (HOME.0 - 100., HOME.1));
        assert_eq!(rig.cursor(), shown, "beside it");

        let popup = other
            .create_popup(
                PopupParent::Toplevel(front),
                PopupSpec::at((100, 0), (64, 48)),
            )
            .unwrap();
        other.commit_popup(popup).unwrap();
        rig.fixture.roundtrip(&mut other).unwrap();
        other.set_input_region(popup, NOWHERE, &[]).unwrap();
        other
            .ack_popup_and_attach(popup, ShmContents::Zero)
            .unwrap();
        rig.fixture.roundtrip(&mut other).unwrap();
        assert_eq!(rig.cursor(), None, "{seat:?}: its popup");
        other.destroy_popup(popup).unwrap();
        rig.fixture.roundtrip(&mut other).unwrap();
        assert_eq!(rig.cursor(), shown);

        let part = other.create_subsurface(front, (100, 0)).unwrap();
        other.set_input_region(part, NOWHERE, &[]).unwrap();
        other
            .attach_subsurface_shm(part, ShmContents::Zero)
            .unwrap();
        other.commit_subsurface(part).unwrap();
        other.commit(front).unwrap();
        rig.fixture.roundtrip(&mut other).unwrap();
        assert_eq!(rig.cursor(), None, "{seat:?}: its subsurface");
        other.unmap_subsurface(part).unwrap();
        other.commit(front).unwrap();
        rig.fixture.roundtrip(&mut other).unwrap();
        assert_eq!(rig.cursor(), shown);
    }
}

#[test]
fn a_popup_past_the_window_shows_the_cursor_until_it_closes() {
    for seat in SEATS {
        let mut rig = Rig::new(seat, false);
        assert!(rig.go(-18., -8.).is_err());
        let popup = rig
            .client
            .create_popup(
                PopupParent::Toplevel(rig.top),
                PopupSpec::at((-20, -10), (64, 48)),
            )
            .unwrap();
        rig.client.commit_popup(popup).unwrap();
        rig.fixture.roundtrip(&mut rig.client).unwrap();
        rig.client
            .ack_popup_and_attach(popup, ShmContents::Zero)
            .unwrap();
        rig.fixture.roundtrip(&mut rig.client).unwrap();
        rig.go(-18., -8.).unwrap();
        assert_eq!(rig.cursor(), Some((rig.point(-18., -8.), false)));
        rig.client.destroy_popup(popup).unwrap();
        rig.fixture.roundtrip(&mut rig.client).unwrap();
        assert_eq!(rig.cursor(), None, "{seat:?}");
    }
}

#[test]
fn a_drag_shows_over_what_is_below_its_window_and_hides_under_what_is_above() {
    for seat in SEATS {
        let mut rig = Rig::new(seat, false);
        rig.go(10., 12.).unwrap();
        rig.press(true).unwrap();
        rig.go(-80., 12.).unwrap();
        let at = rig.point(-80., 12.);
        assert_eq!(rig.cursor(), Some((at, true)), "over the background");
        rig.place(rig.below, (at.x() - 20., HOME.1));
        assert_eq!(rig.cursor(), Some((at, true)), "over a window below");

        let mut other = rig.fixture.connect().unwrap();
        rig.fixture.map_toplevel(&mut other).unwrap();
        let over = rig.fixture.state().windows.world().stack[0];
        rig.place(over, (at.x() - 20., HOME.1));
        assert_eq!(rig.cursor(), None, "under a window above");
        rig.place(over, (800., 200.));
        assert_eq!(rig.cursor(), Some((at, true)));

        assert!(rig.go(f64::MAX, 0.).is_err());
        assert_eq!(rig.cursor(), Some((at, true)), "a refused motion");
        rig.press(false).unwrap();
        assert_eq!(rig.cursor(), None, "{seat:?}: released off its window");
    }
}

#[test]
fn a_lock_a_mode_and_a_closed_window_hide_the_cursor() {
    for seat in SEATS {
        let mut rig = Rig::new(seat, false);
        rig.fixture.bypass_trial_markers();
        rig.go(10., 12.).unwrap();
        let output = rig.fixture.output_id();
        let state = rig.fixture.state_mut();
        state.open_overview(Mode::Expo, output, None);
        assert!(state.modes_draw_windows());
        assert_eq!(state.agent_cursor(&rig.grant), None);
        state.end_overview(End::Superseded);
        assert_eq!(rig.cursor(), None, "{seat:?}: not where it was before");

        let mut rig = Rig::new(seat, false);
        rig.go(10., 12.).unwrap();
        let mut locker = rig.fixture.connect().unwrap();
        locker.lock_session().unwrap();
        rig.fixture.roundtrip(&mut locker).unwrap();
        assert!(rig.fixture.state().session_locked());
        assert_eq!(rig.cursor(), None);

        let mut rig = Rig::new(seat, true);
        rig.go(10., 12.).unwrap();
        rig.client.destroy_toplevel(rig.top).unwrap();
        rig.fixture.roundtrip(&mut rig.client).unwrap();
        assert_eq!(rig.cursor(), None);
    }
}

#[test]
fn only_a_change_of_the_cursor_redraws_and_only_the_scanouts() {
    for seat in SEATS {
        let mut rig = Rig::new(seat, false);
        assert!(rig.redraws(|r| r.go(10., 12.).unwrap()));
        assert!(!rig.redraws(|r| r.go(10., 12.).unwrap()), "the same place");
        let key = |pressed| Action::Key {
            code: KEY_A,
            pressed,
        };
        assert!(!rig.redraws(|r| r.send(key(true)).unwrap()));
        assert!(!rig.redraws(|r| r.send(key(false)).unwrap()));
        assert!(rig.redraws(|r| r.press(true).unwrap()));
        assert!(rig.redraws(|r| r.press(false).unwrap()));

        assert!(rig.redraws(|r| assert!(r.go(-200., 12.).is_err())));
        assert_eq!(rig.cursor(), None);
        assert!(!rig.redraws(|r| assert!(r.go(-200., 12.).is_err())));

        rig.go(10., 12.).unwrap();
        assert!(rig.redraws(|r| r.fixture.state_mut().agent_pause_input()));
        assert_eq!(rig.cursor(), None);
        assert!(!rig.redraws(|r| r.fixture.state_mut().agent_pause_input()));

        rig.go(10., 12.).unwrap();
        let id = rig.grant.id;
        assert!(rig.redraws(|r| r.fixture.state_mut().agent_release(id)));
        assert_eq!(rig.cursor(), None);
        assert!(!rig.redraws(|r| r.fixture.state_mut().agent_release(id)));
    }
}

#[test]
fn the_user_entering_the_client_ends_only_the_cursor_on_its_devices() {
    for seat in SEATS {
        let mut rig = Rig::new(seat, false);
        rig.go(10., 12.).unwrap();
        let surface = rig.fixture.state().agent_root(rig.id).unwrap();
        assert!(surface.is_alive());
        let ends = seat == SeatMode::Existing;
        let redrawn = rig.redraws(|r| r.fixture.state_mut().agent_before_user_enter(&surface));
        assert_eq!(redrawn, ends);
        assert_eq!(rig.cursor().is_none(), ends);
        assert!(!rig.redraws(|r| r.fixture.state_mut().agent_before_user_enter(&surface)));
    }
}
