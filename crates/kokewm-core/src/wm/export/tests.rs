// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m3-plan 5 章 T1, m6-plan W1): the ids are never used again, the changes are the
//! differences, and a taskbar's outputs are where a window is drawn or, hidden, its own.

use std::collections::BTreeSet;

use koke_geom::{Point, Rect, Size};

use super::{Export, ExportId, ToplevelChange, ToplevelInfo, ToplevelState, WindowOutputs, diff};
use crate::input::OutputId;
use crate::wm::ops::WindowMode;
use crate::wm::{ClientFacts, Snapshot, WindowId, WindowView};

const LEFT: OutputId = OutputId(1);
const RIGHT: OutputId = OutputId(2);

fn window(n: u32) -> WindowId {
    WindowId::from_parts(n, 0)
}

fn view(id: WindowId, app_id: &str, title: &str) -> WindowView {
    WindowView {
        id,
        facts: ClientFacts {
            app_id: app_id.into(),
            title: title.into(),
            parent: None,
            modal: false,
            above: false,
        },
        rect: Rect::new(Point::new(0.0, 0.0), Size::new(64.0, 48.0).unwrap()).unwrap(),
        mode: WindowMode::Normal,
        minimized: false,
        hidden: false,
        home: None,
        tag: String::new(),
        toplevel_tag: Default::default(),
        group: None,
        output: None,
    }
}

fn dialog_of(id: WindowId, parent: WindowId) -> WindowView {
    let mut dialog = view(id, "dialog", "");
    dialog.facts.parent = Some(parent);
    dialog
}

fn world(windows: Vec<WindowView>, focus: Option<WindowId>) -> Snapshot {
    let stack = windows.iter().map(|w| w.id).collect();
    Snapshot {
        windows,
        stack,
        focus,
        groups: Vec::new(),
        shown_groups: Vec::new(),
    }
}

fn info(id: ExportId, app_id: &str, title: &str) -> ToplevelInfo {
    ToplevelInfo {
        id,
        title: title.into(),
        app_id: app_id.into(),
        state: ToplevelState::default(),
        parent: None,
        output: None,
        shell_outputs: BTreeSet::new(),
    }
}

/// A window whose primary output is `primary`, drawn on `drawn_on`.
fn at(primary: Option<OutputId>, drawn_on: &[OutputId]) -> WindowOutputs {
    WindowOutputs {
        primary,
        drawn_on: drawn_on.iter().copied().collect(),
    }
}

fn outputs(of: &[OutputId]) -> BTreeSet<OutputId> {
    of.iter().copied().collect()
}

fn nowhere(_: WindowId) -> WindowOutputs {
    WindowOutputs::default()
}

/// The ids the changes add, in order.
fn added(changes: &[ToplevelChange]) -> Vec<ExportId> {
    changes
        .iter()
        .filter_map(|c| match c {
            ToplevelChange::Added(info) => Some(info.id),
            _ => None,
        })
        .collect()
}

/// The changes, each as its kind and id.
fn kinds(changes: &[ToplevelChange]) -> Vec<(&'static str, ExportId)> {
    changes
        .iter()
        .map(|c| match c {
            ToplevelChange::Added(info) => ("added", info.id),
            ToplevelChange::Changed(info) => ("changed", info.id),
            ToplevelChange::Removed(id) => ("removed", *id),
        })
        .collect()
}

#[test]
fn a_mapped_window_is_added_with_what_its_client_said() {
    let mut export = Export::default();
    let a = window(1);
    let here = |_| at(Some(OutputId(7)), &[OutputId(7)]);
    let changes = export.update(&world(vec![view(a, "foot", "~")], Some(a)), here);
    let [ToplevelChange::Added(info)] = changes.as_slice() else {
        panic!("{changes:?}");
    };
    assert_eq!(info.app_id, "foot");
    assert_eq!(info.title, "~");
    assert_eq!(
        info.state,
        ToplevelState {
            focused: true,
            ..ToplevelState::default()
        }
    );
    assert_eq!(info.parent, None);
    assert_eq!(info.output, Some(OutputId(7)));
    assert_eq!(info.shell_outputs, outputs(&[OutputId(7)]));
    assert_eq!(export.list(), std::slice::from_ref(info));
    assert_eq!(export.window(info.id), Some(a));
    assert_eq!(export.id_of(a), Some(info.id));
    // Nothing changed: nothing to tell.
    assert_eq!(
        export.update(&world(vec![view(a, "foot", "~")], Some(a)), here),
        []
    );
}

/// An id is never handed out again: not to another window, nor to the same window when it
/// maps again (a new toplevel), however many come and go.
#[test]
fn ids_are_never_used_again() {
    let mut export = Export::default();
    let mut seen = BTreeSet::new();
    let a = window(1);
    for round in 0..100 {
        // The registry reuses slots with a new generation; the same slot index comes back.
        let b = WindowId::from_parts(2, round);
        let changes = export.update(
            &world(vec![view(a, "a", ""), view(b, "b", "")], None),
            nowhere,
        );
        for id in added(&changes) {
            assert!(seen.insert(id), "{id:?} handed out again");
        }
        let changes = export.update(&world(vec![], None), nowhere);
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert!(export.list().is_empty());
    }
    assert_eq!(seen.len(), 200);
    assert!(seen.iter().all(|id| id.get() != 0));
}

#[test]
fn an_unmapped_window_is_removed_and_forgotten() {
    let mut export = Export::default();
    let (a, b) = (window(1), window(2));
    export.update(
        &world(vec![view(a, "a", ""), view(b, "b", "")], None),
        nowhere,
    );
    let ida = export.id_of(a).unwrap();
    let changes = export.update(&world(vec![view(b, "b", "")], None), nowhere);
    assert_eq!(changes, [ToplevelChange::Removed(ida)]);
    assert_eq!(export.window(ida), None);
    assert_eq!(export.id_of(a), None);
    assert_eq!(export.list().len(), 1);
}

/// One window as the window manager and the app see it.
#[derive(Clone)]
struct Seen {
    view: WindowView,
    focused: bool,
    at: WindowOutputs,
}

impl Seen {
    /// Window 1, shown on `drawn_on` with `primary` as its primary output.
    fn shown(primary: OutputId, drawn_on: &[OutputId]) -> Self {
        Self {
            view: view(window(1), "a", "x"),
            focused: false,
            at: at(Some(primary), drawn_on),
        }
    }

    fn with(mut self, change: impl FnOnce(&mut Self)) -> Self {
        change(&mut self);
        self
    }
}

/// What a toplevel is told: its state, primary output and taskbar outputs.
type Told = (ToplevelState, Option<OutputId>, BTreeSet<OutputId>);

/// The change table (m6-plan W1's L0): a change of the state alone, outputs entered and
/// left, a minimize that puts a window drawn across two outputs on its primary one alone, a
/// hide by its group or the policy, and a hotplug while it is hidden. Each row is one window
/// before and after, and what its one `Changed` says (`None`: nothing changes).
#[test]
fn the_change_table() {
    let state = |change: fn(&mut ToplevelState)| {
        let mut state = ToplevelState::default();
        change(&mut state);
        state
    };
    let normal = ToplevelState::default();
    let rows: Vec<(&str, Seen, Seen, Option<Told>)> = vec![
        (
            "maximized: the state alone",
            Seen::shown(LEFT, &[LEFT]),
            Seen::shown(LEFT, &[LEFT]).with(|s| s.view.mode = WindowMode::Maximized),
            Some((state(|s| s.maximized = true), Some(LEFT), outputs(&[LEFT]))),
        ),
        (
            "fullscreen: the state alone",
            Seen::shown(LEFT, &[LEFT]),
            Seen::shown(LEFT, &[LEFT]).with(|s| s.view.mode = WindowMode::Fullscreen),
            Some((state(|s| s.fullscreen = true), Some(LEFT), outputs(&[LEFT]))),
        ),
        (
            "focused: activated",
            Seen::shown(LEFT, &[LEFT]),
            Seen::shown(LEFT, &[LEFT]).with(|s| s.focused = true),
            Some((state(|s| s.focused = true), Some(LEFT), outputs(&[LEFT]))),
        ),
        (
            "dragged onto a second output: on both, its primary one kept",
            Seen::shown(LEFT, &[LEFT]),
            Seen::shown(LEFT, &[LEFT, RIGHT]),
            Some((normal, Some(LEFT), outputs(&[LEFT, RIGHT]))),
        ),
        (
            "across two outputs, its primary one switches: both kept",
            Seen::shown(LEFT, &[LEFT, RIGHT]),
            Seen::shown(RIGHT, &[LEFT, RIGHT]),
            Some((normal, Some(RIGHT), outputs(&[LEFT, RIGHT]))),
        ),
        (
            "dragged off the first output",
            Seen::shown(LEFT, &[LEFT, RIGHT]),
            Seen::shown(RIGHT, &[RIGHT]),
            Some((normal, Some(RIGHT), outputs(&[RIGHT]))),
        ),
        (
            "minimized across two outputs: on its primary one alone",
            Seen::shown(RIGHT, &[LEFT, RIGHT]),
            Seen::shown(RIGHT, &[]).with(|s| s.view.minimized = true),
            Some((
                state(|s| s.minimized = true),
                Some(RIGHT),
                outputs(&[RIGHT]),
            )),
        ),
        (
            "restored: drawn on both again",
            Seen::shown(RIGHT, &[]).with(|s| s.view.minimized = true),
            Seen::shown(RIGHT, &[LEFT, RIGHT]),
            Some((normal, Some(RIGHT), outputs(&[LEFT, RIGHT]))),
        ),
        (
            "hidden by its group: on its primary output, not minimized",
            Seen::shown(LEFT, &[LEFT, RIGHT]),
            Seen::shown(LEFT, &[]),
            Some((normal, Some(LEFT), outputs(&[LEFT]))),
        ),
        (
            "hidden by the policy: on its primary output, not minimized",
            Seen::shown(LEFT, &[LEFT]),
            Seen::shown(LEFT, &[]).with(|s| s.view.hidden = true),
            Some((
                state(|s| s.hidden_by_policy = true),
                Some(LEFT),
                outputs(&[LEFT]),
            )),
        ),
        (
            "minimized, its output went: on the one it was moved to",
            Seen::shown(RIGHT, &[]).with(|s| s.view.minimized = true),
            Seen::shown(LEFT, &[]).with(|s| s.view.minimized = true),
            Some((state(|s| s.minimized = true), Some(LEFT), outputs(&[LEFT]))),
        ),
        (
            "hidden by its group, every output went: on none",
            Seen::shown(LEFT, &[]),
            Seen::shown(LEFT, &[]).with(|s| s.at.primary = None),
            Some((normal, None, outputs(&[]))),
        ),
        (
            "shown but drawn on no output (off every one): on its primary output",
            Seen::shown(LEFT, &[LEFT]),
            Seen::shown(LEFT, &[]),
            None,
        ),
        (
            "moved within its output, retagged: nothing told",
            Seen::shown(LEFT, &[LEFT]),
            Seen::shown(LEFT, &[LEFT]).with(|s| {
                s.view.rect =
                    Rect::new(Point::new(10.0, 20.0), Size::new(100.0, 80.0).unwrap()).unwrap();
                s.view.tag = "chat".into();
            }),
            None,
        ),
    ];
    for (case, before, after, told) in rows {
        let mut export = Export::default();
        let mut update = |seen: &Seen| {
            let focus = seen.focused.then_some(seen.view.id);
            let outputs = seen.at.clone();
            export.update(&world(vec![seen.view.clone()], focus), move |_| {
                outputs.clone()
            })
        };
        let first = update(&before);
        let [ToplevelChange::Added(was)] = first.as_slice() else {
            panic!("{case}: {first:?}");
        };
        let was = was.clone();
        let changes = update(&after);
        match (told, changes.as_slice()) {
            (None, []) => {}
            (Some((state, output, shell_outputs)), [ToplevelChange::Changed(now)]) => {
                assert_eq!(
                    now,
                    &ToplevelInfo {
                        state,
                        output,
                        shell_outputs,
                        ..was.clone()
                    },
                    "{case}"
                );
            }
            (told, changes) => panic!("{case}: told {changes:?}, not {told:?}"),
        }
    }
}

/// The title and the app_id each make a change of that toplevel alone.
#[test]
fn a_new_title_or_app_id_is_a_change_of_its_toplevel_alone() {
    let mut export = Export::default();
    let (a, b) = (window(1), window(2));
    export.update(
        &world(vec![view(a, "a", "x"), view(b, "b", "y")], None),
        nowhere,
    );
    let ida = export.id_of(a).unwrap();
    let changed = |changes: Vec<ToplevelChange>| -> ToplevelInfo {
        match changes.as_slice() {
            [ToplevelChange::Changed(info)] if info.id == ida => info.clone(),
            other => panic!("{other:?}"),
        }
    };
    let now = changed(export.update(
        &world(vec![view(a, "a", "z"), view(b, "b", "y")], None),
        nowhere,
    ));
    assert_eq!(now.title, "z");
    let now = changed(export.update(
        &world(vec![view(a, "c", "z"), view(b, "b", "y")], None),
        nowhere,
    ));
    assert_eq!((now.app_id.as_str(), now.id), ("c", ida));
}

/// A dialog names its parent by the parent's id while the parent is listed: from the update
/// the parent maps in, and no longer once it unmapped. A parent the list does not hold is
/// none.
#[test]
fn a_dialog_names_its_parent_while_the_parent_is_listed() {
    let mut export = Export::default();
    let (parent, dialog, stranger) = (window(1), window(2), window(9));
    let changes = export.update(
        &world(vec![view(parent, "p", ""), dialog_of(dialog, parent)], None),
        nowhere,
    );
    let (idp, idd) = (export.id_of(parent).unwrap(), export.id_of(dialog).unwrap());
    assert_eq!(kinds(&changes), [("added", idp), ("added", idd)]);
    assert_eq!(export.list()[1].parent, Some(idp));
    assert_eq!(export.list()[0].parent, None);

    let changes = export.update(&world(vec![dialog_of(dialog, parent)], None), nowhere);
    assert_eq!(kinds(&changes), [("removed", idp), ("changed", idd)]);
    assert_eq!(export.list()[0].parent, None);

    let changes = export.update(&world(vec![dialog_of(dialog, stranger)], None), nowhere);
    assert_eq!(changes, []);
}

/// A parent is always added before a toplevel that names it: before its dialogs added with
/// it (even when they hold the lower ids, as a reused window slot gives them), and before
/// the change that tells a dialog listed already of its parent mapped later.
#[test]
fn a_parent_is_added_before_whatever_names_it() {
    let mut export = Export::default();
    // The dialog's window sorts first, so it takes the lower id.
    let (dialog, parent, inner) = (window(1), window(2), window(3));
    let changes = export.update(
        &world(
            vec![
                dialog_of(dialog, parent),
                view(parent, "p", ""),
                dialog_of(inner, dialog),
            ],
            None,
        ),
        nowhere,
    );
    let ids = [dialog, parent, inner].map(|w| export.id_of(w).unwrap());
    assert!(ids[0] < ids[1], "{ids:?}");
    assert_eq!(
        kinds(&changes),
        [("added", ids[1]), ("added", ids[0]), ("added", ids[2])]
    );
    // A client that comes later is told the whole list as additions: parents first again.
    assert_eq!(
        kinds(&diff(&[], export.list())),
        [("added", ids[1]), ("added", ids[0]), ("added", ids[2])]
    );

    let mut export = Export::default();
    let (dialog, parent) = (window(1), window(2));
    export.update(&world(vec![dialog_of(dialog, parent)], None), nowhere);
    let changes = export.update(
        &world(vec![dialog_of(dialog, parent), view(parent, "p", "")], None),
        nowhere,
    );
    let (idd, idp) = (export.id_of(dialog).unwrap(), export.id_of(parent).unwrap());
    assert!(idd < idp);
    assert_eq!(kinds(&changes), [("added", idp), ("changed", idd)]);
}

/// Toplevels that name each other as parents (which xdg-shell forbids, but a list is a
/// value) are each added once.
#[test]
fn a_loop_of_parents_is_added_once_each() {
    let (one, two) = (ExportId(1), ExportId(2));
    let mut a = info(one, "a", "");
    a.parent = Some(two);
    let mut b = info(two, "b", "");
    b.parent = Some(one);
    let mut told = kinds(&diff(&[], &[a, b]));
    told.sort();
    assert_eq!(told, [("added", one), ("added", two)]);
}

#[test]
fn the_list_is_in_id_order() {
    let mut export = Export::default();
    // Snapshot order is by window id; ids follow mapping order.
    let (a, b) = (window(5), window(1));
    export.update(&world(vec![view(a, "a", "")], None), nowhere);
    export.update(
        &world(vec![view(b, "b", ""), view(a, "a", "")], None),
        nowhere,
    );
    let ids: Vec<ExportId> = export.list().iter().map(|t| t.id).collect();
    assert_eq!(ids, [export.id_of(a).unwrap(), export.id_of(b).unwrap()]);
    assert!(ids[0] < ids[1]);
}

#[test]
fn diff_lists_removals_first_then_additions_then_changes() {
    let (one, two, three) = (ExportId(1), ExportId(2), ExportId(3));
    let prev = [info(one, "a", ""), info(two, "b", "")];
    let now = [info(two, "b", "t"), info(three, "c", "")];
    assert_eq!(
        diff(&prev, &now),
        [
            ToplevelChange::Removed(one),
            ToplevelChange::Added(info(three, "c", "")),
            ToplevelChange::Changed(info(two, "b", "t")),
        ]
    );
    assert_eq!(diff(&now, &now), []);
    assert_eq!(diff(&[], &[]), []);
    assert_eq!(
        diff(&now, &[]),
        [ToplevelChange::Removed(two), ToplevelChange::Removed(three)]
    );
}

/// m3-plan 3.51: what a log of a toplevel or a change would print names no title.
#[test]
fn the_debug_form_names_no_title() {
    const MARKER: &str = "kokewm-title-marker-51";
    let toplevel = info(ExportId(4), "foot", MARKER);
    for printed in [
        format!("{toplevel:?}"),
        format!("{toplevel:#?}"),
        format!("{:?}", ToplevelChange::Changed(toplevel.clone())),
        format!("{:?}", ToplevelChange::Added(toplevel.clone())),
    ] {
        assert!(!printed.contains(MARKER), "{printed}");
        assert!(printed.contains("foot"), "{printed}");
    }
}
