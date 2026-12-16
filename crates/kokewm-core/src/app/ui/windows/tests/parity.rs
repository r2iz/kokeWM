// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan C16-4, C16-5; the round's last verifier): a window whose tree the worker builds
//! in one combination and the loop builds in another shows M6's main loop's revision each time,
//! the worker preparing what it can and the playback working out the rest over what it shows;
//! a redeclaration takes its own tree's declared motion.

use std::sync::Arc;

use koke_ui::{
    AtRest, Combination, FixedAdvance, HitTable, LayoutInput, Place, Selection, UiScene,
    WindowFacts, layout,
};

use super::{App, MAXIMIZED, SIZE, wide};
use crate::app::ui::atoms::WindowStates;
use crate::app::ui::budget::Holding;
use crate::app::ui::motion_decl::MotionDecl;
use crate::app::ui::playback::Playback;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::test_support::{bar, declare, node, window};

const ROOM: Holding = Holding {
    nodes: usize::MAX,
    regions: usize::MAX,
};

/// Window 1's revision is M6's main loop's path of its inputs now; where that path lays it out.
fn main_loop_s(app: &App) -> (UiSceneRevision, Place) {
    let revision = app.ui.revision(window(1)).expect("decorated").clone();
    let tree = revision.tree();
    let combination = Combination(revision.combination());
    let pointer = app.ui.pointer_state(window(1)).expect("mapped");
    let facts = WindowFacts {
        states: app.ui.atoms_now(window(1)).expect("mapped"),
        title: "t",
        app_id: "foot",
    };
    let measure = FixedAdvance::default();
    let selection = Selection::new(tree, combination, &pointer);
    let input = LayoutInput::new(tree, &selection, &facts, SIZE, &measure);
    let laid = layout(&input);
    assert_eq!(revision.selection(), &selection, "the selection");
    assert_eq!(revision.layout(), &laid, "the layout");
    assert!(
        revision.scene() == &UiScene::new(tree, &selection, &laid, &facts, &AtRest),
        "the scene at rest"
    );
    assert!(
        revision.hits() == &HitTable::new(tree, &selection, &laid),
        "the hit table"
    );
    let place = input.place();
    (revision, place)
}

/// Publishes window 1's revision as `drive` does; whether what the worker prepared was of use,
/// and whether there was a prepared publication at all.
fn publish(app: &mut App, play: &mut Playback) -> (bool, bool) {
    let revision = app.ui.revision(window(1)).cloned();
    let prepared = app.ui.take_prepared(window(1));
    let had = prepared.is_some();
    let of_use = play.published_prepared(window(1), revision.as_ref(), prepared, app.now(), ROOM);
    (had, of_use)
}

/// [`bar`] whose bar holds three chains of 40 nested boxes: 124 nodes, whose layout costs past
/// the frame's (`koke_ui::limits::SYNC_LAYOUT_COST`) unmaximized and two nodes maximized (the
/// bar is gone).
fn deep_bar() -> koke_policy::contract::ui::UiDecoration {
    let mut d = bar(20);
    for c in 0..3 {
        let mut chain = node(100 + c * 100, koke_policy::contract::ui::UiContent::Box);
        for i in 1..40 {
            chain = koke_policy::contract::ui::UiNode {
                children: vec![chain],
                ..node(100 + c * 100 + i, koke_policy::contract::ui::UiContent::Box)
            };
        }
        d.root.children[0].children.push(chain);
    }
    d
}

/// A bar of deep chains that is gone maximized: the worker builds the tree unmaximized, the
/// loop maximized. Each revision is M6's main loop's; the worker's is prepared over the one
/// shown (also when that one was built in the loop), the loop's is worked out at its
/// publication; both lanes' switches keep the tree's declared motion.
#[test]
fn a_tree_built_on_the_worker_in_one_combination_and_in_the_loop_in_another_is_m6_s_each_time() {
    let d = deep_bar();
    let mut app = App::new();
    let mut play = Playback::default();
    app.batch(&[declare(1, 1, Some(d))]);
    app.map(1);
    app.run();
    assert_eq!(app.worker.requests(), 1, "the worker builds it unmaximized");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    let (first, place) = main_loop_s(&app);
    assert_eq!(place, Place::Worker);
    assert_eq!(publish(&mut app, &mut play), (true, true));

    app.configure(1, MAXIMIZED, 5);
    app.run();
    assert_eq!(app.worker.requests(), 0, "built in the loop maximized");
    app.ui.committed(window(1), 5);
    assert_eq!(app.run().published, [window(1)]);
    let (maximized, place) = main_loop_s(&app);
    assert_eq!(place, Place::Frame);
    assert_eq!(app.top(1), Some(0));
    assert!(Arc::ptr_eq(maximized.motion(), first.motion()), "one tree");
    assert_eq!(
        publish(&mut app, &mut play),
        (false, false),
        "worked out at its publication"
    );

    app.configure(1, WindowStates::default(), 6);
    app.run();
    assert_eq!(app.worker.requests(), 1, "the worker builds it again");
    app.worker.finish();
    app.ui.committed(window(1), 6);
    assert_eq!(app.run().published, [window(1)]);
    let (back, place) = main_loop_s(&app);
    assert_eq!(place, Place::Worker);
    assert_eq!(app.top(1), Some(20));
    assert!(Arc::ptr_eq(back.motion(), first.motion()), "one tree");
    assert_eq!(
        publish(&mut app, &mut play),
        (true, true),
        "prepared over the loop's revision shown"
    );
    assert!(!app.run().busy);
}

/// A redeclaration's tree, built on the worker over the revision of the tree before, takes
/// its own declared motion; a resize of one tree shares it.
#[test]
fn a_redeclared_tree_built_on_the_worker_takes_its_own_declared_motion() {
    let mut app = App::new();
    let mut play = Playback::default();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    app.run();
    app.worker.finish();
    app.run();
    let (first, _) = main_loop_s(&app);
    publish(&mut app, &mut play);

    app.ui
        .resized(window(1), koke_ui::WindowSize { width: 300, ..SIZE });
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    let resized = app.ui.revision(window(1)).expect("decorated").clone();
    assert!(Arc::ptr_eq(resized.motion(), first.motion()), "one tree");
    assert_eq!(publish(&mut app, &mut play), (true, true));

    let mut animated = wide(301, 20);
    animated.root.animation = Some(koke_policy::contract::ui::UiAnimation::Spring(
        koke_policy::contract::ui::UiSpring {
            response: 0.3,
            damping_fraction: 1.0,
        },
    ));
    app.batch(&[declare(1, 2, Some(animated))]);
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    let redeclared = app.ui.revision(window(1)).expect("decorated").clone();
    assert!(!Arc::ptr_eq(redeclared.tree_arc(), resized.tree_arc()));
    assert_eq!(**redeclared.motion(), MotionDecl::of(redeclared.tree()));
    assert_ne!(**redeclared.motion(), **resized.motion(), "its own");
    assert_eq!(publish(&mut app, &mut play), (true, true));
}

/// m7-plan's C16-5 note bounds the re-requests of a configure once it is committed: the now
/// lane takes no change after the commit, but a now result asked for before it may still be
/// published after the first re-request was asked for, so the configured lane is asked for
/// again twice after the commit, never more.
#[test]
fn a_committed_configure_is_asked_for_again_at_most_twice() {
    let mut app = App::new();
    let mut always = wide(300, 20);
    always.root.children[0].present = None;
    app.batch(&[declare(1, 1, Some(always))]);
    app.map(1);
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)], "A");

    app.configure(1, MAXIMIZED, 5);
    app.run();
    app.worker.finish();
    let wider = koke_ui::WindowSize { width: 300, ..SIZE };
    app.ui.resized(window(1), wider);
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)], "B, on the now lane");
    app.ui
        .resized(window(1), koke_ui::WindowSize { width: 250, ..SIZE });
    app.run();
    assert_eq!(app.worker.requests(), 1, "the now lane's request waits");

    app.ui.committed(window(1), 5);
    assert_eq!(app.run().published, [], "made over A: asked for again");
    assert_eq!(app.ui.rebased(), 1);
    // The now lane's request, asked before the commit, comes first (the worker's queue is in
    // order) and is published before the configure's new result.
    let configured = {
        let mut waiting = app.worker.waiting.borrow_mut();
        let at = waiting
            .iter()
            .position(|(k, _, _)| k.lane == crate::app::ui::layouts::Lane::Configured)
            .expect("the configured lane asks again");
        waiting.remove(at)
    };
    app.worker.finish();
    app.worker.waiting.borrow_mut().push(configured);
    assert_eq!(
        app.run().published,
        [window(1)],
        "the now lane's, after the commit"
    );
    app.worker.finish();
    assert_eq!(app.run().published, [], "made over B: asked for again");
    assert_eq!(app.ui.rebased(), 2);
    app.worker.finish();
    let ran = app.run();
    assert_eq!(ran.published, [window(1)], "the configure's revision");
    assert_eq!(ran.settled.len(), 1);
    assert_eq!(app.top(1), Some(0));
    assert_eq!(app.ui.rebased(), 2);
    assert!(!app.run().busy);
}
