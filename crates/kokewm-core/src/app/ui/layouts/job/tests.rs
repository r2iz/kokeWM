// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m7-plan C16-4): the layout worker's job builds what M6's main loop made of the same
//! inputs (the selection, the snapshot, the layout, the scene at rest and the hit table), a
//! kept selection when one is of them, on the four dressed largest trees; and the main loop's
//! marker-only pre-count (`koke_ui::presence`) places each where the worker's snapshot of its
//! selection places it, with the same presence.

use std::sync::Arc;

use koke_ui::{
    AtRest, FixedAdvance, HitTable, LayoutInput, NodeId, Place, PointerState, Selection, UiScene,
    WindowFacts, WindowSize, layout, presence,
};

use super::RevisionJob;
use crate::app::ui::entity::OwnedFacts;
use crate::app::ui::test_support::largest::{DRAWN, Dress, FOCUSED, HOVERED, largest};
use crate::app::ui::windows::kept::KeptSelections;

const SIZE: WindowSize = WindowSize {
    width: 1000,
    height: 600,
};

#[test]
fn the_job_builds_m6_s_main_loop_path_and_the_pre_count_places_it_as_the_worker_does() {
    let measure = FixedAdvance::default();
    let facts = OwnedFacts {
        title: "t".into(),
        app_id: "foot".into(),
        ..OwnedFacts::default()
    };
    for dress in Dress::ALL {
        let tree = Arc::new(largest(dress));
        let mut kept = KeptSelections::default();
        for combination in [DRAWN, FOCUSED] {
            for hovered in [vec![], vec![NodeId(HOVERED[0])]] {
                let what = format!("{dress:?} {combination:?} {hovered:?}");
                let pointer = PointerState {
                    hovered,
                    pressed: vec![],
                };
                let counted = presence(&tree, combination);
                for round in 0..2 {
                    let job = RevisionJob::new(
                        Arc::clone(&tree),
                        combination,
                        pointer.clone(),
                        facts.clone(),
                        SIZE,
                        None,
                    );
                    let made = kept.made();
                    let built = job.build(&measure, &mut kept).built;
                    assert_eq!(
                        kept.made() - made,
                        usize::from(round == 0),
                        "{what}: a selection kept for the same inputs"
                    );
                    let selection = Selection::new(&tree, combination, &pointer);
                    assert_eq!(built.selection, selection, "{what}: the selection");
                    let window_facts = facts.facts();
                    let input = LayoutInput::new(&tree, &selection, &window_facts, SIZE, &measure);
                    assert_eq!(
                        (counted.present, counted.place),
                        (built.selection.present(), input.place()),
                        "{what}: the pre-count"
                    );
                    assert_eq!(counted.place, Place::Worker, "{what}: the worker's");
                    let laid = layout(&input);
                    assert_eq!(built.layout, laid, "{what}: the layout");
                    let scene = UiScene::new(&tree, &selection, &laid, &window_facts, &AtRest);
                    assert!(built.scene == scene, "{what}: the scene at rest");
                    assert!(
                        built.hits == HitTable::new(&tree, &selection, &laid),
                        "{what}: the hit table"
                    );
                }
            }
        }
    }
}

/// The worker's job measures from its copy and lists the runs it estimated, as the main loop's
/// measure of the same table does.
#[test]
fn the_worker_s_job_measures_from_its_copy_and_lists_its_estimates() {
    use koke_ui::LayoutJob;

    use crate::app::ui::text_cache::measure::{LayoutMeasure, MeasureFeed, WorkerMeasures};

    let tree = Arc::new(largest(Dress::Styled));
    let copy = MeasureFeed::default().start(&koke_text::LearnedMeasures::default());
    let main = LayoutMeasure::new(&copy);
    let held = WorkerMeasures::new(copy.clone());
    let facts = OwnedFacts::default();
    let job = || {
        RevisionJob::new(
            Arc::clone(&tree),
            DRAWN,
            PointerState::default(),
            facts.clone(),
            SIZE,
            None,
        )
    };
    let done = job().run(&held, &mut KeptSelections::default());
    let built = job().build(&main, &mut KeptSelections::default());
    assert_eq!(done.decoration.built.layout, built.built.layout);
    assert_eq!(
        done.decoration.built.looks, built.built.looks,
        "the looks at rest kept for the publication"
    );
    assert!(
        built.prepared.is_none(),
        "the loop's: worked out where published"
    );
    assert_eq!(
        done.decoration.prepared.as_ref().map(|p| p.base()),
        Some(None),
        "prepared over what the window showed: nothing"
    );
    assert_eq!(done.measured_at, copy.epoch());
    assert!(done.estimated);
    assert!(
        !done.inexact.is_empty(),
        "no shape learned: every run estimated"
    );
    let every = main.into_inexact();
    assert!(every.len() > super::MAX_ESTIMATED_RUNS, "{}", every.len());
    assert_eq!(
        done.inexact,
        every[..super::MAX_ESTIMATED_RUNS],
        "the first estimated runs, at most MAX_ESTIMATED_RUNS (J-5878): the rest come with the \
         results after their shapes came"
    );
    assert_eq!(done.missed, None);
    assert!(done.selected_anew);
}

/// J-5878: a result hands the main loop at most `MAX_ESTIMATED_RUNS` of the runs it estimated,
/// and still says it estimated; once their shapes came, the next result hands the next ones,
/// and once those came, it estimates nothing.
#[test]
fn a_result_s_estimated_runs_come_in_rounds_as_their_shapes_come() {
    use koke_text::{SlotKey, TextWorker, WorkerLimits};
    use koke_ui::{Content, Decoration, Direction, LayoutJob, Node, Style, Text, Tree};

    use super::MAX_ESTIMATED_RUNS;
    use crate::app::ui::text_cache::measure::{MeasureFeed, WorkerMeasures};
    use crate::app::ui::text_cache::testing::library;

    let texts = MAX_ESTIMATED_RUNS as u32 + 44;
    let rows: Vec<Node> = (0..texts.div_ceil(16))
        .map(|row| {
            let leaves = (row * 16..texts.min(row * 16 + 16))
                .map(|k| Node::new(1_000 + k, Content::Text(Text::Literal(format!("run {k}")))))
                .collect();
            Node::boxed(10 + row, leaves).with_style(Style {
                direction: Some(Direction::Row),
                ..Style::default()
            })
        })
        .chain([Node::new(2, Content::ClientArea)])
        .collect();
    let tree = Arc::new(
        Tree::new(Decoration {
            root: Node::boxed(1, rows),
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let mut worker = TextWorker::spawn(library(), WorkerLimits::default()).expect("a text worker");
    let feed = MeasureFeed::default();
    let run = |worker: &TextWorker| {
        let held = WorkerMeasures::new(feed.start(worker.learned_measures()));
        RevisionJob::new(
            Arc::clone(&tree),
            DRAWN,
            PointerState::default(),
            OwnedFacts::default(),
            SIZE,
            None,
        )
        .run(&held, &mut KeptSelections::default())
    };
    let shaped = |worker: &mut TextWorker, asked: Vec<koke_text::TextRequest>| {
        let want = worker.learned_measures().len() + asked.len();
        for (k, request) in asked.into_iter().enumerate() {
            worker.request(
                SlotKey {
                    owner: 1,
                    run: k as u32,
                },
                request,
            );
        }
        for _ in 0..20_000 {
            worker.poll();
            if worker.learned_measures().len() >= want {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the shapes never came");
    };

    let first = run(&worker);
    assert!(first.estimated);
    assert_eq!(first.inexact.len(), MAX_ESTIMATED_RUNS, "the first round");
    assert_eq!(first.inexact[0].text, "run 0");
    shaped(&mut worker, first.inexact);
    let second = run(&worker);
    assert!(second.estimated);
    assert_eq!(second.inexact.len(), 44, "the rest");
    assert_eq!(second.inexact[0].text, format!("run {MAX_ESTIMATED_RUNS}"));
    shaped(&mut worker, second.inexact);
    let third = run(&worker);
    assert!(
        !third.estimated && third.inexact.is_empty(),
        "every run measured"
    );
}

/// A tree within the frame's bounds is placed in the loop by the pre-count, as its snapshot
/// is.
#[test]
fn a_tree_of_the_frame_is_placed_in_the_loop() {
    let tree =
        crate::app::ui::convert::tree(&crate::app::ui::test_support::bar(20)).expect("a tree");
    let counted = presence(&tree, DRAWN);
    let selection = Selection::new(&tree, DRAWN, &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &WindowFacts::default(),
        SIZE,
        &FixedAdvance::default(),
    );
    assert_eq!(counted.place, Place::Frame);
    assert_eq!(
        (counted.present, counted.place),
        (selection.present(), input.place())
    );
}
