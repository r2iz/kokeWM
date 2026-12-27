// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan C16-6): the invariants of the C16-6 row the earlier tests left to trees the loop
//! builds, on a tree the worker builds (a held tree's deadline, a rebuild's answer, a remeasure,
//! kokeWM's own tree after a give-up), and the hover layer of the revision shown at every loop
//! in between (round 2's parity checker saw the tests look at the pointer state and the atoms
//! only), and two end paths of such a tree: the worker's restart during a configure, and a
//! give-up while its layout is on the worker. Every one runs on [`App`], whose audit holds that
//! the loop built none of these trees.

use std::time::Duration;

use koke_policy::contract::UiSlotId;
use koke_policy::contract::ui::{UiContent, UiDecoration, UiStyle};
use koke_ui::{NodeId, UiPoint};

use super::{
    App, MAXIMIZED, SIZE, bar_opacity, declare, node, opaque_bar, patch, rebuilt_bar, wide, window,
};
use crate::app::ui::atoms::WindowStates;
use crate::app::ui::revision::audit::{On, Work};
use crate::app::ui::test_support::largest::{Dress, largest};

/// [`rebuilt_bar`] and `n` boxes between the bar and the client area: a tree the worker builds
/// whose rebuild notices go out.
fn wide_rebuilt(n: u32, top: u32) -> UiDecoration {
    let mut d = rebuilt_bar(top);
    let client = d.root.children.pop().expect("the client area");
    d.root
        .children
        .extend((0..n).map(|i| node(100 + i, UiContent::Box)));
    d.root.children.push(client);
    d
}

/// A loop, the worker's builds, and the loop that takes them.
fn settle(app: &mut App) -> Vec<crate::wm::WindowId> {
    app.run();
    app.worker.finish();
    app.run().published
}

/// How many layouts the worker's side made of trees it builds.
fn worker_layouts(app: &App) -> usize {
    app.audit.did(Work::Layout, On::Worker, On::Worker)
}

/// A window's diff held over a redeclaration of its slot goes a second later without its
/// answer, its tree built on the worker each time.
#[test]
fn a_large_tree_s_held_previous_tree_goes_after_a_second() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide_rebuilt(300, 20)))]);
    app.map(1);
    assert_eq!(settle(&mut app), [window(1)]);
    app.flush();
    app.batch(&[patch(1, 1, Some(1), Some(1), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 1, true);
    assert_eq!(settle(&mut app), [window(1)], "the window's diff");
    app.batch(&[declare(1, 2, Some(wide_rebuilt(300, 20)))]);
    settle(&mut app);
    assert_eq!(bar_opacity(&app, 1), Some(1.0), "the diff held");
    app.clock.advance(Duration::from_millis(999));
    settle(&mut app);
    assert_eq!(bar_opacity(&app, 1), Some(1.0));
    let before = worker_layouts(&app);
    app.clock.advance(Duration::from_millis(1));
    assert_eq!(settle(&mut app), [window(1)]);
    assert_eq!(bar_opacity(&app, 1), None, "a second without an answer");
    assert!(worker_layouts(&app) > before, "built on the worker");
}

/// A rebuild's answer (a window's diff) of a tree the worker builds is built there and shown.
#[test]
fn a_large_tree_s_rebuild_answer_is_built_on_the_worker() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide_rebuilt(300, 20)))]);
    app.map(1);
    settle(&mut app);
    assert_eq!(app.flush(), 1, "the notice of its first build");
    app.ui.focus(window(1), true);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 1, true);
    assert_eq!(app.flush(), 1, "the focus's notice");
    let before = worker_layouts(&app);
    app.batch(&[patch(1, 1, Some(1), Some(2), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 2, true);
    let ran = app.run();
    assert_eq!(ran.published, [], "the answer waits for the worker");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(bar_opacity(&app, 1), Some(1.0), "the answer shown");
    assert!(worker_layouts(&app) > before);
}

/// New measures lay a tree the worker builds out again there: a new revision, though nothing
/// else changed.
#[test]
fn remeasure_lays_a_large_tree_out_again_on_the_worker() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    settle(&mut app);
    let shown = app.id(1);
    assert_eq!(app.run().published, [], "nothing changed");
    app.ui.remeasure(window(1));
    let ran = app.run();
    assert_eq!(ran.published, [], "it waits for the worker");
    assert_eq!(app.worker.requests(), 1);
    assert_eq!(app.id(1), shown, "the revision shown stays meanwhile");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_ne!(app.id(1), shown, "a new revision");
}

/// After the host gave up (its slots forgotten), the windows draw kokeWM's own tree; one the
/// worker builds is built there, the window keeping what it showed until it comes.
#[test]
fn kokewm_s_own_large_tree_after_a_give_up_is_built_on_the_worker() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(super::bar(20)))]);
    app.map(1);
    assert_eq!(
        app.run().published,
        [window(1)],
        "the host's tree, in the loop"
    );
    let shown = app.id(1);
    app.ui
        .set_own(Some(std::sync::Arc::new(largest(Dress::Styled))));
    app.batch(&[declare(1, 2, None)]);
    let ran = app.run();
    assert_eq!(ran.published, [], "kokeWM's own tree waits for the worker");
    assert_eq!(ran.configures, [window(1)], "its insets are configured");
    assert_eq!(app.id(1), shown, "what it showed meanwhile");
    let now = app.now();
    app.ui.configured(window(1), 9, now);
    app.ui.committed(window(1), 9);
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    let revision = app.ui.revision(window(1)).expect("decorated");
    assert_eq!(revision.tree().len(), koke_ui::limits::MAX_NODES);
    assert!(app.audit.did(Work::Layout, On::Worker, On::Worker) > 0);
}

/// A tree the worker builds whose bar has a hover layer (opacity 0.5).
fn hovered_wide() -> UiDecoration {
    let mut d = wide(300, 20);
    d.root.children[0].hover = Some(UiStyle {
        opacity: Some(0.5),
        ..UiStyle::default()
    });
    d
}

/// The bar's opacity in the revision shown: 0.5 under its hover layer.
fn bar_look(app: &App) -> f32 {
    app.ui
        .revision(window(1))
        .and_then(|r| r.looks().get(&NodeId(2)).map(|l| l.opacity))
        .expect("the bar shown")
}

/// Whether the revision shown was selected with the pointer on the nodes it is on now.
fn selected_with_the_pointer(app: &App) -> bool {
    let shown = app.ui.revision(window(1)).expect("decorated");
    let pointer = app.ui.pointer_state(window(1)).expect("mapped");
    shown.selection().is_of(
        shown.tree(),
        koke_ui::Combination(shown.combination()),
        &pointer,
    )
}

const SNAPPED: WindowStates = WindowStates {
    maximized: false,
    fullscreen: false,
    snapped_left: true,
    snapped_right: false,
    snapped_top: false,
    snapped_bottom: false,
};

/// The hover layer of the revision shown, at every loop in between: once the hovered revision
/// shows, every later loop's revision draws the bar under the layer while the pointer stays
/// (across a configure, its commit, a title and a resize, the worker's results late), and once
/// the pointer left and the revision without it shows, no later loop draws the layer again.
/// Each shows at the loop that takes the worker's first result after the pointer moved, not
/// later (a hover that waited for the next configure or resize would pass the rest).
#[test]
fn the_revision_shown_keeps_the_hover_layer_at_every_loop_in_between() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(hovered_wide()))]);
    app.map(1);
    settle(&mut app);
    assert_eq!(bar_look(&app), 1.0);
    assert!(
        app.ui
            .pointer_motion(window(1), Some(UiPoint::new(10.0, 10.0).into()))
    );
    // Loop by loop: what happens before the loop, whether the worker finishes after it.
    type Step = (&'static str, fn(&mut App), bool);
    let steps: [Step; 9] = [
        ("the hover's request", |_| {}, true),
        ("the hovered revision", |_| {}, false),
        ("a configure", |app| app.configure(1, SNAPPED, 5), false),
        ("its tree on its way", |_| {}, true),
        (
            "a title",
            |app| app.ui.set_title(window(1), "another"),
            true,
        ),
        ("the commit", |app| app.ui.committed(window(1), 5), false),
        ("asked again", |_| {}, true),
        (
            "a resize",
            |app| {
                app.ui
                    .resized(window(1), koke_ui::WindowSize { width: 320, ..SIZE });
            },
            true,
        ),
        ("settled", |_| {}, false),
    ];
    let mut seen = None;
    for (step, (what, before, finish)) in steps.into_iter().enumerate() {
        before(&mut app);
        app.run();
        if seen.is_none() && bar_look(&app) == 0.5 {
            seen = Some(step);
        }
        if seen.is_some() {
            assert_eq!(bar_look(&app), 0.5, "{what}: the hover layer drawn");
            assert!(selected_with_the_pointer(&app), "{what}");
        }
        if finish {
            app.worker.finish();
        }
    }
    assert_eq!(
        seen,
        Some(1),
        "the hovered revision showed at the loop after the worker built it"
    );

    app.ui.pointer_motion(window(1), None);
    let mut left = None;
    for round in 0..6 {
        if round == 2 {
            app.configure(1, WindowStates::default(), 6);
        }
        if round == 3 {
            app.ui.committed(window(1), 6);
        }
        app.run();
        if left.is_none() && bar_look(&app) == 1.0 {
            left = Some(round);
        }
        if left.is_some() {
            assert_eq!(bar_look(&app), 1.0, "round {round}: no hover layer again");
        }
        app.worker.finish();
    }
    assert_eq!(
        left,
        Some(1),
        "the revision without the hover showed at the loop after the worker built it"
    );
}

/// m7-plan C16-6's end paths: the layout worker's thread ends while a configure's layout of a
/// tree the worker builds is on its way, before its commit and after it (`WorkerRunner::follow`
/// starts another, what waited gone: `UiWindows::worker_restarted`): the window asks the new
/// worker again, and the configure settles on the configured revision after its commit.
#[test]
fn a_worker_restart_during_a_configure_asks_again_and_the_configure_settles() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    settle(&mut app);
    assert_eq!(app.top(1), Some(20));

    app.configure(1, MAXIMIZED, 5);
    app.run();
    assert_eq!(
        app.worker.requests(),
        1,
        "the configure's layout on its way"
    );
    app.worker.restart();
    app.ui.worker_restarted();
    assert_eq!(app.run().published, []);
    assert!(app.worker.requests() >= 1, "asked again of the new worker");
    app.ui.committed(window(1), 5);
    assert_eq!(app.run().published, [], "committed, its layout on its way");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(0), "the maximized revision");

    app.configure(1, WindowStates::default(), 6);
    app.run();
    app.ui.committed(window(1), 6);
    app.run();
    assert_eq!(app.worker.requests(), 1, "the restore's layout on its way");
    app.worker.restart();
    app.ui.worker_restarted();
    app.run();
    assert!(app.worker.requests() >= 1, "asked again after the commit");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(20), "the restored revision");
}

/// m7-plan C16-6's end paths: the host gives up while a resize's layout of its tree, one the
/// worker builds, is on the worker. kokeWM's own tree (the loop's) has insets of its own, so it
/// waits on the configured lane for its configure's commit, and the now lane draws the host's
/// tree until then: the late result is its answer (the window resized, as M6's loop would have
/// drawn it). Once the commit comes the own tree shows, and nothing of the host's after it.
#[test]
fn a_give_up_while_a_large_tree_is_on_the_worker_draws_it_until_the_own_tree_s_commit() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    settle(&mut app);
    let host_nodes = app.ui.revision(window(1)).expect("decorated").tree().len();
    app.ui
        .resized(window(1), koke_ui::WindowSize { width: 300, ..SIZE });
    app.run();
    assert_eq!(app.worker.requests(), 1, "the resize's layout on its way");
    let own = crate::app::ui::convert::tree(&super::bar(30)).expect("a tree");
    let own_nodes = own.len();
    app.ui.set_own(Some(std::sync::Arc::new(own)));
    app.batch(&[declare(1, 2, None)]);
    let ran = app.run();
    assert_eq!(
        ran.configures,
        [window(1)],
        "the own tree's insets configured"
    );
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)], "the late result");
    let shown = app.ui.revision(window(1)).expect("decorated");
    assert_eq!(
        (shown.tree().len(), shown.layout().window().width),
        (host_nodes, 300),
        "the host's tree, resized, until the commit"
    );
    assert_eq!(app.top(1), Some(20));
    let now = app.now();
    app.ui.configured(window(1), 9, now);
    app.ui.committed(window(1), 9);
    assert_eq!(app.run().published, [window(1)]);
    let shown = app.ui.revision(window(1)).expect("decorated");
    assert_eq!(shown.tree().len(), own_nodes, "kokeWM's own tree");
    assert_eq!(app.top(1), Some(30));
    app.worker.finish();
    assert_eq!(app.run().published, [], "nothing of the host's comes after");
    assert_eq!(app.top(1), Some(30));
}

/// Window 1's width as its shown revision was laid out.
fn shown_width(app: &App) -> u32 {
    app.ui
        .revision(window(1))
        .map(|r| r.layout().window().width)
        .expect("decorated")
}

/// CX1-2: a window resized every loop while the worker's job for it takes longer than the loops
/// between (the worker takes a request as soon as it is free and finishes it four loops later)
/// shows each result it waited for, a new revision within a few loops of each, and once the
/// resizes stop its last size.
#[test]
fn a_window_resized_every_loop_while_its_job_runs_shows_the_results_it_waited_for() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    settle(&mut app);
    let mut width = SIZE.width;
    let mut publications = Vec::new();
    let mut started: Option<usize> = None;
    for round in 0..32 {
        width += 1;
        app.ui
            .resized(window(1), koke_ui::WindowSize { width, ..SIZE });
        if !app.run().published.is_empty() {
            publications.push(round);
        }
        if started.is_some_and(|at| round - at >= 3) {
            app.worker.finish_started();
            started = None;
        }
        if started.is_none() && app.worker.requests() > 0 {
            app.worker.start();
            started = Some(round);
        }
    }
    assert!(
        publications.len() >= 6,
        "a new revision after each job: {publications:?}"
    );
    assert!(
        publications.windows(2).all(|p| p[1] - p[0] <= 6),
        "within a few loops of each other: {publications:?}"
    );
    for _ in 0..3 {
        settle(&mut app);
    }
    assert_eq!(
        shown_width(&app),
        width,
        "its last size once the resizes stop"
    );
}

/// CX1-2: a configure while the now lane's job is on the worker asks the worker for the
/// configured lane at once (it does not wait for that job), and settles on its revision.
#[test]
fn a_configure_while_a_job_runs_asks_for_its_revision_at_once() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    settle(&mut app);
    app.ui
        .resized(window(1), koke_ui::WindowSize { width: 300, ..SIZE });
    app.run();
    app.worker.start();
    app.configure(1, MAXIMIZED, 5);
    app.run();
    assert_eq!(app.worker.requests(), 1, "the configure's request waits");
    app.ui.committed(window(1), 5);
    app.worker.finish();
    app.run();
    assert_eq!(app.top(1), Some(0), "the maximized revision");
}

/// [`super::bar`] with a box of `n` boxes present only maximized: a tree of more than
/// `koke_ui::limits::SYNC_LAYOUT_NODES` nodes of which the bar's few are present unmaximized.
fn mostly_absent(n: u32) -> UiDecoration {
    let mut d = super::bar(20);
    let client = d.root.children.pop().expect("the client area");
    d.root.children.push(koke_policy::contract::ui::UiNode {
        children: (0..n).map(|i| node(100 + i, UiContent::Box)).collect(),
        present: Some(koke_policy::contract::ui::UiMask::of([1])),
        ..node(99, UiContent::Box)
    });
    d.root.children.push(client);
    d
}

/// CX1-4: a tree of the most nodes a host may declare, few of them present, is selected and
/// laid out on the worker, never on the loop (J-5694: no selection of a large tree on the main
/// loop, whatever its combination holds).
#[test]
fn a_large_tree_of_few_present_nodes_is_never_selected_on_the_loop() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(mostly_absent(4000)))]);
    app.map(1);
    settle(&mut app);
    let shown = app.ui.revision(window(1)).expect("decorated");
    assert!(shown.tree().len() > 4000);
    assert_eq!(
        shown.selection().present(),
        4,
        "the bar's few nodes present"
    );
    let on_loop = app.audit.did(Work::Selection, On::Loop, On::Loop)
        + app.audit.did(Work::Selection, On::Loop, On::Worker);
    assert_eq!(on_loop, 0, "no selection on the loop");
    assert!(app.audit.did(Work::Selection, On::Worker, On::Worker) > 0);
}
