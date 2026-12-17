// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the window under the pointer as the policy hears of it (judgment-log 147), against the
//! headless fixture with FloatingPolicy, as the events the policy was told: the motions onto
//! another window, the looks under a still pointer, one look per policy batch, the holds and
//! their end, and the change of the focus that arms the next motion.

use koke_geom::Point;
use koke_policy::contract::{self, Command, Event, HoverCause};

use crate::app::focus::{FocusTarget, Hit};
use crate::app::overview::{End, Mode};
use crate::app::policy::bridge;
use crate::input::InputEvent;
use crate::testkit::client::{
    ClientPopup, ClientToplevel, DecorationMode, LayerSpec, PopupParent, PopupSpec, ShmContents,
    TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::wm::WindowId;

/// The hover notices the policy was told since the last call, as the window told and why.
#[derive(Default)]
struct Told {
    seen: usize,
}

impl Told {
    fn next(&mut self, fixture: &Fixture) -> Vec<(Option<WindowId>, HoverCause)> {
        let events = fixture.state().policy_events();
        let told = events[self.seen..]
            .iter()
            .filter_map(|event| match event {
                Event::PointerHover { window, cause, .. } => {
                    Some((window.map(bridge::window), *cause))
                }
                _ => None,
            })
            .collect();
        self.seen = events.len();
        told
    }
}

/// Where the pointer was as the policy was told of the last hover notice.
fn last_pointer(fixture: &Fixture) -> Option<(f64, f64)> {
    fixture
        .state()
        .policy_events()
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::PointerHover { pointer, .. } => Some((pointer.x, pointer.y)),
            _ => None,
        })
}

/// The ids of the windows, in the order they were added (none was removed before).
fn window_ids(fixture: &Fixture) -> Vec<WindowId> {
    fixture.state().windows().iter().map(|(id, _)| id).collect()
}

/// A fixture with one client and its two windows: the back one at the origin (64x48) and
/// the front one at (32, 32), which has the focus. Both are under (40, 40); (10, 10) is on
/// the back one alone, (50, 50) on the front one alone.
fn two_windows() -> (Fixture, TestClient, ClientToplevel, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let back = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let front = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client, back, front)
}

/// [`two_windows`] with the pointer at (40, 40), on the front window, told; and the ids of
/// the back and the front window.
fn still_on_both() -> (Fixture, TestClient, ClientToplevel, [WindowId; 2], Told) {
    let (mut fixture, client, _, front) = two_windows();
    let [back_id, front_id] = window_ids(&fixture)[..] else {
        panic!("two windows");
    };
    let mut told = Told::default();
    fixture.pointer_at(40.0, 40.0);
    assert_eq!(told.next(&fixture), [(Some(front_id), HoverCause::Motion)]);
    (fixture, client, front, [back_id, front_id], told)
}

/// The policy's commands, as one batch of a session of version 5.
fn apply(fixture: &mut Fixture, commands: Vec<Command>) {
    fixture.state_mut().apply_commands(commands, 5);
}

fn raise(id: WindowId) -> Command {
    Command::Raise {
        id: bridge::policy_window(id),
    }
}

fn lower(id: WindowId) -> Command {
    Command::Lower {
        id: bridge::policy_window(id),
    }
}

fn visible(id: WindowId, visible: bool) -> Command {
    Command::SetVisible {
        id: bridge::policy_window(id),
        visible,
    }
}

fn minimized(id: WindowId) -> Command {
    Command::SetMinimized {
        id: bridge::policy_window(id),
        minimized: true,
        transition: None,
    }
}

fn focus(id: WindowId) -> Command {
    Command::Focus {
        id: bridge::policy_window(id),
    }
}

/// Window `id` at (`x`, `y`), at its size (64x48).
fn place(id: WindowId, x: f64, y: f64) -> Command {
    Command::Place {
        id: bridge::policy_window(id),
        rect: contract::Rect {
            x,
            y,
            width: 64.0,
            height: 48.0,
        },
        transition: None,
    }
}

/// A buffer of `size`.
fn buffer(size: (i32, i32)) -> ShmContents {
    ShmContents::SizedPattern {
        width: size.0,
        height: size.1,
    }
}

/// Maps a toplevel whose client asks for server-side decorations before the initial commit
/// (64x48 at the origin, in a frame of 70x79: a 3 px border all round and a 25 px title bar).
fn map_decorated(fixture: &mut Fixture, client: &mut TestClient) -> ClientToplevel {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    toplevel
}

/// Maps a popup of `toplevel` placed by `spec`, asking for a grab before its initial commit
/// if `grab`.
fn map_popup(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    spec: PopupSpec,
    grab: bool,
) -> ClientPopup {
    let popup = client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    if grab {
        client.grab_popup(popup).expect("a grab request");
    }
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_popup_and_attach(popup, buffer(spec.size))
        .expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    popup
}

#[test]
fn crossing_windows_tells_each_window_once_and_motion_within_one_tells_nothing() {
    let (mut fixture, _client, _, _) = two_windows();
    let [back, front] = window_ids(&fixture)[..] else {
        panic!("two windows");
    };
    let mut told = Told::default();
    assert_eq!(told.next(&fixture), [], "nothing before the pointer moves");

    fixture.pointer_at(10.0, 10.0);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Motion)]);
    assert_eq!(last_pointer(&fixture), Some((10.0, 10.0)));
    fixture.pointer_at(12.0, 14.0);
    assert_eq!(told.next(&fixture), [], "within the same window");
    fixture.pointer_at(50.0, 50.0);
    assert_eq!(told.next(&fixture), [(Some(front), HoverCause::Motion)]);
    fixture.pointer_at(200.0, 200.0);
    assert_eq!(
        told.next(&fixture),
        [(None, HoverCause::Motion)],
        "the desktop"
    );
}

/// The border with its resize edges, the title bar, the client's surface and a popup outside
/// the frame are all the one window.
#[test]
fn a_window_s_decoration_and_its_popups_are_the_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_decorated(&mut fixture, &mut client);
    let [id] = window_ids(&fixture)[..] else {
        panic!("one window");
    };
    map_popup(
        &mut fixture,
        &mut client,
        toplevel,
        PopupSpec::at((40, 40), (100, 50)),
        false,
    );
    let mut told = Told::default();

    fixture.pointer_at(1.0, 50.0);
    assert!(matches!(
        fixture.state().hit(Point::new(1.0, 50.0)),
        Some(Hit::Decoration(..))
    ));
    assert_eq!(told.next(&fixture), [(Some(id), HoverCause::Motion)]);
    for at in [(12.0, 10.0), (10.0, 40.0), (120.0, 100.0)] {
        fixture.pointer_at(at.0, at.1);
        assert_eq!(told.next(&fixture), [], "at {at:?}");
    }
    assert!(matches!(
        fixture.state().hit(Point::new(120.0, 100.0)),
        Some(Hit::Surface {
            target: FocusTarget::Window(_),
            ..
        })
    ));
    fixture.pointer_at(300.0, 300.0);
    assert_eq!(told.next(&fixture), [(None, HoverCause::Motion)]);
}

/// A layer surface is no window, nor is the outside of the outputs.
#[test]
fn a_layer_surface_and_the_outside_are_no_window() {
    let (mut fixture, mut client, _, _) = two_windows();
    let back = window_ids(&fixture)[0];
    let osd = client
        .create_layer_surface(&LayerSpec::osd((100, 100)))
        .expect("a layer surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_layer_and_attach(osd)
        .expect("a drawn layer surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(matches!(
        fixture.state().hit(Point::new(640.0, 400.0)),
        Some(Hit::Surface {
            target: FocusTarget::Layer(_),
            ..
        })
    ));
    let mut told = Told::default();

    fixture.pointer_at(10.0, 10.0);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Motion)]);
    fixture.pointer_at(640.0, 400.0);
    assert_eq!(
        told.next(&fixture),
        [(None, HoverCause::Motion)],
        "the layer"
    );
    fixture.pointer_at(10.0, 10.0);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Motion)]);
    fixture.inject(InputEvent::PointerLeft);
    assert_eq!(told.next(&fixture), [(None, HoverCause::Motion)], "outside");
}

/// The policy changes what is under a still pointer, one command at a time, or a client
/// destroys the window there: the window under it now is told as a scene change, if another.
#[test]
fn what_changes_under_a_still_pointer_is_told_as_scene() {
    type Case = (&'static str, fn([WindowId; 2]) -> Vec<Command>);
    let to_back: [Case; 4] = [
        ("the back window raised", |[back, _]| vec![raise(back)]),
        ("the front window lowered", |[_, front]| vec![lower(front)]),
        ("the front window hidden", |[_, front]| {
            vec![visible(front, false)]
        }),
        ("the front window minimized", |[_, front]| {
            vec![minimized(front)]
        }),
    ];
    for (case, commands) in to_back {
        let (mut fixture, _client, _, ids, mut told) = still_on_both();
        apply(&mut fixture, commands(ids));
        assert_eq!(
            told.next(&fixture),
            [(Some(ids[0]), HoverCause::Scene)],
            "{case}"
        );
    }

    let (mut fixture, _client, _, [back, front], mut told) = still_on_both();
    apply(&mut fixture, vec![place(back, 0.0, 10.0)]);
    assert_eq!(told.next(&fixture), [], "the front window is still there");
    apply(&mut fixture, vec![place(front, 300.0, 300.0)]);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Scene)]);
    apply(&mut fixture, vec![place(back, 300.0, 100.0)]);
    assert_eq!(
        told.next(&fixture),
        [(None, HoverCause::Scene)],
        "placed away"
    );

    let (mut fixture, mut client, front, [back, _], mut told) = still_on_both();
    client.destroy_toplevel(front).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        told.next(&fixture),
        [(Some(back), HoverCause::Scene)],
        "the window behind the one destroyed"
    );
}

/// A policy batch tells the window under the pointer once, at its end: the windows it hides
/// and shows on the way (a workspace's switch) are not told.
#[test]
fn a_policy_batch_tells_only_the_scene_it_ends_with() {
    let (mut fixture, _client, _, [back, front], mut told) = still_on_both();
    apply(
        &mut fixture,
        vec![visible(front, false), visible(back, false)],
    );
    assert_eq!(told.next(&fixture), [(None, HoverCause::Scene)]);
    apply(&mut fixture, vec![visible(back, true)]);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Scene)]);
    apply(
        &mut fixture,
        vec![visible(back, false), visible(back, true)],
    );
    assert_eq!(
        told.next(&fixture),
        [],
        "the same window at the batch's end"
    );
}

/// While a button is down nothing is told; at the release, the window there as a scene
/// change, which leaves one motion within it armed while another window has the focus (the
/// press focused the back window).
#[test]
fn no_notice_while_a_button_is_down_then_the_window_there_as_scene() {
    let (mut fixture, _client, _, _) = two_windows();
    let [back, front] = window_ids(&fixture)[..] else {
        panic!("two windows");
    };
    let mut told = Told::default();
    fixture.pointer_at(10.0, 10.0);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Motion)]);

    fixture.button(BTN_LEFT, true);
    assert_eq!(fixture.state().window_focus(), Some(back));
    fixture.pointer_at(50.0, 50.0);
    assert_eq!(told.next(&fixture), [], "the press and the drag");
    fixture.button(BTN_LEFT, false);
    assert_eq!(told.next(&fixture), [(Some(front), HoverCause::Scene)]);
    fixture.pointer_at(52.0, 52.0);
    assert_eq!(
        told.next(&fixture),
        [(Some(front), HoverCause::MotionUnfocused)]
    );
    fixture.pointer_at(54.0, 54.0);
    assert_eq!(told.next(&fixture), []);
}

/// During a move nothing is told, whatever goes under the pointer (the policy raises the
/// back window under it); at the drop, the window there.
#[test]
fn no_notice_during_a_move_then_the_window_there() {
    let (mut fixture, _client, _, _) = two_windows();
    let [back, front] = window_ids(&fixture)[..] else {
        panic!("two windows");
    };
    let mut told = Told::default();
    fixture.pointer_at(50.0, 50.0);
    assert_eq!(told.next(&fixture), [(Some(front), HoverCause::Motion)]);

    fixture.key(KEY_LEFTMETA, true);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(40.0, 40.0);
    let moved = fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .find(|w| w.id == front)
        .map(|w| (w.rect.left(), w.rect.top()));
    assert_eq!(
        moved,
        Some((22.0, 22.0)),
        "the front window follows the pointer"
    );
    apply(&mut fixture, vec![raise(back)]);
    assert_eq!(fixture.state().windows().world().stack[0], back);
    fixture.pointer_at(41.0, 41.0);
    assert_eq!(told.next(&fixture), [], "the move");
    fixture.button(BTN_LEFT, false);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Scene)]);
}

/// While a popup's grab holds nothing is told; when the popup goes, the window there.
#[test]
fn no_notice_while_a_popup_grab_holds_then_the_window_there() {
    let (mut fixture, mut client, _, front_toplevel) = two_windows();
    let [back, front] = window_ids(&fixture)[..] else {
        panic!("two windows");
    };
    let mut told = Told::default();
    fixture.click(50.0, 50.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let menu = map_popup(
        &mut fixture,
        &mut client,
        front_toplevel,
        PopupSpec::at((40, 20), (100, 50)),
        true,
    );
    assert!(matches!(
        fixture.state().keyboard_owner(),
        Some(FocusTarget::Popup(_))
    ));
    assert_eq!(told.next(&fixture), [(Some(front), HoverCause::Motion)]);

    fixture.pointer_at(10.0, 10.0);
    assert_eq!(told.next(&fixture), [], "the grab holds");
    client.destroy_popup(menu).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Scene)]);
}

/// A reset (the session paused) lets the buttons down go up: the hold ends, and the window
/// under the pointer is told as a scene change. The press is on the desktop: it focuses no
/// window, so nothing marks the pointer stale for the input event's end to look again
/// (`State::settle_pointer`).
#[test]
fn a_reset_ends_the_hold_and_tells_the_window_there_as_scene() {
    let (mut fixture, _client, _, _) = two_windows();
    let [back, front] = window_ids(&fixture)[..] else {
        panic!("two windows");
    };
    let mut told = Told::default();
    fixture.pointer_at(10.0, 10.0);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Motion)]);
    fixture.pointer_at(200.0, 200.0);
    assert_eq!(told.next(&fixture), [(None, HoverCause::Motion)]);

    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(50.0, 50.0);
    assert_eq!(told.next(&fixture), [], "the press and the drag");
    fixture.inject(InputEvent::PointerReset);
    assert_eq!(told.next(&fixture), [(Some(front), HoverCause::Scene)]);
}

/// A mode that takes the pointer (the overview here; the lock and a screenshot's pick take
/// it the same way) leaves it over no window, and the mode's end gives it back to the window
/// there: both are told as scene changes.
#[test]
fn a_mode_that_takes_the_pointer_tells_no_window_and_its_end_the_window_there() {
    let (mut fixture, _client, _, [_, front], mut told) = still_on_both();
    let output = fixture.output_id();

    fixture.state_mut().open_overview(Mode::Expo, output, None);
    assert!(fixture.state().overview_owns_pointer());
    assert_eq!(told.next(&fixture), [(None, HoverCause::Scene)]);
    fixture.state_mut().end_overview(End::Superseded);
    assert_eq!(told.next(&fixture), [(Some(front), HoverCause::Scene)]);
}

/// A change of the window focus arms one motion within the window under the pointer, told
/// if that window does not have the focus; the focus moves without a restack here.
#[test]
fn a_motion_within_an_unfocused_window_after_the_focus_moved_is_told_once() {
    let (mut fixture, _client, _, _) = two_windows();
    let [back, front] = window_ids(&fixture)[..] else {
        panic!("two windows");
    };
    let mut told = Told::default();
    fixture.pointer_at(10.0, 10.0);
    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Motion)]);
    fixture.pointer_at(12.0, 12.0);
    assert_eq!(told.next(&fixture), []);

    apply(&mut fixture, vec![focus(back)]);
    assert_eq!(fixture.state().window_focus(), Some(back));
    fixture.pointer_at(14.0, 14.0);
    assert_eq!(told.next(&fixture), [], "it has the focus");

    apply(&mut fixture, vec![focus(front)]);
    assert_eq!(fixture.state().window_focus(), Some(front));
    fixture.pointer_at(16.0, 16.0);
    assert_eq!(
        told.next(&fixture),
        [(Some(back), HoverCause::MotionUnfocused)]
    );
    fixture.pointer_at(18.0, 18.0);
    assert_eq!(told.next(&fixture), [], "once");
}

// --- Chapter 151's hover seams (HOVER#2, #7, #9). ---

/// The WARN `State::hover_moved` writes if it is reached inside a policy batch (HOVER#7):
/// none of these tests may reach it.
fn assert_no_motion_in_a_batch(log: &CapturedLog) {
    assert!(
        log.lines("a motion of the pointer was observed inside a policy batch")
            .is_empty(),
        "no motion inside a batch"
    );
}

/// HOVER#2 (judgment-log J-12208's rule: an unmap ends the hold): the client of a grabbing
/// popup unmaps it with a null buffer and keeps its xdg_popup. The grab goes at once: the
/// window under the pointer is told as a scene change, and the keyboard goes back to the
/// popup's window.
#[test]
fn a_grabbing_popup_unmapped_by_a_null_buffer_lets_the_grab_go() {
    let (mut fixture, mut client, _, front_toplevel) = two_windows();
    let [back, front] = window_ids(&fixture)[..] else {
        panic!("two windows");
    };
    let mut told = Told::default();
    fixture.click(50.0, 50.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let menu = map_popup(
        &mut fixture,
        &mut client,
        front_toplevel,
        PopupSpec::at((40, 20), (100, 50)),
        true,
    );
    assert!(matches!(
        fixture.state().keyboard_owner(),
        Some(FocusTarget::Popup(_))
    ));
    assert_eq!(told.next(&fixture), [(Some(front), HoverCause::Motion)]);
    fixture.pointer_at(10.0, 10.0);
    assert_eq!(told.next(&fixture), [], "the grab holds");

    let ((), log) = capture(|| {
        client.unmap_popup(menu).expect("unmapped");
        fixture.roundtrip(&mut client).expect("a roundtrip");
    });

    assert_eq!(told.next(&fixture), [(Some(back), HoverCause::Scene)]);
    assert!(
        matches!(fixture.state().keyboard_owner(), Some(FocusTarget::Window(id)) if id == front),
        "{:?}",
        fixture.state().keyboard_owner()
    );
    assert_eq!(client.keyboard_focus(), Some(front_toplevel.into()));
    assert_no_motion_in_a_batch(&log);
}

/// HOVER#7: a retell asked inside a policy batch (no known path does) is told once, at the
/// batch's end, as the window under the still pointer then, not as the window the batch had
/// there on its way.
#[test]
fn a_retell_inside_a_batch_tells_once() {
    let (mut fixture, _client, _, [_, front], mut told) = still_on_both();

    let ((), log) = capture(|| {
        fixture.state_mut().one_hover_look(|state| {
            state.apply_commands(vec![place(front, 300.0, 300.0)], 5);
            state.retell_hover();
            state.apply_commands(vec![place(front, 32.0, 32.0)], 5);
        });
    });

    assert_eq!(told.next(&fixture), [(Some(front), HoverCause::Scene)]);
    assert_no_motion_in_a_batch(&log);
}

/// HOVER#9 (a pin of `State::refresh_pointer`'s last look): the policy places away the window
/// whose decoration is under a still pointer, with nothing behind. No surface had the pointer
/// and none has it, so only that look sees the change: no window, told once.
#[test]
fn a_window_placed_from_under_its_decoration_is_told_once_as_none() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    map_decorated(&mut fixture, &mut client);
    let [id] = window_ids(&fixture)[..] else {
        panic!("one window");
    };
    let mut told = Told::default();
    fixture.pointer_at(1.0, 50.0);
    assert!(matches!(
        fixture.state().hit(Point::new(1.0, 50.0)),
        Some(Hit::Decoration(..))
    ));
    assert_eq!(told.next(&fixture), [(Some(id), HoverCause::Motion)]);
    let frame = fixture.state().windows().rect(id).expect("placed");
    let away = Command::Place {
        id: bridge::policy_window(id),
        rect: contract::Rect {
            x: 300.0,
            y: 300.0,
            width: frame.width(),
            height: frame.height(),
        },
        transition: None,
    };

    let ((), log) = capture(|| apply(&mut fixture, vec![away]));

    assert_eq!(told.next(&fixture), [(None, HoverCause::Scene)]);
    assert_no_motion_in_a_batch(&log);
}

#[test]
fn a_policy_warp_cannot_move_the_pointer_of_a_mode() {
    let (mut fixture, _client, _, _, _) = still_on_both();
    let output = fixture.output_id();
    fixture.state_mut().open_overview(Mode::Expo, output, None);
    assert!(fixture.state().overview_owns_pointer());
    let before = fixture.state().pointer_location();
    fixture.state_mut().apply_commands(
        vec![Command::WarpCursor(contract::Point { x: 600.0, y: 200.0 })],
        6,
    );
    assert_eq!(fixture.state().pointer_location(), before);
}
