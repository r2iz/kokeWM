// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of a live cursor's input against the headless fixture (m8-plan 3.2's L2 rows that the
//! input's wiring makes true; m8-stage5-freeze 1.4): a press anywhere (the empty desktop, a
//! client, a Mod+drag of kokeWM's own, the expo) presses it and the last release of its buttons
//! ends it, a button outside its set
//! presses nothing, a client that hides the cursor hides it while its press follows the
//! buttons and it shows again pressed, and the VT's reset, the pointer leaving the outputs and
//! the lock cancel its press. (What it draws is its rest picture until the frame path draws
//! its motion.)

use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_policy::contract::{
    Command, CursorDecl, CursorLive, CursorLook, GridCell, GroupDecl, GroupId,
    Point as PolicyPoint, PolicyOutputId,
};

use super::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use crate::app::overview::Mode;
use crate::input::InputEvent;
use crate::testkit::client::{CursorShape, TestClient};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, KEY_LEFTMETA};

/// A 16 px red ring, half transparent while pressed.
fn ring() -> UiNode {
    UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(16.0)),
            height: Some(UiLength::Px(16.0)),
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        pressed: Some(UiStyle {
            opacity: Some(0.5),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    }
}

/// A fixture whose policy declared a live cursor everywhere, decorating the plain one,
/// counting `buttons` (the contract's bits), as kokeWM takes a batch's.
fn with_live_cursor(buttons: u32) -> Fixture {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let (root, _) =
        koke_policy::ui::check::cursor_tree(ring(), true).expect("the contract takes it");
    let decl = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: PolicyPoint { x: 0.0, y: 0.0 },
        scope: CursorScope::Everywhere,
        form: CursorForm::Decorate,
        brightness: 1.0,
        live: Some(CursorLive { buttons }),
    };
    let cursor = CursorDeclaration::of(CursorId(1), &decl).expect("a look");
    fixture
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
    fixture
}

/// Whether the live cursor shows, and whether it is pressed.
fn live(fixture: &mut Fixture) -> (bool, bool) {
    let (_, cursor) = fixture
        .state_mut()
        .cursor
        .declared
        .live_cursors()
        .next()
        .expect("the live cursor");
    (cursor.shows(), cursor.pressing())
}

/// A 64x48 window at the origin of the first output, the pointer on it at `at`.
fn window_under(fixture: &mut Fixture, at: (f64, f64)) -> TestClient {
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(at.0, at.1);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// A press anywhere presses it, on the empty desktop and on a client; a second button does
/// not end the press its first began, the last release does.
#[test]
fn a_press_anywhere_presses_it_and_the_last_release_ends_it() {
    let mut fixture = with_live_cursor(0);
    fixture.pointer_at(300.0, 300.0);
    assert_eq!(
        live(&mut fixture),
        (true, false),
        "it shows where the pointer is"
    );
    fixture.button(BTN_LEFT, true);
    assert_eq!(
        live(&mut fixture),
        (true, true),
        "pressed on the empty desktop"
    );
    fixture.button(BTN_RIGHT, true);
    fixture.button(BTN_LEFT, false);
    assert_eq!(
        live(&mut fixture),
        (true, true),
        "the right button holds it"
    );
    fixture.button(BTN_RIGHT, false);
    assert_eq!(live(&mut fixture), (true, false));

    let _client = window_under(&mut fixture, (10.0, 30.0));
    fixture.button(BTN_LEFT, true);
    assert_eq!(live(&mut fixture), (true, true), "pressed on a client");
    fixture.button(BTN_LEFT, false);
    assert_eq!(live(&mut fixture), (true, false));
}

/// m8-plan 3.2's "a press anywhere" through the presses kokeWM takes itself: a Mod+drag of a
/// window (the move grab: a decorating cursor shows through its shape) and a press in the expo
/// (on its cover) press it as a client's does, and their last release ends it.
#[test]
fn a_press_kokewm_takes_itself_presses_it_too() {
    let mut fixture = with_live_cursor(0);
    let client = window_under(&mut fixture, (10.0, 30.0));
    let window = fixture.state().windows.focus().expect("the window");
    let before = fixture.state().windows.rect(window);
    fixture.key(KEY_LEFTMETA, true);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(40.0, 50.0);
    assert_ne!(
        fixture.state().windows.rect(window),
        before,
        "the move grab moves it"
    );
    assert_eq!(
        live(&mut fixture),
        (true, true),
        "pressed under the move grab"
    );
    fixture.button(BTN_LEFT, false);
    assert_eq!(live(&mut fixture), (true, false));
    drop(client);

    fixture.bypass_trial_markers();
    let output = fixture.output_id();
    let groups = (0..2)
        .map(|i| GroupDecl {
            id: GroupId(i + 1),
            name: format!("{}", i + 1),
            output: None,
            cell: Some(GridCell { column: i, row: 0 }),
        })
        .collect();
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: GroupId(1),
                transition: None,
            },
        ],
        2,
    );
    fixture.pointer_at(300.0, 300.0);
    fixture.state_mut().open_expo();
    assert_eq!(
        fixture.state().overview_shown(),
        Some((Mode::Expo, output)),
        "the expo opens"
    );
    fixture.button(BTN_LEFT, true);
    assert!(live(&mut fixture).1, "pressed in the expo");
    fixture.button(BTN_LEFT, false);
    assert!(!live(&mut fixture).1);
}

/// A cursor of the left button alone is not pressed by the right one.
#[test]
fn a_button_outside_its_set_presses_nothing() {
    let mut fixture = with_live_cursor(0b1);
    fixture.pointer_at(300.0, 300.0);
    fixture.button(BTN_RIGHT, true);
    assert_eq!(live(&mut fixture), (true, false));
    fixture.button(BTN_LEFT, true);
    assert_eq!(live(&mut fixture), (true, true));
}

/// A client that hides the cursor hides it (it plays nothing) while its press follows the
/// buttons; when the client shows a cursor again, it shows pressed from the press then.
#[test]
fn hidden_by_a_client_it_keeps_its_press_and_shows_again_pressed() {
    let mut fixture = with_live_cursor(0);
    let mut client = window_under(&mut fixture, (10.0, 30.0));
    assert_eq!(live(&mut fixture), (true, false));
    client.hide_cursor().expect("hidden");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        live(&mut fixture),
        (false, false),
        "hidden with the plain cursor"
    );
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        live(&mut fixture),
        (false, true),
        "its press follows unseen"
    );
    client
        .set_cursor_shape(CursorShape::Text)
        .expect("a shape request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(live(&mut fixture), (true, true), "shown again, pressed");
    fixture.button(BTN_LEFT, false);
    assert_eq!(live(&mut fixture), (true, false));
}

/// The VT's reset (the session paused), the pointer leaving the outputs and the lock end
/// its press (RELEASE alone: `live::tests`); off the outputs and locked it does not show.
#[test]
fn the_reset_the_leave_and_the_lock_cancel_its_press() {
    let mut fixture = with_live_cursor(0);
    fixture.pointer_at(300.0, 300.0);
    fixture.button(BTN_LEFT, true);
    fixture.inject(InputEvent::PointerReset);
    assert_eq!(live(&mut fixture), (true, false), "the reset");
    fixture.button(BTN_LEFT, true);
    assert_eq!(live(&mut fixture), (true, true), "pressed again");
    fixture.inject(InputEvent::PointerLeft);
    assert_eq!(live(&mut fixture), (false, false), "off the outputs");
    fixture.pointer_at(300.0, 300.0);
    fixture.button(BTN_LEFT, true);
    assert_eq!(live(&mut fixture), (true, true));
    let mut locker = fixture.connect().expect("a locker");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(live(&mut fixture), (false, false), "locked");
}

/// Regression for M1: during an interactive move drag (`Mod+Left`), a pointer jump outside the
/// window's pre-motion rectangle moves the window under the pointer synchronously in
/// `pointer.motion`; a `CursorForm::Decorate` live cursor scoped to that window must stay shown
/// rather than reading the stale pre-motion hit.
#[test]
fn a_window_scoped_decorating_live_cursor_stays_shown_across_a_fast_move_drag() {
    use koke_policy::contract::WindowMatch;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let (root, _) =
        koke_policy::ui::check::cursor_tree(ring(), true).expect("the contract takes it");
    let decl = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: PolicyPoint { x: 0.0, y: 0.0 },
        scope: CursorScope::Windows(WindowMatch {
            app_id: "drag-target".into(),
            roles: Vec::new(),
        }),
        form: CursorForm::Decorate,
        brightness: 1.0,
        live: Some(CursorLive { buttons: 0 }),
    };
    let cursor = CursorDeclaration::of(CursorId(1), &decl).expect("a look");
    fixture
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");

    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client
        .set_app_id(toplevel, "drag-target")
        .expect("set app_id");
    client.commit(toplevel).expect("commit app_id");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    // Pointer on the window at (10, 30): scoped live cursor shows.
    fixture.pointer_at(10.0, 30.0);
    assert_eq!(live(&mut fixture), (true, false));

    // Begin Mod+Left interactive move drag.
    let window = fixture.state().windows.focus().expect("the window");
    let before = fixture.state().windows.rect(window);
    fixture.key(KEY_LEFTMETA, true);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    assert_eq!(live(&mut fixture), (true, true));

    // Jump far outside the pre-drag window bounds (64x48): the drag moves the window so it is
    // still under the pointer at (400, 300), and the window-scoped live cursor must stay shown.
    fixture.pointer_at(400.0, 300.0);
    assert_ne!(
        fixture.state().windows.rect(window),
        before,
        "interactive move relocated the window"
    );
    assert_eq!(
        live(&mut fixture),
        (true, true),
        "window-scoped decorating live cursor must remain shown mid-drag"
    );

    fixture.button(BTN_LEFT, false);
    assert_eq!(live(&mut fixture), (true, false));
}
