// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use proptest::prelude::*;

use super::{ArrivalTicket, ClientFacts, Home, ToplevelTag, WindowView, Windows, WmError};
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;
use crate::wm::groups::{GroupId, GroupSpec, OutputSlot};
use crate::wm::ops::{TiledEdges, WindowMode, WmOp};
use crate::wm::{Desk, WindowId};

fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
    Point::new(x, y)
}

fn size(w: f64, h: f64) -> Size<f64, GlobalLogical> {
    Size::new(w, h).expect("a valid size")
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(at(x, y), size(w, h)).expect("a valid rect")
}

fn place(id: WindowId, x: f64, y: f64) -> WmOp {
    WmOp::Place(id, rect(x, y, 10.0, 10.0))
}

/// A window placed at (`x`, `y`) and mapped at 100x50.
fn mapped(windows: &mut Windows<&'static str>, name: &'static str, x: f64, y: f64) -> WindowId {
    let id = windows.insert(name);
    windows.apply(place(id, x, y)).expect("placed");
    windows.map(id, size(100.0, 50.0)).expect("mapped");
    id
}

fn shown(windows: &Windows<&'static str>) -> Vec<&'static str> {
    windows.shown().map(|(_, name, _)| *name).collect()
}

#[test]
fn a_window_maps_in_front_where_it_was_placed() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    let b = windows.insert("b");
    assert_eq!(windows.map(b, size(1.0, 1.0)), Err(WmError::NotPlaced(b)));
    windows.apply(place(b, 30.0, 40.0)).expect("placed");
    assert!(!windows.is_mapped(b), "placing does not map");
    windows.map(b, size(200.0, 100.0)).expect("mapped");

    let shown_at: Vec<_> = windows.shown().map(|(id, _, p)| (id, p)).collect();
    assert_eq!(shown_at, [(b, at(30.0, 40.0)), (a, at(10.0, 20.0))]);
    let world = windows.world();
    assert_eq!(world.stack, [b, a]);
    assert_eq!(
        world
            .windows
            .iter()
            .map(|w| (w.id, w.rect))
            .collect::<Vec<_>>(),
        [
            (a, rect(10.0, 20.0, 100.0, 50.0)),
            (b, rect(30.0, 40.0, 200.0, 100.0))
        ],
        "by id, at the size the client took"
    );
    windows.verify_invariants().expect("the invariants hold");
}

#[test]
fn an_unmapped_window_keeps_its_place_and_maps_in_front_again() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    let b = mapped(&mut windows, "b", 30.0, 40.0);

    windows.unmap(a).expect("unmapped");
    assert_eq!(shown(&windows), ["b"]);
    assert_eq!(windows.shown_at(a), None, "not drawn");
    assert!(windows.world().windows.iter().all(|w| w.id != a));
    windows.map(a, size(100.0, 50.0)).expect("mapped");

    assert_eq!(windows.world().stack, [a, b]);
    assert_eq!(windows.position(a), Some(at(10.0, 20.0)));
    windows.verify_invariants().expect("the invariants hold");
}

#[test]
fn raise_and_lower_change_the_order_of_mapped_windows() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 0.0, 0.0);
    let b = mapped(&mut windows, "b", 0.0, 0.0);
    let c = mapped(&mut windows, "c", 0.0, 0.0);
    windows.apply(WmOp::Raise(a)).expect("raised");
    windows.apply(WmOp::Lower(c)).expect("lowered");
    assert_eq!(shown(&windows), ["a", "b", "c"]);

    windows.unmap(b).expect("unmapped");
    assert_eq!(windows.apply(WmOp::Raise(b)), Err(WmError::NotMapped(b)));
    assert_eq!(windows.apply(WmOp::Lower(b)), Err(WmError::NotMapped(b)));
}

#[test]
fn minimized_and_hidden_windows_are_not_drawn_but_stay_in_the_stack() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 0.0, 0.0);
    let b = mapped(&mut windows, "b", 0.0, 0.0);
    let c = mapped(&mut windows, "c", 0.0, 0.0);
    windows
        .apply(WmOp::SetMinimized(a, true))
        .expect("minimized");
    windows.apply(WmOp::SetHidden(b, true)).expect("hidden");

    assert_eq!(shown(&windows), ["c"]);
    assert_eq!(
        [a, b, c].map(|id| windows.shown_at(id)),
        [None, None, Some(at(0.0, 0.0))]
    );
    let world = windows.world();
    assert_eq!(world.stack, [c, b, a], "the cycle reaches them");
    let flags: Vec<(bool, bool)> = world
        .windows
        .iter()
        .map(|w| (w.minimized, w.hidden))
        .collect();
    assert_eq!(flags, [(true, false), (false, true), (false, false)]);

    windows
        .apply(WmOp::SetMinimized(a, false))
        .expect("restored");
    windows.apply(WmOp::SetHidden(b, false)).expect("shown");
    assert_eq!(shown(&windows), ["c", "b", "a"]);
}

#[test]
fn the_focus_is_on_a_mapped_shown_window_and_goes_back_when_it_leaves() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 0.0, 0.0);
    let b = mapped(&mut windows, "b", 0.0, 0.0);
    let c = mapped(&mut windows, "c", 0.0, 0.0);
    let unmapped = windows.insert("d");
    for id in [a, b, c] {
        windows.apply(WmOp::Focus(Some(id))).expect("focused");
    }
    assert_eq!(
        windows.apply(WmOp::Focus(Some(unmapped))),
        Err(WmError::NotMapped(unmapped))
    );

    windows
        .apply(WmOp::SetMinimized(c, true))
        .expect("minimized");
    assert_eq!(
        windows.focus(),
        Some(b),
        "back to the window focused before"
    );
    assert_eq!(
        windows.apply(WmOp::Focus(Some(c))),
        Err(WmError::NotShown(c))
    );
    windows.apply(WmOp::SetHidden(b, true)).expect("hidden");
    assert_eq!(windows.focus(), Some(a));
    windows.unmap(a).expect("unmapped");
    assert_eq!(windows.focus(), None, "no window focused before is shown");

    windows.apply(WmOp::SetHidden(b, false)).expect("shown");
    assert_eq!(windows.focus(), None, "showing a window does not focus it");
    windows.apply(WmOp::Focus(Some(b))).expect("focused");
    windows.apply(WmOp::Focus(None)).expect("unfocused");
    assert_eq!(windows.world().focus, None);
    windows.verify_invariants().expect("the invariants hold");
}

#[test]
fn a_removed_window_is_gone_from_every_part() {
    let mut windows = Windows::default();
    let parent = mapped(&mut windows, "parent", 0.0, 0.0);
    let dialog = mapped(&mut windows, "dialog", 0.0, 0.0);
    let facts = ClientFacts {
        app_id: "foot".into(),
        title: String::new(),
        parent: Some(parent),
        modal: false,
        above: false,
    };
    assert_eq!(windows.set_facts(dialog, facts.clone()), Ok(true));
    assert_eq!(windows.set_facts(dialog, facts), Ok(false), "unchanged");
    windows.apply(WmOp::Focus(Some(parent))).expect("focused");

    assert_eq!(windows.remove(parent), Some("parent"));

    assert_eq!(windows.remove(parent), None);
    assert_eq!(windows.focus(), None);
    let world = windows.world();
    assert_eq!(world.stack, [dialog]);
    assert_eq!(
        world.windows[0].facts.parent, None,
        "the dialog's parent is gone"
    );
    for op in [
        place(parent, 0.0, 0.0),
        WmOp::Focus(Some(parent)),
        WmOp::Raise(parent),
        WmOp::SetHidden(parent, true),
        WmOp::SetMode(parent, WindowMode::Fullscreen),
    ] {
        assert_eq!(windows.apply(op), Err(WmError::Unknown(parent)), "{op:?}");
    }
    assert_eq!(
        windows.map(parent, size(1.0, 1.0)),
        Err(WmError::Unknown(parent))
    );
    windows.verify_invariants().expect("the invariants hold");
}

/// What a client says of a dialog of `parent`.
fn dialog_of(parent: WindowId) -> ClientFacts {
    ClientFacts {
        parent: Some(parent),
        ..ClientFacts::default()
    }
}

/// S6b (dolphin's confirmation behind its window): a dialog maps in front with its parent
/// and stays right in front of it when the parent is raised; a window that becomes a dialog
/// joins its parent's family; a dialog of a dialog is a dialog of both.
#[test]
fn a_dialog_stays_right_in_front_of_its_parent() {
    let mut windows = Windows::default();
    let parent = mapped(&mut windows, "parent", 0.0, 0.0);
    let other = mapped(&mut windows, "other", 0.0, 0.0);
    let dialog = windows.insert("dialog");
    assert_eq!(windows.set_facts(dialog, dialog_of(parent)), Ok(true));
    windows.apply(place(dialog, 0.0, 0.0)).expect("placed");
    windows.map(dialog, size(10.0, 10.0)).expect("mapped");
    assert_eq!(windows.world().stack, [dialog, parent, other]);

    windows.apply(WmOp::Raise(other)).expect("raised");
    windows.apply(WmOp::Raise(parent)).expect("raised");
    assert_eq!(
        windows.world().stack,
        [dialog, parent, other],
        "the parent brings its dialog"
    );

    let inner = mapped(&mut windows, "inner", 0.0, 0.0);
    windows.set_facts(inner, dialog_of(dialog)).expect("known");
    windows.set_facts(other, dialog_of(parent)).expect("known");
    assert_eq!(windows.world().stack, [inner, dialog, other, parent]);
    assert!(windows.is_dialog_of(inner, parent) && windows.is_dialog_of(inner, dialog));
    assert!(windows.is_dialog_of(dialog, parent));
    assert!(!windows.is_dialog_of(parent, dialog) && !windows.is_dialog_of(parent, parent));
    windows.verify_invariants().expect("the invariants hold");
}

/// Maps a dialog of `parent`, modal or not, in front.
fn map_dialog(
    windows: &mut Windows<&'static str>,
    name: &'static str,
    parent: WindowId,
    modal: bool,
) -> WindowId {
    let dialog = windows.insert(name);
    let facts = ClientFacts {
        modal,
        ..dialog_of(parent)
    };
    windows.set_facts(dialog, facts).expect("known");
    windows.apply(place(dialog, 0.0, 0.0)).expect("placed");
    windows.map(dialog, size(10.0, 10.0)).expect("mapped");
    dialog
}

/// xdg-dialog: a window the user activates gives the focus to its modal dialog, which goes
/// in front of the window's other dialogs, and that one to its own; a dialog that is not
/// modal, or a modal one of another window, takes nothing.
#[test]
fn a_modal_dialog_takes_the_focus_of_its_activated_parent() {
    let mut windows = Windows::default();
    let parent = mapped(&mut windows, "parent", 0.0, 0.0);
    let other = mapped(&mut windows, "other", 0.0, 0.0);
    let modal = map_dialog(&mut windows, "modal", parent, true);
    let plain = map_dialog(&mut windows, "plain", parent, false);
    let of_plain = map_dialog(&mut windows, "modal of the plain one", plain, true);
    windows.apply(WmOp::Focus(Some(other))).expect("focused");
    assert_eq!(windows.modal_front(other), other);
    assert_eq!(windows.modal_front(plain), of_plain);

    windows.apply(WmOp::FocusFront(parent)).expect("focused");
    assert_eq!(windows.focus(), Some(modal));
    assert_eq!(
        windows.world().stack,
        [modal, of_plain, plain, parent, other],
        "in front of its siblings"
    );

    let inner = map_dialog(&mut windows, "inner", modal, true);
    let fronts = [(parent, inner), (modal, inner), (plain, of_plain)];
    assert_eq!(windows.modal_fronts(), BTreeMap::from(fronts));
    for (id, _) in windows.iter() {
        let front = windows.modal_fronts().get(&id).copied().unwrap_or(id);
        assert_eq!(windows.modal_front(id), front, "one by one or at once");
    }
    windows.apply(WmOp::FocusFront(parent)).expect("focused");
    assert_eq!(windows.focus(), Some(inner), "the innermost modal dialog");
    windows.unmap(inner).expect("unmapped");
    assert_eq!(
        windows.focus(),
        Some(modal),
        "not the window focused before"
    );
    windows.unmap(modal).expect("unmapped");
    assert_eq!(windows.focus(), Some(parent));
    windows.map(modal, size(10.0, 10.0)).expect("mapped");
    windows.apply(WmOp::Focus(Some(parent))).expect("focused");
    assert_eq!(windows.focus(), Some(parent), "a plain focus is as it was");
    windows.verify_invariants().expect("the invariants hold");
}

/// A modal dialog the user cannot see leaves its parent the focus, whatever hides it.
#[test]
fn a_modal_dialog_that_is_not_shown_takes_no_focus() {
    let mut windows = Windows::default();
    grouped_desk(&mut windows);
    let parent = mapped(&mut windows, "parent", 0.0, 0.0);
    let modal = map_dialog(&mut windows, "modal", parent, true);

    let (away, back) = (Some(GroupId(2)), Some(GroupId(1)));
    for (hide, show) in [
        (
            WmOp::SetMinimized(modal, true),
            WmOp::SetMinimized(modal, false),
        ),
        (WmOp::SetHidden(modal, true), WmOp::SetHidden(modal, false)),
        (WmOp::SetGroup(modal, away), WmOp::SetGroup(modal, back)),
    ] {
        windows.apply(hide).expect("hidden");
        windows.apply(WmOp::FocusFront(parent)).expect("focused");
        assert_eq!(windows.focus(), Some(parent), "{hide:?}");
        windows.apply(show).expect("shown");
        windows.apply(WmOp::FocusFront(parent)).expect("focused");
        assert_eq!(windows.focus(), Some(modal), "{show:?}");
    }
    windows
        .apply(WmOp::SetMinimized(parent, true))
        .expect("minimized");
    assert_eq!(
        windows.apply(WmOp::FocusFront(parent)),
        Err(WmError::NotShown(parent)),
        "a parent that is not shown"
    );
    windows
        .apply(WmOp::SetMinimized(parent, false))
        .expect("restored");
    windows.unmap(modal).expect("unmapped");
    windows.apply(WmOp::FocusFront(parent)).expect("focused");
    assert_eq!(windows.focus(), Some(parent), "an unmapped dialog");
    windows.verify_invariants().expect("the invariants hold");
}

/// Two windows that call each other their parent (which no client can do) end the search.
#[test]
fn a_loop_of_modal_dialogs_ends() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 0.0, 0.0);
    let b = map_dialog(&mut windows, "b", a, true);
    let of_b = ClientFacts {
        modal: true,
        ..dialog_of(b)
    };
    windows.set_facts(a, of_b).expect("known");
    assert!([a, b].contains(&windows.modal_front(a)));
    assert_eq!(windows.modal_fronts().len(), 2);
}

/// xdg-toplevel-tag: a client's tag is the window's until it unmaps, one set before it maps
/// again counts, and the policy's tag is another.
#[test]
fn a_clients_tag_goes_when_the_window_unmaps() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 0.0, 0.0);
    windows.set_tag(a, "the policy's".into()).expect("known");
    let said = ToplevelTag {
        tag: "settings".into(),
        description: "The settings".into(),
    };
    assert_eq!(windows.set_toplevel_tag(a, said.clone()), Ok(true));
    let generation = windows.generation();
    assert_eq!(windows.set_toplevel_tag(a, said.clone()), Ok(false));
    assert_eq!(windows.generation(), generation, "nothing changed");
    assert_eq!(windows.world().windows[0].toplevel_tag, said);

    windows.unmap(a).expect("unmapped");
    assert_eq!(windows.toplevel_tag(a), Some(&ToplevelTag::default()));
    windows.set_toplevel_tag(a, said.clone()).expect("known");
    windows.unmap(a).expect("it is unmapped already");
    windows.map(a, size(10.0, 10.0)).expect("mapped");
    let view = &windows.world().windows[0];
    assert_eq!(view.toplevel_tag, said);
    assert_eq!(view.tag, "the policy's");

    windows.remove(a);
    assert_eq!(windows.toplevel_tag(a), None);
    assert_eq!(windows.set_toplevel_tag(a, said), Err(WmError::Unknown(a)));
}

/// m3-plan P4's remainder (J-421): a window its client says to keep above (a portal's
/// dialog) maps in front and stays there, with its parent, whatever the policy raises.
#[test]
fn a_window_kept_above_stays_in_front() {
    let mut windows = Windows::default();
    let app = mapped(&mut windows, "app", 0.0, 0.0);
    let portal = windows.insert("portal");
    let above = ClientFacts {
        parent: Some(app),
        above: true,
        ..ClientFacts::default()
    };
    windows.set_facts(portal, above).expect("known");
    windows.apply(place(portal, 0.0, 0.0)).expect("placed");
    windows.map(portal, size(10.0, 10.0)).expect("mapped");
    let other = mapped(&mut windows, "other", 0.0, 0.0);
    assert_eq!(windows.world().stack, [portal, app, other]);
    windows.apply(WmOp::Raise(other)).expect("raised");
    assert_eq!(windows.world().stack, [portal, app, other]);
    windows.verify_invariants().expect("the invariants hold");

    windows.unmap(portal).expect("unmapped");
    windows.apply(WmOp::Raise(other)).expect("raised");
    assert_eq!(windows.world().stack, [other, app]);
}

/// B6-02, xdg-shell's set_parent: the dialogs of a window that goes become dialogs of its
/// parent, all at once; those of a window that unmaps are handed up as the app says (the
/// parent it had while mapped, which its client's unmap forgot); those of a window that goes
/// unmapped become dialogs of none.
#[test]
fn the_dialogs_of_a_window_that_unmaps_or_goes_are_handed_to_its_parent() {
    let mut windows = Windows::default();
    let g = mapped(&mut windows, "g", 0.0, 0.0);
    let p = mapped(&mut windows, "p", 0.0, 0.0);
    let c = mapped(&mut windows, "c", 0.0, 0.0);
    let d = mapped(&mut windows, "d", 0.0, 0.0);
    windows.set_facts(p, dialog_of(g)).expect("known");
    windows.set_facts(c, dialog_of(p)).expect("known");
    windows.set_facts(d, dialog_of(p)).expect("known");

    assert_eq!(windows.remove(p), Some("p"));
    assert_eq!([c, d].map(|w| windows.parent(w)), [Some(g); 2]);
    assert!(windows.is_dialog_of(c, g) && windows.is_dialog_of(d, g));
    assert_eq!(
        windows.world().stack.last(),
        Some(&g),
        "a family with g at its back"
    );

    let e = mapped(&mut windows, "e", 0.0, 0.0);
    windows.set_facts(e, dialog_of(d)).expect("known");
    windows.unmap(d).expect("unmapped");
    assert_eq!(windows.hand_dialogs_up(d, Some(g)), [e]);
    assert_eq!(windows.parent(e), Some(g));
    assert_eq!(windows.hand_dialogs_up(d, Some(g)), [], "none is left");

    let unmapped = windows.insert("unmapped");
    windows.set_facts(c, dialog_of(unmapped)).expect("known");
    windows.remove(unmapped);
    assert_eq!(windows.parent(c), None);
    windows.verify_invariants().expect("the invariants hold");
}

/// m7 dog2: the outputs as the homes' tests have them: DP-1 at 0 and DP-4 at 2000, each
/// 1000 x 800, and DP-2 between them (at 1000) when `with_dp2` (the home's monitor, back).
fn home_outputs(with_dp2: bool) -> Vec<OutputSlot> {
    let slot = |n: u32, x: f64| OutputSlot {
        id: OutputId(n),
        desk: Desk::Monitors,
        head: monitor(&format!("DP-{n}")),
        rect: rect(x, 0.0, 1000.0, 800.0),
    };
    let mut outputs = vec![slot(1, 0.0), slot(4, 2000.0)];
    if with_dp2 {
        outputs.insert(1, slot(2, 1000.0));
    }
    outputs
}

fn monitor(connector: &str) -> HeadIdentity {
    HeadIdentity {
        make: "Maker".into(),
        model: "27M2V".into(),
        serial: String::new(),
        connector: connector.into(),
    }
}

/// A home on DP-2 (at 1000) of a window at `at`, at its own size.
fn dp2_home(at: Rect<f64, GlobalLogical>) -> Home {
    Home::left(
        monitor("DP-2"),
        rect(1000.0, 0.0, 1000.0, 800.0),
        at,
        WindowMode::Normal,
        None,
    )
}

/// DP-2 went: window `a` (100 x 50) was moved off it onto DP-1, at (100, 100), with its home.
fn moved_off_dp2(windows: &mut Windows<&'static str>) -> WindowId {
    windows.set_outputs(home_outputs(false));
    let a = mapped(windows, "a", 1100.0, 100.0);
    windows
        .rehome(
            a,
            at(100.0, 100.0),
            Some(rect(0.0, 0.0, 1000.0, 800.0)),
            Some(dp2_home(rect(1100.0, 100.0, 100.0, 50.0))),
        )
        .expect("rehomed");
    a
}

/// The home's lifetime (U1): a second move off a monitor keeps the first home; places on the
/// output it went to keep it; a place onto its monitor, back, drops it.
#[test]
fn a_window_keeps_its_first_home_until_it_is_placed_onto_its_monitor() {
    let mut windows = Windows::default();
    let a = moved_off_dp2(&mut windows);
    let first = dp2_home(rect(1100.0, 100.0, 100.0, 50.0));
    let second = Home::left(
        monitor("DP-1"),
        rect(0.0, 0.0, 1000.0, 800.0),
        rect(100.0, 100.0, 100.0, 50.0),
        WindowMode::Normal,
        None,
    );
    windows
        .rehome(a, at(2100.0, 100.0), None, Some(second))
        .expect("rehomed");

    let view: WindowView = windows.world().windows[0].clone();
    assert_eq!(view.rect, rect(2100.0, 100.0, 100.0, 50.0));
    assert_eq!(view.home, Some(first.clone()), "the first home");

    windows.apply(place(a, 2300.0, 300.0)).expect("placed");
    assert_eq!(windows.home(a), Some(&first), "on the output it is on");

    windows.set_outputs(home_outputs(true));
    windows.apply(place(a, 1100.0, 100.0)).expect("placed");
    assert_eq!(windows.home(a), None, "onto its monitor");
}

/// U1: while the monitor is away, moves, snaps, maximizes and their ends, fullscreen, groups,
/// a drag on the output it went to and kokeWM's own moves keep the home.
#[test]
fn the_home_survives_places_snaps_modes_and_groups_while_the_monitor_is_away() {
    let mut windows = Windows::default();
    let a = moved_off_dp2(&mut windows);
    let home = windows.home(a).cloned();
    assert!(home.is_some());
    let neighbor = rect(0.0, 0.0, 1000.0, 800.0);
    let ops = [
        place(a, 300.0, 200.0),
        WmOp::SetMode(a, WindowMode::Maximized),
        WmOp::Place(a, neighbor),
        WmOp::SetMode(a, WindowMode::Normal),
        place(a, 150.0, 150.0),
        WmOp::SetMode(a, WindowMode::Fullscreen),
        WmOp::Place(a, neighbor),
        WmOp::SetMode(a, WindowMode::Normal),
        WmOp::Place(a, rect(0.0, 0.0, 500.0, 800.0)),
        WmOp::SetGroup(a, Some(GroupId(7))),
        WmOp::ShowGroup(OutputId(1), Some(GroupId(7))),
        WmOp::Raise(a),
    ];
    for op in ops {
        windows.apply(op).expect("applied");
        assert_eq!(windows.home(a).cloned(), home, "after {op:?}");
    }
    windows.set_snapped(a, Some(crate::wm::ops::TiledEdges::NONE));
    windows
        .relocate(a, at(40.0, 40.0), None)
        .expect("relocated");
    windows.set_dragged(Some(a));
    windows.apply(place(a, 600.0, 300.0)).expect("dragged");
    windows.set_dragged(None);
    assert_eq!(windows.home(a).cloned(), home, "a drag on the neighbor");
    windows.verify_invariants().expect("the invariants hold");
}

/// U1 and the restore: a place onto its monitor, back, drops the home; a window not at its
/// own size goes back from its mode to where it was at its own size on that monitor.
#[test]
fn a_place_onto_the_returned_monitor_drops_the_home_and_gives_back_the_restore() {
    let mut windows = Windows::default();
    windows.set_outputs(home_outputs(false));
    let a = mapped(&mut windows, "a", 1000.0, 0.0);
    windows
        .apply(WmOp::SetMode(a, WindowMode::Maximized))
        .expect("maximized");
    windows.remember_restore(a, rect(1300.0, 200.0, 300.0, 200.0));
    let home = Home::left(
        monitor("DP-2"),
        rect(1000.0, 0.0, 1000.0, 800.0),
        rect(1000.0, 0.0, 1000.0, 800.0),
        WindowMode::Maximized,
        Some(rect(1300.0, 200.0, 300.0, 200.0)),
    );
    windows
        .rehome(
            a,
            at(0.0, 0.0),
            Some(rect(0.0, 0.0, 1000.0, 800.0)),
            Some(home),
        )
        .expect("rehomed");
    assert_eq!(windows.restore(a), Some(rect(300.0, 200.0, 300.0, 200.0)));
    let b = mapped(&mut windows, "b", 1100.0, 100.0);
    windows
        .rehome(
            b,
            at(100.0, 100.0),
            None,
            Some(dp2_home(rect(1100.0, 100.0, 100.0, 50.0))),
        )
        .expect("rehomed");

    windows.set_outputs(home_outputs(true));
    windows
        .apply(WmOp::Place(a, rect(1000.0, 0.0, 1000.0, 800.0)))
        .expect("placed");
    windows.apply(place(b, 1100.0, 100.0)).expect("placed");

    assert_eq!(windows.home(a), None);
    assert_eq!(
        windows.restore(a),
        Some(rect(1300.0, 200.0, 300.0, 200.0)),
        "its own size on DP-2"
    );
    assert_eq!(windows.home(b), None);
    assert_eq!(windows.restore(b), None, "at its own size: none");
}

/// U1: with its monitor back, a place on the output the window is on keeps its home (the
/// policy has not brought it back yet).
#[test]
fn a_place_elsewhere_while_the_monitor_is_back_keeps_the_home() {
    let mut windows = Windows::default();
    let a = moved_off_dp2(&mut windows);
    let home = windows.home(a).cloned();
    windows.set_outputs(home_outputs(true));
    windows.apply(place(a, 500.0, 500.0)).expect("placed");
    windows
        .apply(WmOp::Place(a, rect(0.0, 0.0, 1000.0, 800.0)))
        .expect("placed");
    assert_eq!(windows.home(a).cloned(), home);
}

/// The user's Q2 (source U), the orchestrator's rule (source A): a place onto another output
/// than the one the window is on drops its home, while its monitor is away or back.
#[test]
fn a_place_onto_another_output_while_the_monitor_is_away_drops_the_home() {
    let mut windows = Windows::default();
    let a = moved_off_dp2(&mut windows);
    windows.apply(place(a, 2100.0, 100.0)).expect("placed");
    assert_eq!(windows.home(a), None, "onto DP-4");

    let b = mapped(&mut windows, "b", 1200.0, 100.0);
    windows
        .rehome(
            b,
            at(200.0, 100.0),
            None,
            Some(dp2_home(rect(1200.0, 100.0, 100.0, 50.0))),
        )
        .expect("rehomed");
    windows.set_outputs(home_outputs(true));
    windows.apply(place(b, 2200.0, 100.0)).expect("placed");
    assert_eq!(windows.home(b), None, "onto DP-4, DP-2 back");
}

/// Q2 at the drop: a drag is judged where it ends against where it started; a drag over
/// DP-4 that ends on DP-1 keeps the home, one that ends on DP-4 drops it there.
#[test]
fn a_drag_within_the_neighbor_keeps_the_home() {
    let mut windows = Windows::default();
    let a = moved_off_dp2(&mut windows);
    let home = windows.home(a).cloned();

    windows.set_dragged(Some(a));
    windows.apply(place(a, 2100.0, 100.0)).expect("over DP-4");
    assert_eq!(windows.home(a).cloned(), home, "not while it is dragged");
    windows.apply(place(a, 400.0, 100.0)).expect("back on DP-1");
    windows.set_dragged(None);
    assert_eq!(windows.home(a).cloned(), home, "dropped on DP-1");

    windows.set_dragged(Some(a));
    windows.apply(place(a, 2100.0, 100.0)).expect("over DP-4");
    assert_eq!(windows.home(a).cloned(), home, "not while it is dragged");
    windows.set_dragged(None);
    assert_eq!(windows.home(a), None, "dropped on DP-4");
}

/// m7 dog2 verify (J-8118): a place onto outputs that hold the window equally (DP-2 back
/// where DP-1 still is, before the layout moves DP-1 away) lands it on neither for its home:
/// kokeWM's refit there keeps the home, and so does the policy's place home until the
/// outputs are laid out.
#[test]
fn a_place_onto_outputs_that_hold_the_window_equally_keeps_the_home() {
    let mut windows = Windows::default();
    let a = moved_off_dp2(&mut windows);
    let home = windows.home(a).cloned();
    let mut overlapping = home_outputs(false);
    overlapping.push(OutputSlot {
        id: OutputId(2),
        desk: Desk::Monitors,
        head: monitor("DP-2"),
        rect: rect(0.0, 0.0, 1000.0, 800.0),
    });
    windows.set_outputs(overlapping);
    windows
        .apply(WmOp::Place(a, rect(0.0, 0.0, 1000.0, 800.0)))
        .expect("refit");
    windows.apply(place(a, 100.0, 100.0)).expect("placed home");
    assert_eq!(windows.home(a).cloned(), home, "on neither");

    windows.set_outputs(home_outputs(true));
    windows.apply(place(a, 1100.0, 100.0)).expect("placed home");
    assert_eq!(windows.home(a), None, "laid out: home");
}

/// m7 dog2 verify (Q2, J-8119): a drop the drop's batch puts on an output (a snap, a
/// maximize at the output's top edge) settles the home on that output, wherever the window's
/// body was at the drop, and the batch's place of it there keeps that.
#[test]
fn a_drop_settles_the_home_on_the_output_the_drop_puts_it_on() {
    let mut windows = Windows::default();
    let a = moved_off_dp2(&mut windows);
    let home = windows.home(a).cloned();
    windows.set_dragged(Some(a));
    windows
        .apply(place(a, 1990.0, 100.0))
        .expect("its body over DP-4");
    windows.drop_onto(OutputId(1));
    windows.set_dragged(None);
    assert_eq!(windows.home(a).cloned(), home, "landed on DP-1");
    windows
        .apply(WmOp::Place(a, rect(0.0, 0.0, 1000.0, 800.0)))
        .expect("the drop's batch");
    assert_eq!(windows.home(a).cloned(), home, "maximized on DP-1");

    windows.set_dragged(Some(a));
    windows.apply(place(a, 300.0, 100.0)).expect("on DP-1");
    windows.drop_onto(OutputId(4));
    windows.set_dragged(None);
    assert_eq!(windows.home(a), None, "landed on DP-4");
}

/// m7 dog2 verify (J-8120): the output a drag began on went during the drag (kokeWM moved
/// the window off it): the drop judges no move between outputs.
#[test]
fn a_drop_from_an_output_that_went_keeps_the_home() {
    let mut windows = Windows::default();
    windows.set_outputs(home_outputs(true));
    let a = mapped(&mut windows, "a", 1100.0, 100.0);
    windows.set_dragged(Some(a));
    windows.set_outputs(home_outputs(false));
    windows
        .rehome(
            a,
            at(100.0, 100.0),
            Some(rect(0.0, 0.0, 1000.0, 800.0)),
            Some(dp2_home(rect(1100.0, 100.0, 100.0, 50.0))),
        )
        .expect("rehomed");
    windows.apply(place(a, 300.0, 200.0)).expect("dragged");
    windows.set_dragged(None);
    assert!(windows.home(a).is_some());
}

/// A window moved off a monitor that went takes what it goes back to from its mode along,
/// kept inside the output it goes to.
#[test]
fn a_rehome_moves_the_restore_inside_the_output_it_goes_to() {
    let mut windows = Windows::default();
    windows.set_outputs(home_outputs(false));
    let a = mapped(&mut windows, "a", 1100.0, 100.0);
    windows.remember_restore(a, rect(1900.0, 700.0, 300.0, 200.0));
    windows
        .rehome(
            a,
            at(100.0, 100.0),
            Some(rect(0.0, 0.0, 1000.0, 800.0)),
            Some(dp2_home(rect(1100.0, 100.0, 100.0, 50.0))),
        )
        .expect("rehomed");
    assert_eq!(windows.restore(a), Some(rect(700.0, 600.0, 300.0, 200.0)));

    let b = mapped(&mut windows, "b", 1100.0, 100.0);
    windows.remember_restore(b, rect(1900.0, 700.0, 300.0, 200.0));
    windows
        .rehome(
            b,
            at(100.0, 100.0),
            None,
            Some(dp2_home(rect(1100.0, 100.0, 100.0, 50.0))),
        )
        .expect("rehomed");
    assert_eq!(
        windows.restore(b),
        Some(rect(900.0, 700.0, 300.0, 200.0)),
        "moved as far"
    );
}

/// The policy's tag stays with a window, unmapped and mapped again, and goes with it.
#[test]
fn a_window_keeps_its_tag_until_it_is_removed() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    let tag = |windows: &Windows<&'static str>| {
        windows
            .world()
            .windows
            .iter()
            .find(|w| w.id == a)
            .map(|w| w.tag.clone())
    };
    assert_eq!(tag(&windows), Some(String::new()), "none at first");

    assert_eq!(windows.set_tag(a, "ws=1,0".into()), Ok(true));
    assert_eq!(windows.set_tag(a, "ws=1,0".into()), Ok(false), "the same");
    windows.unmap(a).expect("unmapped");
    windows.map(a, size(100.0, 50.0)).expect("mapped");
    assert_eq!(tag(&windows), Some("ws=1,0".into()));

    windows.remove(a);
    assert_eq!(
        windows.set_tag(a, "ws=2,0".into()),
        Err(WmError::Unknown(a))
    );
}

#[test]
fn the_mode_and_size_are_recorded() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 0.0, 0.0);
    windows
        .apply(WmOp::SetMode(a, WindowMode::Fullscreen))
        .expect("set");
    assert_eq!(windows.mode(a), Some(WindowMode::Fullscreen));
    assert_eq!(windows.resize(a, size(100.0, 50.0)), Ok(false));
    assert_eq!(windows.resize(a, size(640.0, 480.0)), Ok(true));
    assert_eq!(
        windows.world().windows[0].rect,
        rect(0.0, 0.0, 640.0, 480.0)
    );
}

#[test]
fn a_window_remembers_its_first_place_to_go_back_to() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    assert_eq!(windows.rect(a), Some(rect(10.0, 20.0, 100.0, 50.0)));

    windows.keep_restore(a);
    windows.apply(place(a, 0.0, 0.0)).expect("placed");
    windows.resize(a, size(640.0, 480.0)).expect("resized");
    windows.keep_restore(a);

    assert_eq!(
        windows.take_restore(a),
        Some(rect(10.0, 20.0, 100.0, 50.0)),
        "where it was the first time"
    );
    assert_eq!(windows.take_restore(a), None, "taken once");

    let unplaced = windows.insert("b");
    windows.keep_restore(unplaced);
    assert_eq!(windows.take_restore(unplaced), None, "no place to remember");
}

/// CXM2-2: a window going back to its place (its restore taken) that leaves its own size
/// again before that place applied remembers that place, not where it is now; once the
/// place applied, where it is.
#[test]
fn a_window_leaving_its_size_again_before_it_went_back_remembers_where_it_goes() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    windows.keep_restore(a);
    windows.apply(place(a, 0.0, 0.0)).expect("placed");
    windows.resize(a, size(640.0, 480.0)).expect("resized");
    assert_eq!(windows.take_restore(a), Some(rect(10.0, 20.0, 100.0, 50.0)));

    windows.keep_restore(a);
    assert_eq!(
        windows.take_restore(a),
        Some(rect(10.0, 20.0, 100.0, 50.0)),
        "the place it was going back to"
    );
    windows
        .apply(WmOp::Place(a, rect(10.0, 20.0, 100.0, 50.0)))
        .expect("gone back");
    windows.resize(a, size(100.0, 50.0)).expect("resized");
    windows.apply(place(a, 30.0, 40.0)).expect("moved");
    windows.keep_restore(a);
    assert_eq!(windows.take_restore(a), Some(rect(30.0, 40.0, 100.0, 50.0)));
}

/// CXM3-1: a relocate moves what the window goes back to from its mode where it is told;
/// without a place for it, the restore stays.
#[test]
fn a_relocate_moves_the_restore_where_it_is_told() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 1000.0, 0.0);
    windows.remember_restore(a, rect(1100.0, 100.0, 64.0, 48.0));
    windows.relocate(a, at(0.0, 0.0), None).expect("relocated");
    assert_eq!(windows.restore(a), Some(rect(1100.0, 100.0, 64.0, 48.0)));
    windows
        .relocate(a, at(0.0, 0.0), Some(at(100.0, 100.0)))
        .expect("relocated");
    assert_eq!(windows.restore(a), Some(rect(100.0, 100.0, 64.0, 48.0)));
    assert_eq!(windows.home(a), None);
}

/// A move that maximizes a window remembers where the move began, not where it ended.
#[test]
fn a_window_remembers_a_place_it_is_given_to_go_back_to() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 10.0, 20.0);

    windows.remember_restore(a, rect(300.0, 200.0, 100.0, 50.0));
    windows.keep_restore(a);
    windows.remember_restore(a, rect(0.0, 0.0, 1.0, 1.0));

    assert_eq!(
        windows.take_restore(a),
        Some(rect(300.0, 200.0, 100.0, 50.0)),
        "the first place it was given"
    );
}

/// One step of a sequence: what happens to the `n`-th window ever added (a gone one,
/// too).
#[derive(Clone, Debug)]
enum Step {
    Insert,
    Remove(usize),
    Place(usize, f64, f64),
    Map(usize),
    Unmap(usize),
    Focus(Option<usize>),
    Raise(usize),
    Lower(usize),
    Hide(usize, bool),
    Minimize(usize, bool),
    Mode(usize, WindowMode),
    Parent(usize, usize),
    HandDialogsUp(usize, Option<usize>),
}

fn step() -> impl Strategy<Value = Step> {
    let n = 0..8usize;
    let mode = prop_oneof![
        Just(WindowMode::Normal),
        Just(WindowMode::Maximized),
        Just(WindowMode::Fullscreen)
    ];
    prop_oneof![
        3 => Just(Step::Insert),
        1 => n.clone().prop_map(Step::Remove),
        3 => (n.clone(), -100.0f64..3000.0, -100.0f64..2000.0).prop_map(|(i, x, y)| Step::Place(i, x, y)),
        3 => n.clone().prop_map(Step::Map),
        1 => n.clone().prop_map(Step::Unmap),
        2 => proptest::option::of(n.clone()).prop_map(Step::Focus),
        1 => n.clone().prop_map(Step::Raise),
        1 => n.clone().prop_map(Step::Lower),
        1 => (n.clone(), any::<bool>()).prop_map(|(i, h)| Step::Hide(i, h)),
        1 => (n.clone(), any::<bool>()).prop_map(|(i, m)| Step::Minimize(i, m)),
        1 => (n.clone(), mode).prop_map(|(i, m)| Step::Mode(i, m)),
        1 => (n.clone(), n.clone()).prop_map(|(i, p)| Step::Parent(i, p)),
        1 => (n.clone(), proptest::option::of(n)).prop_map(|(i, to)| Step::HandDialogsUp(i, to)),
    ]
}

/// Runs `step` on `windows`, whose windows ever added are `ids`; errors are expected (a
/// step may name a gone window).
fn run(windows: &mut Windows<usize>, ids: &mut Vec<WindowId>, step: &Step) {
    let id = |i: usize| ids.get(i).copied();
    let _ = match *step {
        Step::Insert => {
            ids.push(windows.insert(ids.len()));
            Ok(())
        }
        Step::Remove(i) => {
            if let Some(w) = id(i) {
                windows.remove(w);
            }
            Ok(())
        }
        Step::Place(i, x, y) => id(i).map_or(Ok(()), |w| {
            windows.apply(WmOp::Place(w, rect(x, y, 50.0, 50.0)))
        }),
        Step::Map(i) => id(i).map_or(Ok(()), |w| windows.map(w, size(64.0, 48.0))),
        Step::Unmap(i) => id(i).map_or(Ok(()), |w| windows.unmap(w)),
        Step::Focus(i) => match i {
            None => windows.apply(WmOp::Focus(None)),
            Some(i) => id(i).map_or(Ok(()), |w| windows.apply(WmOp::Focus(Some(w)))),
        },
        Step::Raise(i) => id(i).map_or(Ok(()), |w| windows.apply(WmOp::Raise(w))),
        Step::Lower(i) => id(i).map_or(Ok(()), |w| windows.apply(WmOp::Lower(w))),
        Step::Hide(i, h) => id(i).map_or(Ok(()), |w| windows.apply(WmOp::SetHidden(w, h))),
        Step::Minimize(i, m) => id(i).map_or(Ok(()), |w| windows.apply(WmOp::SetMinimized(w, m))),
        Step::Mode(i, m) => id(i).map_or(Ok(()), |w| windows.apply(WmOp::SetMode(w, m))),
        Step::Parent(i, p) => match (id(i), id(p)) {
            (Some(w), Some(parent)) => windows
                .set_facts(
                    w,
                    ClientFacts {
                        parent: Some(parent),
                        ..ClientFacts::default()
                    },
                )
                .map(|_| ()),
            _ => Ok(()),
        },
        Step::HandDialogsUp(i, to) => {
            if let Some(w) = id(i) {
                windows.hand_dialogs_up(w, to.and_then(id));
            }
            Ok(())
        }
    };
}

proptest! {
    /// Whatever happens, the rules hold after every step: the focus is a mapped, shown
    /// window or none, the stack is a permutation of the mapped windows, every mapped
    /// window is drawn or reached by the cycle, and nothing names a gone window (which no
    /// operation reaches either).
    #[test]
    fn the_rules_hold_after_any_sequence(steps in proptest::collection::vec(step(), 0..120)) {
        let mut windows = Windows::default();
        let mut ids = Vec::new();
        let mut gone = Vec::new();
        for step in &steps {
            run(&mut windows, &mut ids, step);
            if let Step::Remove(i) = *step && let Some(&w) = ids.get(i) {
                gone.push(w);
            }
            prop_assert!(windows.verify_invariants().is_ok(), "{:?} after {step:?}", windows.verify_invariants());

            let world = windows.world();
            let mut stacked = world.stack.clone();
            stacked.sort();
            let mapped: Vec<WindowId> = world.windows.iter().map(|w| w.id).collect();
            prop_assert_eq!(&stacked, &mapped, "the stack is a permutation of the mapped windows");
            if let Some(focus) = world.focus {
                let view = world.windows.iter().find(|w| w.id == focus);
                prop_assert!(view.is_some_and(|w| !w.minimized && !w.hidden), "{focus:?}");
            }
            let drawn: Vec<WindowId> = windows.shown().map(|(id, _, _)| id).collect();
            for view in &world.windows {
                prop_assert!(
                    drawn.contains(&view.id) || view.minimized || view.hidden,
                    "{:?} is drawn or the cycle shows it", view.id
                );
            }
            for &w in &gone {
                prop_assert_eq!(windows.apply(WmOp::Raise(w)), Err(WmError::Unknown(w)));
                prop_assert!(windows.get(w).is_none());
            }
        }
    }
}

/// One output of 1000 x 800 at the origin, DP-1, and another right of it, DP-2; groups 1 and
/// 2 for any output; DP-1 shows group 1.
fn grouped_desk(windows: &mut Windows<&'static str>) -> (OutputId, OutputId) {
    let slot = |n: u32, x: f64| OutputSlot {
        id: OutputId(n),
        desk: Desk::Monitors,
        head: HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: format!("DP-{n}"),
        },
        rect: rect(x, 0.0, 1000.0, 800.0),
    };
    windows.set_outputs(vec![slot(1, 0.0), slot(2, 1000.0)]);
    let spec = |n: u32| GroupSpec {
        id: GroupId(n),
        name: String::new(),
        head: None,
        cell: Some((n - 1, 0)),
    };
    windows.declare_groups(vec![spec(1), spec(2)]);
    windows
        .apply(WmOp::ShowGroup(OutputId(1), Some(GroupId(1))))
        .expect("shown");
    (OutputId(1), OutputId(2))
}

/// ADR-022 decision 10, m4-stage2-freeze 7.1: a window shows when its output shows its group
/// (or it has none); the switch of an output's group hides the other group's windows, which
/// lose the focus at the end of the batch; the world tells each window's group and output.
#[test]
fn an_outputs_group_decides_which_of_its_windows_show() {
    let mut windows = Windows::default();
    let (one, _) = grouped_desk(&mut windows);
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    let b = mapped(&mut windows, "b", 300.0, 20.0);
    let _c = mapped(&mut windows, "c", 600.0, 20.0);
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(1))))
        .expect("a group");
    windows
        .apply(WmOp::SetGroup(b, Some(GroupId(2))))
        .expect("a group");
    windows.apply(WmOp::Focus(Some(a))).expect("focused");
    assert_eq!(
        shown(&windows),
        ["c", "a"],
        "b's group is not shown, c has none"
    );
    assert_eq!(
        windows.apply(WmOp::Focus(Some(b))),
        Err(WmError::NotShown(b))
    );

    windows
        .apply(WmOp::ShowGroup(one, Some(GroupId(2))))
        .expect("switched");
    assert_eq!(windows.focus(), Some(a), "until the batch ends");
    windows.settle_focus();
    assert_eq!(shown(&windows), ["c", "b"]);
    assert_eq!(windows.focus(), None, "a, the only one focused, is hidden");
    windows.verify_invariants().expect("the invariants hold");

    let world = windows.world();
    let groups: Vec<_> = world.windows.iter().map(|w| (w.group, w.output)).collect();
    assert_eq!(
        groups,
        [
            (Some(GroupId(1)), Some(one)),
            (Some(GroupId(2)), Some(one)),
            (None, Some(one))
        ]
    );
    assert_eq!(world.shown_groups, [(one, GroupId(2))]);
    assert_eq!(world.groups.len(), 2);
}

/// `grouped_desk` with a group 3 too and DP-2 showing group 2, and windows `a` (at the right
/// edge of DP-1) and `b` of group 1, both shown, `a` focused after `b`.
fn focused_at_the_edge(windows: &mut Windows<&'static str>) -> (WindowId, WindowId) {
    let (_, two) = grouped_desk(windows);
    let mut groups = windows.declared_groups().to_vec();
    groups.push(GroupSpec {
        id: GroupId(3),
        name: String::new(),
        head: None,
        cell: Some((2, 0)),
    });
    windows.declare_groups(groups);
    windows
        .apply(WmOp::ShowGroup(two, Some(GroupId(2))))
        .expect("shown");
    let a = mapped(windows, "a", 900.0, 20.0);
    let b = mapped(windows, "b", 10.0, 20.0);
    for id in [a, b] {
        windows
            .apply(WmOp::SetGroup(id, Some(GroupId(1))))
            .expect("a group");
    }
    windows.apply(WmOp::Focus(Some(b))).expect("focused");
    windows.apply(WmOp::Focus(Some(a))).expect("focused");
    (a, b)
}

/// `focused_at_the_edge`, with `a` dragged onto DP-2 (whose group, 2, is not its own) and
/// dropped there into a snap back onto DP-1, whose place waits for its size: the ticket of
/// its arrival on DP-1.
fn dropped_back(windows: &mut Windows<&'static str>, a: WindowId) -> ArrivalTicket {
    windows.set_dragged(Some(a));
    windows.apply(place(a, 1500.0, 20.0)).expect("dragged");
    let ticket = windows.drop_onto(OutputId(1)).expect("a mapped window");
    windows.set_dragged(None);
    ticket
}

/// A window a drop brings back to DP-1 (`drop_onto`) is not hidden by its group where the
/// drop left it (DP-2, whose group is not its own) until the drop's batch applied
/// (`arrived`): it keeps the focus through the drop (the user's report of 2026-12-17), and
/// through another place of it meanwhile (the policy's: CX review of eb2faac9). Without an
/// arrival, a drop there hides it and the focus steps aside.
#[test]
fn a_dropped_window_keeps_the_focus_until_its_drop_arrives() {
    let mut windows = Windows::default();
    let (a, b) = focused_at_the_edge(&mut windows);
    let ticket = dropped_back(&mut windows, a);
    assert!(windows.is_shown(a), "arriving");
    assert!(!windows.hidden_by_group(a));
    assert_eq!(windows.focus(), Some(a));
    windows.verify_invariants().expect("a shown focus");

    windows
        .apply(place(a, 1600.0, 20.0))
        .expect("another place, at the window's size");
    windows.settle_focus();
    assert!(windows.is_shown(a), "still arriving");
    assert_eq!(windows.focus(), Some(a));

    windows
        .apply(place(a, 500.0, 20.0))
        .expect("the drop's place");
    windows.arrived(ticket);
    windows.settle_focus();
    assert!(windows.is_shown(a));
    assert_eq!(windows.focus(), Some(a));
    windows
        .apply(place(a, 1500.0, 20.0))
        .expect("a later place");
    assert!(
        windows.hidden_by_group(a),
        "arrived: its group hides it again"
    );

    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    windows.set_dragged(Some(a));
    windows.apply(place(a, 1500.0, 20.0)).expect("dragged");
    windows.set_dragged(None);
    assert!(!windows.is_shown(a), "no arrival");
    assert_eq!(windows.focus(), Some(b));
}

/// CX review of eb2faac9 (its must-fix): a switch of the group the arrival's output shows,
/// or the window put in another group, hides it at once (the switch's focus settles as
/// usual); so does its group once its body is on that output, whatever the arrival.
#[test]
fn an_arrival_does_not_outlast_a_switch_or_a_group_or_the_output_it_is_on() {
    let mut windows = Windows::default();
    let (a, b) = focused_at_the_edge(&mut windows);
    let _ticket = dropped_back(&mut windows, a);
    windows
        .apply(WmOp::ShowGroup(OutputId(1), Some(GroupId(3))))
        .expect("switched");
    assert!(!windows.is_shown(a), "DP-1 no longer shows group 1");
    windows.settle_focus();
    assert_ne!(windows.focus(), Some(a));
    assert!(!windows.is_shown(b), "the premise: b is of group 1 too");
    windows.verify_invariants().expect("the invariants hold");
    windows
        .apply(WmOp::ShowGroup(OutputId(1), Some(GroupId(1))))
        .expect("switched back");
    assert!(windows.is_shown(b), "the premise: DP-1 shows group 1 again");
    assert!(
        !windows.is_shown(a),
        "a switch back does not bring the arrival back"
    );
    assert!(
        windows.apply(WmOp::Focus(Some(a))).is_err(),
        "and a stays out of reach"
    );

    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    let _ticket = dropped_back(&mut windows, a);
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(1))))
        .expect("the group it is in");
    assert!(
        windows.is_shown(a),
        "a put into its own group keeps the arrival"
    );
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(3))))
        .expect("another group");
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(1))))
        .expect("back in its group");
    assert!(!windows.is_shown(a), "the group put ended the arrival");

    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    windows.set_dragged(Some(a));
    let _ticket = windows.drop_onto(OutputId(1)).expect("a mapped window");
    windows.set_dragged(None);
    windows
        .apply(WmOp::ShowGroup(OutputId(1), Some(GroupId(3))))
        .expect("switched");
    assert!(
        !windows.is_shown(a),
        "its body is on DP-1, which shows group 3"
    );
}

/// A window back from a maximize, dropped before it took its size, arrives wherever that size
/// lands it (CX review of c960a093): its group hides it meanwhile as it would any window, a
/// switch to the group an output already shows leaves the arrival, and any other switch ends
/// it. So does the window's put into the group its output shows by `ShowGroupOf`.
#[test]
fn a_landing_ends_with_a_switch_of_any_output() {
    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    let ticket = windows
        .expect_landing(a, Some(OutputId(1)))
        .expect("a mapped window");
    windows.apply(place(a, 1500.0, 20.0)).expect("on DP-2");
    assert!(
        !windows.is_shown(a),
        "group 1 is hidden on DP-2 all the same"
    );
    windows
        .apply(WmOp::ShowGroup(OutputId(2), Some(GroupId(2))))
        .expect("the group DP-2 shows");
    assert!(windows.arrival(ticket).is_some(), "nothing switched");
    windows
        .apply(WmOp::ShowGroup(OutputId(2), Some(GroupId(3))))
        .expect("switched");
    assert!(windows.arrival(ticket).is_none(), "a switch ended it");

    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    let on = |connector: &str| {
        Some(HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: connector.into(),
        })
    };
    let mut groups = windows.declared_groups().to_vec();
    for group in &mut groups {
        group.head = on(if group.id == GroupId(1) {
            "DP-1"
        } else {
            "DP-2"
        });
    }
    windows.declare_groups(groups);
    windows.apply(place(a, 1500.0, 20.0)).expect("on DP-2");
    let ticket = windows.expect_landing(a, None).expect("a mapped window");
    windows.apply(WmOp::ShowGroupOf(a)).expect("shown");
    assert_eq!(
        windows.group(a),
        Some(GroupId(2)),
        "the premise: DP-2 may not show DP-1's group 1"
    );
    assert_eq!(
        windows.shown_group(OutputId(2)),
        Some(GroupId(2)),
        "no switch"
    );
    assert!(windows.arrival(ticket).is_none(), "put in DP-2's group");
}

/// Each window arrives by its own latest drop: a second window's drop does not end the
/// first's arrival, a later drop of a window supersedes its earlier one (whose batch then ends
/// nothing), a new drag of it ends it, and so does its unmap.
#[test]
fn arrivals_are_each_windows_own_and_end_with_their_own_drop() {
    let mut windows = Windows::default();
    let (a, b) = focused_at_the_edge(&mut windows);
    let first = dropped_back(&mut windows, a);
    let of_b = dropped_back(&mut windows, b);
    assert!(windows.is_shown(a) && windows.is_shown(b), "both arriving");
    windows.arrived(of_b);
    assert!(windows.is_shown(a), "b's drop ended b's arrival only");

    let second = dropped_back(&mut windows, a);
    windows.arrived(first);
    assert!(windows.is_shown(a), "the earlier drop ends nothing");
    windows.arrived(second);
    assert!(!windows.is_shown(a));

    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    let _ticket = dropped_back(&mut windows, a);
    windows.set_dragged(Some(a));
    windows.set_dragged(None);
    assert!(!windows.is_shown(a), "dragged again");

    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    let _ticket = dropped_back(&mut windows, a);
    windows.unmap(a).expect("unmapped");
    windows.map(a, size(100.0, 50.0)).expect("mapped again");
    assert!(windows.hidden_by_group(a), "the arrival ends as it unmaps");
}

/// J-12670 (the user kept the behaviour, chapter 151's CP3): the focused window's own new
/// size takes it onto DP-2, whose group hides it. The focus stays, and the rules allow that
/// until the focus is next settled (a batch's end, an interactive resize's), or until the
/// policy takes the window into the group shown there.
#[test]
fn a_focus_hidden_by_its_own_size_keeps_the_rules_until_it_settles() {
    let mut windows = Windows::default();
    let (a, b) = focused_at_the_edge(&mut windows);

    assert_eq!(windows.resize(a, size(300.0, 50.0)), Ok(true));
    assert!(!windows.is_shown(a), "the premise: DP-2 shows group 2");
    assert_eq!(windows.focus(), Some(a));
    windows
        .verify_invariants()
        .expect("a focus hidden by its own size");
    assert_eq!(windows.resize(a, size(320.0, 50.0)), Ok(true));
    windows
        .verify_invariants()
        .expect("still hidden by its own size");

    windows.settle_focus();
    assert_eq!(windows.focus(), Some(b), "the settle ends it");
    windows.verify_invariants().expect("the invariants hold");

    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    windows.resize(a, size(300.0, 50.0)).expect("resized");
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(2))))
        .expect("the policy's group");
    assert!(windows.is_shown(a));
    windows.verify_invariants().expect("a shown focus");
}

/// What J-12670 allows is only a focus hidden by its own size, as it was then: once the
/// window is hidden by anything else as well (its output's switch, the policy's group or
/// place), a focus on it breaks the rules until it is settled, as before. A settle, or the
/// focus stepping aside, ends what was allowed: hidden again later as it was then, the window
/// does not keep the focus.
#[test]
fn a_focus_hidden_otherwise_after_its_own_size_hid_it_breaks_the_rules() {
    type Hide = fn(WindowId) -> WmOp;
    let hides: [(&str, Hide); 3] = [
        ("a switch of its output", |_| {
            WmOp::ShowGroup(OutputId(2), Some(GroupId(3)))
        }),
        ("the policy's group", |a| {
            WmOp::SetGroup(a, Some(GroupId(3)))
        }),
        ("the policy's place", |a| place(a, 1500.0, 20.0)),
    ];
    for (what, hide) in hides {
        let mut windows = Windows::default();
        let (a, _) = focused_at_the_edge(&mut windows);
        windows.resize(a, size(300.0, 50.0)).expect("resized");
        windows.verify_invariants().expect("hidden by its own size");

        windows.apply(hide(a)).expect("applied");

        assert!(!windows.is_shown(a), "{what}: still hidden");
        assert!(
            windows.verify_invariants().is_err(),
            "{what}: a focus hidden otherwise"
        );
    }

    let mut windows = Windows::default();
    let (a, _) = focused_at_the_edge(&mut windows);
    windows.resize(a, size(300.0, 50.0)).expect("resized");
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(2))))
        .expect("the policy's group");
    windows.settle_focus();
    assert_eq!(windows.focus(), Some(a));
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(1))))
        .expect("hidden again as it was");
    assert!(!windows.is_shown(a));
    assert!(
        windows.verify_invariants().is_err(),
        "a settle ended what was allowed"
    );

    let mut windows = Windows::default();
    let (a, b) = focused_at_the_edge(&mut windows);
    windows.resize(a, size(300.0, 50.0)).expect("resized");
    windows
        .apply(WmOp::SetMinimized(a, true))
        .expect("minimized");
    assert_eq!(windows.focus(), Some(b));
    windows
        .apply(WmOp::SetMinimized(a, false))
        .expect("restored");
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(2))))
        .expect("shown on DP-2");
    windows.apply(WmOp::SetHidden(b, true)).expect("hidden");
    assert_eq!(windows.focus(), Some(a), "back from the history");
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(1))))
        .expect("hidden again as it was");
    assert!(!windows.is_shown(a));
    assert!(
        windows.verify_invariants().is_err(),
        "the step aside ended what was allowed"
    );
}

/// m4-stage2-freeze 7.1: a window the user drags is shown whatever its group (it does not
/// vanish on its way to an output that shows another group); a group whose monitor is away
/// hides nothing.
#[test]
fn a_dragged_window_and_a_stray_group_show() {
    let mut windows = Windows::default();
    let (_, two) = grouped_desk(&mut windows);
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(1))))
        .expect("a group");
    windows.set_dragged(Some(a));
    windows.apply(place(a, 1200.0, 20.0)).expect("moved");
    assert_eq!(windows.output_of(a), Some(two));
    assert_eq!(shown(&windows), ["a"], "dragged");
    windows.set_dragged(None);
    assert_eq!(shown(&windows), Vec::<&str>::new(), "DP-2 shows no group");

    let spec = GroupSpec {
        id: GroupId(9),
        name: String::new(),
        head: Some(HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: "DP-9".into(),
        }),
        cell: None,
    };
    windows.declare_groups(vec![spec]);
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(9))))
        .expect("a group");
    assert_eq!(shown(&windows), ["a"], "DP-9 is away: a stray group");
    windows.verify_invariants().expect("the invariants hold");
}

/// The policy allowed a window its group hides to be activated: its output shows its group.
#[test]
fn showing_a_windows_group_switches_its_output() {
    let mut windows = Windows::default();
    let (one, _) = grouped_desk(&mut windows);
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    let b = mapped(&mut windows, "b", 300.0, 20.0);
    windows
        .apply(WmOp::SetGroup(a, Some(GroupId(1))))
        .expect("a group");
    windows
        .apply(WmOp::SetGroup(b, Some(GroupId(2))))
        .expect("a group");

    windows.apply(WmOp::ShowGroupOf(b)).expect("shown");
    assert_eq!(windows.shown_group(one), Some(GroupId(2)));
    windows.apply(WmOp::ShowGroupOf(b)).expect("already");
    assert_eq!(windows.shown_group(one), Some(GroupId(2)));
    assert_eq!(shown(&windows), ["b"]);
}

/// m7 dog1 HOTPLUG (Note 1, ADR-022 7.1's dated row): a window of DP-1's group that sits on
/// DP-2 while DP-1 is connected (it was moved off DP-1 while DP-1 was away, then settled on
/// DP-2) is activated: DP-2 keeps the group it shows and the window joins it; DP-1 keeps
/// its own. A window of a stray group (its monitor away) is shown already: nothing changes.
#[test]
fn showing_another_monitors_group_puts_the_window_in_its_outputs_group() {
    let mut windows = Windows::default();
    let slot = |n: u32, x: f64| OutputSlot {
        id: OutputId(n),
        desk: Desk::Monitors,
        head: HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: format!("DP-{n}"),
        },
        rect: rect(x, 0.0, 1000.0, 800.0),
    };
    windows.set_outputs(vec![slot(1, 0.0), slot(2, 1000.0)]);
    let spec = |n: u32, on: &str| GroupSpec {
        id: GroupId(n),
        name: String::new(),
        head: Some(HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: on.into(),
        }),
        cell: None,
    };
    windows.declare_groups(vec![
        spec(1, "DP-1"),
        spec(2, "DP-1"),
        spec(3, "DP-2"),
        spec(9, "DP-9"),
    ]);
    for (output, group) in [(1, 1), (2, 3)] {
        windows
            .apply(WmOp::ShowGroup(OutputId(output), Some(GroupId(group))))
            .expect("shown");
    }
    let moved = mapped(&mut windows, "moved", 1200.0, 20.0);
    let native = mapped(&mut windows, "native", 1400.0, 20.0);
    let stray = mapped(&mut windows, "stray", 1600.0, 20.0);
    for (id, group) in [(moved, 1), (native, 3), (stray, 9)] {
        windows
            .apply(WmOp::SetGroup(id, Some(GroupId(group))))
            .expect("a group");
    }
    assert!(!windows.is_shown(moved), "DP-2 shows DP-2's group");

    windows.apply(WmOp::ShowGroupOf(moved)).expect("activated");
    assert_eq!(windows.shown_group(OutputId(2)), Some(GroupId(3)), "kept");
    assert_eq!(windows.shown_group(OutputId(1)), Some(GroupId(1)), "kept");
    assert_eq!(windows.group(moved), Some(GroupId(3)), "it joins DP-2's");
    assert_eq!(shown(&windows), ["stray", "native", "moved"]);

    windows.apply(WmOp::ShowGroupOf(native)).expect("activated");
    windows.apply(WmOp::ShowGroupOf(stray)).expect("activated");
    assert_eq!(windows.shown_group(OutputId(2)), Some(GroupId(3)));
    assert_eq!(
        windows.group(stray),
        Some(GroupId(9)),
        "stray, shown already"
    );
    assert_eq!(shown(&windows), ["stray", "native", "moved"]);
    windows.verify_invariants().expect("the invariants hold");
}

/// m4-plan E12: what a cube's face of a group shows of an output: the windows on the output
/// that would show if it showed that group (its own and those of no group), front to back,
/// not minimized ones nor those of the other output; and the row of the faces.
#[test]
fn a_faces_windows_are_those_its_group_would_show() {
    let mut windows = Windows::default();
    let (one, _) = grouped_desk(&mut windows);
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    let b = mapped(&mut windows, "b", 300.0, 20.0);
    let _c = mapped(&mut windows, "c", 600.0, 20.0);
    let d = mapped(&mut windows, "d", 1200.0, 20.0);
    let e = mapped(&mut windows, "e", 400.0, 20.0);
    for (id, group) in [(a, 1), (b, 2), (d, 2), (e, 2)] {
        windows
            .apply(WmOp::SetGroup(id, Some(GroupId(group))))
            .expect("a group");
    }
    windows
        .apply(WmOp::SetMinimized(e, true))
        .expect("minimized");
    let names = |windows: &Windows<&'static str>, group: u32| -> Vec<&'static str> {
        windows
            .shown_if(one, GroupId(group))
            .into_iter()
            .map(|(_, name, _)| *name)
            .collect()
    };
    assert_eq!(names(&windows, 1), ["c", "a"]);
    assert_eq!(names(&windows, 2), ["c", "b"]);
    assert_eq!(windows.shown_group(one), Some(GroupId(1)), "as it was");
    assert_eq!(
        windows.group_row(one),
        Some((vec![GroupId(1), GroupId(2)], 0))
    );
}

/// A window remembers the size mode it had when it became fullscreen, to leave fullscreen
/// to; a request for another while it is fullscreen changes only that.
#[test]
fn a_fullscreen_window_remembers_the_mode_it_leaves_to() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 0.0, 0.0);
    windows.set_after_fullscreen(a, WindowMode::Maximized);
    assert_eq!(
        windows.after_fullscreen(a),
        Some(WindowMode::Normal),
        "only a fullscreen window has a mode to leave to"
    );

    for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
        windows.apply(WmOp::SetMode(a, mode)).expect("set");
    }
    assert_eq!(windows.after_fullscreen(a), Some(WindowMode::Maximized));
    windows
        .apply(WmOp::SetMode(a, WindowMode::Fullscreen))
        .expect("set again");
    assert_eq!(
        windows.after_fullscreen(a),
        Some(WindowMode::Maximized),
        "fullscreen again keeps it"
    );

    windows.set_after_fullscreen(a, WindowMode::Normal);
    assert_eq!(windows.after_fullscreen(a), Some(WindowMode::Normal));
    windows.set_after_fullscreen(a, WindowMode::Fullscreen);
    assert_eq!(
        windows.after_fullscreen(a),
        Some(WindowMode::Normal),
        "fullscreen is not a mode to leave fullscreen to"
    );
    windows.set_after_fullscreen(a, WindowMode::Maximized);

    windows
        .apply(WmOp::SetMode(a, WindowMode::Normal))
        .expect("left");
    assert_eq!(
        windows.after_fullscreen(a),
        Some(WindowMode::Normal),
        "forgotten once it left"
    );
}

/// MF-v: a window going back to no place of its own (an empty restore: a window that started
/// fullscreen is centered at its size) that is then placed remembers where it is when it
/// leaves its own size again, not the empty place.
#[test]
fn a_window_placed_after_going_back_to_no_place_of_its_own_remembers_where_it_is() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    windows.remember_restore(a, rect(10.0, 20.0, 0.0, 0.0));
    assert_eq!(windows.take_restore(a), Some(rect(10.0, 20.0, 0.0, 0.0)));
    windows
        .apply(WmOp::Place(a, rect(300.0, 200.0, 100.0, 50.0)))
        .expect("centered");
    windows.keep_restore(a);
    assert_eq!(
        windows.take_restore(a),
        Some(rect(300.0, 200.0, 100.0, 50.0))
    );
}

/// The policy's tiled edges and a snap's are window state: a change bumps the generation,
/// the same value again does not.
#[test]
fn generation_bumps_on_a_change_of_tiled_or_snapped_edges() {
    let mut windows = Windows::default();
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    let edges = TiledEdges {
        left: true,
        ..TiledEdges::NONE
    };
    type Change = fn(&mut Windows<&'static str>, WindowId, TiledEdges);
    let changes: [Change; 2] = [
        |w, id, e| w.set_tiled(id, e),
        |w, id, e| w.set_snapped(id, Some(e)),
    ];
    for change in changes {
        let g0 = windows.generation();
        change(&mut windows, a, edges);
        let g1 = windows.generation();
        assert_ne!(g0, g1);
        change(&mut windows, a, edges);
        assert_eq!(windows.generation(), g1, "the same edges");
    }
    assert_eq!(windows.tiled(a), edges);
    assert_eq!(windows.snapped(a), Some(edges));
}

#[test]
fn generation_bumps_on_window_and_group_mutations() {
    let mut windows = Windows::default();
    let g0 = windows.generation();
    let a = mapped(&mut windows, "a", 10.0, 20.0);
    let g1 = windows.generation();
    assert_ne!(g0, g1);

    // No-op fact or size update does not bump generation.
    let facts = windows.facts(a).expect("facts").clone();
    assert_eq!(windows.set_facts(a, facts), Ok(false));
    assert_eq!(windows.generation(), g1);

    // Title change bumps generation.
    assert_eq!(
        windows.set_facts(
            a,
            ClientFacts {
                title: "updated".into(),
                ..ClientFacts::default()
            }
        ),
        Ok(true)
    );
    let g2 = windows.generation();
    assert_ne!(g1, g2);

    // Payload mutable access bumps generation (covers `entered` output updates).
    assert!(windows.get_mut(a).is_some());
    let g3 = windows.generation();
    assert_ne!(g2, g3);

    // Focus/apply and group declarations bump generation.
    windows.apply(WmOp::Focus(Some(a))).expect("focus");
    let g4 = windows.generation();
    assert_ne!(g3, g4);

    let (_, _) = grouped_desk(&mut windows);
    let g5 = windows.generation();
    assert_ne!(g4, g5);

    // Unmap and remove bump generation.
    windows.unmap(a).expect("unmap");
    let g6 = windows.generation();
    assert_ne!(g5, g6);
    assert!(windows.remove(a).is_some());
    assert_ne!(windows.generation(), g6);
}
