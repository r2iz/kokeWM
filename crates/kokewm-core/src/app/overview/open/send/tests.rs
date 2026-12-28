// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: an overview send's fixed rules (m8-plan 3.3): the press that lifts, where a dropped
//! window goes, which windows go with it, which sends place, and a grid's numbers.

use koke_geom::{GlobalLogical, Point, Rect, Size};

use super::super::pointer::{LIFT_DISTANCE, Lift, Pending, Press};
use super::{family, placed, places, sent_place};
use crate::app::overview::declared::choice::numbered;
use crate::app::overview::declared::mode::ItemId;
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;
use crate::wm::groups::{GroupId, Groups, OutputSlot};
use crate::wm::ops::WindowMode;
use crate::wm::{Desk, WindowId};

fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
    Point::new(x, y)
}

fn size(w: f64, h: f64) -> Size<f64, GlobalLogical> {
    Size::new(w, h).expect("a size")
}

fn output() -> Rect<f64, GlobalLogical> {
    Rect::new(at(1280.0, 0.0), size(1280.0, 800.0)).expect("a rect")
}

fn w(n: u32) -> WindowId {
    WindowId::from_parts(n, 0)
}

fn pending(window: Option<WindowId>) -> Press {
    Press::Pending(Pending {
        at: at(100.0, 100.0),
        window: window.map(|w| (w, (12.0, 7.0))),
        template: 0,
        item: Some(ItemId::Group(GroupId(1))),
    })
}

/// m8-stage5-freeze 1.6 (J-8414): a press lifts its window past 8 logical px from where it
/// went down, not within: 7.9 px is still a click's, 8.1 px lifts (with where it holds the
/// window and what it came from); a press with no window under it is no click past it.
#[test]
fn a_press_lifts_its_window_past_eight_logical_px() {
    assert_eq!(LIFT_DISTANCE, 8.0);
    let press = pending(Some(w(3)));
    assert_eq!(
        press.moved(at(107.9, 100.0)),
        Some(press),
        "within: a click"
    );
    assert_eq!(press.moved(at(100.0, 92.1)), Some(press), "within, up");
    let lifted = Press::Lifted(Lift {
        window: w(3),
        template: 0,
        from: Some(ItemId::Group(GroupId(1))),
        grab: (12.0, 7.0),
    });
    assert_eq!(press.moved(at(108.1, 100.0)), Some(lifted), "past: lifted");
    assert_eq!(
        press.moved(at(106.0, 106.0)),
        Some(lifted),
        "past, diagonally"
    );
    assert_eq!(
        lifted.moved(at(100.0, 100.0)),
        Some(lifted),
        "it stays lifted"
    );
    assert_eq!(
        pending(None).moved(at(108.1, 100.0)),
        None,
        "no window: no press"
    );
    assert_eq!(pending(None).moved(at(104.0, 100.0)), Some(pending(None)));
}

/// The user's Q9, recommendation (a) (J-8440): a dropped window keeps the point the press held
/// it by under the release's point, inside its output (its top left one when it is larger).
#[test]
fn a_dropped_window_keeps_its_held_point_under_the_release_inside_its_output() {
    let s = size(400.0, 300.0);
    assert_eq!(
        placed((50.0, 20.0), at(1600.0, 400.0), s, output()),
        at(1550.0, 380.0)
    );
    assert_eq!(
        placed((50.0, 20.0), at(2500.0, 790.0), s, output()),
        at(2160.0, 500.0),
        "kept in at the right and the bottom"
    );
    assert_eq!(
        placed((350.0, 280.0), at(1300.0, 10.0), s, output()),
        at(1280.0, 0.0),
        "kept in at the left and the top"
    );
    assert_eq!(
        placed(
            (10.0, 10.0),
            at(2000.0, 400.0),
            size(1500.0, 900.0),
            output()
        ),
        at(1280.0, 0.0),
        "larger than the output: its top left"
    );
}

/// M8 R C1-2, the user's Q1 (a) (an exception to J-8765's top left): output A (1280 wide) with
/// B (2560) on its right; a window 2700 wide at x = -400 is A's (1280 over A, 1020 over B). Sent
/// within A to A's top left it would overlap B more (1420): it keeps its place, and so does any
/// window whose place would be on another output. A place that stays on A is taken, where the
/// window is too.
#[test]
fn a_sent_window_keeps_its_place_where_the_place_would_be_another_output_s() {
    let head = |connector: &str| HeadIdentity {
        make: "Maker".into(),
        model: "M".into(),
        serial: String::new(),
        connector: connector.into(),
    };
    let (a, b) = (OutputId(1), OutputId(2));
    let a_area = Rect::new(at(0.0, 0.0), size(1280.0, 800.0)).expect("a rect");
    let mut groups = Groups::default();
    groups.set_outputs(vec![
        OutputSlot {
            id: a,
            desk: Desk::Monitors,
            head: head("DP-1"),
            rect: a_area,
        },
        OutputSlot {
            id: b,
            desk: Desk::Monitors,
            head: head("DP-2"),
            rect: Rect::new(at(1280.0, 0.0), size(2560.0, 800.0)).expect("a rect"),
        },
    ]);
    let on_a = |r: Rect<f64, GlobalLogical>| groups.output_of(Desk::Monitors, r) == Some(a);
    let wide = Rect::new(at(-400.0, 100.0), size(2700.0, 600.0)).expect("a rect");
    assert!(on_a(wide), "A's window");
    let to = placed((10.0, 10.0), at(500.0, 300.0), wide.size(), a_area);
    assert_eq!(
        to,
        at(0.0, 200.0),
        "A's top left (and kept in at the bottom)"
    );
    let by = (to.x() - wide.left(), to.y() - wide.top());
    assert!(
        !on_a(Rect::new(to, wide.size()).expect("a rect")),
        "B's place"
    );
    assert_eq!(
        sent_place(wide, by, a_area, on_a),
        None,
        "it keeps its place"
    );

    let small = Rect::new(at(100.0, 100.0), size(400.0, 300.0)).expect("a rect");
    assert_eq!(
        sent_place(small, (200.0, 50.0), a_area, on_a),
        Some(Rect::new(at(300.0, 150.0), small.size()).expect("a rect")),
        "a place on A is taken"
    );
    assert_eq!(
        sent_place(small, (0.0, 0.0), a_area, on_a),
        Some(small),
        "where it is: taken too (W1C-7)"
    );
}

/// The user's Q9 table, recommendation (a): a drop places a window at its own size; a
/// maximized, fullscreen or snapped window keeps its place, and so does any window a key sends.
#[test]
fn a_drop_places_a_window_at_its_own_size_alone() {
    for (dropped, mode, snapped, placed) in [
        (true, WindowMode::Normal, false, true),
        (true, WindowMode::Maximized, false, false),
        (true, WindowMode::Fullscreen, false, false),
        (true, WindowMode::Normal, true, false),
        (false, WindowMode::Normal, false, false),
        (false, WindowMode::Maximized, false, false),
        (false, WindowMode::Fullscreen, false, false),
        (false, WindowMode::Normal, true, false),
    ] {
        assert_eq!(
            places(dropped, mode, snapped),
            placed,
            "{dropped} {mode:?} {snapped}"
        );
    }
}

/// The user's Q11, recommendation (a) (J-8450): a window goes with its parent and their
/// transient children (a dialog's dialog too), in the windows' order; a dialog lifted takes
/// its family; another window stays; parents that loop end.
#[test]
fn a_window_goes_with_its_parent_and_their_dialogs() {
    let windows = [w(1), w(2), w(3), w(4), w(5)];
    // 2's parent is 1, 3's is 2 (a dialog's dialog), 5's is 1; 4 stands alone.
    let parent = |id: WindowId| match id {
        x if x == w(2) => Some(w(1)),
        x if x == w(3) => Some(w(2)),
        x if x == w(5) => Some(w(1)),
        _ => None,
    };
    let whole = vec![w(1), w(2), w(3), w(5)];
    assert_eq!(family(w(1), &windows, parent), whole, "from the parent");
    assert_eq!(
        family(w(3), &windows, parent),
        whole,
        "from a dialog's dialog"
    );
    assert_eq!(family(w(4), &windows, parent), [w(4)], "alone");
    let looping = |id: WindowId| match id {
        x if x == w(1) => Some(w(2)),
        x if x == w(2) => Some(w(1)),
        _ => None,
    };
    let family = family(w(1), &windows, looping);
    assert!(family.contains(&w(1)), "{family:?}");
    assert!(!family.contains(&w(4)), "{family:?}");
}

/// m8-stage5-freeze 1.2: a send's number counts the grid's cells row by row, holes too, over
/// the columns the grid spans: none on a hole or past the grid.
#[test]
fn a_send_s_number_counts_the_grid_s_holes() {
    // A 3-column grid: (0, 0), (2, 0), (1, 1); cells 2, 4 and 6 are holes or past it.
    let places = [(0, 0), (2, 0), (1, 1)];
    let found: Vec<Option<usize>> = (1..=7).map(|n| numbered(&places, n)).collect();
    assert_eq!(
        found,
        [Some(0), None, Some(1), None, Some(2), None, None],
        "cells 1, 3 and 5"
    );
    assert_eq!(numbered(&places, 0), None);
}
