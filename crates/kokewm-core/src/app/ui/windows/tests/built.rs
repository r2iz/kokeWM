// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan C16-4; koke-ui's `tests/build.rs` through the app): on generated trees, the
//! decoration a window shows is the one M6's main loop made of the same inputs (the selection
//! of its tree in its combination with the pointer's nodes, the snapshot and layout of its
//! facts and size, the scene at rest and the hit table), whether the loop built it (a tree
//! within the frame's bounds) or the worker did, focused or not and hovered or not; and the
//! looks at rest it publishes are M6's `targets_of` of it (the second scene the main loop made
//! at each publication; m7-plan C16-5), its declared motion its tree's.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use koke_ui::{
    Animator, AtRest, Combination, FixedAdvance, HitTable, LayoutInput, Look, NodeId, Place,
    Selection, UiPoint, UiScene, WindowFacts, WindowSize, layout,
};

use super::super::Mapped;
use super::App;
use crate::app::ui::atoms::WindowStates;
use crate::app::ui::motion_decl::MotionDecl;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::test_support::window;

#[path = "../../../../../../koke-ui/tests/generated/mod.rs"]
mod generated;

const TITLE: &str = "a title long enough to be cut by its box";
const APP_ID: &str = "org.example.app";

/// Runs the app's loops until nothing is left: the configures asked for sent and committed,
/// the worker's requests built.
fn settle(app: &mut App, serial: &mut u32) {
    for _ in 0..64 {
        let ran = app.run();
        let asked = !ran.configures.is_empty();
        for id in ran.configures {
            *serial += 1;
            let now = app.now();
            app.ui.configured(id, *serial, now);
            app.ui.committed(id, *serial);
        }
        let built = app.worker.requests() > 0;
        app.worker.finish();
        if !ran.busy && !asked && !built {
            return;
        }
    }
    panic!("the decorations did not settle");
}

/// Window 1's revision is M6's main loop's path of its inputs now; where that path lays it
/// out.
fn assert_main_loop_s(app: &App, size: WindowSize, what: &str) -> Place {
    let revision = app.ui.revision(window(1)).expect("decorated");
    let tree = revision.tree();
    let combination = Combination(revision.combination());
    let pointer = app.ui.pointer_state(window(1)).expect("mapped");
    let facts = WindowFacts {
        states: app.ui.atoms_now(window(1)).expect("mapped"),
        title: TITLE,
        app_id: APP_ID,
    };
    let measure = FixedAdvance::default();
    let selection = Selection::new(tree, combination, &pointer);
    let input = LayoutInput::new(tree, &selection, &facts, size, &measure);
    let laid = layout(&input);
    assert_eq!(revision.selection(), &selection, "{what}: the selection");
    assert_eq!(revision.layout(), &laid, "{what}: the layout");
    assert!(
        revision.scene() == &UiScene::new(tree, &selection, &laid, &facts, &AtRest),
        "{what}: the scene at rest"
    );
    assert!(
        revision.hits() == &HitTable::new(tree, &selection, &laid),
        "{what}: the hit table"
    );
    input.place()
}

/// Puts the pointer on the middle of the first laid-out box of window 1's decoration that is
/// on other nodes than it is on; whether one is.
fn hover(app: &mut App) -> bool {
    let middles: Vec<UiPoint> = app
        .ui
        .revision(window(1))
        .expect("decorated")
        .layout()
        .nodes()
        .iter()
        .map(|laid| {
            let f = laid.frame;
            UiPoint::new(f.left() + f.width() / 2.0, f.top() + f.height() / 2.0)
        })
        .collect();
    middles
        .into_iter()
        .skip(1)
        .any(|at| app.ui.pointer_motion(window(1), Some(at.into())))
}

/// M6's `targets_of` (`playback`'s before C16-5): every node the scene composes, with the
/// look it asked for at rest.
fn m6_targets_of(revision: &UiSceneRevision) -> BTreeMap<NodeId, Look> {
    struct Recorder(RefCell<BTreeMap<NodeId, Look>>);
    impl Animator for Recorder {
        fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
            self.0.borrow_mut().insert(node, target.clone());
            None
        }
    }
    let recorder = Recorder(RefCell::new(BTreeMap::new()));
    let _scene = revision.scene_with(&recorder);
    recorder.0.into_inner()
}

/// Window 1's revision publishes M6's targets of it, and its tree's declared motion; where it
/// was laid out.
fn assert_m6_s_targets(app: &App, size: WindowSize, what: &str) -> Place {
    let revision = app.ui.revision(window(1)).expect("decorated");
    assert_eq!(
        revision.looks(),
        &m6_targets_of(revision),
        "{what}: the looks at rest"
    );
    assert_eq!(
        **revision.motion(),
        MotionDecl::of(revision.tree()),
        "{what}: the declared motion"
    );
    let selection = revision.selection();
    let facts = WindowFacts {
        states: app.ui.atoms_now(window(1)).expect("mapped"),
        title: TITLE,
        app_id: APP_ID,
    };
    LayoutInput::new(
        revision.tree(),
        selection,
        &facts,
        size,
        &FixedAdvance::default(),
    )
    .place()
}

/// Each of 120 generated trees on a window, laid out, focused (half of them), hovered and
/// left, each time checked by `check`; how many were built in the loop, on the worker, and
/// hovered.
fn each_generated_case(check: fn(&App, WindowSize, &str) -> Place) -> (usize, usize, usize) {
    let mut rand = generated::Rand::new(0x00C1_6400_0000_0001);
    let (mut in_loop, mut on_worker, mut hovered) = (0, 0, 0);
    for case in 0..120 {
        let nodes = if case % 3 == 0 {
            300 + rand.below(900) as usize
        } else {
            2 + rand.below(80) as usize
        };
        let tree = Arc::new(generated::tree(&mut rand, nodes));
        let size = WindowSize {
            width: 120 + rand.below(700) as u32,
            height: 60 + rand.below(400) as u32,
        };
        let mut app = App::new();
        app.ui.set_own(Some(Arc::clone(&tree)));
        app.ui.map(
            window(1),
            &Mapped {
                app_id: APP_ID,
                title: TITLE,
                dialog: false,
                xwayland: false,
                decorated: true,
                size,
                states: WindowStates::default(),
                insets: tree.insets(Combination(0)),
            },
        );
        let mut serial = 0;
        settle(&mut app, &mut serial);
        let place = check(&app, size, &format!("case {case}"));
        match place {
            Place::Frame => in_loop += 1,
            Place::Worker => on_worker += 1,
        }
        if rand.one_in(2) {
            app.ui.focus(window(1), true);
            settle(&mut app, &mut serial);
            check(&app, size, &format!("case {case}, focused"));
        }
        if hover(&mut app) {
            hovered += 1;
            settle(&mut app, &mut serial);
            check(&app, size, &format!("case {case}, hovered"));
            app.ui.pointer_motion(window(1), None);
            settle(&mut app, &mut serial);
            check(&app, size, &format!("case {case}, left"));
        }
    }
    (in_loop, on_worker, hovered)
}

#[test]
fn the_app_s_decoration_is_m6_s_main_loop_path_on_generated_trees() {
    let (in_loop, on_worker, hovered) = each_generated_case(assert_main_loop_s);
    assert!(
        in_loop > 20 && on_worker > 10 && hovered > 20,
        "both paths and hovers compared: {in_loop} in the loop, {on_worker} on the worker, \
         {hovered} hovered"
    );
}

#[test]
fn the_published_looks_are_m6_s_targets_of_on_generated_trees() {
    let (in_loop, on_worker, hovered) = each_generated_case(assert_m6_s_targets);
    assert!(
        in_loop > 20 && on_worker > 10 && hovered > 20,
        "both paths and hovers compared: {in_loop} in the loop, {on_worker} on the worker, \
         {hovered} hovered"
    );
}
