// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-activation against the headless fixture (m2-plan 3.7, 4.6, row D6): the token's
//! deadline, the policy's answer, the activation of a window that has not mapped yet, the
//! activations held while the session is locked, and the focus-steal prevention while the
//! user types.

use std::time::Duration;

use koke_geom::{Point, Rect, Size};
use koke_policy::contract::{ChangeReason, Event};
use tracing::Level;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

use super::launch::OriginFrom;
use super::{LaunchOrigin, Outcome, PressKind, TOKEN_LIFETIME, TYPING_QUIET};
use crate::app::census_keys::SURFACES;
use crate::app::policy::bridge::{self, Effect};
use crate::assert_census_eq;
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
use crate::input::{DeviceId, DeviceInfo, InputEvent};
use crate::testkit::client::ClientToken;
use crate::testkit::client::{
    ClientSurface, ClientToplevel, LayerSpec, ShmContents, TestClient, TokenSpec,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    KEY_A, KEY_DELETE, KEY_ENTER, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_N,
};
use crate::testkit::log_capture::{CapturedLog, LoggedEvent, capture};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// A session of two clients, each with a mapped window: `b`'s at the origin, then `a`'s at
/// (32, 32), which has the keyboard (a click on it, so that `a` has an input serial).
struct Session {
    fixture: Fixture,
    a: TestClient,
    b: TestClient,
    /// `a`'s window.
    wa: ClientToplevel,
    /// `b`'s window.
    wb: ClientToplevel,
    ida: WindowId,
    idb: WindowId,
}

impl Session {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut a = fixture.connect().expect("a client");
        let mut b = fixture.connect().expect("a client");
        let wb = fixture.map_toplevel(&mut b).expect("a mapped toplevel");
        let wa = fixture.map_toplevel(&mut a).expect("a mapped toplevel");
        fixture.click(80.0, 70.0);
        fixture.settle(&mut [&mut a, &mut b]).expect("settled");
        let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
        let session = Self {
            fixture,
            a,
            b,
            wa,
            wb,
            ida: ids[1],
            idb: ids[0],
        };
        assert_eq!(session.focus(), Some(session.ida));
        session
    }

    fn settle(&mut self) {
        self.fixture
            .settle(&mut [&mut self.a, &mut self.b])
            .expect("settled");
    }

    fn focus(&self) -> Option<WindowId> {
        self.fixture.state().window_focus()
    }

    fn front(&self) -> WindowId {
        self.fixture.state().windows().world().stack[0]
    }

    /// A token `a` asks for with its window and its latest click, as a client does when the
    /// user opens a link in it.
    fn token_of_a(&mut self) -> String {
        let token = self
            .a
            .request_activation_token(TokenSpec {
                surface: Some(self.wa.into()),
                serial: true,
            })
            .expect("a token request");
        self.settle();
        self.a
            .activation_token(token)
            .expect("the compositor answered")
            .to_owned()
    }

    /// `b` asks for `window` to be activated with `token`.
    fn b_activates(&mut self, window: ClientToplevel, token: &str) {
        self.b.activate(window, token).expect("a request");
        self.settle();
    }

    /// Maps a dialog of `a`'s window (`in_a`) or of `b`'s, from that window's client.
    fn map_dialog(&mut self, in_a: bool) -> (ClientToplevel, WindowId) {
        let parent = if in_a { self.wa } else { self.wb };
        let client = if in_a { &mut self.a } else { &mut self.b };
        let dialog = client.create_toplevel_without_commit().expect("a toplevel");
        client.set_parent(dialog, parent).expect("a request");
        client.commit(dialog).expect("the initial commit");
        self.settle();
        let client = if in_a { &mut self.a } else { &mut self.b };
        client.ack_configure_and_attach(dialog).expect("mapped");
        self.settle();
        let windows = self.fixture.state().windows();
        let id = windows.iter().map(|(id, _)| id).last().expect("a window");
        (dialog, id)
    }

    fn outcomes(&self) -> Vec<Outcome> {
        self.fixture
            .state()
            .activation_outcomes()
            .iter()
            .map(|&(_, outcome)| outcome)
            .collect()
    }
}

/// ADR-035 decision 2: an activation of a window with a modal dialog in front gives the dialog
/// the keyboard, and counts; when the dialog goes, the window has it.
#[test]
fn an_activated_window_gives_the_keyboard_to_its_modal_dialog() {
    let mut s = Session::new();
    let (dialog, dialog_id) = s.map_dialog(false);
    let hint = s.b.xdg_dialog(dialog).expect("a dialog object");
    hint.set_modal();
    s.settle();
    // Off `a`'s window, which it would cover.
    let size = Size::new(64.0, 48.0).expect("a size");
    let beside = Rect::new(Point::new(400.0, 400.0), size).expect("a rect");
    let place = Effect::Wm(WmOp::Place(dialog_id, beside));
    s.fixture.state_mut().apply_effect(place);
    s.fixture.click(80.0, 70.0);
    s.settle();
    assert_eq!(s.focus(), Some(s.ida));
    let token = s.token_of_a();
    s.b_activates(s.wb, &token);
    assert_eq!(s.focus(), Some(dialog_id));
    assert_eq!(s.front(), dialog_id);
    assert_eq!(s.outcomes().last(), Some(&Outcome::Activated));

    s.b.destroy_toplevel(dialog).expect("destroyed");
    s.settle();
    assert_eq!(s.focus(), Some(s.idb), "not the window focused before");
}

/// The application of the link a user opened in `a` (which holds the keyboard) passes `a`'s
/// token on, and `b`'s window comes to the front with the keyboard.
#[test]
fn a_token_of_the_client_with_the_keyboard_activates_another_clients_window() {
    let mut s = Session::new();
    let token = s.token_of_a();

    let (wb, idb) = (s.wb, s.idb);
    s.b_activates(wb, &token);

    assert_eq!(s.focus(), Some(idb));
    assert_eq!(s.front(), idb);
    assert!(s.b.is_activated(wb));
    assert_eq!(s.outcomes(), [Outcome::Activated]);
}

/// FloatingPolicy: a client that did not hold the keyboard cannot take it with its own
/// token.
#[test]
fn a_token_of_a_client_without_the_keyboard_activates_nothing() {
    let mut s = Session::new();
    let token =
        s.b.request_activation_token(TokenSpec {
            surface: Some(s.wb.into()),
            serial: false,
        })
        .expect("a token request");
    s.settle();
    let token = s.b.activation_token(token).expect("answered").to_owned();

    let wb = s.wb;
    s.b_activates(wb, &token);

    assert_eq!(s.focus(), Some(s.ida));
    assert_eq!(s.front(), s.ida);
    assert_eq!(s.outcomes(), [Outcome::Refused]);
}

/// Row D6, WF's xdg-activation timeout: a token is good for 30 s after it was made. The
/// test's thread may be held off between two steps (a loaded machine): the activations'
/// clock moves only as the test ages it, so the millisecond before the deadline holds.
#[test]
fn a_token_activates_until_its_deadline_only() {
    for (age, activated) in [
        (TOKEN_LIFETIME - Duration::from_millis(1), true),
        (TOKEN_LIFETIME, false),
    ] {
        let mut s = Session::new();
        let token = s.token_of_a();
        std::thread::sleep(Duration::from_millis(2));
        s.fixture.state_mut().age_activation(age);

        let wb = s.wb;
        s.b_activates(wb, &token);

        let expected = if activated { s.idb } else { s.ida };
        assert_eq!(s.focus(), Some(expected), "{age:?}");
        assert_eq!(
            s.outcomes(),
            [if activated {
                Outcome::Activated
            } else {
                Outcome::Expired
            }],
            "{age:?}"
        );
    }
}

/// Row D6: a client may ask for its new window to be activated before it maps; the
/// activation is decided once it maps (the token's deadline counts to the request).
#[test]
fn an_activation_before_its_window_maps_applies_once_it_maps() {
    let mut s = Session::new();
    let token = s.token_of_a();
    let new = s.b.create_toplevel().expect("a toplevel");
    s.settle();

    s.b_activates(new, &token);
    assert_eq!(s.outcomes(), [Outcome::UntilMapped]);
    assert_eq!(s.focus(), Some(s.ida));

    s.fixture.state_mut().age_activation(TOKEN_LIFETIME);
    s.b.ack_configure_and_attach(new).expect("mapped");
    s.settle();

    assert_eq!(s.outcomes(), [Outcome::UntilMapped, Outcome::Activated]);
    assert!(s.b.is_activated(new));
}

/// m2-plan 3.7: while the session is locked, an activation waits; it applies once the
/// session is unlocked.
#[test]
fn an_activation_while_locked_waits_for_the_unlock() {
    let mut s = Session::new();
    let token = s.token_of_a();
    s.fixture.state_mut().activation_lock_changed(true);

    let wb = s.wb;
    s.b_activates(wb, &token);
    assert_eq!(s.focus(), Some(s.ida));
    assert_eq!(s.outcomes(), [Outcome::UntilUnlocked]);

    s.fixture.state_mut().activation_lock_changed(false);
    s.settle();

    assert_eq!(s.focus(), Some(s.idb));
    assert_eq!(s.outcomes(), [Outcome::UntilUnlocked, Outcome::Activated]);
}

/// D3 with D6: a lock client holds the session; an activation waits for its unlock, and
/// applies then.
#[test]
fn an_activation_waits_while_a_lock_client_holds_the_session() {
    let mut s = Session::new();
    let token = s.token_of_a();
    let mut locker = s.fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    s.fixture.roundtrip(&mut locker).expect("a roundtrip");

    let wb = s.wb;
    s.b_activates(wb, &token);
    assert_eq!(s.outcomes(), [Outcome::UntilUnlocked]);
    assert_eq!(s.focus(), Some(s.ida));

    // The backend's frames show the lock: it holds, and the client may unlock.
    for id in s.fixture.output_ids() {
        assert!(s.fixture.state_mut().scene_lock(id).is_some());
        s.fixture.state_mut().lock_frame_shown(id);
    }
    s.fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(locker.is_locked());
    assert_eq!(s.outcomes(), [Outcome::UntilUnlocked], "still waiting");

    locker.unlock_session().expect("an unlock");
    s.fixture.roundtrip(&mut locker).expect("a roundtrip");
    s.settle();
    assert_eq!(s.outcomes(), [Outcome::UntilUnlocked, Outcome::Activated]);
    assert_eq!(s.focus(), Some(s.idb));
    assert!(s.b.is_activated(wb));
}

/// WF's focus-steal-prevent: for a second after the user typed into the focused window,
/// no other window takes the keyboard; Enter (the end of a command that opens a window)
/// ends that at once.
#[test]
fn typing_into_the_focused_window_holds_off_activations() {
    for (after_typing, activated) in [(Vec::new(), false), (vec![KEY_ENTER], true)] {
        let mut s = Session::new();
        let token = s.token_of_a();
        for key in [KEY_A].into_iter().chain(after_typing.iter().copied()) {
            s.fixture.key(key, true);
            s.fixture.key(key, false);
        }
        s.settle();

        let wb = s.wb;
        s.b_activates(wb, &token);

        let (focus, outcome) = if activated {
            (s.idb, Outcome::Activated)
        } else {
            (s.ida, Outcome::Typing)
        };
        assert_eq!(s.focus(), Some(focus), "after {after_typing:?}");
        assert_eq!(s.outcomes(), [outcome], "after {after_typing:?}");
    }
}

/// The quiet second passes: the next activation goes through.
#[test]
fn an_activation_goes_through_a_second_after_the_typing() {
    let mut s = Session::new();
    let token = s.token_of_a();
    s.fixture.key(KEY_A, true);
    s.fixture.key(KEY_A, false);
    s.fixture.state_mut().age_activation(TYPING_QUIET);

    let wb = s.wb;
    s.b_activates(wb, &token);

    assert_eq!(s.focus(), Some(s.idb));
    assert_eq!(s.outcomes(), [Outcome::Activated]);
}

/// D6 note, WF's focus-steal-prevent for new windows: a window that maps less than a second
/// after the user typed into the focused window does not take the keyboard although the
/// policy focuses it (`ManageReply.focus`); it goes right behind the focused window. Once
/// the quiet second passed, or after Enter, or after a shortcut (a key pressed with Ctrl,
/// Alt or Super, as Ctrl+N), a new window takes it as the policy says.
#[test]
fn a_window_that_maps_while_the_user_types_does_not_take_the_keyboard() {
    for (keys, quiet, steals) in [
        (vec![(KEY_A, false)], false, false),
        (vec![(KEY_A, false)], true, true),
        (vec![(KEY_A, false), (KEY_ENTER, false)], false, true),
        (vec![(KEY_A, false), (KEY_N, true)], false, true),
    ] {
        let mut s = Session::new();
        for &(key, with_ctrl) in &keys {
            if with_ctrl {
                s.fixture.key(KEY_LEFTCTRL, true);
            }
            s.fixture.key(key, true);
            s.fixture.key(key, false);
            if with_ctrl {
                s.fixture.key(KEY_LEFTCTRL, false);
            }
        }
        if quiet {
            s.fixture.state_mut().age_activation(TYPING_QUIET);
        }
        s.settle();

        let new = s.fixture.map_toplevel(&mut s.b).expect("a mapped toplevel");
        s.settle();
        let idnew = s.fixture.state().windows().world().stack[if steals { 0 } else { 1 }];

        let case = format!("after {keys:?}, quiet {quiet}");
        if steals {
            assert_eq!(s.focus(), Some(idnew), "{case}");
            assert!(s.b.is_activated(new), "{case}");
        } else {
            assert_eq!(s.focus(), Some(s.ida), "{case}");
            assert!(!s.b.is_activated(new), "{case}");
            assert_eq!(
                s.fixture.state().windows().world().stack,
                [s.ida, idnew, s.idb],
                "right behind the focused window: {case}"
            );
            assert!(s.a.is_activated(s.wa), "{case}");
        }
        s.fixture
            .state()
            .windows()
            .verify_invariants()
            .expect("the window manager's invariants");
    }
}

/// S6b: Shift+Del in dolphin opens its confirmation, a dialog of the window the user typed
/// into, which the user's keys opened: it is no other window, so it takes the keyboard as the
/// policy decides, in front. Pressing on its parent later focuses the parent, which comes
/// to the front with its dialog still right in front of it.
#[test]
fn a_dialog_of_the_focused_window_takes_the_keyboard_while_the_user_types() {
    let mut s = Session::new();
    s.fixture.key_combo(&[KEY_LEFTSHIFT, KEY_DELETE]);
    s.settle();

    let (dialog, iddialog) = s.map_dialog(true);

    assert_eq!(s.focus(), Some(iddialog));
    assert!(s.a.is_activated(dialog) && !s.a.is_activated(s.wa));
    assert_eq!(
        s.fixture.state().windows().world().stack,
        [iddialog, s.ida, s.idb]
    );

    // The dialog is a step into its parent, at (64, 64): (40, 40) is the parent's.
    s.fixture.click(40.0, 40.0);
    s.settle();
    assert_eq!(s.focus(), Some(s.ida));
    assert_eq!(
        s.fixture.state().windows().world().stack,
        [iddialog, s.ida, s.idb],
        "the dialog stays right in front of its parent"
    );
    s.fixture
        .state()
        .windows()
        .verify_invariants()
        .expect("the window manager's invariants");
}

/// S6b: a dialog of a window the user does not type into maps without the keyboard, as any
/// other window then, right behind the focused window with its parent right behind it (a
/// dialog is never apart from its parent).
#[test]
fn a_dialog_of_another_window_maps_right_in_front_of_its_parent_without_the_keyboard() {
    let mut s = Session::new();
    let mut c = s.fixture.connect().expect("a client");
    s.fixture.map_toplevel(&mut c).expect("a mapped toplevel");
    s.fixture.click(40.0, 40.0);
    s.fixture
        .settle(&mut [&mut s.a, &mut s.b, &mut c])
        .expect("settled");
    let idc = s.fixture.state().windows().world().stack[1];
    assert_eq!(
        s.fixture.state().windows().world().stack,
        [s.ida, idc, s.idb]
    );
    s.fixture.key(KEY_A, true);
    s.fixture.key(KEY_A, false);
    s.settle();

    let (dialog, iddialog) = s.map_dialog(false);

    assert_eq!(s.focus(), Some(s.ida));
    assert!(!s.b.is_activated(dialog));
    assert_eq!(
        s.fixture.state().windows().world().stack,
        [s.ida, iddialog, s.idb, idc]
    );
    s.fixture
        .state()
        .windows()
        .verify_invariants()
        .expect("the window manager's invariants");
}

/// The same holds for an activation: a dialog of the window the user types into may be
/// activated (as the policy decides).
#[test]
fn a_dialog_of_the_focused_window_is_activated_while_the_user_types() {
    let mut s = Session::new();
    let (dialog, iddialog) = s.map_dialog(true);
    s.fixture.click(40.0, 40.0);
    s.settle();
    assert_eq!(s.focus(), Some(s.ida));
    let token = s.token_of_a();
    s.fixture.key(KEY_A, true);
    s.fixture.key(KEY_A, false);
    s.settle();

    s.a.activate(dialog, &token).expect("a request");
    s.settle();

    assert_eq!(s.outcomes(), [Outcome::Activated]);
    assert_eq!(s.focus(), Some(iddialog));
}

/// WF's focus-steal-prevent: a shortcut (a key pressed with Ctrl, Alt or Super held) is no
/// typing, so the activation it leads to goes through.
#[test]
fn a_shortcut_does_not_hold_off_activations() {
    let mut s = Session::new();
    let token = s.token_of_a();
    s.fixture.key(KEY_A, true);
    s.fixture.key(KEY_A, false);
    s.fixture.key_combo(&[KEY_LEFTCTRL, KEY_N]);
    s.settle();

    let wb = s.wb;
    s.b_activates(wb, &token);

    assert_eq!(s.focus(), Some(s.idb));
    assert_eq!(s.outcomes(), [Outcome::Activated]);
}

/// An activated window that was minimized is shown again.
#[test]
fn an_activation_shows_a_minimized_window() {
    let mut s = Session::new();
    let token = s.token_of_a();
    let wb = s.wb;
    s.b.set_minimized(wb).expect("a request");
    s.settle();
    assert!(s.fixture.state().windows().world().windows[0].minimized);

    s.b_activates(wb, &token);

    assert!(!s.fixture.state().windows().world().windows[0].minimized);
    assert_eq!(s.focus(), Some(s.idb));
}

/// A window the policy hid (a workspace not shown, which the C# host hid before it went
/// away) that FloatingPolicy lets be activated is shown again, raised and focused: the
/// policy that allows an activation lets the window be seen, as its Alt+Tab cycle does
/// (m2-plan 3.12), and the policy is told it is shown.
#[test]
fn an_activation_shows_a_window_the_policy_hid() {
    let mut s = Session::new();
    let token = s.token_of_a();
    let (wb, idb) = (s.wb, s.idb);
    s.fixture
        .state_mut()
        .apply_batch(vec![Effect::Wm(WmOp::SetHidden(idb, true))]);
    s.settle();
    let hidden = |s: &Session| {
        s.fixture
            .state()
            .windows()
            .world()
            .windows
            .iter()
            .any(|w| w.id == idb && w.hidden)
    };
    assert!(hidden(&s));
    let told = s.fixture.state().policy_events().len();

    s.b_activates(wb, &token);

    assert!(!hidden(&s), "shown");
    assert_eq!(s.focus(), Some(idb));
    assert_eq!(s.front(), idb);
    assert!(s.b.is_activated(wb));
    assert_eq!(s.outcomes(), [Outcome::Activated]);
    let shown = s.fixture.state().policy_events()[told..].iter().any(|e| {
        matches!(
            e,
            Event::WindowChanged { info, reason: ChangeReason::Client, snap_zone: None, overview: None }
                if !info.hidden_by_policy && info.id.index == bridge::policy_window(idb).index
        )
    });
    assert!(shown, "{:?}", &s.fixture.state().policy_events()[told..]);
}

/// A token lets go of the surface it was asked for with when that surface goes, and waiting
/// activations go with their windows: once their clients went, every resource is back at its
/// baseline (judgment-log 148, KM1: the token itself stays until it is swept).
#[test]
fn tokens_let_go_of_their_surfaces_and_waiting_activations_go_with_their_windows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let mut a = fixture.connect().expect("a client");
    let mut b = fixture.connect().expect("a client");
    let wa = fixture.map_toplevel(&mut a).expect("a mapped toplevel");
    fixture.click(10.0, 10.0);
    fixture.settle(&mut [&mut a, &mut b]).expect("settled");
    let token = a
        .request_activation_token(TokenSpec {
            surface: Some(wa.into()),
            serial: true,
        })
        .expect("a token request");
    fixture.settle(&mut [&mut a, &mut b]).expect("settled");
    let token = a.activation_token(token).expect("answered").to_owned();
    let new = b.create_toplevel().expect("a toplevel");
    fixture.settle(&mut [&mut a, &mut b]).expect("settled");
    b.activate(new, &token).expect("a request");
    fixture.settle(&mut [&mut a, &mut b]).expect("settled");
    assert_eq!(
        fixture
            .state()
            .activation_outcomes()
            .iter()
            .map(|&(_, o)| o)
            .collect::<Vec<_>>(),
        [Outcome::UntilMapped]
    );

    fixture.disconnect(b).expect("disconnected");
    fixture.disconnect(a).expect("disconnected");

    assert_census_eq!(base, fixture.census());
    assert_eq!(fixture.state().activations_waiting(), 0);
}

/// FOCUS#5: a surface its client destroys between naming it in a token's builder and the
/// token's commit (the token was not known when the surface went) is let go once the tokens
/// are next looked at (here a later token's making); the token stays (KM1) and still
/// activates another client's window.
#[test]
fn a_destroyed_token_surface_leaves_the_census() {
    let mut s = Session::new();
    let base = s.fixture.census().count(SURFACES);
    let gone = s.a.create_toplevel_without_commit().expect("a toplevel");
    s.settle();
    let token =
        s.a.begin_activation_token(TokenSpec {
            surface: Some(gone.into()),
            serial: true,
        })
        .expect("a token's builder");
    s.a.destroy_toplevel(gone).expect("destroyed");
    s.settle();
    s.a.commit_activation_token(token).expect("committed");
    s.settle();
    let token = s.a.activation_token(token).expect("answered").to_owned();

    let later =
        s.a.request_activation_token(TokenSpec::default())
            .expect("a token request");
    s.settle();
    assert!(s.a.activation_token(later).is_some(), "answered");
    assert_eq!(
        s.fixture.census().count(SURFACES),
        base,
        "the destroyed surface is let go"
    );

    let wb = s.wb;
    s.b.activate(wb, &token).expect("a request");
    s.settle();
    assert_eq!(s.outcomes(), [Outcome::Activated]);
    assert_eq!(s.focus(), Some(s.idb));
}

/// The user's report (2026-12-06, KM1 of judgment-log 148): a token stays when the surface it
/// was asked for with goes, as wlroots keeps it (mako destroys its notification's surface a
/// frame after the click). A third client `m`'s window has the keyboard (a click), so that its
/// token is from the focused client; the cases are whether the token names `m`'s surface and
/// whether that surface is destroyed before `b` uses the token: `b`'s window is activated in
/// each.
#[test]
fn a_token_outlives_the_surface_it_was_asked_for_with() {
    for (names_surface, destroyed) in [(true, true), (false, true), (true, false)] {
        let case = format!("names the surface {names_surface}, destroyed {destroyed}");
        let mut s = Session::new();
        let mut m = s.fixture.connect().expect("a client");
        let wm = s.fixture.map_toplevel(&mut m).expect("a mapped toplevel");
        let idm = s.fixture.state().windows().world().stack[0];
        let rect = s.fixture.state().windows().rect(idm).expect("m's frame");
        s.fixture.click(
            rect.left() + rect.width() / 2.0,
            rect.top() + rect.height() / 2.0,
        );
        s.fixture
            .settle(&mut [&mut s.a, &mut s.b, &mut m])
            .expect("settled");
        assert_eq!(s.focus(), Some(idm), "{case}: m has the keyboard");
        let token = m
            .request_activation_token(TokenSpec {
                surface: names_surface.then_some(wm.into()),
                serial: true,
            })
            .expect("a token request");
        s.fixture
            .settle(&mut [&mut s.a, &mut s.b, &mut m])
            .expect("settled");
        let token = m.activation_token(token).expect("answered").to_owned();
        if destroyed {
            m.destroy_toplevel(wm).expect("destroyed");
            s.fixture
                .settle(&mut [&mut s.a, &mut s.b, &mut m])
                .expect("settled");
        }

        let wb = s.wb;
        s.b.activate(wb, &token).expect("a request");
        s.fixture
            .settle(&mut [&mut s.a, &mut s.b, &mut m])
            .expect("settled");

        assert_eq!(s.outcomes(), [Outcome::Activated], "{case}");
        assert_eq!(s.focus(), Some(s.idb), "{case}");
        assert!(s.b.is_activated(wb), "{case}");
    }
}

/// KM1 as mako does it: a notification daemon's layer surface that takes the keyboard on
/// demand is clicked, its token names that surface and the click, and the daemon destroys
/// the surface before the application activates its window with the token: the window is
/// activated.
#[test]
fn a_token_outlives_its_layer_surface() {
    let mut s = Session::new();
    let mut m = s.fixture.connect().expect("a client");
    let spec = LayerSpec::centered(Layer::Top, (200, 100), KeyboardInteractivity::OnDemand);
    let layer = m.create_layer_surface(&spec).expect("a layer surface");
    s.fixture.roundtrip(&mut m).expect("a roundtrip");
    m.ack_layer_and_attach(layer).expect("a drawn layer");
    s.fixture.roundtrip(&mut m).expect("a roundtrip");
    // The middle of the 1280x800 output, the layer surface's.
    s.fixture.click(640.0, 400.0);
    s.fixture
        .settle(&mut [&mut s.a, &mut s.b, &mut m])
        .expect("settled");
    assert_eq!(m.keyboard_focus(), Some(ClientSurface::Layer(layer)));
    let token = m
        .request_activation_token(TokenSpec {
            surface: Some(ClientSurface::Layer(layer)),
            serial: true,
        })
        .expect("a token request");
    s.fixture
        .settle(&mut [&mut s.a, &mut s.b, &mut m])
        .expect("settled");
    let token = m.activation_token(token).expect("answered").to_owned();
    m.destroy_layer_surface(layer).expect("destroyed");
    s.fixture
        .settle(&mut [&mut s.a, &mut s.b, &mut m])
        .expect("settled");

    let wb = s.wb;
    s.b.activate(wb, &token).expect("a request");
    s.fixture
        .settle(&mut [&mut s.a, &mut s.b, &mut m])
        .expect("settled");

    assert_eq!(s.outcomes(), [Outcome::Activated]);
    assert_eq!(s.focus(), Some(s.idb));
    assert!(s.b.is_activated(wb));
}

// --- What the log tells of an activation that does nothing (judgment-log 148, KM5). ---

const DOES_NOTHING: &str = "an activation does nothing";

/// The lines `log` has at INFO with `message`.
fn at_info<'a>(log: &'a CapturedLog, message: &str) -> Vec<&'a LoggedEvent> {
    log.lines(message)
        .into_iter()
        .filter(|e| e.level == Level::INFO)
        .collect()
}

/// The facts an INFO line of an activation that does nothing tells.
fn facts(line: &LoggedEvent) -> [Option<&str>; 5] {
    ["window", "source", "from_focused", "from_press", "outcome"].map(|name| line.field(name))
}

/// The user's report (2026-12-06): a refusal by the policy is told at INFO, also before any
/// click (the budget starts full), with the window's id, the source and what the token
/// claimed, and no title, app id or token string.
#[test]
fn a_refused_activation_is_told_at_info_with_its_facts_and_no_text() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut b = fixture.connect().expect("a client");
    let mut a = fixture.connect().expect("a client");
    let wb = fixture
        .map_toplevel_with(&mut b, ShmContents::Zero, |client, toplevel| {
            client.set_app_id(toplevel, "marker.app.b")?;
            client.set_title(toplevel, "Marker title b")
        })
        .expect("a window");
    fixture
        .map_toplevel_with(&mut a, ShmContents::Zero, |client, toplevel| {
            client.set_app_id(toplevel, "marker.app.a")?;
            client.set_title(toplevel, "Marker title a")
        })
        .expect("a window");
    fixture.settle(&mut [&mut a, &mut b]).expect("settled");
    let idb = fixture.state().windows().world().stack[1];
    let token = b
        .request_activation_token(TokenSpec {
            surface: Some(wb.into()),
            serial: false,
        })
        .expect("a token request");
    fixture.settle(&mut [&mut a, &mut b]).expect("settled");
    let token = b.activation_token(token).expect("answered").to_owned();

    let ((), log) = capture(|| {
        b.activate(wb, &token).expect("a request");
        fixture.settle(&mut [&mut a, &mut b]).expect("settled");
    });

    let told = at_info(&log, DOES_NOTHING);
    assert_eq!(told.len(), 1, "{log:?}");
    let window = format!("{idb:?}");
    assert_eq!(
        facts(told[0]),
        [
            Some(window.as_str()),
            Some("client"),
            Some("false"),
            Some("false"),
            Some("Refused")
        ]
    );
    for line in log.at_or_above(Level::INFO) {
        let written = line.as_written();
        for text in ["marker", "Marker", token.as_str()] {
            assert!(!written.contains(text), "{written}");
        }
    }
}

/// An activation held off by the user's typing is told at INFO.
#[test]
fn a_typing_held_activation_is_told_at_info() {
    let mut s = Session::new();
    let token = s.token_of_a();
    s.fixture.key(KEY_A, true);
    s.fixture.key(KEY_A, false);
    s.settle();

    let wb = s.wb;
    let ((), log) = capture(|| s.b_activates(wb, &token));

    assert_eq!(s.outcomes(), [Outcome::Typing]);
    let told = at_info(&log, DOES_NOTHING);
    assert_eq!(told.len(), 1, "{log:?}");
    let window = format!("{:?}", s.idb);
    assert_eq!(
        [told[0].field("window"), told[0].field("outcome")],
        [Some(window.as_str()), Some("Typing")]
    );
}

/// An activation with a token past its deadline is told at INFO.
#[test]
fn an_expired_token_is_told_at_info() {
    let mut s = Session::new();
    let token = s.token_of_a();
    s.fixture.state_mut().age_activation(TOKEN_LIFETIME);

    let wb = s.wb;
    let ((), log) = capture(|| s.b_activates(wb, &token));

    assert_eq!(s.outcomes(), [Outcome::Expired]);
    let told = at_info(&log, DOES_NOTHING);
    assert_eq!(told.len(), 1, "{log:?}");
    let window = format!("{:?}", s.idb);
    assert_eq!(
        [told[0].field("window"), told[0].field("outcome")],
        [Some(window.as_str()), Some("Expired")]
    );
}

/// An activation of a window with a token kokeWM does not know (swept after its deadline, of
/// an earlier run, or never made) is told at INFO, without the token string.
#[test]
fn an_activation_with_an_unknown_token_is_told_at_info() {
    let mut s = Session::new();

    let wb = s.wb;
    let ((), log) = capture(|| s.b_activates(wb, "not-a-token"));

    let told = at_info(
        &log,
        "an activation with a token kokeWM does not know does nothing",
    );
    assert_eq!(told.len(), 1, "{log:?}");
    let window = format!("{:?}", s.idb);
    assert_eq!(told[0].field("window"), Some(window.as_str()));
    assert!(
        !log.at_or_above(Level::INFO)
            .iter()
            .any(|line| line.as_written().contains("not-a-token")),
        "{log:?}"
    );
    assert_eq!(s.focus(), Some(s.ida));
}

/// D20 (judgment-log 148): eight activations that do nothing are told at INFO, then one
/// notice, then DEBUG; a click, even on the empty desktop, lets the next one be told at INFO
/// again.
#[test]
fn activations_that_do_nothing_are_told_at_info_eight_times_until_the_next_click() {
    let mut s = Session::new();
    let token =
        s.b.request_activation_token(TokenSpec {
            surface: Some(s.wb.into()),
            serial: false,
        })
        .expect("a token request");
    let token = s.answered(token, false);
    let wb = s.wb;

    let ((), log) = capture(|| {
        for _ in 0..10 {
            s.b_activates(wb, &token);
        }
    });

    assert_eq!(s.outcomes(), [Outcome::Refused; 10]);
    assert_eq!(at_info(&log, DOES_NOTHING).len(), 8, "{log:?}");
    let notice = "activations that do nothing are logged at DEBUG until the next click";
    assert_eq!(at_info(&log, notice).len(), 1, "{log:?}");
    assert_eq!(log.lines(DOES_NOTHING).len(), 10, "the rest at DEBUG");

    s.fixture.click(1000.0, 700.0);
    s.settle();
    let ((), log) = capture(|| s.b_activates(wb, &token));
    assert_eq!(at_info(&log, DOES_NOTHING).len(), 1, "{log:?}");
}

impl Session {
    /// The string of `client`'s `token`, once the compositor answered.
    fn answered(&mut self, token: ClientToken, of_a: bool) -> String {
        self.settle();
        let client = if of_a { &self.a } else { &self.b };
        client
            .activation_token(token)
            .expect("the compositor answered")
            .to_owned()
    }

    /// `b` opens a window it activates with `token` before it maps, as an application a
    /// launcher started does.
    fn b_opens_activated(&mut self, token: &str) -> (ClientToplevel, WindowId) {
        let window = self.b.create_toplevel_without_commit().expect("a toplevel");
        self.b.commit(window).expect("the initial commit");
        self.settle();
        self.b.activate(window, token).expect("a request");
        self.settle();
        self.b.ack_configure_and_attach(window).expect("mapped");
        self.settle();
        let id = self
            .fixture
            .state()
            .windows()
            .iter()
            .map(|(id, _)| id)
            .last()
            .expect("a window");
        (window, id)
    }

    fn origin(&self, id: WindowId) -> Option<LaunchOrigin> {
        self.fixture.state().launch_origin(id)
    }

    /// The middle of window `id`'s frame.
    fn middle(&self, id: WindowId) -> (f64, f64) {
        let rect = self.fixture.state().windows().rect(id).expect("its frame");
        (
            rect.left() + rect.width() / 2.0,
            rect.top() + rect.height() / 2.0,
        )
    }
}

/// m7-plan 4.4 (12 の 8): a window activated with a token that names the press of the client
/// asking for it (the click on `a` at (80, 70)) opens from that press, taken at its opening
/// though the activation waited for its map.
#[test]
fn a_launched_window_opens_from_the_press_its_token_named() {
    let mut s = Session::new();
    let token = s.token_of_a();
    let (_, id) = s.b_opens_activated(&token);
    let origin = s.origin(id).expect("an origin");
    assert_eq!(
        (origin.generation, origin.from, origin.velocity),
        (1, OriginFrom::Press(PressKind::Pointer), [0.0, 0.0])
    );
    assert_eq!((origin.at.x(), origin.at.y()), (80.0, 70.0));
}

/// The press may be a finger's: the window opens from where that came down.
#[test]
fn a_launched_window_opens_from_the_finger_its_token_named() {
    let mut s = Session::new();
    let screen = DeviceId(5);
    let panel = DeviceInfo {
        touch: true,
        ..DeviceInfo::new(screen, "a panel")
    };
    s.fixture.inject(InputEvent::DeviceAdded(panel));
    s.settle();
    s.a.take_touch().expect("the fingers");
    s.settle();
    for action in [FingerAction::Down([0.0625, 0.0625]), FingerAction::Up] {
        s.fixture.inject(InputEvent::Touch(TouchFrame {
            screen,
            changes: vec![FingerChange { slot: 0, action }],
            time_us: 1_000_000,
        }));
    }
    s.settle();

    let token = s.token_of_a();
    let (_, id) = s.b_opens_activated(&token);

    let origin = s.origin(id).expect("an origin");
    assert_eq!(origin.from, OriginFrom::Press(PressKind::Touch));
    assert_eq!((origin.at.x(), origin.at.y()), (80.0, 50.0));
}

/// A client cannot forge a press origin: a token that names another client's press, or a
/// press past its lifetime, gives none, and the window opens from its middle.
#[test]
fn a_token_that_names_no_press_of_its_client_opens_from_the_window() {
    let mut s = Session::new();
    s.fixture.click(10.0, 10.0);
    s.settle();
    let b_pressed = s.b.press_serial().expect("b got a press");
    let forged =
        s.a.request_activation_token_naming(b_pressed)
            .expect("a token request");
    let forged = s.answered(forged, true);
    let (_, id) = s.b_opens_activated(&forged);
    let origin = s.origin(id).expect("an origin");
    assert_eq!(origin.from, OriginFrom::Window, "another client's press");
    assert_eq!((origin.at.x(), origin.at.y()), s.middle(id));

    s.fixture
        .state_mut()
        .age_activation(super::press::PRESS_LIFETIME);
    let late = s.token_of_a();
    let (_, id) = s.b_opens_activated(&late);
    assert_eq!(
        s.origin(id).map(|o| o.from),
        Some(OriginFrom::Window),
        "a press past its lifetime"
    );
}

/// CX1-5: the origin is taken once per map: an activation once the window mapped changes
/// nothing, and a remap takes a new one (here, with no token, the window's middle).
#[test]
fn the_origin_is_taken_once_per_map_and_a_remap_takes_a_new_one() {
    let mut s = Session::new();
    let token = s.token_of_a();
    let (window, id) = s.b_opens_activated(&token);
    let first = s.origin(id).expect("an origin");

    s.fixture.click(40.0, 60.0);
    s.settle();
    let again = s.token_of_a();
    s.b_activates(window, &again);
    assert_eq!(s.origin(id), Some(first), "taken once");

    s.b.unmap(window).expect("unmapped");
    s.settle();
    assert_eq!(s.origin(id), None, "the map's generation ended");
    s.b.ack_configure_and_attach(window).expect("mapped again");
    s.settle();
    let second = s.origin(id).expect("an origin");
    assert_eq!((second.generation, second.from), (2, OriginFrom::Window));
}
