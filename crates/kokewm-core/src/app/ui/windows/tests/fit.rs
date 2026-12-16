// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan 4.11, C16-6; J-5816 (a)): a loop starts a unit that is not its first only if
//! the unit's estimated time fits what is left of the UI clock's share, and the units that wait
//! for it land: across eight windows that the loop lays out itself, every window's layout lands
//! within a bounded number of loops, and a window whose layout alone takes more than the share
//! lands as a loop's first unit while another window's results wait to be installed.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use koke_ui::WindowSize;

use super::{App, SIZE, wide};
use crate::app::ui::revision::UiRevisionId;
use crate::app::ui::test_support::{declare, window};
use crate::app::ui::ui_clock::fake::TickingCpu;
use crate::app::ui::ui_clock::{Spent, UI_SHARE, UiClock, UnitRates};
use crate::app::ui::windows::Ran;

/// Nodes beside the bar of the tree each window lays out in the loop: as many as the loop's
/// bounds let in (`koke_ui::limits::SYNC_LAYOUT_COST`; derived from them, J-5994).
fn boxes() -> u32 {
    (1..=koke_ui::limits::SYNC_LAYOUT_NODES as u32)
        .take_while(|n| {
            let tree = crate::app::ui::convert::tree(&wide(*n, 24)).expect("a tree");
            koke_ui::presence(&tree, koke_ui::Combination(0)).place == koke_ui::Place::Frame
        })
        .last()
        .expect("one box in the loop")
}

/// The loops each test runs.
const LOOPS: usize = 48;

/// A loop of `app`'s on a UI clock each of whose units takes `tick`, its units estimated by
/// what the loops before learned (`rates`).
fn run_learning(app: &mut App, rates: &mut UnitRates, tick: Duration) -> (Ran, Spent) {
    let mut ui = UiClock::with_rates(Rc::new(TickingCpu::new(tick)), *rates);
    let ran = app.ui.run_on(
        &app.clock,
        &mut ui,
        &app.worker,
        &koke_ui::FixedAdvance::default(),
    );
    *rates = ui.rates();
    (ran, ui.finish())
}

/// A window's size at loop `round`: a new one each loop.
fn resized(round: usize) -> WindowSize {
    WindowSize {
        width: SIZE.width + 1 + round as u32,
        ..SIZE
    }
}

/// How many loops each window waited at most for a new revision, over the loops `revisions`
/// saw (one entry a loop).
fn longest_waits(revisions: &[BTreeMap<u32, Option<UiRevisionId>>]) -> BTreeMap<u32, usize> {
    let mut waits: BTreeMap<u32, usize> = BTreeMap::new();
    let mut waiting: BTreeMap<u32, usize> = BTreeMap::new();
    for pair in revisions.windows(2) {
        for (n, now) in &pair[1] {
            let w = waiting.entry(*n).or_default();
            *w = if pair[0].get(n) == Some(now) {
                *w + 1
            } else {
                0
            };
            let most = waits.entry(*n).or_default();
            *most = (*most).max(*w + 1);
        }
    }
    waits
}

/// Eight windows each lay out a tree in the loop that takes 320 µs: a loop lays out one (a second
/// would end past the 500 µs share; J-5593's rule started it at 320 µs), every loop stays within
/// the share, and every window's layout lands within eight loops (the windows take turns).
#[test]
fn eight_windows_laid_out_in_the_loop_take_turns_within_the_share() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(boxes(), 20)))]);
    for n in 1..=8 {
        app.map(n);
    }
    app.run();
    assert!(
        (1..=8).all(|n| app.top(n) == Some(20)),
        "every window on its tree"
    );
    let tick = Duration::from_micros(320);
    let mut rates = UnitRates::default();
    let mut revisions = Vec::new();
    let mut deferred = 0;
    for round in 0..LOOPS {
        for n in 1..=8 {
            app.ui.resized(window(n), resized(round));
        }
        let (ran, spent) = run_learning(&mut app, &mut rates, tick);
        assert!(
            spent.used <= UI_SHARE,
            "loop {round}: {spent:?} (published {:?})",
            ran.published
        );
        assert_eq!(spent.units, 1, "loop {round}: one layout");
        deferred += spent.deferred;
        revisions.push((1..=8).map(|n| (n, app.id(n))).collect());
    }
    assert!(
        deferred >= LOOPS,
        "the second layout waited every loop: {deferred}"
    );
    for (n, waited) in longest_waits(&revisions) {
        assert!(
            waited <= 8,
            "window {n} waited {waited} loops for its layout"
        );
    }
}

/// A window whose layout alone takes 600 µs (past the share) lands as a loop's first unit while
/// another window's results keep coming to be installed (each also 600 µs): the two take turns,
/// neither waiting more than a few loops.
#[test]
fn a_layout_past_the_share_lands_as_a_loop_s_first_unit_beside_installs() {
    let mut app = App::new();
    app.batch(&[
        declare(1, 1, Some(super::with_match(wide(300, 20), "large"))),
        declare(2, 1, Some(super::with_match(wide(boxes(), 24), "loop"))),
    ]);
    app.map_as(1, "large", true);
    app.ui.policy_sees(window(1));
    app.map_as(2, "loop", true);
    app.ui.policy_sees(window(2));
    app.run();
    app.worker.finish();
    app.run();
    assert_eq!((app.top(1), app.top(2)), (Some(20), Some(24)));
    let tick = Duration::from_micros(600);
    let mut rates = UnitRates::default();
    let mut revisions = Vec::new();
    for round in 0..LOOPS {
        for n in 1..=2 {
            app.ui.resized(window(n), resized(round));
        }
        let (_, spent) = run_learning(&mut app, &mut rates, tick);
        assert!(spent.units >= 1, "loop {round}: a unit ran");
        app.worker.finish();
        revisions.push((1..=2).map(|n| (n, app.id(n))).collect());
    }
    let waits = longest_waits(&revisions);
    assert!(waits[&2] <= 3, "the loop's window waited {waits:?}");
    assert!(waits[&1] <= 4, "the worker's window waited {waits:?}");
}

/// A window laid out again to what its lanes saw last (its size came back) costs the loop no
/// unit: the window after it still starts as the loop's first.
#[test]
fn a_relayout_that_changes_nothing_costs_no_unit() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(boxes(), 20)))]);
    app.map(1);
    app.map(2);
    app.run();
    let tick = Duration::from_micros(320);
    let mut rates = UnitRates::default();
    for n in 1..=2 {
        app.ui.resized(window(n), resized(1));
    }
    let (ran, _) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(
        ran.published,
        [window(1)],
        "the second waits for its estimate"
    );
    // The second's size comes back to what it shows; the first's changes again.
    app.ui.resized(window(2), SIZE);
    app.ui.resized(window(1), resized(2));
    let (ran, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(
        ran.published,
        [window(1)],
        "the first laid out, as the loop's first unit"
    );
    assert_eq!(spent.units, 1);
    let width = app
        .ui
        .revision(window(1))
        .map(|r| r.layout().window().width);
    assert_eq!(width, Some(resized(2).width));
}

/// J-5878: a loop takes at most `layouts::job::MAX_ESTIMATED_RUNS` estimated runs of the
/// worker's results to be asked for (each costs the main thread its handoff); the rest are let
/// go on the worker, and the results after the shapes came estimate them again.
#[test]
fn a_loop_takes_a_bounded_number_of_the_runs_the_worker_s_results_estimated() {
    use crate::app::ui::layouts::job::MAX_ESTIMATED_RUNS;
    use koke_policy::contract::ui::{UiContent, UiText};

    let mut texts = wide(300, 20);
    let client = texts.root.children.pop().expect("the client area");
    texts.root.children.extend((0..200).map(|i| {
        crate::app::ui::test_support::node(
            1_000 + i,
            UiContent::Text(UiText::Literal(format!("text {i}"))),
        )
    }));
    texts.root.children.push(client);
    let mut app = App::new();
    app.worker.estimating.set(true);
    app.batch(&[declare(1, 1, Some(texts))]);
    app.map_as(1, "a", true);
    app.map_as(2, "b", true);
    app.run();
    app.worker.finish();
    assert_eq!(
        app.worker.estimated_runs.get(),
        2 * 201,
        "every text estimated"
    );
    app.run();
    let asked = app.ui.take_estimated().len();
    assert_eq!(asked, MAX_ESTIMATED_RUNS, "the loop's bound");
}

/// The trees the tests use are where they say: the loop's in the loop, at a cost the seeds put
/// past the share, and the large one on the worker.
#[test]
fn the_fit_tests_trees_are_laid_out_where_they_say() {
    let loop_tree = crate::app::ui::convert::tree(&wide(boxes(), 20)).expect("a tree");
    let counted = koke_ui::presence(&loop_tree, koke_ui::Combination(0));
    assert_eq!(counted.place, koke_ui::Place::Frame);
    assert!(
        UnitRates::default().estimate(crate::app::ui::ui_clock::UnitKind::Layout, counted.cost)
            > UI_SHARE - Duration::from_micros(320),
        "a second one does not fit on the seeds: cost {}",
        counted.cost
    );
    let large = crate::app::ui::convert::tree(&wide(300, 20)).expect("a tree");
    assert_eq!(
        koke_ui::presence(&large, koke_ui::Combination(0)).place,
        koke_ui::Place::Worker
    );
}

/// J-5918 (i): a unit's estimate counts the work of the publication after it, not its windows:
/// with a publication's learned rate of 2 µs a unit of work, two windows of the loop's trees (each
/// publication about 80 units) leave no room for a second layout of 150 µs after the first
/// (150 + 150 + 2 × 80 × 2 µs is past the share), where a count of two windows would have.
#[test]
fn a_unit_s_estimate_counts_the_work_of_the_publication_after_it() {
    use crate::app::ui::ui_clock::UnitKind;
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(boxes(), 20)))]);
    for n in 1..=2 {
        app.map(n);
    }
    app.run();
    let cost = koke_ui::presence(
        app.ui.revision(window(1)).expect("shown").tree(),
        koke_ui::Combination(0),
    )
    .cost;
    let tick = Duration::from_micros(150);
    let mut rates = UnitRates::default();
    for _ in 0..crate::app::ui::ui_clock::rates::LEARNED_AFTER {
        rates.learn(UnitKind::Layout, cost, tick);
        rates.learn(UnitKind::Publication, 100, Duration::from_micros(200));
    }
    for n in 1..=2 {
        app.ui.resized(window(n), resized(0));
    }
    let (_, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(
        (spent.units, spent.deferred),
        (1, 1),
        "the second layout waits for the next loop: {spent:?}"
    );
}

/// J-6022 (J-5918 (i)): the publication after a unit counts every window the loop publishes,
/// those touched before the unit with the one it touches: with a publication's learned rate of
/// 2 µs a unit of work, two windows of the loop's trees (each publication about 64 units) after
/// layouts of 80 µs end past the share less its headroom (80 + 80 + 2 × 64 × 2 + 150 µs), where
/// the window laid out alone would not (80 + 80 + 64 × 2 + 150 µs).
#[test]
fn a_unit_s_estimate_counts_the_publications_of_the_windows_touched_before_it() {
    use crate::app::ui::ui_clock::{FIT_HEADROOM, UnitKind};
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(boxes(), 20)))]);
    for n in 1..=2 {
        app.map(n);
    }
    app.run();
    let revision = app.ui.revision(window(1)).expect("shown");
    let cost = koke_ui::presence(revision.tree(), koke_ui::Combination(0)).cost;
    let work = crate::app::ui::playback::publication_work(None, revision.looks().len());
    let tick = Duration::from_micros(80);
    let per_unit = Duration::from_micros(2);
    let both = 2 * tick + per_unit * (2 * work as u32) + FIT_HEADROOM;
    let alone = 2 * tick + per_unit * work as u32 + FIT_HEADROOM;
    assert!(alone <= UI_SHARE && both > UI_SHARE, "{alone:?} {both:?}");
    let mut rates = UnitRates::default();
    for _ in 0..crate::app::ui::ui_clock::rates::LEARNED_AFTER {
        rates.learn(UnitKind::Layout, cost, tick);
        rates.learn(UnitKind::Publication, 100, Duration::from_micros(200));
    }
    for n in 1..=2 {
        app.ui.resized(window(n), resized(0));
    }
    let (_, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(
        (spent.units, spent.deferred),
        (1, 1),
        "the second layout waits for the next loop: {spent:?}"
    );
}

/// Nodes beside the bar of the worker trees the publication-estimate tests draw: about the
/// most a host may declare.
const LARGE_BOXES: u32 = 4000;

/// Rates learned for the publication-estimate tests: an install of `nodes` nodes and a layout of
/// the loop's tree each `tick`, a publication 0.5 µs a unit of work.
fn learned_rates(app: &App, loop_window: u32, nodes: usize, tick: Duration) -> UnitRates {
    use crate::app::ui::ui_clock::UnitKind;
    let cost = koke_ui::presence(
        app.ui.revision(window(loop_window)).expect("shown").tree(),
        koke_ui::Combination(0),
    )
    .cost;
    let mut rates = UnitRates::default();
    for _ in 0..crate::app::ui::ui_clock::rates::LEARNED_AFTER {
        rates.learn(UnitKind::Install, nodes, tick);
        rates.learn(UnitKind::Layout, cost, tick);
        rates.learn(UnitKind::Publication, 100, Duration::from_micros(50));
    }
    rates
}

/// Two windows of a large worker tree and a window of the loop's, each on its tree.
fn large_and_loop_windows() -> App {
    let mut app = App::new();
    app.batch(&[
        declare(
            1,
            1,
            Some(super::with_match(wide(LARGE_BOXES, 20), "large")),
        ),
        declare(2, 1, Some(super::with_match(wide(boxes(), 24), "loop"))),
    ]);
    for (n, app_id) in [(1, "large"), (2, "large"), (3, "loop")] {
        app.map_as(n, app_id, true);
        app.ui.policy_sees(window(n));
    }
    app.run();
    app.worker.finish();
    app.run();
    assert_eq!(
        (app.top(1), app.top(2), app.top(3)),
        (Some(20), Some(20), Some(24))
    );
    app
}

/// L1-1 (J-6004, J-6014): a window's first publication of a large tree walks its nodes on the
/// main loop (the playback's first decoration, the draw path's and the pins' new tree): the
/// installs after the first count that walk, so that two windows' first results of a
/// 4000-node tree land in two loops, not one.
#[test]
fn the_first_installs_of_a_large_tree_count_their_walk_and_spread_across_loops() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(LARGE_BOXES, 20)))]);
    app.map(1);
    app.map(2);
    app.run();
    app.worker.finish();
    let nodes = LARGE_BOXES as usize + 3;
    let tick = Duration::from_micros(80);
    let mut rates = UnitRates::default();
    for _ in 0..crate::app::ui::ui_clock::rates::LEARNED_AFTER {
        rates.learn(crate::app::ui::ui_clock::UnitKind::Install, nodes, tick);
        rates.learn(
            crate::app::ui::ui_clock::UnitKind::Publication,
            100,
            Duration::from_micros(50),
        );
    }
    let (ran, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(ran.published, [window(1)], "{spent:?}");
    assert_eq!((spent.units, spent.deferred), (1, 1), "{spent:?}");
    let (ran, _) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(ran.published, [window(2)]);
}

/// L1-1: a redeclared large tree (a new tree, equal to the one shown) is published over the
/// revision of the old one, whose looks it moves nothing of; its publication still walks the
/// new tree on the main loop (the draw path's and the pins'), and the installs after the first
/// count that walk.
#[test]
fn the_installs_of_a_redeclared_large_tree_count_their_walk_and_spread_across_loops() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(LARGE_BOXES, 20)))]);
    app.map(1);
    app.map(2);
    app.run();
    app.worker.finish();
    app.run();
    assert_eq!((app.top(1), app.top(2)), (Some(20), Some(20)));
    for n in 1..=2 {
        let _ = app.ui.take_prepared(window(n));
    }
    app.batch(&[declare(1, 2, Some(wide(LARGE_BOXES, 20)))]);
    app.run();
    app.worker.finish();
    let nodes = LARGE_BOXES as usize + 3;
    let tick = Duration::from_micros(80);
    let mut rates = UnitRates::default();
    for _ in 0..crate::app::ui::ui_clock::rates::LEARNED_AFTER {
        rates.learn(crate::app::ui::ui_clock::UnitKind::Install, nodes, tick);
        rates.learn(
            crate::app::ui::ui_clock::UnitKind::Publication,
            100,
            Duration::from_micros(50),
        );
    }
    let (ran, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(ran.published.len(), 1, "{spent:?}");
    assert_eq!((spent.units, spent.deferred), (1, 1), "{spent:?}");
}

/// L2-4: a window touched in a loop that publishes nothing of it (its configure's layout
/// installed on the configured lane before the commit) charges the units after it no
/// publication: a 4000-node window's revision, at about 1,000 units of 0.5 µs, would leave the
/// loop's window no room for its layout after the install.
#[test]
fn a_window_touched_without_a_publication_charges_the_units_after_it_none() {
    let mut app = large_and_loop_windows();
    for n in 1..=2 {
        let _ = app.ui.take_prepared(window(n));
    }
    app.configure(
        1,
        crate::app::ui::atoms::WindowStates {
            maximized: true,
            ..Default::default()
        },
        5,
    );
    app.run();
    assert_eq!(
        app.worker.requests(),
        1,
        "the configure's layout on its way"
    );
    app.worker.finish();
    let tick = Duration::from_micros(80);
    let mut rates = learned_rates(&app, 3, LARGE_BOXES as usize + 3, tick);
    app.ui.resized(window(3), resized(0));
    let (ran, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(ran.published, [window(3)], "{spent:?}");
    assert_eq!(app.top(1), Some(20), "the configure not committed");
    assert_eq!((spent.units, spent.deferred), (2, 0), "{spent:?}");
}

/// L1-2 (J-5925): a window of the loop's tree resized while its configure waits lays out its two
/// lanes as two units: the configured lane, whose layout does not fit after the now lane's, waits
/// for the next loop as a later unit (and lands there), where both lanes were one unit of twice
/// the time.
#[test]
fn a_configure_s_two_lanes_are_two_units_and_the_second_may_wait() {
    use crate::app::ui::ui_clock::UnitKind;
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(boxes(), 24)))]);
    app.map(1);
    app.run();
    assert_eq!(app.top(1), Some(24));
    let cost = koke_ui::presence(
        app.ui.revision(window(1)).expect("shown").tree(),
        koke_ui::Combination(0),
    )
    .cost;
    let tick = Duration::from_micros(200);
    let mut rates = UnitRates::default();
    for _ in 0..crate::app::ui::ui_clock::rates::LEARNED_AFTER {
        rates.learn(UnitKind::Layout, cost, tick);
        rates.learn(UnitKind::Publication, 100, Duration::from_micros(10));
    }
    app.configure(
        1,
        crate::app::ui::atoms::WindowStates {
            maximized: true,
            ..Default::default()
        },
        5,
    );
    app.ui.resized(window(1), resized(0));
    let (ran, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(
        (spent.units, spent.deferred),
        (1, 1),
        "the now lane alone: {spent:?}"
    );
    assert_eq!(ran.published, [window(1)], "the resize shows");
    assert!(spent.used <= UI_SHARE, "{spent:?}");
    let (_, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(
        (spent.units, spent.deferred),
        (1, 0),
        "the configured lane: {spent:?}"
    );
    app.ui.committed(window(1), 5);
    let (ran, _) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(ran.published, [window(1)]);
    assert_eq!(app.top(1), Some(0), "the maximized revision");
}

/// Two large windows of a tree redeclared (a new, equal one) while each waits for its configure:
/// the configured lanes' results are on the worker's (the now lanes' too), the configures not
/// committed.
fn redeclared_while_configures_wait() -> App {
    let mut app = large_and_loop_windows();
    app.batch(&[declare(
        1,
        2,
        Some(super::with_match(wide(LARGE_BOXES, 20), "large")),
    )]);
    for n in 1..=2 {
        app.configure(
            n,
            crate::app::ui::atoms::WindowStates {
                maximized: true,
                ..Default::default()
            },
            5,
        );
    }
    app.run();
    app.worker.finish();
    app
}

/// L2-4: a configured lane's install before its configure ends publishes nothing this loop: the
/// second of two such installs of a new 4000-node tree (about 1,000 units of 0.5 µs, would it
/// publish) charges no publication, and both land in one loop.
#[test]
fn a_configured_install_before_its_configure_ends_charges_no_publication() {
    let mut app = redeclared_while_configures_wait();
    let tick = Duration::from_micros(80);
    let mut rates = learned_rates(&app, 3, LARGE_BOXES as usize + 3, tick);
    let (_, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(spent.counts.install, 2, "both configured lanes: {spent:?}");
    assert_eq!(
        (app.top(1), app.top(2)),
        (Some(20), Some(20)),
        "not committed"
    );
}

/// L2-4 (AFX verify): a configured lane's install in the loop its configure times out is
/// published in that loop (the deadline ends the wait before the windows are laid out): the
/// second of two such installs of a new 4000-node tree counts its own publication and the
/// first's, and waits for the next loop rather than overrunning the share.
#[test]
fn a_configured_install_in_the_loop_its_configure_times_out_charges_its_publication() {
    let mut app = redeclared_while_configures_wait();
    let tick = Duration::from_micros(80);
    let mut rates = learned_rates(&app, 3, LARGE_BOXES as usize + 3, tick);
    app.clock
        .advance(crate::wm::txn::TIMEOUT + Duration::from_millis(1));
    let (_, spent) = run_learning(&mut app, &mut rates, tick);
    assert_eq!(spent.counts.install, 1, "the first alone: {spent:?}");
    assert!(spent.deferred >= 1, "{spent:?}");
    let (_, spent) = run_learning(&mut app, &mut rates, tick);
    assert!(spent.counts.install >= 1, "the second next loop: {spent:?}");
}
