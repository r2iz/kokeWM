// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows attached to a client's drag (xdg-toplevel-drag-v1) against the headless fixture:
//! the protocol's errors, where the window goes and maps, what the drag is over, the drops,
//! the size modes, and every way the drag can end.

mod aborts;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::{
    Answer, ChangeReason, DecorationMode as PolicyDecoration, Event, FromPolicy, InteractiveKind,
    ManageReply, Reply, RequestKind, TiledEdges, ToPolicy, WindowState,
};
use smithay::input::pointer::CursorIcon;

use crate::app::census_keys::DRAGS;
use crate::app::focus::{FocusTarget, Hit};
use crate::app::policy::bridge::Effect;
use crate::app::policy::remote::ConnectionId;
use crate::testkit::client::{
    ClientToplevel, ClientToplevelDrag, DecorationMode, DragEvent, PopupParent, PopupSpec,
    SeatEvent, ShmContents, SourceEvent, TestClient,
};
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::groups::GroupId;
use crate::wm::ops::{WindowMode, WmOp};

const MIME: &str = "application/x-tab";
const DATA: &[u8] = b"a tab";
/// Where the drags start: on the browser's window.
const PRESS: (f64, f64) = (10.0, 10.0);
/// Where nothing is but what a drag brings there.
const NOWHERE: (f64, f64) = (700.0, 500.0);
/// On the other client's window.
const TARGET: (f64, f64) = (410.0, 310.0);
/// Where the tests' clients say the pointer holds their windows.
const OFFSET: (i32, i32) = (20, 8);

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a valid rect")
}

/// A browser with a window of tabs at the origin (64x48), and another client with a window at
/// (400, 300) that takes the browser's drags.
struct Tabs {
    fixture: Fixture,
    browser: TestClient,
    other: TestClient,
    strip: ClientToplevel,
    strip_id: WindowId,
    target: ClientToplevel,
    target_id: WindowId,
}

impl Tabs {
    fn new() -> Self {
        Self::on(Fixture::new().expect("a fixture"))
    }

    /// The two clients on `fixture`, which has none yet.
    fn on(mut fixture: Fixture) -> Self {
        let mut browser = fixture.connect().expect("a client");
        let mut other = fixture.connect().expect("a client");
        browser.create_data_device().expect("a data device");
        other.create_data_device().expect("a data device");
        other.accept_drags(MIME);
        let strip = fixture.map_toplevel(&mut browser).expect("a window");
        let target = fixture.map_toplevel(&mut other).expect("a window");
        let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
        let [strip_id, target_id] = ids[..] else {
            panic!("two windows: {ids:?}");
        };
        let mut tabs = Self {
            fixture,
            browser,
            other,
            strip,
            strip_id,
            target,
            target_id,
        };
        tabs.place(target_id, (400.0, 300.0));
        tabs
    }

    /// Moves window `id` to `at`, at its size.
    fn place(&mut self, id: WindowId, at: (f64, f64)) {
        let size = self.rect(id).size();
        let to = Rect::new(Point::new(at.0, at.1), size).expect("a rect");
        self.fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, to)));
        self.both();
    }

    /// Pumps both clients until nothing is left to do.
    fn both(&mut self) {
        self.fixture
            .settle(&mut [&mut self.browser, &mut self.other])
            .expect("settled");
    }

    /// Presses the left button on the browser's window.
    fn press(&mut self) {
        self.fixture.pointer_at(PRESS.0, PRESS.1);
        self.fixture.button(BTN_LEFT, true);
        self.both();
    }

    /// Starts the browser's drag from the press, of the source made ahead if there is one.
    fn start(&mut self) {
        self.browser
            .start_drag(self.strip, MIME, DATA, false)
            .expect("a drag");
        self.both();
    }

    /// The browser's drag, with a toplevel drag and nothing attached, started on its window.
    fn drag(&mut self) -> ClientToplevelDrag {
        let drag = self
            .browser
            .prepare_toplevel_drag(MIME)
            .expect("a toplevel drag");
        self.press();
        self.start();
        drag
    }

    fn move_to(&mut self, at: (f64, f64)) {
        self.fixture.pointer_at(at.0, at.1);
        self.both();
    }

    fn release(&mut self) {
        self.fixture.button(BTN_LEFT, false);
        self.both();
    }

    /// A toplevel of the browser's that was not committed yet, and its window.
    fn new_tab(&mut self) -> (ClientToplevel, WindowId) {
        let known: Vec<WindowId> = self.window_ids();
        let tab = self
            .browser
            .create_toplevel_without_commit()
            .expect("a toplevel");
        self.both();
        let new = self.window_ids().into_iter().find(|id| !known.contains(id));
        (tab, new.expect("its window"))
    }

    fn window_ids(&self) -> Vec<WindowId> {
        let windows = self.fixture.state().windows();
        windows.iter().map(|(id, _)| id).collect()
    }

    /// Commits `tab` for the first time and maps it (64x48) as its configure says.
    fn map(&mut self, tab: ClientToplevel) {
        self.browser.commit(tab).expect("the initial commit");
        self.both();
        self.browser
            .ack_configure_and_attach(tab)
            .expect("configured");
        self.both();
    }

    fn attach(&mut self, drag: &ClientToplevelDrag, tab: ClientToplevel) {
        self.browser
            .attach_to_drag(drag, tab, OFFSET)
            .expect("attached");
        self.both();
    }

    /// A drag at [`NOWHERE`] that took a new tab out of the browser's window and carries it.
    fn carrying() -> (Self, ClientToplevelDrag, ClientToplevel, WindowId) {
        let mut tabs = Self::new();
        let drag = tabs.drag();
        tabs.move_to(NOWHERE);
        let (tab, id) = tabs.new_tab();
        tabs.attach(&drag, tab);
        tabs.map(tab);
        assert!(tabs.is_carried(id), "the tab is carried");
        (tabs, drag, tab, id)
    }

    /// The browser commits the size its latest configure of `tab` asked for.
    fn take_size(&mut self, tab: ClientToplevel) {
        let (serial, configure) = *self.browser.configures(tab).last().expect("a configure");
        let (width, height) = configure.size;
        self.browser.ack_configure(tab, serial).expect("acked");
        self.browser
            .attach_shm(tab, ShmContents::SizedPattern { width, height })
            .expect("committed");
        self.both();
    }

    fn rect(&self, id: WindowId) -> Rect<f64, GlobalLogical> {
        self.fixture.state().windows.rect(id).expect("placed")
    }

    fn mode(&self, id: WindowId) -> WindowMode {
        self.fixture.state().windows().mode(id).expect("a window")
    }

    fn is_carried(&self, id: WindowId) -> bool {
        self.fixture.state().interactive.carried() == Some(id)
    }

    /// Where window `id` is with the pointer at `at` holding it at [`OFFSET`].
    fn held_at(at: (f64, f64)) -> Rect<f64, GlobalLogical> {
        rect(
            at.0 - f64::from(OFFSET.0),
            at.1 - f64::from(OFFSET.1),
            64.0,
            48.0,
        )
    }

    /// The window in front.
    fn front(&self) -> WindowId {
        let windows = self.fixture.state().windows();
        windows.shown().next().expect("a shown window").0
    }

    /// The moves and resizes the policy was told of.
    fn moves_told(&self) -> Vec<Event> {
        let told = self.fixture.state().policy_events();
        told.iter()
            .filter(|event| {
                matches!(
                    event,
                    Event::InteractiveStarted { .. }
                        | Event::WindowChanged {
                            reason: ChangeReason::Interactive,
                            ..
                        }
                )
            })
            .cloned()
            .collect()
    }

    /// Nothing is left of the drag, and the user can go on: no window is moved or hidden from
    /// the pointer, a move of kokeWM's own starts and ends, and so does another drag.
    fn assert_over(&mut self) {
        self.assert_nothing_dragged();
        if self.fixture.state().input.buttons().contains(&BTN_LEFT) {
            self.release();
            self.assert_nothing_dragged();
        }
        let id = self.front();
        let at = self.rect(id).origin();
        // The window may be partly off the desktop, as the pointer held it.
        let grip = (at.x().max(0.0) + 5.0, at.y().max(0.0) + 5.0);
        let hit = self.fixture.state().hit(Point::new(grip.0, grip.1));
        let under = match hit {
            Some(Hit::Decoration(under, _)) => Some(under),
            Some(Hit::Surface {
                target: FocusTarget::Window(under),
                ..
            }) => Some(under),
            _ => None,
        };
        assert_eq!(under, Some(id), "the pointer finds the window in front");
        self.fixture.key(KEY_LEFTMETA, true);
        self.fixture.pointer_at(grip.0, grip.1);
        self.fixture.button(BTN_LEFT, true);
        self.fixture.key(KEY_LEFTMETA, false);
        assert!(self.fixture.state().interactive.is_active(), "a new move");
        self.fixture.pointer_at(grip.0 + 30.0, grip.1 + 20.0);
        self.fixture.button(BTN_LEFT, false);
        self.both();
        assert_eq!(
            self.rect(id).origin(),
            Point::new(at.x() + 30.0, at.y() + 20.0)
        );
        self.assert_nothing_dragged();
    }

    fn assert_nothing_dragged(&self) {
        let state = self.fixture.state();
        assert!(state.drag.is_none(), "a drag goes on");
        assert_eq!(self.fixture.census().count(DRAGS), 0);
        assert!(!state.interactive.is_active(), "a window is moved");
        assert!(!state.interactive.awaits_finish(), "a move is not finished");
        assert_eq!(state.toplevel_drag.taken_up, None);
        assert_eq!(state.interactive.cursor(), None);
        assert_eq!(state.cursor.overridden(), None, "kokeWM's cursor stays");
        assert!(state.windows.dragged().is_none(), "the wm drags a window");
    }
}

#[test]
fn a_source_has_one_toplevel_drag() {
    let mut tabs = Tabs::new();
    let first = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    tabs.both();
    first.destroy();
    tabs.browser.toplevel_drag_of_source().expect("a second");

    assert!(tabs.fixture.roundtrip(&mut tabs.browser).is_err());
    let error = tabs.browser.protocol_error().expect("an error");
    assert_eq!(error.object_interface, "xdg_toplevel_drag_manager_v1");
    assert_eq!(error.code, 0, "invalid_source");
}

#[test]
fn a_second_window_is_refused_while_one_is_attached() {
    let (mut tabs, drag, _, _) = Tabs::carrying();
    let strip = tabs.strip;
    tabs.browser
        .attach_to_drag(&drag, strip, OFFSET)
        .expect("sent");

    assert!(tabs.fixture.roundtrip(&mut tabs.browser).is_err());
    let error = tabs.browser.protocol_error().expect("an error");
    assert_eq!(error.object_interface, "xdg_toplevel_drag_v1");
    assert_eq!(error.code, 0, "toplevel_attached");
}

#[test]
fn a_toplevel_drag_outlives_its_drag() {
    let mut tabs = Tabs::new();
    let drag = tabs.drag();
    drag.destroy();

    assert!(tabs.fixture.roundtrip(&mut tabs.browser).is_err());
    let error = tabs.browser.protocol_error().expect("an error");
    assert_eq!(error.object_interface, "xdg_toplevel_drag_v1");
    assert_eq!(error.code, 1, "ongoing_drag");
}

/// Before its drag starts (which the client may give up, or kokeWM deny without a word) and
/// after it ended, by a drop or a cancel, a toplevel drag goes without an error.
#[test]
fn a_toplevel_drag_goes_when_no_drag_does() {
    let mut tabs = Tabs::new();
    let unused = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    tabs.both();
    unused.destroy();
    tabs.both();

    for at in [NOWHERE, TARGET] {
        let drag = tabs.drag();
        tabs.move_to(at);
        tabs.release();
        drag.destroy();
        tabs.both();
        assert!(tabs.browser.protocol_error().is_none());
    }
    // The source goes first, which ends the drag, and the toplevel drag in the same breath.
    let drag = tabs.drag();
    tabs.browser.destroy_drag_source().expect("destroyed");
    drag.destroy();
    tabs.both();
    assert!(tabs.browser.protocol_error().is_none());
    tabs.assert_over();
}

/// A window with one tab, attached before the drag starts, as Qt's docks and a browser do:
/// it goes under the pointer as its client says, and follows it.
#[test]
fn a_window_attached_before_the_drag_follows_the_pointer() {
    let mut tabs = Tabs::new();
    let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    let (strip, id) = (tabs.strip, tabs.strip_id);
    tabs.attach(&drag, strip);
    assert!(!tabs.is_carried(id), "no drag yet");
    tabs.press();
    tabs.start();

    assert_eq!(tabs.rect(id), Tabs::held_at(PRESS));
    for at in [(200.0, 100.0), NOWHERE, (300.0, 40.0)] {
        tabs.move_to(at);
        assert_eq!(tabs.rect(id), Tabs::held_at(at));
    }
    tabs.release();

    assert_eq!(tabs.rect(id), Tabs::held_at((300.0, 40.0)));
    tabs.assert_over();
}

/// A tab taken out: its new window is attached before it maps, and the policy, asked all the
/// same, does not place it.
#[test]
fn a_window_attached_before_it_maps_maps_under_the_pointer() {
    let (mut tabs, _, _, id) = Tabs::carrying();

    assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE));
    assert_eq!(tabs.front(), id);
    assert_eq!(tabs.fixture.state().windows().focus(), Some(id));
    tabs.move_to((300.0, 200.0));
    assert_eq!(tabs.rect(id), Tabs::held_at((300.0, 200.0)));
    tabs.release();

    assert_eq!(tabs.rect(id), Tabs::held_at((300.0, 200.0)));
    assert_eq!(
        tabs.fixture.state().windows().focus(),
        Some(id),
        "the window dropped keeps the focus"
    );
    tabs.assert_over();
}

/// The pointer goes on while the client draws the window: it maps where the pointer is then.
#[test]
fn a_window_that_maps_late_maps_where_the_pointer_is() {
    let mut tabs = Tabs::new();
    let drag = tabs.drag();
    let (tab, id) = tabs.new_tab();
    tabs.attach(&drag, tab);
    tabs.browser.commit(tab).expect("the initial commit");
    tabs.both();
    tabs.move_to(NOWHERE);
    tabs.browser
        .ack_configure_and_attach(tab)
        .expect("configured");
    tabs.both();

    assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE));
    assert!(tabs.is_carried(id));
}

/// Attached between its configure and its first buffer, and once it is mapped.
#[test]
fn a_window_may_be_attached_at_any_time_of_its_life() {
    let mut tabs = Tabs::new();
    let drag = tabs.drag();
    tabs.move_to(NOWHERE);
    let (tab, id) = tabs.new_tab();
    tabs.browser.commit(tab).expect("the initial commit");
    tabs.both();
    tabs.attach(&drag, tab);
    tabs.browser
        .ack_configure_and_attach(tab)
        .expect("configured");
    tabs.both();
    assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE));
    tabs.browser.unmap(tab).expect("unmapped");
    tabs.both();
    assert!(!tabs.is_carried(id));

    let (tab, id) = tabs.new_tab();
    tabs.map(tab);
    assert_ne!(tabs.rect(id), Tabs::held_at(NOWHERE));
    tabs.attach(&drag, tab);
    assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE));
    assert_eq!(tabs.front(), id);
    tabs.move_to((300.0, 200.0));
    assert_eq!(tabs.rect(id), Tabs::held_at((300.0, 200.0)));
    tabs.release();
    tabs.assert_over();
}

/// A tab docked and taken out again: the window unmaps or goes, the drag goes on without one,
/// and another one, or the same mapped again, is attached.
#[test]
fn another_window_is_attached_after_one_went() {
    let (mut tabs, drag, first, first_id) = Tabs::carrying();
    tabs.browser.unmap(first).expect("unmapped");
    tabs.both();
    assert!(!tabs.fixture.state().interactive.is_active());
    assert_eq!(tabs.fixture.census().count(DRAGS), 1, "the drag goes on");
    tabs.move_to((300.0, 200.0));

    // The window that unmapped is no longer attached: it has to be again.
    tabs.browser
        .ack_configure_and_attach(first)
        .expect("configured");
    tabs.both();
    assert!(!tabs.is_carried(first_id));
    tabs.attach(&drag, first);
    assert!(tabs.is_carried(first_id));
    assert_eq!(tabs.rect(first_id), Tabs::held_at((300.0, 200.0)));

    tabs.browser.destroy_toplevel(first).expect("destroyed");
    tabs.both();
    assert!(!tabs.fixture.state().interactive.is_active());
    let (second, second_id) = tabs.new_tab();
    tabs.attach(&drag, second);
    tabs.map(second);
    tabs.move_to(NOWHERE);
    assert_eq!(tabs.rect(second_id), Tabs::held_at(NOWHERE));
    tabs.release();

    drag.destroy();
    tabs.both();
    assert!(tabs.browser.protocol_error().is_none());
    tabs.assert_over();
}

/// Mapped again on another output, the window is in the workspace shown there: the one it was
/// in would hide it.
#[test]
fn a_window_mapped_again_is_in_the_workspace_under_the_pointer() {
    let mut tabs = Tabs::on(Fixture::two_outputs().expect("a fixture"));
    let outputs = tabs.fixture.output_ids();
    let groups = [GroupId(1), GroupId(2)];
    for (&output, group) in outputs.iter().zip(groups) {
        let shown = Effect::Wm(WmOp::ShowGroup(output, Some(group)));
        tabs.fixture.state_mut().apply_effect(shown);
    }
    let drag = tabs.drag();
    tabs.move_to(NOWHERE);
    let (tab, id) = tabs.new_tab();
    tabs.attach(&drag, tab);
    tabs.map(tab);
    let group = |tabs: &Tabs| tabs.fixture.state().windows().group(id);
    assert_eq!(group(&tabs), Some(groups[0]));

    tabs.browser.unmap(tab).expect("docked");
    tabs.both();
    tabs.move_to((1500.0, 200.0));
    tabs.attach(&drag, tab);
    tabs.browser
        .ack_configure_and_attach(tab)
        .expect("taken out again");
    tabs.both();

    assert!(tabs.is_carried(id));
    assert_eq!(group(&tabs), Some(groups[1]));
    tabs.release();
    assert_eq!(tabs.rect(id), Tabs::held_at((1500.0, 200.0)));
    assert_eq!(tabs.front(), id);
    tabs.assert_over();
}

/// The sources that went are forgotten.
#[test]
fn the_toplevel_drags_do_not_pile_up() {
    let mut tabs = Tabs::new();
    for _ in 0..200 {
        let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
        let source = tabs.browser.drag_source().expect("its source");
        source.destroy();
        drag.destroy();
        tabs.both();
    }
    assert!(tabs.browser.protocol_error().is_none());
    let known = tabs.fixture.state().toplevel_drag.drags.len();
    assert!(known <= 16, "{known}");
}

/// The client's offset may be any number: the pointer stays on the window.
#[test]
fn the_pointer_holds_the_window_whatever_the_offset() {
    for (offset, into) in [
        ((-5, 1000), (0.0, 48.0)),
        ((i32::MIN, i32::MAX), (0.0, 48.0)),
        ((i32::MAX, i32::MIN), (64.0, 0.0)),
    ] {
        let mut tabs = Tabs::new();
        let drag = tabs.drag();
        let (tab, id) = tabs.new_tab();
        tabs.browser
            .attach_to_drag(&drag, tab, offset)
            .expect("attached");
        tabs.map(tab);
        tabs.move_to(NOWHERE);
        assert_eq!(
            tabs.rect(id),
            rect(NOWHERE.0 - into.0, NOWHERE.1 - into.1, 64.0, 48.0),
            "{offset:?}"
        );
        tabs.release();
        tabs.assert_over();
    }
}

/// The offset is into the window as its client knows it, inside kokeWM's decoration.
#[test]
fn the_offset_is_into_the_window_geometry() {
    let mut tabs = Tabs::new();
    let drag = tabs.drag();
    tabs.move_to(NOWHERE);
    let (tab, id) = tabs.new_tab();
    tabs.browser
        .decorate(tab, Some(DecorationMode::Server))
        .expect("a decoration");
    tabs.attach(&drag, tab);
    tabs.map(tab);

    let window = tabs
        .fixture
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    let state = tabs.fixture.state();
    let geometry = state.geometry_corner(&window, tabs.rect(id).origin());
    assert!(
        geometry.y() > tabs.rect(id).top(),
        "kokeWM decorates the window"
    );
    assert_eq!(
        geometry,
        Point::new(
            NOWHERE.0 - f64::from(OFFSET.0),
            NOWHERE.1 - f64::from(OFFSET.1)
        )
    );
}

/// The drag's target is the surface behind the window it carries: under its surface, its
/// decoration and its popups alike.
#[test]
fn the_drag_goes_to_the_surface_behind_the_window() {
    let mut tabs = Tabs::new();
    let drag = tabs.drag();
    tabs.move_to(NOWHERE);
    let (tab, id) = tabs.new_tab();
    tabs.browser
        .decorate(tab, Some(DecorationMode::Server))
        .expect("a decoration");
    tabs.attach(&drag, tab);
    tabs.map(tab);
    let popup = tabs
        .browser
        .create_popup(
            PopupParent::Toplevel(tab),
            PopupSpec::at((0, 0), (200, 200)),
        )
        .expect("a popup");
    tabs.browser.commit_popup(popup).expect("its commit");
    tabs.both();
    tabs.browser
        .ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("mapped");
    tabs.both();
    assert_eq!(tabs.other.drag_events(), []);

    tabs.move_to(TARGET);
    assert!(
        tabs.rect(id).contains_point(Point::new(TARGET.0, TARGET.1)),
        "the window is over the target"
    );
    assert_eq!(
        tabs.other.drag_events(),
        [DragEvent::Enter {
            surface: Some(tabs.target),
            x: 10.0,
            y: 10.0,
            mime_types: vec![MIME.to_owned()],
        }]
    );

    // Held by its title bar: the pointer is on the decoration.
    tabs.browser.destroy_popup(popup).expect("destroyed");
    tabs.browser.unmap(tab).expect("unmapped");
    let (tab, id) = tabs.new_tab();
    tabs.browser
        .decorate(tab, Some(DecorationMode::Server))
        .expect("a decoration");
    tabs.map(tab);
    tabs.browser
        .attach_to_drag(&drag, tab, (20, -4))
        .expect("attached");
    tabs.both();
    tabs.move_to((420.0, 320.0));
    let at = Point::new(420.0, 320.0);
    assert!(tabs.fixture.state().decoration_at(id, at).is_some());
    assert_eq!(
        tabs.other.drag_events().last(),
        Some(&DragEvent::Motion { x: 20.0, y: 20.0 })
    );
}

/// The window attached and not carried any more (the policy ended its move) is no target
/// either, and is not carried again.
#[test]
fn a_window_whose_move_the_policy_ended_is_no_target() {
    let (mut tabs, _, _, id) = Tabs::carrying();
    tabs.fixture
        .state_mut()
        .apply_effect(Effect::CancelInteractive(id));
    tabs.place(id, (390.0, 290.0));
    assert_eq!(tabs.front(), id, "in front of the target");
    tabs.move_to(TARGET);

    assert_eq!(tabs.rect(id), rect(390.0, 290.0, 64.0, 48.0), "it stays");
    assert!(
        matches!(tabs.other.drag_events(), [DragEvent::Enter { .. }]),
        "{:?}",
        tabs.other.drag_events()
    );
    tabs.release();
    tabs.assert_over();
}

/// The drag over, such a window has the pointer that rests on it, not the surface behind it that
/// the drag was over.
#[test]
fn a_window_that_was_no_target_has_the_pointer_after_the_drop() {
    let (mut tabs, _, tab, id) = Tabs::carrying();
    tabs.fixture
        .state_mut()
        .apply_effect(Effect::CancelInteractive(id));
    tabs.place(id, (0.0, 0.0));
    tabs.move_to((20.0, 20.0));
    tabs.browser.take_seat_events();
    tabs.release();

    let seen = tabs.browser.take_seat_events();
    let entered = seen
        .iter()
        .rfind(|e| matches!(e, SeatEvent::PointerEnter { .. }));
    let there = SeatEvent::PointerEnter {
        surface: Some(tab),
        x: 20.0,
        y: 20.0,
    };
    assert_eq!(entered, Some(&there), "{seen:?}");
}

/// A drop where nothing takes the drag is a move's: the source hears of it, the policy hears
/// where the window went, and the window stays there.
#[test]
fn a_drop_nothing_takes_leaves_the_window_there() {
    let (mut tabs, _, _, id) = Tabs::carrying();
    tabs.move_to((300.0, 200.0));
    tabs.release();

    assert_eq!(
        tabs.browser.source_events(),
        [SourceEvent::DropPerformed, SourceEvent::Cancelled]
    );
    assert_eq!(tabs.rect(id), Tabs::held_at((300.0, 200.0)));
    let told = tabs.moves_told();
    let [
        Event::InteractiveStarted {
            kind: InteractiveKind::Move,
            ..
        },
        Event::WindowChanged { info, .. },
    ] = &told[..]
    else {
        panic!("a move's start and end: {told:?}");
    };
    assert_eq!((info.rect.x, info.rect.y), (280.0, 192.0));
    tabs.assert_over();
}

/// The policy hears of the window before it hears that the window moves.
#[test]
fn the_policy_hears_of_the_map_first() {
    let (tabs, _, _, _) = Tabs::carrying();
    let told = tabs.fixture.state().policy_events();
    let mapped = told
        .iter()
        .rposition(|e| matches!(e, Event::WindowMapped { .. }));
    let moved = told
        .iter()
        .position(|e| matches!(e, Event::InteractiveStarted { .. }));
    assert!(mapped.is_some() && mapped < moved, "{told:?}");
}

/// A plain drag that nothing takes is cancelled without a drop, as before.
#[test]
fn a_plain_drag_hears_of_no_drop() {
    let mut tabs = Tabs::new();
    tabs.press();
    tabs.start();
    tabs.move_to(NOWHERE);
    tabs.release();
    assert_eq!(tabs.browser.source_events(), [SourceEvent::Cancelled]);
}

/// A move's drop at the top edge maximizes the window; so does this one.
#[test]
fn a_drop_in_a_snap_zone_snaps() {
    let (mut tabs, _, _, id) = Tabs::carrying();
    tabs.move_to((300.0, 0.0));
    let output = tabs.fixture.output_id();
    assert!(tabs.fixture.state().scene_snap_preview(output).is_some());
    tabs.release();

    assert!(tabs.fixture.state().scene_snap_preview(output).is_none());
    assert_eq!(tabs.mode(id), WindowMode::Maximized);
    tabs.assert_nothing_dragged();
}

/// A client takes the drop: it decides, not a snap zone; the window still attached stays
/// where it is, with the focus.
#[test]
fn a_drop_a_client_takes_snaps_nothing() {
    let (mut tabs, _, _, id) = Tabs::carrying();
    let target = tabs.target_id;
    tabs.place(target, (280.0, 0.0));
    tabs.move_to((300.0, 0.0));
    let output = tabs.fixture.output_id();
    assert!(tabs.fixture.state().scene_snap_preview(output).is_some());
    tabs.release();
    let pipe = tabs.other.receive_drop(MIME).expect("the drop");
    tabs.both();
    let mut data = [0; 16];
    let read = rustix::io::read(&pipe, &mut data).expect("the data");
    tabs.other.finish_drop().expect("finished");
    tabs.both();

    assert_eq!(&data[..read], DATA);
    assert_eq!(tabs.mode(id), WindowMode::Normal);
    assert_eq!(tabs.rect(id), Tabs::held_at((300.0, 0.0)));
    assert_eq!(tabs.fixture.state().windows().focus(), Some(id));
    assert_eq!(tabs.front(), id);
    assert_eq!(
        tabs.browser.source_events().last(),
        Some(&SourceEvent::Finished)
    );
    tabs.assert_over();
}

/// The client the drop went to lets it go unfinished: the source hears of one drop, not two.
#[test]
fn an_abandoned_drop_is_told_once() {
    let (mut tabs, _, tab, _) = Tabs::carrying();
    tabs.move_to(TARGET);
    tabs.browser.destroy_toplevel(tab).expect("docked");
    tabs.both();
    tabs.release();
    tabs.other.abandon_drop().expect("abandoned");
    tabs.both();
    let told = tabs.browser.source_events();
    assert!(
        matches!(
            told,
            [
                SourceEvent::Action(_),
                SourceEvent::DropPerformed,
                SourceEvent::Cancelled
            ]
        ),
        "{told:?}"
    );
}

/// Docked before the drop: the window it is dropped on has the focus, as after any drag.
#[test]
fn a_docked_tabs_drop_focuses_the_window_it_is_on() {
    let (mut tabs, _, tab, _) = Tabs::carrying();
    tabs.move_to(TARGET);
    tabs.browser.destroy_toplevel(tab).expect("docked");
    tabs.both();
    tabs.release();

    let target = tabs.target_id;
    assert_eq!(tabs.fixture.state().windows().focus(), Some(target));
    assert!(
        tabs.browser
            .source_events()
            .contains(&SourceEvent::DropPerformed)
    );
    tabs.assert_nothing_dragged();
}

/// Dropped before the client drew it: it maps where the drop was.
#[test]
fn a_window_dropped_before_it_maps_maps_at_the_drop() {
    for committed in [false, true] {
        let mut tabs = Tabs::new();
        let drag = tabs.drag();
        let (tab, id) = tabs.new_tab();
        tabs.attach(&drag, tab);
        if committed {
            tabs.browser.commit(tab).expect("the initial commit");
            tabs.both();
        }
        tabs.move_to(NOWHERE);
        tabs.release();
        // Another drag meanwhile, with no window.
        tabs.press();
        tabs.start();
        tabs.release();
        tabs.move_to((100.0, 400.0));
        if committed {
            tabs.browser
                .ack_configure_and_attach(tab)
                .expect("configured");
            tabs.both();
        } else {
            tabs.map(tab);
        }

        assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE), "{committed}");
        assert!(tabs.fixture.state().toplevel_drag.landing.is_none());
        tabs.assert_over();
    }
}

/// The output it was dropped on went before it mapped: it maps where the user sees it.
#[test]
fn a_window_dropped_on_an_output_that_went_maps_on_the_one_left() {
    let mut tabs = Tabs::on(Fixture::two_outputs().expect("a fixture"));
    let drag = tabs.drag();
    let (tab, id) = tabs.new_tab();
    tabs.attach(&drag, tab);
    tabs.move_to((1500.0, 200.0));
    tabs.release();
    let outputs = tabs.fixture.output_ids();
    tabs.fixture.remove_output(outputs[1]);
    tabs.both();
    tabs.map(tab);

    assert_eq!(tabs.browser.entered_output_names(tab), ["fixture-1"]);
    assert!(tabs.fixture.state().toplevel_drag.landing.is_none());
    assert!(tabs.fixture.state().windows().is_mapped(id));
}

/// Across outputs of different scales the window follows without a jump, is on the outputs it
/// touches, and is told the scale of the one it is on.
#[test]
fn a_window_crosses_outputs_of_different_scales() {
    let mut tabs = Tabs::on(Fixture::two_outputs().expect("a fixture"));
    let drag = tabs.drag();
    let (tab, id) = tabs.new_tab();
    tabs.attach(&drag, tab);
    tabs.map(tab);
    tabs.move_to(NOWHERE);
    assert_eq!(tabs.browser.entered_output_names(tab), ["fixture-1"]);

    for (x, on) in [
        (1270.0, &["fixture-1", "fixture-2"][..]),
        (1400.0, &["fixture-2"]),
        (1270.0, &["fixture-1", "fixture-2"]),
        (1100.0, &["fixture-1"]),
        (1500.0, &["fixture-2"]),
    ] {
        tabs.move_to((x, 200.0));
        assert_eq!(tabs.rect(id), Tabs::held_at((x, 200.0)));
        assert_eq!(tabs.browser.entered_output_names(tab), on, "at {x}");
    }
    let scales = tabs.browser.preferred_scales(tab);
    tabs.release();

    let outputs = tabs.fixture.output_ids();
    assert_eq!(tabs.fixture.state().windows.output_of(id), Some(outputs[1]));
    assert_eq!(tabs.browser.preferred_scales(tab), scales);
    tabs.assert_over();
}

/// A maximized window goes back to its own size once the pointer took it far enough, held as
/// far across as it was, as in a move.
#[test]
fn a_maximized_window_goes_back_to_its_size_under_the_pointer() {
    leaves_its_mode(|tabs, id| {
        tabs.fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)));
    });
}

/// A fullscreen window as well, which no move of kokeWM's own takes.
#[test]
fn a_fullscreen_window_goes_back_to_its_size_under_the_pointer() {
    leaves_its_mode(|tabs, id| {
        tabs.fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMode(id, WindowMode::Fullscreen)));
    });
}

/// One that was maximized before its fullscreen goes to its own size, not to the maximize.
#[test]
fn a_fullscreen_window_does_not_go_back_to_a_maximize() {
    leaves_its_mode(|tabs, id| {
        for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
            tabs.fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::SetMode(id, mode)));
        }
        let state = tabs.fixture.state_mut();
        state
            .windows
            .set_after_fullscreen(id, WindowMode::Maximized);
    });
}

/// One that was fullscreen from its first map on, and dropped before its client chose a size:
/// it comes where the pointer let it go, not to the middle of the output.
#[test]
fn a_fullscreen_window_without_a_size_of_its_own_comes_under_the_pointer() {
    let mut tabs = Tabs::new();
    let (tab, id) = tabs.new_tab();
    tabs.browser.set_fullscreen(tab).expect("asked");
    tabs.browser.commit(tab).expect("the initial commit");
    tabs.both();
    tabs.take_size(tab);
    assert_eq!(tabs.mode(id), WindowMode::Fullscreen);
    let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    tabs.attach(&drag, tab);
    tabs.fixture.pointer_at(PRESS.0, PRESS.1);
    tabs.fixture.button(BTN_LEFT, true);
    tabs.both();
    tabs.browser
        .start_drag(tab, MIME, DATA, false)
        .expect("a drag");
    tabs.both();
    tabs.fixture.pointer_at(300.0, 200.0);
    tabs.fixture.button(BTN_LEFT, false);
    tabs.both();
    tabs.browser
        .ack_configure_and_attach(tab)
        .expect("its own size");
    tabs.both();

    assert_eq!(tabs.mode(id), WindowMode::Normal);
    let there = tabs.rect(id);
    assert_eq!((there.width(), there.height()), (64.0, 48.0));
    assert!(
        there.contains_point(Point::new(300.0, 200.0)),
        "under the pointer: {there:?}"
    );
    tabs.assert_over();
}

/// Attaches the browser's window, in the mode `enter` puts it in, to a drag from it, and moves
/// it out.
fn leaves_its_mode(enter: impl FnOnce(&mut Tabs, WindowId)) {
    let mut tabs = Tabs::new();
    let (strip, id) = (tabs.strip, tabs.strip_id);
    enter(&mut tabs, id);
    tabs.both();
    tabs.take_size(strip);
    let full = tabs.rect(id);
    assert!(full.width() > 1000.0, "{full:?}");
    let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    tabs.attach(&drag, strip);
    tabs.press();
    tabs.start();
    tabs.move_to((PRESS.0 + 4.0, PRESS.1 + 4.0));
    assert_eq!(tabs.rect(id), full, "not far enough");

    tabs.move_to((300.0, 200.0));
    tabs.take_size(strip);
    assert_eq!(tabs.mode(id), WindowMode::Normal);
    let held = tabs.rect(id);
    assert_eq!((held.width(), held.height()), (64.0, 48.0));
    assert!(
        held.contains_point(Point::new(300.0, 200.0)),
        "under the pointer: {held:?}"
    );
    tabs.move_to((340.0, 230.0));
    assert_eq!(
        tabs.rect(id),
        rect(held.left() + 40.0, held.top() + 30.0, 64.0, 48.0)
    );
    tabs.release();
    tabs.assert_over();
}

/// A window its client maximizes while the drag carries it stays maximized, and the drag goes
/// on over what is behind it.
#[test]
fn a_window_maximized_on_the_way_is_let_go() {
    let (mut tabs, _, tab, id) = Tabs::carrying();
    tabs.browser.set_maximized(tab).expect("asked");
    tabs.both();
    tabs.take_size(tab);
    assert_eq!(tabs.mode(id), WindowMode::Maximized);
    assert!(!tabs.fixture.state().interactive.is_active());
    let there = tabs.rect(id);
    tabs.move_to(TARGET);

    assert_eq!(tabs.rect(id), there);
    assert!(matches!(
        tabs.other.drag_events(),
        [DragEvent::Enter { .. }]
    ));
    tabs.release();
    tabs.assert_nothing_dragged();
}

/// Windows turned in the plane or in depth follow the pointer's steps from where they are.
#[test]
fn a_turned_window_follows_the_pointers_steps() {
    use crate::fx::Tilt;
    for (rotation, tilt) in [
        (0.7, Tilt::default()),
        (0.0, Tilt::default().rotated(1.0, 0.3)),
        // On its edge: the pointer has no point in its plane.
        (
            0.0,
            Tilt::default().rotated(std::f64::consts::FRAC_PI_2, 0.0),
        ),
    ] {
        let mut tabs = Tabs::new();
        let (strip, id) = (tabs.strip, tabs.strip_id);
        let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
        tabs.press();
        tabs.start();
        let state = tabs.fixture.state_mut();
        state.fx.set_rotation(id, rotation);
        state.fx.set_tilt(id, tilt);
        let before = tabs.rect(id);
        tabs.attach(&drag, strip);
        assert_eq!(tabs.rect(id), before);
        tabs.move_to((PRESS.0 + 200.0, PRESS.1 + 100.0));
        assert_eq!(
            tabs.rect(id).origin(),
            Point::new(before.left() + 200.0, before.top() + 100.0)
        );
        tabs.move_to(TARGET);
        assert!(matches!(
            tabs.other.drag_events(),
            [DragEvent::Enter { .. }]
        ));
        tabs.release();
        tabs.assert_nothing_dragged();
    }
}

/// The cursor is a move's while the window is carried, and the drag's own again after.
#[test]
fn the_cursor_is_a_closed_hand_while_a_window_is_carried() {
    let (mut tabs, _, tab, _) = Tabs::carrying();
    let shown = |tabs: &Tabs| tabs.fixture.state().cursor.overridden();
    assert_eq!(shown(&tabs), Some(CursorIcon::Grabbing));
    tabs.move_to(TARGET);
    assert_eq!(shown(&tabs), Some(CursorIcon::Grabbing));
    tabs.browser.unmap(tab).expect("unmapped");
    tabs.both();
    assert_eq!(shown(&tabs), None);
}

/// A policy host that answers when the test says so.
struct SlowPolicy {
    host: FakePolicy,
    conn: ConnectionId,
}

impl SlowPolicy {
    fn new(tabs: &mut Tabs) -> Self {
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let state = tabs.fixture.state_mut();
        let conn = state.connect_policy(ours).expect("connected");
        host.hello();
        assert!(tabs.fixture.state_mut().policy_readable(conn));
        host.pending();
        Self { host, conn }
    }

    /// Answers the request to place a window with somewhere else, maximized.
    fn place_elsewhere(&mut self, tabs: &mut Tabs) {
        let seq = self
            .host
            .pending()
            .into_iter()
            .find_map(|told| match told {
                ToPolicy::Request(request) => {
                    matches!(request.kind, RequestKind::Manage { .. }).then_some(request.seq)
                }
                _ => None,
            })
            .expect("a request to place the window");
        self.host.send(FromPolicy::Answer(Answer {
            seq,
            reply: Reply::Manage(ManageReply {
                x: 500.0,
                y: 20.0,
                size: Some(koke_policy::contract::Size {
                    width: 300.0,
                    height: 200.0,
                }),
                state: WindowState::Maximized,
                focus: false,
                decoration: PolicyDecoration::Client,
                open: None,
                group: None,
                tiled: TiledEdges::NONE,
            }),
            along: Vec::new(),
        }));
        assert!(tabs.fixture.state_mut().policy_readable(self.conn));
        tabs.both();
    }
}

/// The policy says maximized, elsewhere, without the focus: the window maps at its own size
/// under the pointer all the same, with it.
#[test]
fn the_policys_place_waits_for_no_dragged_window() {
    let mut tabs = Tabs::new();
    let mut policy = SlowPolicy::new(&mut tabs);
    let drag = tabs.drag();
    let (tab, id) = tabs.new_tab();
    tabs.attach(&drag, tab);
    tabs.browser.commit(tab).expect("the initial commit");
    tabs.both();
    assert!(!tabs.browser.is_configured(tab), "the policy is asked");
    tabs.move_to(NOWHERE);
    policy.place_elsewhere(&mut tabs);

    let configure = tabs.browser.last_configure(tab).expect("configured");
    assert_eq!((configure.size, configure.maximized), ((0, 0), false));
    tabs.browser
        .ack_configure_and_attach(tab)
        .expect("configured");
    tabs.both();
    assert_eq!(tabs.mode(id), WindowMode::Normal);
    assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE));
    assert_eq!(tabs.fixture.state().windows().focus(), Some(id));
    assert!(tabs.is_carried(id));
}
