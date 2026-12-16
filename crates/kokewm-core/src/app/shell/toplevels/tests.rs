// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m6-plan 4.4, 3 の 5–9; 付録 C の C-02, C-04): what a handle is told of a toplevel and
//! of its changes, by its version, and the rectangles' table.

use std::collections::BTreeSet;

use koke_geom::{GlobalLogical, Point, Rect, Size};

use super::rectangles::Rectangles;
use super::{Reach, States, Tell, Told, tell};
use crate::input::OutputId;
use crate::protocols::foreign_toplevel::SurfaceRect;
use crate::wm::export::{ExportId, ToplevelInfo, ToplevelState};

const V3: Reach = Reach {
    fullscreen: true,
    parent: true,
};
const V2: Reach = Reach {
    fullscreen: true,
    parent: false,
};
const V1: Reach = Reach {
    fullscreen: false,
    parent: false,
};

/// A parent's id and its child's.
fn ids() -> (ExportId, ExportId) {
    (ExportId::for_tests(1), ExportId::for_tests(2))
}

fn outputs(of: &[u32]) -> BTreeSet<OutputId> {
    of.iter().copied().map(OutputId).collect()
}

fn info(id: ExportId) -> ToplevelInfo {
    ToplevelInfo {
        id,
        title: "~/src".into(),
        app_id: "foot".into(),
        state: ToplevelState::default(),
        parent: None,
        output: Some(OutputId(1)),
        shell_outputs: outputs(&[1]),
    }
}

/// A new handle is told everything it can be, its parent only when it has one, then `done`.
#[test]
fn a_new_handle_is_told_everything_then_done() {
    let (parent, child) = ids();
    let mut now = info(child);
    now.parent = Some(parent);
    now.shell_outputs = outputs(&[1, 2]);
    now.state.focused = true;
    let state = States {
        activated: true,
        ..States::default()
    };
    assert_eq!(
        tell(None, &Told::of(&now, V3)),
        [
            Tell::Title("~/src".into()),
            Tell::AppId("foot".into()),
            Tell::Enter(OutputId(1)),
            Tell::Enter(OutputId(2)),
            Tell::State(state),
            Tell::Parent(Some(parent)),
            Tell::Done,
        ]
    );
    assert_eq!(
        tell(None, &Told::of(&now, V2)),
        [
            Tell::Title("~/src".into()),
            Tell::AppId("foot".into()),
            Tell::Enter(OutputId(1)),
            Tell::Enter(OutputId(2)),
            Tell::State(state),
            Tell::Done,
        ],
        "version 2 is told no parent"
    );
    now.parent = None;
    assert!(
        !tell(None, &Told::of(&now, V3))
            .iter()
            .any(|t| matches!(t, Tell::Parent(_))),
        "no parent: no parent event"
    );
}

/// A change of a toplevel, as a row of [`the_change_table`] makes it.
type Change = Box<dyn Fn(&mut ToplevelInfo)>;

/// Each change alone is told with `done`; a change of nothing a handle can be told sends
/// nothing (hidden by the policy is no state, fullscreen is none of version 1's, the parent
/// none of versions 1 and 2's, the primary output none of the protocol's).
#[test]
fn the_change_table() {
    let (parent, id) = ids();
    let was = info(id);
    let maximized = States {
        maximized: true,
        ..States::default()
    };
    let fullscreen = States {
        fullscreen: true,
        ..States::default()
    };
    let rows: Vec<(&str, Change, Reach, Vec<Tell>)> = vec![
        (
            "the title",
            Box::new(|t| t.title = "two".into()),
            V3,
            vec![Tell::Title("two".into()), Tell::Done],
        ),
        (
            "the app_id",
            Box::new(|t| t.app_id = "firefox".into()),
            V1,
            vec![Tell::AppId("firefox".into()), Tell::Done],
        ),
        (
            "maximized",
            Box::new(|t| t.state.maximized = true),
            V1,
            vec![Tell::State(maximized), Tell::Done],
        ),
        (
            "fullscreen on version 2",
            Box::new(|t| t.state.fullscreen = true),
            V2,
            vec![Tell::State(fullscreen), Tell::Done],
        ),
        (
            "fullscreen on version 1",
            Box::new(|t| t.state.fullscreen = true),
            V1,
            vec![],
        ),
        (
            "hidden by the policy",
            Box::new(|t| t.state.hidden_by_policy = true),
            V3,
            vec![],
        ),
        (
            "the primary output alone",
            Box::new(|t| t.output = Some(OutputId(2))),
            V3,
            vec![],
        ),
        (
            "dragged across onto a second output",
            Box::new(|t| t.shell_outputs = outputs(&[1, 2])),
            V3,
            vec![Tell::Enter(OutputId(2)), Tell::Done],
        ),
        (
            "moved onto another output",
            Box::new(|t| t.shell_outputs = outputs(&[2])),
            V3,
            vec![
                Tell::Leave(OutputId(1)),
                Tell::Enter(OutputId(2)),
                Tell::Done,
            ],
        ),
        (
            "on no output",
            Box::new(|t| t.shell_outputs = outputs(&[])),
            V3,
            vec![Tell::Leave(OutputId(1)), Tell::Done],
        ),
        (
            "a parent on version 3",
            Box::new(move |t| t.parent = Some(parent)),
            V3,
            vec![Tell::Parent(Some(parent)), Tell::Done],
        ),
        (
            "a parent on version 2",
            Box::new(move |t| t.parent = Some(parent)),
            V2,
            vec![],
        ),
    ];
    for (name, change, reach, expected) in rows {
        let mut now = was.clone();
        change(&mut now);
        assert_eq!(
            tell(Some(&Told::of(&was, reach)), &Told::of(&now, reach)),
            expected,
            "{name}"
        );
    }
}

/// A parent that goes is told as null; a minimized window keeps its output (the export's
/// shell outputs) and is told minimized.
#[test]
fn a_parent_that_goes_is_null_and_a_minimize_keeps_the_output() {
    let (parent, id) = ids();
    let mut was = info(id);
    was.parent = Some(parent);
    let mut now = was.clone();
    now.parent = None;
    now.state.minimized = true;
    let minimized = States {
        minimized: true,
        ..States::default()
    };
    assert_eq!(
        tell(Some(&Told::of(&was, V3)), &Told::of(&now, V3)),
        [Tell::State(minimized), Tell::Parent(None), Tell::Done]
    );
}

/// The `Debug` forms name no title (m3-plan 3.51).
#[test]
fn the_debug_forms_name_no_title() {
    const MARKER: &str = "kokewm-title-marker-41c9";
    let (_, id) = ids();
    let mut now = info(id);
    now.title = MARKER.into();
    let told = Told::of(&now, V3);
    let events = tell(None, &told);
    assert!(!format!("{told:?}").contains(MARKER));
    assert!(!format!("{events:?}").contains(MARKER));
}

// --- The rectangles (12 の 6, PR-04). ---

/// A window, a handle and a surface of the table's tests.
type Table = Rectangles<u32, u32, &'static str>;

fn rect(x: i32, y: i32, width: i32, height: i32) -> SurfaceRect {
    SurfaceRect {
        x,
        y,
        width,
        height,
    }
}

fn global(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
}

/// The surfaces that show, and where their (0, 0) is: "bar" at (0, 1050), "dock" at
/// (-1920, 0) (an output left of the origin); "gone" shows nowhere.
fn corner(surface: &&str) -> Option<Point<f64, GlobalLogical>> {
    match *surface {
        "bar" => Some(Point::new(0.0, 1050.0)),
        "dock" => Some(Point::new(-1920.0, 0.0)),
        _ => None,
    }
}

/// The row set last is resolved where its surface is now, plus its rectangle.
#[test]
fn a_rectangle_resolves_on_its_surface_where_it_is_now() {
    let mut table = Table::default();
    assert_eq!(table.target(1, corner), None, "no row");
    table.set(1, 10, Some(("bar", rect(100, 4, 200, 26))));
    assert_eq!(
        table.target(1, corner),
        Some(global(100.0, 1054.0, 200.0, 26.0))
    );
    let moved = |surface: &&str| (*surface == "bar").then(|| Point::new(0.0, 0.0));
    assert_eq!(
        table.target(1, moved),
        Some(global(100.0, 4.0, 200.0, 26.0)),
        "the bar moved to the top"
    );
    assert_eq!(table.target(2, corner), None, "another window's");
}

/// The handle that asked for the minimize wins over the row set last; without it, the row
/// set last.
#[test]
fn the_minimizing_handle_s_row_wins_else_the_latest() {
    let mut table = Table::default();
    table.set(1, 10, Some(("bar", rect(0, 0, 10, 10))));
    table.set(1, 11, Some(("dock", rect(5, 5, 10, 10))));
    assert_eq!(
        table.target(1, corner),
        Some(global(-1915.0, 5.0, 10.0, 10.0))
    );
    table.minimizing(1, 10);
    assert_eq!(
        table.target(1, corner),
        Some(global(0.0, 1050.0, 10.0, 10.0))
    );
    table.minimize_started(1);
    assert_eq!(
        table.target(1, corner),
        Some(global(-1915.0, 5.0, 10.0, 10.0))
    );
    table.set(1, 10, Some(("bar", rect(1, 1, 10, 10))));
    assert_eq!(
        table.target(1, corner),
        Some(global(1.0, 1051.0, 10.0, 10.0)),
        "set again, it is the latest"
    );
}

/// A row that does not resolve leaves the default: its surface gone or not shown, its far
/// corner past `i32`; negative coordinates resolve; width = height = 0 removes the row.
#[test]
fn a_row_that_does_not_resolve_leaves_the_default() {
    let mut table = Table::default();
    table.set(1, 10, Some(("gone", rect(0, 0, 10, 10))));
    assert_eq!(table.target(1, corner), None, "its surface is gone");
    table.set(1, 10, Some(("bar", rect(i32::MAX - 5, 0, 10, 10))));
    assert_eq!(table.target(1, corner), None, "x + width overflows");
    table.set(1, 10, Some(("bar", rect(0, i32::MAX, 0, 1))));
    assert_eq!(table.target(1, corner), None, "y + height overflows");
    table.set(1, 10, Some(("bar", rect(-30, -20, 10, 10))));
    assert_eq!(
        table.target(1, corner),
        Some(global(-30.0, 1030.0, 10.0, 10.0)),
        "negative coordinates"
    );
    table.set(1, 10, None);
    assert_eq!(table.target(1, corner), None, "removed");
    assert!(table.is_empty());
}

/// A handle's rows and minimizes go with it.
#[test]
fn rows_go_with_their_handle() {
    let mut table = Table::default();
    table.set(1, 10, Some(("bar", rect(0, 0, 10, 10))));
    table.set(2, 10, Some(("bar", rect(0, 0, 10, 10))));
    table.set(2, 11, Some(("dock", rect(0, 0, 10, 10))));
    table.minimizing(1, 10);
    table.forget_handle(10);
    assert_eq!(table.target(1, corner), None);
    assert_eq!(
        table.target(2, corner),
        Some(global(-1920.0, 0.0, 10.0, 10.0))
    );
    table.minimizing(2, 11);
    table.forget_handle(11);
    assert!(table.is_empty());
}
