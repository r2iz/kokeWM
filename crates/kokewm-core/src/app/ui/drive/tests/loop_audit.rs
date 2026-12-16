// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan C16-6): the decorations as `State` drives them with the real layout worker, its
//! work counted across the two threads (`revision::RevisionAudit`): over many loops of resizes
//! and hovers of a window drawing a tree the worker builds, the main thread selects, lays out,
//! scenes and hit-tables none of it, and the revisions it releases are dropped on the worker's
//! thread; and the loop's UI clock, which the installs, the loop's layouts and the publication
//! share, is read loop by loop.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_ui::limits::MAX_NODES;
use koke_ui::{NodeId, UiPoint};

use super::{only_window, ssd_toplevel, white};
use crate::app::ui::revision::RevisionAudit;
use crate::app::ui::revision::audit::{On, Work};
use crate::app::ui::test_support::largest::{Dress, HOVERED, largest};
use crate::app::ui::ui_clock::UI_SHARE;
use crate::app::ui::ui_clock::fake::TickingCpu;
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

/// The loops of resizes and hovers.
const LOOPS: usize = 48;

/// A window with no host, drawing kokeWM's own tree `tree`.
pub(super) fn own_window(tree: koke_ui::Tree) -> (Fixture, TestClient, ClientToplevel, WindowId) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().set_own_decoration(Some(Arc::new(tree)));
    let mut client = fixture.connect().expect("a client");
    let toplevel = ssd_toplevel(&mut client, "t");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, white(64, 48))
        .expect("mapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    let id = only_window(&fixture);
    (fixture, client, toplevel, id)
}

/// One loop of the fixture's (a pump round: dispatch, the decorations' work).
pub(super) fn one_loop(fixture: &mut Fixture, client: &mut TestClient) {
    let mut rounds = 0;
    fixture
        .pump_until(&mut [client], |_, _| {
            rounds += 1;
            rounds > 1
        })
        .expect("a loop");
}

/// Loops (the worker given time between them) until `done` holds.
pub(super) fn loop_until(
    fixture: &mut Fixture,
    client: &mut TestClient,
    what: &str,
    done: impl Fn(&Fixture) -> bool,
) {
    for _ in 0..2000 {
        if done(fixture) {
            return;
        }
        one_loop(fixture, client);
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("never: {what}");
}

/// Whether window `id` shows the tree of the worker (a revision of [`MAX_NODES`] nodes) of
/// `width`, with the pointer on `hovered`'s nodes.
fn shows(fixture: &Fixture, id: WindowId, width: f64, hovered: bool) -> bool {
    let state = fixture.state();
    let Some(revision) = state.decoration_revision(id) else {
        return false;
    };
    let pointer = state.ui.windows.pointer_state(id).unwrap_or_default();
    revision.tree().len() == MAX_NODES
        && revision.layout().window().width == width as u32
        && pointer.hovered.is_empty() != hovered
        && revision.selection().is_of(
            revision.tree(),
            koke_ui::Combination(revision.combination()),
            &pointer,
        )
}

/// The middle of the hovered leaf in window `id`'s revision.
fn on_the_leaf(fixture: &Fixture, id: WindowId) -> UiPoint {
    let revision = fixture.state().decoration_revision(id).expect("shown");
    let frame = revision
        .layout()
        .get(NodeId(HOVERED[0]))
        .expect("laid out")
        .frame;
    UiPoint::new(
        frame.left() + frame.width() / 2.0,
        frame.top() + frame.height() / 2.0,
    )
}

/// Over [`LOOPS`] loops of a window's resizes, with the pointer moved onto the tree's hovered
/// leaf and off it every 8 loops, the worker builds every revision of the tree (the main
/// thread builds none of it) and the revisions the loop released are dropped on the worker's
/// thread (none on the main thread, once the worker runs: before it, J-5720's table says they
/// go at once).
#[test]
fn over_many_loops_the_main_thread_builds_no_worker_tree_and_drops_no_revision() {
    let audit = RevisionAudit::begin();
    let (mut fixture, mut client, toplevel, id) = own_window(largest(Dress::Styled));
    loop_until(&mut fixture, &mut client, "the worker's tree", |f| {
        shows(f, id, 64.0, false)
    });
    let dropped_before = audit.dropped(On::Loop);
    let built_before = audit.did(Work::Layout, On::Worker, On::Worker);
    let mut hovered = false;
    for round in 0..LOOPS {
        let width = 64 + (round % 3) as i32;
        client
            .attach_shm(toplevel, white(width, 48))
            .expect("a resize");
        if round.is_multiple_of(8) {
            hovered = !hovered;
            let at = hovered.then(|| on_the_leaf(&fixture, id));
            fixture.state_mut().hover_decoration_at(id, at);
        }
        one_loop(&mut fixture, &mut client);
        std::thread::sleep(Duration::from_millis(1));
    }
    let width = 64.0 + ((LOOPS - 1) % 3) as f64;
    loop_until(&mut fixture, &mut client, "the last size", |f| {
        shows(f, id, width, hovered)
    });
    // J-5922, J-5918 (ii): what each publication of the worker's tree moves (the hover's
    // retargets) was worked out on the worker; the loop only applied it.
    assert_eq!(
        audit.did(Work::Retarget, On::Loop, On::Worker),
        0,
        "the loop worked out a worker tree's retargets"
    );
    assert!(
        audit.did(Work::Retarget, On::Worker, On::Worker) > 0,
        "the worker worked out the hover's retargets"
    );
    // The revisions released by the last loop go to the worker at its end.
    one_loop(&mut fixture, &mut client);
    std::thread::sleep(Duration::from_millis(50));

    assert_eq!(
        audit.loop_built_worker_trees(),
        0,
        "the main thread built none of the worker's tree"
    );
    // The worker coalesces a lane's requests while it builds (a debug build's builds take
    // longer than a loop): it built at least the last size and the hovers' selections.
    assert!(
        audit.did(Work::Layout, On::Worker, On::Worker) > built_before,
        "the worker built the resizes"
    );
    assert!(
        audit.did(Work::Selection, On::Worker, On::Worker) >= 2,
        "the hovers selected anew on the worker"
    );
    assert_eq!(
        audit.dropped(On::Loop),
        dropped_before,
        "no released revision dropped on the main thread"
    );
    assert!(audit.dropped(On::Worker) > 0, "dropped on the worker");
}

/// m7-plan 4.11, C16-1, C16-6: a loop's layouts and its publication share its one UI clock: on a
/// clock of 300 µs a unit, a loop lays out two windows (the second starts at 300 µs, within the
/// 500 µs share), the third waits for the next loop, and the publication of the two is one more
/// unit; on a clock of 600 µs a unit, only the loop's first unit starts past the share (one
/// layout a loop, and the publication that cannot wait), and each such loop is an exception the
/// measurements read.
#[test]
fn a_loop_s_layouts_and_publication_share_its_ui_clock_and_only_its_first_unit_is_free() {
    let small =
        crate::app::ui::convert::tree(&crate::app::ui::test_support::bar(20)).expect("a tree");
    let (mut fixture, mut client, _toplevel, _) = own_window(small.clone());
    let mut others = Vec::new();
    for _ in 0..2 {
        let toplevel = ssd_toplevel(&mut client, "t");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(toplevel, white(64, 48))
            .expect("mapped");
        fixture.settle(&mut [&mut client]).expect("settled");
        others.push(toplevel);
    }
    let relayout = |fixture: &mut Fixture, tick_us: u64| {
        fixture
            .state_mut()
            .set_decoration_cpu(Rc::new(TickingCpu::new(Duration::from_micros(tick_us))));
        let tree = Arc::new(small.clone());
        fixture.state_mut().set_own_decoration(Some(tree));
    };

    relayout(&mut fixture, 300);
    let exceptions = fixture.state().decoration_clock_exceptions();
    one_loop(&mut fixture, &mut client);
    let spent = fixture.state().decoration_clock_last().expect("a loop ran");
    assert_eq!(spent.units, 3, "two layouts and the publication: {spent:?}");
    assert_eq!(spent.used, Duration::from_micros(900));
    one_loop(&mut fixture, &mut client);
    let spent = fixture.state().decoration_clock_last().expect("a loop ran");
    assert_eq!(
        spent.units, 2,
        "the third layout and its publication: {spent:?}"
    );
    assert_eq!(
        fixture.state().decoration_clock_exceptions(),
        exceptions,
        "no unit alone over the share"
    );

    relayout(&mut fixture, 600);
    for n in 1..=3 {
        one_loop(&mut fixture, &mut client);
        let spent = fixture.state().decoration_clock_last().expect("a loop ran");
        assert_eq!(
            spent.units, 2,
            "loop {n}: one layout, the loop's first unit, and the publication: {spent:?}"
        );
        assert!(spent.overran.is_some_and(|unit| unit > UI_SHARE));
        assert_eq!(
            fixture.state().decoration_clock_exceptions(),
            exceptions + n,
            "loop {n}: counted"
        );
    }
}

/// J-5721, J-5801 (C16-6's audit): a tree that only a lane's proposal held when the window's
/// images were pinned again (a publication of the window, or the loop's settle at the end of a
/// fade: `follow_decoration_fades`) stays in the window's pins after the lane lets go of it; when
/// the next publication pins the window anew, that last reference goes with the released
/// revisions to the worker, not on the main thread.
#[test]
fn a_tree_the_pins_held_past_its_proposal_ends_off_the_main_thread() {
    use crate::app::ui::test_support::largest::largest_loop_tree;
    let audit = RevisionAudit::begin();
    let nodes = largest_loop_tree().len();
    let (mut fixture, mut client, _toplevel, id) = own_window(largest_loop_tree());
    loop_until(&mut fixture, &mut client, "the loop's tree", |f| {
        f.state()
            .decoration_revision(id)
            .is_some_and(|r| r.tree().len() == nodes)
    });

    // A large tree declared: the window's lane proposes it, its job on the worker. Before it
    // lands, the window's images are pinned again (a fade of the window ends: the settle's call).
    let second = Arc::new(largest(Dress::Crowded));
    let watched = Arc::downgrade(&second);
    fixture.state_mut().set_own_decoration(Some(second));
    one_loop(&mut fixture, &mut client);
    let now = koke_time::Clock::now(&fixture.state().clock);
    fixture.state_mut().follow_decoration_fades(id, now);
    let pinned = |f: &Fixture| {
        f.state().ui.pins.get(&id).is_some_and(|p| {
            p.trees
                .iter()
                .any(|t| std::ptr::eq(Arc::as_ptr(t.arc()), watched.as_ptr()))
        })
    };
    assert!(pinned(&fixture), "the proposal's tree is pinned");

    // Declared again before the second tree's layout landed: its lane lets go of it, and the
    // third tree's publication pins the window anew.
    let third = Arc::new(largest(Dress::Bare));
    let third_at = Arc::as_ptr(&third);
    fixture.state_mut().set_own_decoration(Some(third));
    let shows_third = |f: &Fixture| {
        f.state()
            .decoration_revision(id)
            .is_some_and(|r| std::ptr::eq(r.tree(), third_at))
    };
    loop_until(
        &mut fixture,
        &mut client,
        "the pins hold the second alone",
        |f| watched.strong_count() == 1 || shows_third(f),
    );
    assert!(
        watched.strong_count() == 1 && pinned(&fixture),
        "the main thread's pins hold the second tree's last reference"
    );
    loop_until(&mut fixture, &mut client, "the third tree", |f| {
        f.state()
            .decoration_revision(id)
            .is_some_and(|r| std::ptr::eq(r.tree(), third_at))
    });
    loop_until(&mut fixture, &mut client, "the second tree dropped", |_| {
        watched.strong_count() == 0
    });
    assert!(!pinned(&fixture), "pinned no more");
    assert_eq!(
        audit.large_trees_dropped(On::Loop),
        0,
        "no large tree's last drop on the main thread"
    );
    assert_eq!(
        audit.large_trees_dropped(On::Worker),
        1,
        "the second tree's last reference (the pins') dropped on the worker"
    );
}
