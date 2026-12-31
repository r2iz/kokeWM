// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a dialog of a window on a virtual output opens (ADR-051): there only while its window is
//! there, or goes there, as the dialog first shows; and nothing that was decided for it before
//! takes it there later. One that its client hid opens again by the same rule, whether its client
//! names its window again or not, until the user takes it there itself.

use super::VirtualId;
use super::belonging_tests::{
    assert_only_on, bind_outputs, drawn_window, point_at, settle, take_hold,
};
use super::desk_tests::{area, come, declare_workspaces, go, holds, rect_of, send};
use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::testkit::client::{ClientToplevel, ClientToplevelDrag, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::groups::GroupId;
use crate::wm::ops::{WindowMode, WmOp};
use crate::wm::{Desk, WindowId};

const MIME: &str = "application/x-tab";

type Toplevel = (ClientToplevel, WindowId);

/// A window that the user sent to a virtual output, whose client opens dialogs.
struct Shared {
    fixture: Fixture,
    app: TestClient,
    window: Toplevel,
    monitor: OutputId,
    made: (VirtualId, OutputId),
}

/// What takes the window off the virtual output, or its dialog off the window.
#[derive(Copy, Clone, Debug)]
enum Leaves {
    SentBack,
    ShareEnds,
    /// The user sends it back, and then it closes.
    SentBackAndCloses,
    Closes,
}

/// In which order a dialog that shows, and its window, go out of sight, or are none of each other's
/// any more, before the window [leaves](Leaves).
#[derive(Copy, Clone, Debug, PartialEq)]
enum Parts {
    DialogHidesFirst,
    WindowHidesFirst,
    /// Its client takes its window from it, and hides it.
    TakenAndHidden,
    /// Its client takes its window from it, and hides it once the window left.
    Taken,
    /// Its client hides it once the window left.
    Stays,
}

const PARTS: [Parts; 5] = [
    Parts::DialogHidesFirst,
    Parts::WindowHidesFirst,
    Parts::TakenAndHidden,
    Parts::Taken,
    Parts::Stays,
];

const LEAVES: [Leaves; 4] = [
    Leaves::SentBack,
    Leaves::ShareEnds,
    Leaves::SentBackAndCloses,
    Leaves::Closes,
];

impl Shared {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut app, toplevel, id) = drawn_window(&mut fixture, 100.0, 100.0);
        let monitor = fixture.output_id();
        let made = come(&mut fixture);
        bind_outputs(&mut fixture, &mut app);
        send(&mut fixture, id);
        let window = (toplevel, id);
        Self {
            fixture,
            app,
            window,
            monitor,
            made,
        }
    }

    fn roundtrip(&mut self) {
        self.fixture.roundtrip(&mut self.app).expect("a roundtrip");
    }

    /// A dialog of `of` that was placed on the virtual output with it, and has not shown.
    fn dialog(&mut self, of: ClientToplevel) -> Toplevel {
        let dialog = self.placed_dialog(of);
        let desk = self.fixture.state().windows().desk(dialog.1);
        assert_eq!(desk, Desk::Virtual(self.made.1), "placed there");
        dialog
    }

    fn placed_dialog(&mut self, of: ClientToplevel) -> Toplevel {
        let ids = |fixture: &Fixture| -> Vec<WindowId> {
            let windows = fixture.state().windows();
            windows.iter().map(|(id, _)| id).collect()
        };
        let known = ids(&self.fixture);
        let dialog = self.app.create_toplevel_without_commit();
        let dialog = dialog.expect("a toplevel");
        self.app.set_parent(dialog, of).expect("a parent");
        self.app.commit(dialog).expect("a commit");
        self.roundtrip();
        let new = ids(&self.fixture).into_iter();
        let id = { new }.find(|id| !known.contains(id));
        (dialog, id.expect("a dialog"))
    }

    fn leaves(&mut self, how: Leaves) {
        if let Leaves::SentBack | Leaves::SentBackAndCloses = how {
            self.send_back(self.window.1);
        }
        match how {
            Leaves::ShareEnds => go(&mut self.fixture, self.made.0),
            Leaves::Closes | Leaves::SentBackAndCloses => {
                let closed = self.app.destroy_toplevel(self.window.0);
                closed.expect("a request");
                self.roundtrip();
            }
            Leaves::SentBack => {}
        }
    }

    /// A dialog of `of` that shows on the virtual output beside it.
    fn shown_dialog(&mut self, of: ClientToplevel) -> Toplevel {
        let (dialog, id) = self.dialog(of);
        self.show(dialog);
        assert_only_on(&mut self.fixture, id, Some(self.made.1));
        (dialog, id)
    }

    fn hide(&mut self, toplevel: ClientToplevel) {
        self.app.unmap(toplevel).expect("a request");
        self.roundtrip();
    }

    /// The window and `dialog`, which show, part. The window shows then, also if it was hidden.
    fn part(&mut self, dialog: ClientToplevel, how: Parts) {
        let window = self.window.0;
        let hidden = match how {
            Parts::DialogHidesFirst => &[dialog, window][..],
            Parts::WindowHidesFirst => &[window, dialog],
            Parts::TakenAndHidden => &[dialog],
            Parts::Taken | Parts::Stays => &[],
        };
        if let Parts::TakenAndHidden | Parts::Taken = how {
            self.app.unset_parent(dialog).expect("a request");
            self.roundtrip();
        }
        for &toplevel in hidden {
            self.hide(toplevel);
        }
        if hidden.contains(&window) {
            self.show(window);
            assert_only_on(&mut self.fixture, self.window.1, Some(self.made.1));
        }
    }

    /// The user drags `tab`, which does not show, out of another window, on the monitor.
    fn drag_out(&mut self, tab: ClientToplevel) -> ClientToplevelDrag {
        self.app.create_data_device().expect("a data device");
        let other = self.fixture.map_toplevel(&mut self.app);
        let other = other.expect("a window on the monitor");
        let under = self.fixture.state().windows().focus().expect("it");
        let drag = self.app.prepare_toplevel_drag(MIME).expect("a drag");
        let corner = rect_of(&self.fixture, under).origin();
        let (x, y) = (corner.x() + 20.0, corner.y() + 20.0);
        point_at(&mut self.fixture, self.monitor, x, y);
        self.fixture.button(BTN_LEFT, true);
        self.roundtrip();
        let started = self.app.start_drag(other, MIME, b"a tab", false);
        started.expect("a request");
        self.roundtrip();
        let attached = self.app.attach_to_drag(&drag, tab, (20, 8));
        attached.expect("a request");
        self.roundtrip();
        drag
    }

    fn send_back(&mut self, id: WindowId) {
        let name = {
            let outputs = &self.fixture.state().outputs;
            outputs.get(self.monitor).expect("there").output.name()
        };
        let state = self.fixture.state_mut();
        state.send_window(id, None, Some(&name)).expect("sent");
    }

    /// The client draws `dialog` for the last configure it read.
    fn show(&mut self, dialog: ClientToplevel) {
        let shown = self.app.ack_configure_and_attach(dialog);
        shown.expect("a buffer");
        self.roundtrip();
    }

    fn ask(&mut self, of: ClientToplevel, mode: WindowMode) {
        let asked = match mode {
            WindowMode::Maximized => self.app.set_maximized(of),
            WindowMode::Fullscreen => self.app.set_fullscreen(of),
            WindowMode::Normal => self.app.unset_maximized(of),
        };
        asked.expect("a request");
    }

    /// Window `id` is on the monitor alone, all of it.
    #[track_caller]
    fn assert_on_the_monitor(&mut self, id: WindowId, case: &str) {
        let rect = rect_of(&self.fixture, id);
        let monitor = area(&self.fixture, self.monitor);
        assert!(holds(monitor, rect), "{case}: {rect:?}");
        assert_only_on(&mut self.fixture, id, Some(self.monitor));
    }
}

/// A dialog is on the monitors once its window is not on the virtual output any more, whatever
/// took that away, and stays there.
#[test]
fn a_dialog_opens_on_the_monitors_once_its_window_left() {
    for how in LEAVES {
        let mut shared = Shared::new();
        let (dialog, id) = shared.dialog(shared.window.0);
        shared.leaves(how);
        shared.show(dialog);
        shared.assert_on_the_monitor(id, &format!("{how:?}"));
    }
}

/// It is in the workspace shown there, not in the virtual output's, where the policy put it.
#[test]
fn a_dialog_opens_in_the_workspace_that_shows_once_its_window_left() {
    let mut shared = Shared::new();
    let [first, second, virtual_one] = [1, 2, 9].map(GroupId);
    declare_workspaces(&mut shared.fixture, [first, second], virtual_one);
    let (monitor, made) = (shared.monitor, shared.made.1);
    let (dialog, id) = shared.dialog(shared.window.0);
    for op in [
        WmOp::ShowGroup(monitor, Some(first)),
        WmOp::ShowGroup(made, Some(virtual_one)),
        WmOp::SetGroup(id, Some(virtual_one)),
        WmOp::ShowGroup(monitor, Some(second)),
    ] {
        shared.fixture.state_mut().apply_effect(Effect::Wm(op));
    }
    shared.leaves(Leaves::SentBack);
    shared.show(dialog);
    let windows = shared.fixture.state().windows();
    assert_eq!(windows.group(id), Some(second));
    assert_only_on(&mut shared.fixture, id, Some(monitor));
}

/// So is one that asked for a size mode before it showed: the place it was given for that on the
/// virtual output, whether its client took it already, goes with it, and what it goes back to.
#[test]
fn a_dialog_that_asked_for_a_size_mode_opens_on_the_monitors_once_its_window_left() {
    for how in LEAVES {
        for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
            // Whether the client read the size it is to have before it draws.
            for read in [false, true] {
                for answers in [true, false] {
                    let case = format!("{how:?}, {mode:?}, read {read}, answers {answers}");
                    let mut shared = Shared::new();
                    let (dialog, id) = shared.dialog(shared.window.0);
                    if read {
                        shared.ask(dialog, mode);
                        shared.roundtrip();
                    }
                    shared.leaves(how);
                    if !read {
                        shared.ask(dialog, mode);
                    }
                    shared.show(dialog);
                    let monitor = Some(shared.monitor);
                    assert_only_on(&mut shared.fixture, id, monitor);

                    let taken = |shared: &mut Shared| {
                        let client = answers.then_some((&mut shared.app, dialog));
                        settle(&mut shared.fixture, client);
                    };
                    taken(&mut shared);
                    shared.assert_on_the_monitor(id, &case);
                    // What does not show follows no change of the outputs, but goes along.
                    let follows = !read || !matches!(how, Leaves::ShareEnds);
                    if answers && follows {
                        let filled = area(&shared.fixture, shared.monitor);
                        assert_eq!(rect_of(&shared.fixture, id), filled, "{case}");
                    }
                    let back = match mode {
                        WindowMode::Fullscreen => shared.app.unset_fullscreen(dialog),
                        _ => shared.app.unset_maximized(dialog),
                    };
                    back.expect("a request");
                    shared.roundtrip();
                    taken(&mut shared);
                    shared.assert_on_the_monitor(id, &format!("{case}, back"));
                }
            }
        }
    }
}

/// A dialog of a dialog that is yet to show itself opens where the window of that one is.
#[test]
fn a_dialog_of_a_dialog_yet_to_show_opens_on_the_monitors_once_their_window_left() {
    for how in LEAVES {
        let mut shared = Shared::new();
        let (first, one) = shared.dialog(shared.window.0);
        let (second, other) = shared.dialog(shared.window.0);
        shared.app.set_parent(second, first).expect("a parent");
        shared.roundtrip();
        shared.leaves(how);
        for (dialog, id) in [(second, other), (first, one)] {
            shared.show(dialog);
            shared.assert_on_the_monitor(id, &format!("{how:?}"));
        }
    }
}

/// A dialog that changes hands before it shows opens where its new window is, or, if the client
/// takes its window from it, on the monitors.
#[test]
fn a_dialog_that_got_another_window_opens_there() {
    for to_none in [false, true] {
        let mut shared = Shared::new();
        let (dialog, id) = shared.dialog(shared.window.0);
        let other = shared.fixture.map_toplevel(&mut shared.app);
        let other = other.expect("a window on the monitor");
        let set = if to_none {
            shared.app.unset_parent(dialog)
        } else {
            shared.app.set_parent(dialog, other)
        };
        set.expect("a parent");
        shared.show(dialog);
        shared.assert_on_the_monitor(id, &format!("to none: {to_none}"));
    }
}

/// A window that the user sent opens again where it was once its client hid it: that it was sent
/// holds still, unlike for one that never showed.
#[test]
fn a_window_that_was_sent_opens_again_where_it_was() {
    for mode in [WindowMode::Normal, WindowMode::Maximized] {
        let mut shared = Shared::new();
        let (toplevel, id) = shared.window;
        let made = Some(shared.made.1);
        if mode != WindowMode::Normal {
            shared.ask(toplevel, mode);
            shared.roundtrip();
            settle(&mut shared.fixture, Some((&mut shared.app, toplevel)));
        }
        assert_only_on(&mut shared.fixture, id, made);
        shared.app.unmap(toplevel).expect("a request");
        shared.roundtrip();
        assert_only_on_none(&mut shared, id);
        shared.show(toplevel);
        assert_only_on(&mut shared.fixture, id, made);
        settle(&mut shared.fixture, Some((&mut shared.app, toplevel)));
        assert_only_on(&mut shared.fixture, id, made);
    }
}

#[track_caller]
fn assert_only_on_none(shared: &mut Shared, id: WindowId) {
    for on in [shared.monitor, shared.made.1] {
        assert!(!super::belonging_tests::drawn_on(&mut shared.fixture, on).contains(&id));
    }
}

/// So does a dialog, which is where its window is by then, also if it was on its way over as its
/// client hid it, and asked for a size mode there since.
#[test]
fn a_dialog_that_was_hidden_on_its_way_over_opens_where_its_window_is() {
    for back in [true, false] {
        let mut shared = Shared::new();
        let window = shared.window;
        shared.send_back(window.1);
        let (dialog, id) = shared.placed_dialog(window.0);
        shared.show(dialog);
        // Its client has yet to take a size as it is sent, and so it waits to go.
        let state = shared.fixture.state_mut();
        state.resize_window(id, (300.0, 200.0)).expect("asked");
        send(&mut shared.fixture, window.1);
        assert_only_on(&mut shared.fixture, id, Some(shared.monitor));
        shared.app.unmap(dialog).expect("a request");
        shared.roundtrip();
        if back {
            shared.send_back(window.1);
        }
        let set = shared.app.set_parent(dialog, window.0);
        set.expect("a parent");
        shared.roundtrip();

        shared.ask(dialog, WindowMode::Maximized);
        shared.show(dialog);
        settle(&mut shared.fixture, Some((&mut shared.app, dialog)));
        let on = if back { shared.monitor } else { shared.made.1 };
        assert_only_on(&mut shared.fixture, id, Some(on));
    }
}

/// A window that its client hid takes no dialog along that shows for the first time: neither one
/// that was sent, nor one that was on the virtual output with a window that left since.
#[test]
fn a_dialog_of_a_hidden_window_opens_on_the_monitors() {
    for sent in [false, true] {
        let mut shared = Shared::new();
        let hidden = if sent {
            shared.window.0
        } else {
            let (dialog, _) = shared.dialog(shared.window.0);
            shared.show(dialog);
            dialog
        };
        let (before, one) = shared.dialog(shared.window.0);
        shared.app.unmap(hidden).expect("a request");
        shared.roundtrip();
        if !sent {
            shared.leaves(Leaves::SentBack);
        }
        let set = shared.app.set_parent(before, hidden);
        set.expect("a parent");
        let (since, other) = shared.placed_dialog(hidden);
        for (dialog, id) in [(before, one), (since, other)] {
            shared.show(dialog);
            shared.assert_on_the_monitor(id, &format!("sent: {sent}"));
        }
    }
}

/// Once it opens again, a dialog that was placed there with it opens beside it.
#[test]
fn a_dialog_of_a_window_that_opened_again_opens_beside_it() {
    let mut shared = Shared::new();
    let window = shared.window.0;
    let (dialog, id) = shared.dialog(window);
    shared.app.unmap(window).expect("a request");
    shared.roundtrip();
    shared.app.set_parent(dialog, window).expect("a parent");
    shared.show(window);
    shared.show(dialog);
    let made = Some(shared.made.1);
    assert_only_on(&mut shared.fixture, id, made);
}

/// A dialog that showed on the virtual output with its window opens again on the monitors once that
/// left, though its client does not name its window again, whichever of the two went first.
#[test]
fn a_dialog_opens_again_on_the_monitors_once_its_window_left() {
    for parts in PARTS {
        for how in LEAVES {
            let mut shared = Shared::new();
            let (dialog, id) = shared.shown_dialog(shared.window.0);
            shared.part(dialog, parts);
            shared.leaves(how);
            if let Parts::Taken | Parts::Stays = parts {
                shared.hide(dialog);
            }
            shared.show(dialog);
            shared.assert_on_the_monitor(id, &format!("{parts:?}, {how:?}"));
        }
    }
}

/// It opens there again while its window shows there, as often as its client hides it, which never
/// names its window again; and on the monitors once the window left, after any of those.
#[test]
fn a_dialog_opens_again_beside_its_window_as_often_as_it_hides() {
    for parts in PARTS {
        for how in LEAVES {
            let mut shared = Shared::new();
            let made = Some(shared.made.1);
            let (dialog, id) = shared.shown_dialog(shared.window.0);
            shared.part(dialog, parts);
            for title in ["once", "twice"] {
                // Hidden already, or hidden here.
                if shared.fixture.state().windows().is_mapped(id) {
                    shared.hide(dialog);
                }
                shared.app.set_title(dialog, title).expect("a request");
                shared.show(dialog);
                assert_only_on(&mut shared.fixture, id, made);
            }
            shared.hide(dialog);
            shared.leaves(how);
            shared.show(dialog);
            shared.assert_on_the_monitor(id, &format!("{parts:?}, {how:?}"));
        }
    }
}

/// While its window is hidden, it has none there to open beside. On the monitors it is there for no
/// window any more: it stays when its window shows again, and is where the user sends it then.
#[test]
fn a_dialog_that_opens_again_before_its_window_is_on_the_monitors() {
    for window_first in [false, true] {
        let mut shared = Shared::new();
        let (window, sent) = shared.window;
        let (dialog, id) = shared.shown_dialog(window);
        let order = match window_first {
            true => [window, dialog],
            false => [dialog, window],
        };
        for toplevel in order {
            shared.hide(toplevel);
        }
        shared.show(dialog);
        shared.assert_on_the_monitor(id, &format!("window first: {window_first}"));
        shared.show(window);
        assert_only_on(&mut shared.fixture, sent, Some(shared.made.1));
        shared.hide(dialog);
        shared.show(dialog);
        shared.assert_on_the_monitor(id, "its window is back");
        send(&mut shared.fixture, id);
        shared.send_back(sent);
        shared.hide(dialog);
        shared.show(dialog);
        assert_only_on(&mut shared.fixture, id, Some(shared.made.1));
    }
}

/// It opens on another virtual output if its window was sent there meanwhile, as if its client named
/// that again. The user did not take it there: it opens by its window still.
#[test]
fn a_dialog_that_followed_its_window_elsewhere_opens_again_by_it_still() {
    for (how, named_again) in LEAVES.iter().flat_map(|&how| [(how, false), (how, true)]) {
        let mut shared = Shared::new();
        let window = shared.window.0;
        let (dialog, id) = shared.shown_dialog(window);
        shared.hide(dialog);
        shared.made = come(&mut shared.fixture);
        send(&mut shared.fixture, shared.window.1);
        if named_again {
            shared.app.set_parent(dialog, window).expect("a parent");
            shared.app.commit(dialog).expect("a commit");
            shared.roundtrip();
        }
        shared.show(dialog);
        assert_only_on(&mut shared.fixture, id, Some(shared.made.1));
        shared.hide(dialog);
        shared.leaves(how);
        shared.show(dialog);
        shared.assert_on_the_monitor(id, &format!("{how:?}"));
    }
}

/// How the user takes a window to a virtual output.
#[derive(Copy, Clone, Debug)]
enum Takes {
    Sends,
    Drags,
    /// The dialog opens in the user's hand.
    DragsOut,
}

/// One that the user took there itself since is there for no other window any more: it opens again
/// where it was.
#[test]
fn a_dialog_that_the_user_took_over_itself_opens_again_where_it_was() {
    for takes in [Takes::Sends, Takes::Drags, Takes::DragsOut] {
        for parts in [Parts::TakenAndHidden, Parts::Taken] {
            for how in [Leaves::SentBack, Leaves::SentBackAndCloses, Leaves::Closes] {
                let mut shared = Shared::new();
                let made = shared.made.1;
                let (dialog, id) = shared.shown_dialog(shared.window.0);
                shared.part(dialog, parts);
                if parts == Parts::TakenAndHidden {
                    shared.show(dialog);
                }
                shared.leaves(how);
                assert_only_on(&mut shared.fixture, id, Some(made));
                match takes {
                    Takes::Sends => {
                        shared.send_back(id);
                        assert_only_on(&mut shared.fixture, id, Some(shared.monitor));
                        send(&mut shared.fixture, id);
                    }
                    Takes::Drags => {
                        take_hold(&mut shared.fixture, id, made);
                        point_at(&mut shared.fixture, shared.monitor, 300.0, 200.0);
                        assert_only_on(&mut shared.fixture, id, Some(shared.monitor));
                        point_at(&mut shared.fixture, made, 300.0, 200.0);
                        shared.fixture.button(BTN_LEFT, false);
                    }
                    Takes::DragsOut => {
                        shared.hide(dialog);
                        let _drag = shared.drag_out(dialog);
                        point_at(&mut shared.fixture, made, 300.0, 200.0);
                        shared.show(dialog);
                        shared.fixture.button(BTN_LEFT, false);
                        shared.roundtrip();
                    }
                }
                assert_only_on(&mut shared.fixture, id, Some(made));
                for _ in 0..2 {
                    shared.hide(dialog);
                    shared.show(dialog);
                    assert_only_on(&mut shared.fixture, id, Some(made));
                }
            }
        }
    }
}

/// One that the user only moves on the virtual output, or sends there again, came with its window
/// still.
#[test]
fn a_dialog_moved_where_it_is_opens_again_by_its_window_still() {
    let mut shared = Shared::new();
    let made = shared.made.1;
    let (dialog, id) = shared.shown_dialog(shared.window.0);
    shared.part(dialog, Parts::Taken);
    shared.leaves(Leaves::SentBack);
    take_hold(&mut shared.fixture, id, made);
    point_at(&mut shared.fixture, made, 300.0, 200.0);
    shared.fixture.button(BTN_LEFT, false);
    send(&mut shared.fixture, id);
    assert_only_on(&mut shared.fixture, id, Some(made));
    shared.hide(dialog);
    shared.show(dialog);
    shared.assert_on_the_monitor(id, "moved");
}

/// The dialogs of a dialog that went, or is hidden, are of the window that one was of.
#[test]
fn a_dialog_of_a_dialog_that_went_opens_again_by_the_window_of_that_one() {
    for (hides, closes) in [(true, false), (false, true), (true, true)] {
        for back in [false, true] {
            let mut shared = Shared::new();
            let (between, _) = shared.shown_dialog(shared.window.0);
            let (dialog, id) = shared.shown_dialog(between);
            shared.hide(dialog);
            if hides {
                shared.hide(between);
            }
            if closes {
                let closed = shared.app.destroy_toplevel(between);
                closed.expect("a request");
                shared.roundtrip();
            }
            if back {
                shared.send_back(shared.window.1);
            }
            shared.show(dialog);
            let on = if back { shared.monitor } else { shared.made.1 };
            assert_only_on(&mut shared.fixture, id, Some(on));
        }
    }
}

/// A window that took the place of one that closed is not the one that the dialog came with.
#[test]
fn a_dialog_does_not_take_a_later_window_for_its_own() {
    let mut shared = Shared::new();
    let (dialog, id) = shared.shown_dialog(shared.window.0);
    shared.hide(dialog);
    shared.leaves(Leaves::Closes);
    let later = shared.fixture.map_toplevel(&mut shared.app);
    later.expect("a window on the monitor");
    let later = shared.fixture.state().windows().focus().expect("it");
    assert_eq!(later.parts().0, shared.window.1.parts().0, "the same slot");
    send(&mut shared.fixture, later);
    shared.show(dialog);
    shared.assert_on_the_monitor(id, "closed");
}

/// A tab that the user has in hand on a monitor as it opens, or let go of there just before, is
/// there, whatever places it was given with its window on the virtual output before, and stays
/// there.
#[test]
fn a_dialog_opens_in_the_hand_that_has_it() {
    let twice = [WindowMode::Maximized, WindowMode::Normal];
    for (modes, left, in_hand) in [
        (&twice[..1], true, true),
        (&twice[..1], true, false),
        (&twice[..], true, true),
        (&twice[..], true, false),
        (&twice[..], false, true),
        (&twice[..], false, false),
    ] {
        let case = format!("{modes:?}, its window left: {left}, in hand: {in_hand}");
        let mut shared = Shared::new();
        let (tab, id) = shared.dialog(shared.window.0);
        if left {
            shared.leaves(Leaves::SentBack);
        }
        let _drag = shared.drag_out(tab);
        if !in_hand {
            shared.fixture.button(BTN_LEFT, false);
            shared.roundtrip();
        }

        for &mode in modes {
            shared.ask(tab, mode);
        }
        shared.show(tab);
        let monitor = Some(shared.monitor);
        assert_only_on(&mut shared.fixture, id, monitor);
        if in_hand {
            shared.fixture.button(BTN_LEFT, false);
            shared.roundtrip();
        }
        settle(&mut shared.fixture, Some((&mut shared.app, tab)));
        shared.assert_on_the_monitor(id, &case);
    }
}
