// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's switcher against the headless fixture (m4-plan E13's L2): Alt+Tab shows the
//! output's windows small on a row (those hidden by their group too) and goes through them
//! while Alt is held; letting Alt go asks the policy to activate the window chosen (from the
//! switcher), which shows it; Escape closes without a choice. The switcher's Alt+Tab comes
//! before the policy's. On the product path (O4's stage 3: the default package's declared
//! switcher and fast switcher, `Switcher.cs` and `FastSwitcher.cs`); today's numbers (the
//! dimming, the brightness, the fade's speed) are today's Rust switcher's, which stays as the
//! parity tool's reference (`parity::switcher_tests`). Known difference held here: the
//! declared switcher is Opening while it fades in (500 ms; S3, the phase's name only: today's
//! is Active at once and fades all the same).

use std::os::unix::net::UnixStream;
use std::time::Duration;

use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};
use koke_time::{Clock as _, MonoTime};

use super::Phase;
use super::product_tests::thumbnails;
use super::product_tests::{FAST_SWITCHER, SWITCHER, product};
use super::switcher::{BACKDROP, DIMMED, SPEED};
use crate::app::client::ClientCaps;
use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::{Effect, policy_window};
use crate::elements::scene::SceneSnapshot;
use crate::testkit::client::{
    ClientToplevel, GrabEvent, ImEvent, SeatEvent, ShmContents, TestClient, TextInputRequest,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_ESC, KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHTALT, KEY_TAB};
use crate::wm::WindowId;
use crate::wm::groups::GroupId;
use crate::wm::ops::WmOp;

/// Three windows of one client, and their ids front to back; the heavy effects' trial
/// markers bypassed (the switcher runs).
fn three() -> (Fixture, TestClient, Vec<ClientToplevel>, [WindowId; 3]) {
    let mut fixture = Fixture::new().expect("a fixture");
    product(&mut fixture);
    three_in(fixture)
}

/// [`three`] in `fixture`.
fn three_in(mut fixture: Fixture) -> (Fixture, TestClient, Vec<ClientToplevel>, [WindowId; 3]) {
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    let toplevels: Vec<ClientToplevel> = (0..3)
        .map(|_| fixture.map_toplevel(&mut client).expect("a toplevel"))
        .collect();
    let stack: Vec<WindowId> = fixture.state().windows().world().stack.clone();
    let [front, middle, back] = stack[..] else {
        panic!("three windows: {stack:?}");
    };
    client.take_seat_events();
    (fixture, client, toplevels, [front, middle, back])
}

/// The windows of `scene`'s switcher, front to back, as ids, with their tints.
fn row(fixture: &Fixture, scene: &SceneSnapshot) -> Vec<(WindowId, [f32; 4])> {
    let output = fixture.output_id();
    (thumbnails(fixture.state(), scene, output).into_iter())
        .map(|t| (t.window, t.tint))
        .collect()
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// m4-plan E13: Alt+Tab opens the switcher on the window behind the focused one: the
/// windows on a row, the chosen one in front at full brightness and the others at 0.7, all
/// fading in over 500 ms over the dimmed desktop; Tab goes on, Shift+Tab back. Letting Alt
/// go asks the policy to activate the chosen window from the switcher (FloatingPolicy
/// allows it): it is focused, the switcher closes at once, and no client got the keys.
#[test]
fn alt_tab_goes_through_the_windows_and_letting_alt_go_activates_one() {
    let (mut fixture, mut client, toplevels, [front, middle, back]) = three();
    let output = fixture.output_id();
    let start = MonotonicClock.now();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    assert_eq!(fixture.state().overview_shown(), Some((SWITCHER, output)));
    assert_eq!(
        fixture.state().overview_phase(),
        Phase::Opening,
        "S3: Opening while it fades in"
    );
    assert_eq!(fixture.state().windows().focus(), Some(front), "not yet");

    let faded = fixture
        .state_mut()
        .scene_at(output, after(start, SPEED + Duration::from_millis(5)));
    assert_eq!(fixture.state().overview_phase(), Phase::Active);
    let declared = faded.declared.as_ref().expect("the declared switcher");
    assert!(!declared.hides_behind());
    let dimming = declared.background.as_ref().expect("a dimming").color.a();
    assert!((dimming - BACKDROP).abs() < 1e-6, "{dimming}");
    let dim = DIMMED as f32;
    assert_eq!(
        row(&fixture, &faded),
        [
            (middle, [1.0; 4]),
            (front, [dim, dim, dim, 1.0]),
            (back, [dim, dim, dim, 1.0]),
        ]
    );
    assert!(!faded.windows.is_empty(), "the desktop shows behind");
    let half = fixture
        .state_mut()
        .scene_at(output, after(start, Duration::from_millis(100)));
    let fading = row(&fixture, &half)[0].1;
    assert!(fading[3] > 0.0 && fading[3] < 1.0, "{fading:?}");

    fixture.key_combo(&[KEY_TAB]);
    let now = fixture
        .state_mut()
        .scene_at(output, after(MonotonicClock.now(), SPEED));
    assert_eq!(row(&fixture, &now)[0].0, back);
    fixture.key(KEY_LEFTSHIFT, true);
    fixture.key_combo(&[KEY_TAB]);
    fixture.key(KEY_LEFTSHIFT, false);
    let now = fixture
        .state_mut()
        .scene_at(output, after(MonotonicClock.now(), SPEED));
    assert_eq!(row(&fixture, &now)[0].0, middle, "back with Shift");

    fixture.key(KEY_LEFTALT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().windows().focus(), Some(middle));
    let closed = fixture.state_mut().scene_at(output, MonotonicClock.now());
    assert!(closed.declared.is_none() && closed.overview.is_none());
    let keys: Vec<u32> = client
        .take_seat_events()
        .iter()
        .filter_map(|e| match e {
            SeatEvent::Key { key, .. } => Some(*key),
            _ => None,
        })
        .collect();
    assert!(
        !keys.contains(&KEY_TAB) && !keys.contains(&KEY_LEFTSHIFT),
        "{keys:?}"
    );
    let _ = toplevels;
}

/// ADR-035 decision 2: from a modal dialog, one step leads past its parent, which would give
/// the focus back to the dialog, to the next window, and a step back over it to the dialog;
/// Alt+Escape's switcher too. While the dialog is minimized, its parent is a stop (the second:
/// the switcher shows minimized windows).
#[test]
fn a_switcher_steps_past_the_parent_of_a_modal_dialog() {
    steps_past_the_parent_of_a_modal_dialog(three());
}

/// So do kokeWM's own switchers, which stand in without the default package's.
#[test]
fn a_built_in_switcher_steps_past_the_parent_of_a_modal_dialog() {
    let fixture = Fixture::new().expect("a fixture");
    steps_past_the_parent_of_a_modal_dialog(three_in(fixture));
}

fn steps_past_the_parent_of_a_modal_dialog(
    (mut fixture, mut client, toplevels, [front, middle, _]): (
        Fixture,
        TestClient,
        Vec<ClientToplevel>,
        [WindowId; 3],
    ),
) {
    let dialog = fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |c, top| {
            c.set_parent(top, toplevels[2])
        })
        .expect("a dialog");
    let hint = client.xdg_dialog(dialog).expect("a dialog object");
    hint.set_modal();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let dialog = fixture.state().windows().world().stack[0];
    let focus_after = |fixture: &mut Fixture, keys: &[&[u32]]| {
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Raise(front)));
        (fixture.state_mut()).apply_effect(Effect::Wm(WmOp::Focus(Some(dialog))));
        assert_eq!(
            fixture.state().windows().world().stack[..2],
            [dialog, front]
        );
        fixture.key(KEY_LEFTALT, true);
        for combo in keys {
            fixture.key_combo(combo);
        }
        fixture.key(KEY_LEFTALT, false);
        fixture.state().windows().focus()
    };
    let (tab, back_tab): (&[u32], &[u32]) = (&[KEY_TAB], &[KEY_LEFTSHIFT, KEY_TAB]);
    for (keys, want) in [
        (vec![tab], middle),
        (vec![tab, tab, back_tab], middle),
        (vec![tab, back_tab], dialog),
        (vec![&[KEY_ESC]], middle),
    ] {
        assert_eq!(focus_after(&mut fixture, &keys), Some(want), "{keys:?}");
    }

    let minimize = Effect::Wm(WmOp::SetMinimized(dialog, true));
    fixture.state_mut().apply_effect(minimize);
    let state = fixture.state_mut();
    state.apply_effect(Effect::Wm(WmOp::Raise(middle)));
    state.apply_effect(Effect::Wm(WmOp::Focus(Some(middle))));
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(tab);
    fixture.key_combo(tab);
    fixture.key(KEY_LEFTALT, false);
    assert_eq!(fixture.state().windows().focus(), Some(front), "a stop");
}

/// Escape closes the switcher without a choice: the focus stays.
#[test]
fn escape_closes_the_switcher_without_a_choice() {
    let (mut fixture, _client, _, [front, ..]) = three();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    fixture.key(KEY_LEFTALT, false);
    assert_eq!(fixture.state().windows().focus(), Some(front));
}

/// The switcher goes through the windows their groups hide too (as the policy's Alt+Tab
/// cycle did): Alt+Shift+Tab from the front window reaches the back one, of a group the
/// output does not show; letting Alt go shows its group and focuses it.
#[test]
fn the_switcher_reaches_a_window_its_group_hides() {
    let (mut fixture, _client, _, [front, middle, back]) = three();
    let output = PolicyOutputId(fixture.output_id().0);
    let groups = (1..=2)
        .map(|n| GroupDecl {
            id: PolicyGroupId(n),
            name: format!("{n}"),
            output: None,
            cell: Some(GridCell {
                column: n - 1,
                row: 0,
            }),
        })
        .collect();
    let set = |id, group| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(group)),
    };
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            set(back, 1),
            set(middle, 2),
            set(front, 2),
            Command::ActivateGroup {
                output,
                group: PolicyGroupId(2),
                transition: None,
            },
        ],
        2,
    );
    assert!(!fixture.state().windows().is_shown(back));
    fixture.key(KEY_LEFTALT, true);
    fixture.key(KEY_LEFTSHIFT, true);
    fixture.key_combo(&[KEY_TAB]);
    fixture.key(KEY_LEFTSHIFT, false);
    let id = fixture.output_id();
    let scene = fixture.state_mut().scene_at(id, MonotonicClock.now());
    assert_eq!(row(&fixture, &scene)[0].0, back);
    fixture.key(KEY_LEFTALT, false);
    assert_eq!(fixture.state().windows().focus(), Some(back));
    assert_eq!(
        fixture.state().windows().shown_group(fixture.output_id()),
        Some(GroupId(1))
    );
    assert!(fixture.state().windows().is_shown(back));
}

/// [`three`] with a text input enabled on the focused (front) window and an input method
/// active for it that grabs the keyboard (as fcitx5 does at each activation): the window's
/// client, then the input method's.
fn three_typing() -> (Fixture, TestClient, TestClient, [WindowId; 3]) {
    let (mut fixture, mut client, _, ids) = three();
    let text_input = client.text_input().expect("a text input");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
    fixture
        .state_mut()
        .insert_client_with(server_end, ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD)
        .expect("a privileged client");
    let mut im = TestClient::new(client_end).expect("a client");
    // The first round trip delivers the globals, the second the binds they trigger.
    fixture.roundtrip(&mut im).expect("a roundtrip");
    fixture.roundtrip(&mut im).expect("a roundtrip");
    im.create_input_method().expect("an input method");
    fixture.roundtrip(&mut im).expect("a roundtrip");
    client
        .text_input_requests(
            text_input,
            &[TextInputRequest::Enable, TextInputRequest::Commit],
        )
        .expect("requests");
    fixture
        .settle(&mut [&mut client, &mut im])
        .expect("settled");
    assert!(im.take_input_method_events().contains(&ImEvent::Activate));
    im.grab_keyboard().expect("a grab");
    fixture
        .settle(&mut [&mut client, &mut im])
        .expect("settled");
    im.take_grab_events();
    client.take_seat_events();
    (fixture, client, im, ids)
}

/// The input method's grab took the press of Alt (it matches no binding); Alt+Tab opens the
/// switcher all the same, and the switcher takes the keyboard from the text input. Letting
/// Alt go chooses at once, whoever had its press (CP-M4-4 R3-1).
#[test]
fn letting_go_of_an_alt_the_input_method_took_chooses_in_the_switcher() {
    let (mut fixture, mut client, mut im, [_, middle, _]) = three_typing();
    let output = fixture.output_id();
    fixture.key(KEY_LEFTALT, true);
    fixture
        .settle(&mut [&mut client, &mut im])
        .expect("settled");
    assert!(
        im.take_grab_events().contains(&GrabEvent::Key {
            key: KEY_LEFTALT,
            pressed: true
        }),
        "the grab took Alt"
    );
    fixture.key_combo(&[KEY_TAB]);
    fixture
        .settle(&mut [&mut client, &mut im])
        .expect("settled");
    assert_eq!(fixture.state().overview_shown(), Some((SWITCHER, output)));

    fixture.key(KEY_LEFTALT, false);
    fixture
        .settle(&mut [&mut client, &mut im])
        .expect("settled");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().windows().focus(), Some(middle));
}

/// The same with the fast switcher's Alt+Escape.
#[test]
fn letting_go_of_an_alt_the_input_method_took_chooses_in_the_fast_switcher() {
    let (mut fixture, mut client, mut im, [_, middle, _]) = three_typing();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_ESC]);
    fixture
        .settle(&mut [&mut client, &mut im])
        .expect("settled");
    assert_eq!(
        fixture.state().overview_shown().map(|(mode, _)| mode),
        Some(FAST_SWITCHER)
    );

    fixture.key(KEY_LEFTALT, false);
    fixture
        .settle(&mut [&mut client, &mut im])
        .expect("settled");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().windows().focus(), Some(middle));
}

/// Alt handed from one Alt key to the other holds the switcher: the left one's release does
/// not choose while the right one is down, and the right one's release (whose press the
/// mode took) chooses (CP-M4-4 R3-1).
#[test]
fn alt_handed_to_the_other_alt_key_holds_the_switcher_until_it_goes_up() {
    let (mut fixture, _client, _, [_, middle, _]) = three();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    fixture.key(KEY_RIGHTALT, true);
    fixture.key(KEY_LEFTALT, false);
    assert_eq!(
        fixture.state().overview_phase(),
        Phase::Opening,
        "still open (S3: Opening while it fades in)"
    );

    fixture.key(KEY_RIGHTALT, false);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().windows().focus(), Some(middle));
}

/// J-1261 (CP-M4-3 Q3-4 for the switcher, CP-M4-4 R3-5): a window that goes while the
/// switcher is open leaves its row: the row stays on the window it is on, or goes to the one
/// after the window that went, sliding there; letting Alt go activates a window that is
/// there; with none left, the switcher closes without a choice.
#[test]
fn the_switcher_leaves_out_the_windows_that_went() {
    let (mut fixture, mut client, toplevels, [front, middle, back]) = three();
    let output = fixture.output_id();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    let ids = |fixture: &mut Fixture| -> Vec<WindowId> {
        let scene = fixture
            .state_mut()
            .scene_at(output, after(MonotonicClock.now(), SPEED));
        let mut placed: Vec<WindowId> = row(fixture, &scene).iter().map(|(id, _)| *id).collect();
        placed.sort();
        placed
    };
    let chosen = |fixture: &mut Fixture| -> WindowId {
        let scene = fixture
            .state_mut()
            .scene_at(output, after(MonotonicClock.now(), SPEED));
        row(fixture, &scene)[0].0
    };
    assert_eq!(chosen(&mut fixture), middle);

    // The toplevels were made back to front: [back, middle, front].
    client
        .destroy_toplevel(toplevels[1])
        .expect("the middle window goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let mut left = vec![front, back];
    left.sort();
    assert_eq!(ids(&mut fixture), left, "it left the row");
    assert_eq!(chosen(&mut fixture), back, "on the one after it");

    client.unmap(toplevels[2]).expect("the front window unmaps");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(ids(&mut fixture), [back]);
    client
        .destroy_toplevel(toplevels[0])
        .expect("the back window goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().overview_phase(),
        Phase::Inactive,
        "no window left: closed without a choice"
    );
    fixture.key(KEY_LEFTALT, false);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
}

/// J-1261: the window the switcher is on goes right before Alt is let go: the window after
/// it is activated, not the one that went.
#[test]
fn the_switcher_chooses_a_window_that_is_there() {
    let (mut fixture, mut client, toplevels, [_, _, back]) = three();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    client
        .destroy_toplevel(toplevels[1])
        .expect("the middle window goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.key(KEY_LEFTALT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(fixture.state().windows().focus(), Some(back));
}

/// J-1261: a window before the chosen one goes: the row closes up from where the windows
/// that stay were drawn (the chosen one does not jump a place to the side), and slides the
/// chosen one back to the middle.
#[test]
fn a_window_going_before_the_chosen_one_closes_the_row_up_without_a_jump() {
    let (mut fixture, mut client, toplevels, [_, middle, back]) = three();
    let output = fixture.output_id();
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    let middle_of = |fixture: &mut Fixture, id: WindowId, t: MonoTime| -> f64 {
        let scene = fixture.state_mut().scene_at(output, t);
        let rest = fixture.state().windows().rect(id).expect("a rect");
        let m = thumbnails(fixture.state(), &scene, output)
            .into_iter()
            .find(|t| t.window == id)
            .expect("on the row");
        m.at(rest.left() + rest.width() / 2.0, rest.top()).0
    };
    let steady = after(MonotonicClock.now(), SPEED);
    let centered = middle_of(&mut fixture, middle, steady);
    let place = middle_of(&mut fixture, back, steady) - centered;
    assert!(place > 0.0, "the row goes on to the right: {place}");

    // The toplevels were made back to front: [back, middle, front].
    client
        .destroy_toplevel(toplevels[2])
        .expect("the front window goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let right_after = middle_of(&mut fixture, middle, MonotonicClock.now());
    assert!(
        (right_after - centered).abs() < place / 4.0,
        "drawn where it was: {right_after} for {centered} (a place is {place})"
    );
    let settled = middle_of(&mut fixture, middle, after(MonotonicClock.now(), SPEED));
    assert!(
        (settled - centered).abs() < 1e-6,
        "{settled} for {centered}"
    );
    fixture.key(KEY_LEFTALT, false);
}

/// CP-M4-4 R3-2: the switcher's row is laid out on its output's area: a change of another
/// output leaves it open, a change of its own ends it.
#[test]
fn a_change_of_its_output_ends_the_switcher_and_of_another_does_not() {
    use koke_geom::{OutputFrame, Point};
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture.bypass_trial_markers();
    product(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    for _ in 0..2 {
        fixture.map_toplevel(&mut client).expect("a toplevel");
    }
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    fixture.pointer_at(100.0, 100.0);
    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    assert_eq!(fixture.state().overview_shown(), Some((SWITCHER, left)));
    let moved = |fixture: &Fixture, id| {
        let f = fixture.state().output_frame(id).expect("a frame");
        OutputFrame::new(
            Point::new(f.origin().x(), 50),
            f.mode_size(),
            f.scale(),
            f.transform(),
        )
        .expect("moved")
    };
    let frame = moved(&fixture, right);
    fixture.change_output_of(right, frame);
    assert!(
        matches!(
            fixture.state().overview_phase(),
            Phase::Opening | Phase::Active
        ),
        "another output (S3: Opening while it fades in)"
    );
    let frame = moved(&fixture, left);
    fixture.change_output_of(left, frame);
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive, "its own");
    fixture.key(KEY_LEFTALT, false);
}
