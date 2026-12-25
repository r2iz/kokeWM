// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-dialog against the headless fixture: a modal dialog takes the focus of its parent the
//! user clicks or activates, the parent's surface still gets the click, and dialog objects
//! that outlive their toplevels do nothing.

use koke_geom::{GlobalLogical, Point, Rect, Size};
use wayland_protocols::xdg::dialog::v1::client::xdg_dialog_v1::XdgDialogV1;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

use crate::app::activation::Outcome;
use crate::app::agent::{Decision, Scope};
use crate::app::census_keys::SURFACES;
use crate::app::overview::Picked;
use crate::app::policy::bridge::Effect;
use crate::output::FrameId;
use crate::testkit::client::{
    ClientSurface, ClientToplevel, LayerSpec, SeatEvent, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a valid rect")
}

/// A window at (100, 100) with a dialog of it at (400, 100), each 64x48, and a window of
/// another client at (100, 400), which has the focus.
struct Dialog {
    fixture: Fixture,
    app: TestClient,
    _other: TestClient,
    parent: ClientToplevel,
    dialog: ClientToplevel,
    hint: XdgDialogV1,
    parent_id: WindowId,
    dialog_id: WindowId,
    other_id: WindowId,
}

impl Dialog {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut app = fixture.connect().expect("a client");
        let mut other = fixture.connect().expect("a client");
        let parent = fixture.map_toplevel(&mut app).expect("mapped");
        let dialog = fixture
            .map_toplevel_with(&mut app, ShmContents::Zero, |c, top| {
                c.set_parent(top, parent)
            })
            .expect("mapped");
        fixture.map_toplevel(&mut other).expect("mapped");
        let hint = app.xdg_dialog(dialog).expect("a dialog object");
        let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
        let [parent_id, dialog_id, other_id] = ids[..] else {
            panic!("three windows: {ids:?}");
        };
        for (id, x, y) in [
            (parent_id, 100.0, 100.0),
            (dialog_id, 400.0, 100.0),
            (other_id, 100.0, 400.0),
        ] {
            fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, rect(x, y, 64.0, 48.0))));
        }
        fixture.click(110.0, 410.0);
        fixture.roundtrip(&mut app).expect("a roundtrip");
        assert_eq!(fixture.state().window_focus(), Some(other_id));
        Self {
            fixture,
            app,
            _other: other,
            parent,
            dialog,
            hint,
            parent_id,
            dialog_id,
            other_id,
        }
    }

    fn sync(&mut self) {
        self.fixture.roundtrip(&mut self.app).expect("a roundtrip");
    }

    fn focus(&self) -> Option<WindowId> {
        self.fixture.state().window_focus()
    }

    fn click_parent(&mut self) {
        self.fixture.click(110.0, 110.0);
        self.sync();
    }

    fn click_other(&mut self) {
        self.fixture.click(110.0, 410.0);
        self.sync();
        assert_eq!(self.focus(), Some(self.other_id));
    }

    /// The user picks `window` in a switcher.
    fn pick(&mut self, window: WindowId) {
        let state = self.fixture.state_mut();
        state.ask_picked_activation(window, Picked::Switcher, None);
        self.sync();
    }

    /// A new window of the client, lent to an agent, then made a modal dialog of the parent.
    fn lend_a_modal_dialog(&mut self) -> WindowId {
        let lent = self.fixture.map_toplevel(&mut self.app).expect("mapped");
        let windows = self.fixture.state().windows();
        let id = windows.iter().map(|(id, _)| id).last().expect("a window");
        self.apply(WmOp::Place(id, rect(700.0, 100.0, 64.0, 48.0)));
        self.lend(id);

        self.app.set_parent(lent, self.parent).expect("a request");
        let hint = self.app.xdg_dialog(lent).expect("a dialog object");
        hint.set_modal();
        self.sync();
        id
    }

    /// Lends window `id` to an agent.
    fn lend(&mut self, id: WindowId) {
        let output = self.fixture.output_id();
        let state = self.fixture.state_mut();
        let peer = state.agent_connect(80).expect("a peer");
        state.agent_propose(peer, Scope::Window(id)).expect("asked");
        assert!(!state.agent_panels(output).is_empty());
        let frame = FrameId(1);
        state.agent_submitted(output, frame);
        state.agent_shown(output, frame);
        state.agent_decide(state.agent_revision(), Decision::Allow);
        assert!(self.fixture.state().agent_blocked(id));
    }

    fn apply(&mut self, op: WmOp) {
        self.fixture.state_mut().apply_effect(Effect::Wm(op));
        self.sync();
    }
}

/// While the dialog says it is modal, a click of its parent gives it the keyboard, and the
/// parent's surface gets the press and the release all the same.
#[test]
fn a_click_of_the_parent_focuses_its_modal_dialog() {
    let mut s = Dialog::new();
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id), "a dialog that is not modal");
    s.click_other();

    s.hint.set_modal();
    s.sync();
    s.app.take_seat_events();
    s.click_parent();
    assert_eq!(s.focus(), Some(s.dialog_id));
    assert_eq!(s.app.keyboard_focus(), Some(ClientSurface::from(s.dialog)));
    assert_eq!(
        s.fixture.state().windows().world().stack,
        [s.dialog_id, s.parent_id, s.other_id]
    );
    let events = s.app.take_seat_events();
    assert!(
        events.iter().any(|e| matches!(
            e,
            SeatEvent::PointerEnter { surface, .. } if *surface == Some(s.parent)
        )),
        "{events:?}"
    );
    let buttons: Vec<bool> = events
        .iter()
        .filter_map(|e| match e {
            SeatEvent::Button { button, pressed } if *button == BTN_LEFT => Some(*pressed),
            _ => None,
        })
        .collect();
    assert_eq!(buttons, [true, false], "the click is the parent's");
    s.click_other();

    s.hint.unset_modal();
    s.sync();
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id), "no longer modal");
    s.click_other();

    s.hint.set_modal();
    s.hint.destroy();
    s.sync();
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id), "its dialog object went");
}

/// Mod and a drag still move the parent of a modal dialog: the user may look behind it.
#[test]
fn a_parent_of_a_modal_dialog_is_still_moved() {
    let mut s = Dialog::new();
    s.hint.set_modal();
    s.sync();
    s.fixture.key(KEY_LEFTMETA, true);
    s.fixture.drag((110.0, 110.0), (160.0, 130.0));
    s.fixture.key(KEY_LEFTMETA, false);
    s.sync();
    let at = s.fixture.state().windows().position(s.parent_id);
    assert_eq!(at, Some(Point::new(150.0, 120.0)));
    assert_eq!(s.focus(), Some(s.dialog_id));
}

/// A modal dialog the user cannot see keeps nothing from its parent.
#[test]
fn a_minimized_or_hidden_modal_dialog_leaves_its_parent_the_focus() {
    let mut s = Dialog::new();
    s.hint.set_modal();
    s.sync();
    let dialog = s.dialog_id;
    s.apply(WmOp::SetMinimized(dialog, true));
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id), "minimized");
    s.click_other();
    s.apply(WmOp::SetMinimized(dialog, false));
    s.apply(WmOp::SetHidden(dialog, true));
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id), "hidden by the policy");
    s.click_other();
    s.apply(WmOp::SetHidden(dialog, false));

    s.app.unmap(s.dialog).expect("a commit without a buffer");
    s.sync();
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id), "unmapped");
}

/// The parent keeps the keyboard while an agent holds its dialog's input: the user's keys
/// would go nowhere. An agent is lent no dialog, but a window lent may become one.
#[test]
fn a_modal_dialog_lent_to_an_agent_leaves_its_parent_the_focus() {
    let mut s = Dialog::new();
    let lent = s.lend_a_modal_dialog();
    assert!(s.fixture.state().agent_blocked(lent));
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id));
    assert_eq!(s.app.keyboard_focus(), Some(ClientSurface::from(s.parent)));
}

/// So does a parent that the activation itself shows again: the dialog is in front of it only
/// from then on.
#[test]
fn a_restored_parent_keeps_the_focus_from_a_dialog_lent_to_an_agent() {
    for away in [WmOp::SetMinimized, WmOp::SetHidden] {
        let mut s = Dialog::new();
        let lent = s.lend_a_modal_dialog();
        s.click_other();
        let parent = s.parent_id;
        s.apply(away(parent, true));
        s.pick(parent);
        assert!(s.fixture.state().windows().is_shown(parent));
        assert!(s.fixture.state().agent_blocked(lent));
        assert_eq!(s.focus(), Some(parent));
        let outcomes = s.fixture.state().activation_outcomes();
        assert!(matches!(outcomes, [.., (_, Outcome::Activated)]));
    }
}

/// When a modal dialog closes, the focus goes to its parent, also when the user had gone to
/// the dialog itself.
#[test]
fn a_closed_modal_dialog_gives_the_focus_to_its_parent() {
    let mut s = Dialog::new();
    s.hint.set_modal();
    s.sync();
    s.fixture.click(410.0, 110.0);
    s.sync();
    assert_eq!(s.focus(), Some(s.dialog_id));
    s.app.destroy_toplevel(s.dialog).expect("destroyed");
    s.sync();
    assert_eq!(s.focus(), Some(s.parent_id), "not the window before");
}

/// But not to a parent whose input an agent holds: the focus goes to the window before.
#[test]
fn a_closed_modal_dialog_gives_the_focus_to_no_parent_lent_to_an_agent() {
    let mut s = Dialog::new();
    s.hint.set_modal();
    s.sync();
    let parent = s.parent_id;
    s.lend(parent);
    // Away from the panel that tells of the agent.
    let dialog = s.dialog_id;
    s.apply(WmOp::Place(dialog, rect(700.0, 600.0, 64.0, 48.0)));
    s.click_other();
    s.fixture.click(710.0, 610.0);
    s.sync();
    assert_eq!(s.focus(), Some(s.dialog_id));
    s.app.destroy_toplevel(s.dialog).expect("destroyed");
    s.sync();
    assert_eq!(s.focus(), Some(s.other_id));
}

/// A panel that has the keyboard as long as the window focus stays gives it back when the user
/// picks the parent in it, though the dialog keeps the focus.
#[test]
fn a_panel_gives_the_keyboard_back_to_the_dialog_that_had_the_focus() {
    let mut s = Dialog::new();
    s.hint.set_modal();
    s.sync();
    s.click_parent();
    let mut shell = s.fixture.connect().expect("a client");
    let spec = LayerSpec::centered(Layer::Top, (200, 100), KeyboardInteractivity::OnDemand);
    let panel = shell.create_layer_surface(&spec).expect("a layer surface");
    s.fixture.roundtrip(&mut shell).expect("a roundtrip");
    shell.ack_layer_and_attach(panel).expect("attached");
    s.fixture.roundtrip(&mut shell).expect("a roundtrip");
    let of_panel = ClientSurface::Layer(panel);
    assert_eq!(shell.keyboard_focus(), Some(of_panel));

    let parent = s.parent_id;
    s.pick(parent);
    s.fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(s.focus(), Some(s.dialog_id));
    assert_eq!(shell.keyboard_focus(), None);
    assert_eq!(s.app.keyboard_focus(), Some(ClientSurface::from(s.dialog)));
}

/// A dialog object that outlives its toplevel, or its surface, is inert; so are requests of a
/// client that goes with one.
#[test]
fn a_dialog_object_outlives_its_toplevel() {
    let mut s = Dialog::new();
    s.hint.set_modal();
    s.app.destroy_toplevel(s.dialog).expect("destroyed");
    s.hint.unset_modal();
    s.hint.set_modal();
    s.sync();
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id));
    s.hint.destroy();
    s.sync();

    let hint = s.app.xdg_dialog(s.parent).expect("a dialog object");
    hint.set_modal();
    s.sync();
    s.click_parent();
    assert_eq!(s.focus(), Some(s.parent_id), "a modal window of no parent");
    s.fixture.disconnect(s.app).expect("gone");
}

/// A client that ends without destroying its dialog objects leaves nothing of its windows
/// behind, as GTK 4's do, which make one for each window.
#[test]
fn a_client_that_ends_with_a_dialog_object_leaves_no_surface() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census().count(SURFACES);
    for destroys_the_window in [false, true] {
        let mut app = fixture.connect().expect("a client");
        let window = fixture.map_toplevel(&mut app).expect("mapped");
        let hint = app.xdg_dialog(window).expect("a dialog object");
        hint.set_modal();
        fixture.roundtrip(&mut app).expect("a roundtrip");
        if destroys_the_window {
            app.destroy_toplevel(window).expect("destroyed");
            fixture.roundtrip(&mut app).expect("a roundtrip");
        }
        fixture.disconnect(app).expect("gone");
        assert_eq!(
            fixture.census().count(SURFACES),
            base,
            "destroys the window: {destroys_the_window}"
        );
    }
}

/// The protocol's error for a second dialog object of a toplevel; after the first is
/// destroyed, another may be made.
#[test]
fn a_second_dialog_object_of_a_toplevel_is_an_error() {
    let mut s = Dialog::new();
    s.hint.destroy();
    let again = s.app.xdg_dialog(s.dialog).expect("a dialog object");
    again.set_modal();
    s.sync();
    s.click_parent();
    assert_eq!(s.focus(), Some(s.dialog_id));

    let _second = s.app.xdg_dialog(s.dialog).expect("a request");
    assert!(s.fixture.roundtrip(&mut s.app).is_err());
}
