// SPDX-License-Identifier: GPL-3.0-or-later
//! Drag and drop between two clients against the headless fixture (m2-plan 5, stage 1,
//! A11): the drop, the cancels, the icon, the seat afterwards, and the census.

use std::os::fd::OwnedFd;

use koke_geom::Point;

use crate::app::census_keys::DRAGS;
use crate::assert_census_eq;
use crate::input::InputEvent;
use crate::testkit::client::{
    ClientSurface, ClientToplevel, DragEvent, PointerFrame, PopupParent, PopupSpec, SeatEvent,
    ShmContents, SourceEvent, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, KEY_A};
use crate::wm::WindowId;

const MIME: &str = "text/plain;charset=utf-8";
const DATA: &[u8] = b"kokeWM drag";
/// `wl_data_device_manager.dnd_action.copy`.
const COPY: u32 = 1;
/// Where nothing is.
const NOWHERE: (f64, f64) = (600.0, 400.0);

/// Two clients with their data devices: `source`'s window at the origin (64x48) and
/// `target`'s at (32, 32), which accepts drags in [`MIME`].
struct TwoClients {
    fixture: Fixture,
    source: TestClient,
    target: TestClient,
    source_window: ClientToplevel,
    target_window: ClientToplevel,
}

impl TwoClients {
    fn new() -> Self {
        Self::on(Fixture::new().expect("a fixture"))
    }

    /// The two clients on `fixture`, which has none yet.
    fn on(mut fixture: Fixture) -> Self {
        let mut source = fixture.connect().expect("a client");
        let mut target = fixture.connect().expect("a client");
        source.create_data_device().expect("a data device");
        target.create_data_device().expect("a data device");
        target.accept_drags(MIME);
        let source_window = fixture
            .map_toplevel(&mut source)
            .expect("a mapped toplevel");
        let target_window = fixture
            .map_toplevel(&mut target)
            .expect("a mapped toplevel");
        fixture
            .settle(&mut [&mut source, &mut target])
            .expect("settled");
        Self {
            fixture,
            source,
            target,
            source_window,
            target_window,
        }
    }

    /// Presses the left button on the source's window and starts a drag of [`DATA`] there,
    /// as a client does on the press.
    fn start_drag(&mut self, icon: bool) {
        self.fixture.pointer_at(10.0, 10.0);
        self.fixture.button(BTN_LEFT, true);
        self.fixture
            .roundtrip(&mut self.source)
            .expect("a roundtrip");
        self.source
            .start_drag(self.source_window, MIME, DATA, icon)
            .expect("a drag");
        self.both();
    }

    /// Moves the pointer to `at` and lets both clients see it.
    fn move_to(&mut self, at: (f64, f64)) {
        self.fixture.pointer_at(at.0, at.1);
        self.both();
    }

    /// Releases the left button and lets both clients see it.
    fn release(&mut self) {
        self.fixture.button(BTN_LEFT, false);
        self.both();
    }

    /// Pumps both clients until neither nor the compositor has anything left to do (the
    /// target answers the drag's events with requests of its own).
    fn both(&mut self) {
        self.fixture
            .settle(&mut [&mut self.source, &mut self.target])
            .expect("settled");
    }

    /// Takes the dropped data in [`MIME`] and finishes the drop.
    fn take_drop(&mut self) -> Vec<u8> {
        let pipe = self.target.receive_drop(MIME).expect("a receive");
        self.both();
        let data = read_all(&pipe);
        self.target.finish_drop().expect("a finish");
        self.both();
        data
    }

    /// The fixture's window of the source client.
    fn source_id(&self) -> WindowId {
        self.window_id(0)
    }

    /// The fixture's window of the target client.
    fn target_id(&self) -> WindowId {
        self.window_id(1)
    }

    /// The fixture's window mapped `n`th.
    fn window_id(&self, n: usize) -> WindowId {
        self.fixture
            .state()
            .windows()
            .iter()
            .map(|(id, _)| id)
            .nth(n)
            .expect("two windows")
    }
}

/// What the non-blocking `pipe` holds until its writers closed it or it runs dry.
fn read_all(pipe: &OwnedFd) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 256];
    loop {
        match rustix::io::read(pipe, &mut chunk) {
            Ok(0) | Err(rustix::io::Errno::AGAIN) => return bytes,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(e) => panic!("reading the drop failed: {e}"),
        }
    }
}

/// The pointer's events among `events`.
fn pointer(events: &[SeatEvent]) -> Vec<SeatEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                SeatEvent::PointerEnter { .. }
                    | SeatEvent::PointerLeave { .. }
                    | SeatEvent::Motion { .. }
                    | SeatEvent::Button { .. }
            )
        })
        .cloned()
        .collect()
}

/// The keyboard's enter and leave events among `events`.
fn keyboard_focus(events: &[SeatEvent]) -> Vec<SeatEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                SeatEvent::KeyboardEnter { .. } | SeatEvent::KeyboardLeave { .. }
            )
        })
        .cloned()
        .collect()
}

#[test]
fn a_drag_between_two_clients_delivers_its_data() {
    let mut t = TwoClients::new();
    t.start_drag(false);
    assert_eq!(t.source.source_events(), [], "the drag goes on");

    t.move_to((80.0, 70.0));
    t.release();
    let data = t.take_drop();

    assert_eq!(data, DATA);
    assert_eq!(
        t.target.drag_events(),
        [
            DragEvent::Enter {
                surface: Some(t.target_window),
                x: 48.0,
                y: 38.0,
                mime_types: vec![MIME.to_owned()],
            },
            DragEvent::Drop,
            DragEvent::Leave,
        ]
    );
    assert_eq!(
        t.source.source_events(),
        [
            SourceEvent::Action(COPY),
            SourceEvent::DropPerformed,
            SourceEvent::Finished,
        ]
    );
}

/// A commit under a drag that does not move (the target drawing its drop zone) leaves the
/// drag where it is: no motion goes to the target for it.
#[test]
fn a_commit_under_a_still_drag_moves_nothing() {
    let mut t = TwoClients::new();
    t.start_drag(false);
    t.move_to((80.0, 70.0));
    let before = t.target.drag_events().len();

    for _ in 0..3 {
        t.target.commit(t.target_window).expect("a commit");
        t.source.commit(t.source_window).expect("a commit");
        t.both();
    }

    assert_eq!(
        t.target.drag_events().len(),
        before,
        "{:?}",
        t.target.drag_events()
    );
    t.release();
    assert_eq!(t.take_drop(), DATA);
}

#[test]
fn a_drag_released_over_nothing_is_cancelled() {
    let mut t = TwoClients::new();
    t.start_drag(false);
    t.move_to((80.0, 70.0));
    t.move_to(NOWHERE);
    assert!(
        !t.source.source_events().contains(&SourceEvent::Cancelled),
        "the drag goes on over nothing: {:?}",
        t.source.source_events()
    );

    t.release();

    assert_eq!(
        t.target.drag_events(),
        [
            DragEvent::Enter {
                surface: Some(t.target_window),
                x: 48.0,
                y: 38.0,
                mime_types: vec![MIME.to_owned()],
            },
            DragEvent::Leave,
        ]
    );
    assert_eq!(
        t.source.source_events().last(),
        Some(&SourceEvent::Cancelled)
    );
    assert_eq!(t.fixture.census().count(DRAGS), 0);
}

/// A drag whose source the client destroys (as it does to cancel it) ends right away: it
/// leaves the surface it is over, and the pointer goes back to the surface under it.
#[test]
fn a_drag_whose_source_goes_ends() {
    let mut t = TwoClients::new();
    t.start_drag(false);
    t.move_to((80.0, 70.0));
    t.target.take_seat_events();

    t.source.destroy_drag_source().expect("destroyed");
    t.both();

    assert_eq!(t.target.drag_events().last(), Some(&DragEvent::Leave));
    assert_eq!(t.fixture.census().count(DRAGS), 0);
    t.move_to((82.0, 72.0));
    assert_eq!(
        pointer(t.target.seat_events()),
        [
            SeatEvent::PointerEnter {
                surface: Some(t.target_window),
                x: 48.0,
                y: 38.0,
            },
            SeatEvent::Motion { x: 50.0, y: 40.0 },
        ]
    );
}

/// No client has the pointer during a drag; afterwards the surface under it does. The
/// window the drop landed on has the keyboard, as a click there would give it.
#[test]
fn the_seat_is_whole_again_after_the_drop() {
    let mut t = TwoClients::new();
    t.source.take_seat_events();
    t.target.take_seat_events();

    t.start_drag(false);
    t.move_to((80.0, 70.0));
    t.move_to((85.0, 75.0));
    assert_eq!(pointer(t.target.seat_events()), [], "the target's pointer");
    t.release();
    t.take_drop();
    t.fixture.key(KEY_A, true);
    t.fixture.key(KEY_A, false);
    t.both();

    assert_eq!(
        pointer(t.source.seat_events()),
        [
            SeatEvent::PointerEnter {
                surface: Some(t.source_window),
                x: 10.0,
                y: 10.0
            },
            SeatEvent::Button {
                button: BTN_LEFT,
                pressed: true
            },
            SeatEvent::PointerLeave {
                surface: Some(t.source_window)
            },
        ]
    );
    assert_eq!(
        pointer(t.target.seat_events()),
        [SeatEvent::PointerEnter {
            surface: Some(t.target_window),
            x: 53.0,
            y: 43.0,
        }]
    );
    assert_eq!(t.fixture.state().window_focus(), Some(t.target_id()));
    assert_eq!(
        keyboard_focus(t.target.seat_events()),
        [
            SeatEvent::KeyboardLeave {
                surface: Some(t.target_window)
            },
            SeatEvent::KeyboardEnter {
                surface: Some(t.target_window),
                keys: Vec::new()
            },
        ],
        "the press took the keyboard from the target's window, the drop gave it back"
    );
    assert_eq!(
        keyboard_focus(t.source.seat_events()),
        [
            SeatEvent::KeyboardEnter {
                surface: Some(t.source_window),
                keys: Vec::new()
            },
            SeatEvent::KeyboardLeave {
                surface: Some(t.source_window)
            },
        ],
        "the press focused the source's window until the drop"
    );
    assert_eq!(t.source.keys(), []);
    assert_eq!(t.target.keys(), [(KEY_A, true), (KEY_A, false)]);
}

/// S5: a drop that a file manager takes may open a menu on its window (KIO's Move Here /
/// Copy Here / Link Here) with a grab on the client's latest press. The drop gave that
/// window the focus, so the grab holds and the menu gets the keys.
#[test]
fn the_menu_a_drop_opens_holds_its_grab() {
    let mut t = TwoClients::new();
    // The target's client has had a press (the menu's grab takes its serial).
    t.fixture.click(80.0, 70.0);
    t.both();
    t.start_drag(false);
    t.move_to((80.0, 70.0));
    t.release();
    t.take_drop();

    let menu = t
        .target
        .create_popup(
            PopupParent::Toplevel(t.target_window),
            PopupSpec::at((48, 38), (60, 40)),
        )
        .expect("a popup");
    t.target.grab_popup(menu).expect("a grab request");
    t.target.commit_popup(menu).expect("the initial commit");
    t.both();
    t.fixture.key(KEY_A, true);
    t.fixture.key(KEY_A, false);
    t.both();

    assert_eq!(t.target.popups_done(), []);
    assert_eq!(t.target.keyboard_focus(), Some(ClientSurface::Popup(menu)));
    assert_eq!(t.target.keys(), [(KEY_A, true), (KEY_A, false)]);
}

/// A drop that nothing takes changes no focus: the window the press focused keeps it.
#[test]
fn a_drop_that_nothing_takes_leaves_the_focus() {
    let mut t = TwoClients::new();
    t.start_drag(false);
    t.move_to(NOWHERE);
    t.release();

    assert_eq!(
        t.source.source_events().last(),
        Some(&SourceEvent::Cancelled)
    );
    assert_eq!(t.fixture.state().window_focus(), Some(t.source_id()));
}

/// The icon's top-left corner is at the pointer, then where the client's offsets move it.
#[test]
fn the_drag_icon_follows_the_pointer() {
    let mut t = TwoClients::new();
    t.start_drag(true);
    t.move_to((100.0, 80.0));

    let icon = |t: &TwoClients| t.fixture.state().scene_snapshot().drag_icon.map(|i| i.loc);
    assert_eq!(icon(&t), Some(Point::new(100.0, 80.0)));

    t.source.offset_drag_icon(-8, -4).expect("an offset");
    t.both();
    assert_eq!(icon(&t), Some(Point::new(92.0, 76.0)));
    t.fixture.state_mut().take_redraw();

    t.move_to((120.0, 90.0));
    assert!(
        t.fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "the outputs draw the icon where it moved"
    );
    assert_eq!(icon(&t), Some(Point::new(112.0, 86.0)));

    t.release();
    assert_eq!(icon(&t), None);
}

/// m2-plan 15.4 (CP-M2-1 N3): a client cannot start a drag on another client's press (its
/// serial is easy to guess): its source is cancelled, nothing is dragged, and the client
/// that pressed still can.
#[test]
fn a_drag_on_another_clients_press_is_refused() {
    let mut t = TwoClients::new();
    t.fixture.pointer_at(10.0, 10.0);
    t.fixture.button(BTN_LEFT, true);
    t.fixture.roundtrip(&mut t.source).expect("a roundtrip");
    let serial = t.source.press_serial().expect("the source's press");

    t.target
        .start_drag_with_serial(t.target_window, MIME, DATA, true, serial)
        .expect("a drag request");
    t.both();

    assert_eq!(t.target.source_events(), [SourceEvent::Cancelled]);
    assert_eq!(t.fixture.census().count(DRAGS), 0);
    assert!(t.fixture.state().scene_snapshot().drag_icon.is_none());
    t.source
        .start_drag(t.source_window, MIME, DATA, false)
        .expect("a drag");
    t.both();
    assert_eq!(t.fixture.census().count(DRAGS), 1, "the presser's drag");
    t.move_to((80.0, 70.0));
    t.release();
    assert_eq!(t.take_drop(), DATA);
}

/// B6-06: a client cannot start a drag from one of its windows on its press on another (the
/// origin must be the surface pressed, or a subsurface ancestor of it): its source is
/// cancelled and nothing is dragged; a drag from the window pressed still starts on the same
/// press. Smithay dropped the origin, so any surface of the client that pressed passed.
#[test]
fn a_drag_from_another_window_of_the_presser_is_refused() {
    let mut t = TwoClients::new();
    let other_window = t
        .fixture
        .map_toplevel(&mut t.source)
        .expect("a second window of the source");
    t.both();
    t.fixture.pointer_at(10.0, 10.0);
    t.fixture.button(BTN_LEFT, true);
    t.fixture.roundtrip(&mut t.source).expect("a roundtrip");
    assert_eq!(
        t.source.pointer_focus(),
        Some(ClientSurface::Toplevel(t.source_window)),
        "the press is on the source's first window only"
    );
    let serial = t.source.press_serial().expect("the source's press");

    t.source
        .start_drag_with_serial(other_window, MIME, DATA, true, serial)
        .expect("a drag request");
    t.both();

    assert_eq!(t.source.source_events(), [SourceEvent::Cancelled]);
    assert_eq!(t.fixture.census().count(DRAGS), 0);
    assert!(t.fixture.state().scene_snapshot().drag_icon.is_none());
    t.source
        .start_drag(t.source_window, MIME, DATA, false)
        .expect("a drag");
    t.both();
    assert_eq!(
        t.fixture.census().count(DRAGS),
        1,
        "the drag from the window pressed"
    );
    // On the target's window, past the source's two (the second is at the next step of the
    // cascade).
    t.move_to((80.0, 50.0));
    t.release();
    assert_eq!(t.take_drop(), DATA);
}

/// CP-M3-1a D2-3: a second button pressed while the first is held does not end the
/// implicit grab of the first press, and a drag on the first press's serial still starts
/// (the client's ledger of its latest press had moved on to the second).
#[test]
fn a_drag_on_the_first_press_survives_a_second_button() {
    let mut t = TwoClients::new();
    t.fixture.pointer_at(10.0, 10.0);
    t.fixture.button(BTN_LEFT, true);
    t.fixture.roundtrip(&mut t.source).expect("a roundtrip");
    let first = t.source.press_serial().expect("the left press");
    t.fixture.button(BTN_RIGHT, true);
    t.fixture.roundtrip(&mut t.source).expect("a roundtrip");
    assert_ne!(t.source.press_serial(), Some(first), "the right press");

    t.source
        .start_drag_with_serial(t.source_window, MIME, DATA, false, first)
        .expect("a drag request");
    t.both();

    assert_eq!(t.source.source_events(), [], "the drag goes on");
    assert_eq!(t.fixture.census().count(DRAGS), 1);
    t.move_to((80.0, 70.0));
    t.fixture.button(BTN_RIGHT, false);
    t.release();
    assert_eq!(t.take_drop(), DATA);
}

/// B6-06: a press on a subsurface starts a drag from its window, as toolkits name the
/// window's surface (or the root of the tree) as the origin.
#[test]
fn a_drag_from_a_subsurface_press_names_its_window() {
    let mut t = TwoClients::new();
    let subsurface = t
        .source
        .create_subsurface(t.source_window, (0, 0))
        .expect("a subsurface");
    t.source
        .attach_subsurface_shm(subsurface, ShmContents::Pattern)
        .expect("its buffer");
    t.source
        .commit(t.source_window)
        .expect("the subsurface applies");
    t.both();
    t.fixture.pointer_at(10.0, 10.0);
    t.fixture.button(BTN_LEFT, true);
    t.fixture.roundtrip(&mut t.source).expect("a roundtrip");
    assert!(
        matches!(t.source.pointer_position(), Some((None, _))),
        "the press is on the subsurface"
    );

    t.source
        .start_drag(t.source_window, MIME, DATA, false)
        .expect("a drag");
    t.both();
    assert_eq!(t.source.source_events(), [], "the drag goes on");
    assert_eq!(t.fixture.census().count(DRAGS), 1);
    t.move_to((80.0, 70.0));
    t.release();
    assert_eq!(t.take_drop(), DATA);
}

/// A second drag on the same press cancels the first and goes on in its place.
#[test]
fn a_new_drag_replaces_the_one_in_progress() {
    let mut t = TwoClients::new();
    t.start_drag(true);

    t.source
        .start_drag(t.source_window, MIME, DATA, true)
        .expect("a drag");
    t.both();

    assert_eq!(t.fixture.census().count(DRAGS), 1);
    assert!(t.fixture.state().scene_snapshot().drag_icon.is_some());
    t.move_to((80.0, 70.0));
    t.release();
    assert_eq!(t.take_drop(), DATA);
    assert_eq!(t.fixture.census().count(DRAGS), 0);
}

#[test]
fn the_drag_icon_gets_its_frame_callbacks() {
    let mut t = TwoClients::new();
    t.start_drag(true);
    t.source.request_drag_icon_frame().expect("a frame request");
    t.both();

    let id = t.fixture.output_id();
    let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
    t.fixture.state_mut().send_frame_callbacks(id, now, None);
    t.both();

    assert_eq!(t.source.drag_icon_frames_done(), 1);
}

/// m2-plan B3 (L2): the icon (64x48, its corner on the pointer) is on the outputs it touches
/// and told the largest of their scales (here the left output's 1.5 and the right one's 1),
/// so that it draws its buffers for them; it leaves every output when the drag ends.
#[test]
fn the_drag_icon_is_on_the_outputs_it_touches_at_the_largest_scale() {
    let mut t = TwoClients::on(Fixture::two_outputs().expect("a fixture"));
    let buffer_scale = |t: &TwoClients| {
        t.source
            .drag_icon_preferred_scales()
            .expect("an icon")
            .buffer_scale
    };
    let names = |t: &TwoClients| t.source.drag_icon_output_names().expect("an icon");

    t.start_drag(true);
    assert_eq!(buffer_scale(&t), Some(2));
    assert_eq!(names(&t), ["fixture-1"]);

    t.move_to((1400.0, 300.0));
    assert_eq!(buffer_scale(&t), Some(1));
    assert_eq!(names(&t), ["fixture-2"]);

    t.move_to((1250.0, 300.0));
    assert_eq!(buffer_scale(&t), Some(2), "from x = 1250 to 1314");
    assert_eq!(names(&t), ["fixture-1", "fixture-2"]);

    t.release();
    assert!(names(&t).is_empty(), "the drag over nothing was cancelled");
}

/// A drag is counted until its drop or cancel; once the clients go, the census is back
/// at its baseline whether their drag ended or not.
#[test]
fn the_census_is_back_at_its_baseline_after_drags() {
    let fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let mut t = TwoClients::on(fixture);
    t.start_drag(true);
    assert_eq!(t.fixture.census().count(DRAGS), 1);
    t.move_to((80.0, 70.0));
    t.release();
    t.take_drop();
    assert_eq!(t.fixture.census().count(DRAGS), 0);
    t.start_drag(true);
    t.move_to((80.0, 70.0));

    let TwoClients {
        mut fixture,
        source,
        target,
        ..
    } = t;
    fixture.disconnect(source).expect("disconnected");
    fixture.disconnect(target).expect("disconnected");

    assert_census_eq!(base, fixture.census());
}

#[test]
fn a_policy_warp_cannot_retarget_a_drag() {
    use koke_policy::contract::{Command, Point};
    let mut t = TwoClients::new();
    t.start_drag(true);
    let before = t.fixture.state().pointer_location();
    t.fixture
        .state_mut()
        .apply_commands(vec![Command::WarpCursor(Point { x: 80.0, y: 70.0 })], 6);
    t.both();
    assert_eq!(t.fixture.state().pointer_location(), before);
    assert!(t.target.drag_events().is_empty());
    t.release();
}

/// A client starts a drag on the press its open menu's grab is of: with the button down still, the
/// drag takes the pointer from the menu, which goes, and ends as any other; without, there is
/// none, and the menu stays.
#[test]
fn a_drag_on_an_open_menus_press_ends_the_menu() {
    for held in [true, false] {
        let mut t = TwoClients::new();
        t.fixture.pointer_at(10.0, 10.0);
        t.fixture.button(BTN_LEFT, true);
        t.both();
        let menu = t
            .source
            .create_popup(
                PopupParent::Toplevel(t.source_window),
                PopupSpec::at((20, 20), (30, 20)),
            )
            .expect("a popup");
        t.source.grab_popup(menu).expect("a grab request");
        t.source.commit_popup(menu).expect("the initial commit");
        t.both();
        assert!(t.fixture.state().seat.pointer.is_grabbed());
        if !held {
            t.release();
        }
        t.source
            .start_drag(t.source_window, MIME, DATA, false)
            .expect("a request");
        t.both();

        assert_eq!(t.fixture.census().count(DRAGS), u64::from(held));
        if held {
            assert_eq!(t.source.popups_done(), [menu]);
            t.move_to((80.0, 70.0));
            t.release();
            assert_eq!(t.take_drop(), DATA);
        } else {
            assert_eq!(t.source.popups_done(), []);
            assert_eq!(t.source.source_events(), [SourceEvent::Cancelled]);
        }
        assert_eq!(t.fixture.census().count(DRAGS), 0);
        assert!(t.fixture.state().drag.is_none());
    }
}

/// The client under the pointer has it again as the drag's source goes, in a whole frame: a
/// client takes nothing before the frame ends.
#[test]
fn the_pointer_comes_back_in_a_frame_after_the_source_went() {
    let mut t = TwoClients::new();
    t.start_drag(false);
    t.move_to((80.0, 70.0));
    t.target.take_pointer_frames();
    t.source.destroy_drag_source().expect("destroyed");
    t.both();

    assert!(t.fixture.state().drag.is_none());
    let frames = t.target.take_pointer_frames();
    let entered = |frame: &PointerFrame| {
        let mut events = frame.events.iter();
        events.any(|e| matches!(e, SeatEvent::PointerEnter { .. }))
    };
    assert!(frames.iter().any(entered), "{frames:?}");
}

/// The buttons go up by themselves (the session pauses, the pointer leaves the nested
/// window): the user dropped nothing.
#[test]
fn a_drag_whose_button_went_up_without_the_user_is_cancelled() {
    for reset in [InputEvent::PointerReset, InputEvent::PointerLeft] {
        let mut c = TwoClients::new();
        c.start_drag(true);
        c.move_to((80.0, 70.0));
        assert!(matches!(
            c.target.drag_events()[..],
            [DragEvent::Enter { .. }, ..]
        ));
        c.fixture.inject(reset.clone());
        c.both();
        let events = c.target.drag_events();
        assert!(!events.contains(&DragEvent::Drop), "{reset:?}: {events:?}");
        assert_eq!(events.last(), Some(&DragEvent::Leave), "{reset:?}");
        let told = c.source.source_events();
        assert_eq!(told.last(), Some(&SourceEvent::Cancelled), "{told:?}");
        assert!(c.fixture.state().drag.is_none());
        assert!(!c.fixture.state().seat.pointer.is_grabbed());
        assert_eq!(c.fixture.census().count(DRAGS), 0);
    }
}
