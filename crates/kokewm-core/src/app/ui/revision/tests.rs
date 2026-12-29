// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::revision` (m6-plan 4.12): a revision's parts are those of the tree,
//! selection and layout it was made from, its id is fresh and never repeats, a clone is the
//! same revision, and draw-only motion leaves it unchanged.

use std::collections::HashSet;
use std::sync::Arc;

use koke_ui::{
    Animator, AtRest, Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, Hit,
    HitTable, Insets, Layout, LayoutInput, Length, Look, Node, NodeId, Paint, PointerState, Role,
    Selection, Style, Text, Tree, UiPoint, UiScene, WindowFacts, WindowSize, layout,
};

use super::{RevisionAudit, UiRevisionId, UiSceneRevision};

const BAR: NodeId = NodeId(2);

fn tree() -> Arc<Tree> {
    let title = Node::new(3, Content::Text(Text::WindowTitle));
    let bar = Node::boxed(2, vec![title])
        .with_role(Role::Title)
        .with_style(Style {
            height: Some(Length::Px(28.0)),
            fill: Some(Fill::Solid(Color(0x3333_33FF))),
            ..Style::default()
        });
    let root = Node::boxed(1, vec![bar, Node::new(4, Content::ClientArea)]).with_style(Style {
        direction: Some(Direction::Column),
        ..Style::default()
    });
    let decoration = Decoration {
        insets: Insets {
            top: 28,
            right: 0,
            bottom: 0,
            left: 0,
        },
        root,
        ..Decoration::default()
    };
    Arc::new(Tree::new(decoration).expect("a valid tree"))
}

fn facts(title: &str) -> WindowFacts<'_> {
    WindowFacts {
        title,
        ..WindowFacts::default()
    }
}

struct Made {
    tree: Arc<Tree>,
    selection: Selection,
    layout: Layout,
}

fn made(title: &str) -> Made {
    let tree = tree();
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts(title),
        WindowSize {
            width: 200,
            height: 100,
        },
        &FixedAdvance::default(),
    );
    let layout = layout(&input);
    Made {
        tree,
        selection,
        layout,
    }
}

fn revision(title: &str) -> UiSceneRevision {
    let m = made(title);
    UiSceneRevision::new(m.tree, m.selection, m.layout, &facts(title))
}

struct Fade;

impl Animator for Fade {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        (node == BAR).then(|| Look {
            opacity: 0.5,
            ..target.clone()
        })
    }
}

#[test]
fn each_revision_has_a_fresh_increasing_id() {
    let a = revision("a");
    let b = revision("a");
    assert_ne!(a.id(), b.id());
    assert!(a.id() < b.id());
}

#[test]
fn ids_never_repeat_across_threads() {
    let threads: Vec<_> = (0..4)
        .map(|_| std::thread::spawn(|| (0..1000).map(|_| UiRevisionId::next()).collect::<Vec<_>>()))
        .collect();
    let ids: HashSet<UiRevisionId> = threads
        .into_iter()
        .flat_map(|t| t.join().expect("a minting thread"))
        .collect();
    assert_eq!(ids.len(), 4000);
}

#[test]
fn a_clone_is_the_same_revision_and_shares_its_parts() {
    let a = revision("a");
    let b = a.clone();
    assert_eq!(a.id(), b.id());
    assert!(std::ptr::eq(a.scene(), b.scene()));
    assert!(std::ptr::eq(a.hits(), b.hits()));
    assert!(std::ptr::eq(a.tree(), b.tree()));
}

#[test]
fn its_parts_are_those_of_its_tree_selection_and_layout() {
    let m = made("kokeWM");
    let r = UiSceneRevision::new(
        m.tree.clone(),
        m.selection.clone(),
        m.layout.clone(),
        &facts("kokeWM"),
    );
    assert!(std::ptr::eq(r.tree(), &*m.tree));
    assert_eq!(
        r.insets(),
        Insets {
            top: 28,
            right: 0,
            bottom: 0,
            left: 0
        }
    );
    assert_eq!(r.insets(), m.tree.insets(Combination(0)));
    assert_eq!(r.layout(), &m.layout);
    let at_rest = UiScene::new(&m.tree, &m.selection, &m.layout, &facts("kokeWM"), &AtRest);
    assert_eq!(r.scene(), &at_rest);
    assert_eq!(r.hits(), &HitTable::new(&m.tree, &m.selection, &m.layout));
}

#[test]
fn the_hit_path_finds_the_bar_and_the_client_area() {
    let r = revision("a");
    assert!(matches!(
        r.hits().at(UiPoint::new(50.0, 10.0)),
        Some(Hit::Decoration { node: BAR, .. })
    ));
    assert_eq!(r.hits().at(UiPoint::new(50.0, 60.0)), Some(Hit::ClientArea));
}

#[test]
fn draw_only_motion_leaves_the_revision_unchanged() {
    let r = revision("a");
    let id = r.id();
    let before = r.scene().clone();
    assert_eq!(&r.scene_with(&AtRest), r.scene());
    let moving = r.scene_with(&Fade);
    assert_ne!(&moving, r.scene());
    assert!(
        moving
            .items()
            .iter()
            .filter(|i| i.node == BAR)
            .all(|i| i.opacity == 0.5)
    );
    assert_eq!(r.scene(), &before);
    assert_eq!(r.id(), id);
}

#[test]
fn the_window_facts_it_was_made_with_are_kept() {
    let title = String::from("kokeWM");
    let r = revision(&title);
    drop(title);
    let texts = |scene: &UiScene| -> Vec<String> {
        scene
            .items()
            .iter()
            .filter_map(|i| match &i.paint {
                Paint::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(texts(r.scene()), ["kokeWM"]);
    assert_eq!(texts(&r.scene_with(&Fade)), ["kokeWM"]);
}

#[test]
fn it_may_cross_threads() {
    fn shareable<T: Send + Sync>() {}
    shareable::<UiSceneRevision>();
}

/// An audit counts the revisions made on its thread while it runs that are still alive
/// anywhere (a clone keeps one alive), and nothing else.
#[test]
fn an_audit_counts_the_live_revisions_made_while_it_runs() {
    let before = revision("before");
    let audit = RevisionAudit::begin();
    assert_eq!(audit.live_count(), 0);
    let a = revision("a");
    let b = revision("b");
    let kept = b.clone();
    assert_eq!(audit.live_count(), 2);
    drop(a);
    drop(b);
    assert_eq!(audit.live_count(), 1, "a clone keeps its revision alive");
    drop(kept);
    assert_eq!(audit.live_count(), 0);
    let elsewhere = std::thread::spawn(|| revision("elsewhere"))
        .join()
        .expect("a thread");
    assert_eq!(
        audit.live_count(),
        0,
        "another thread's revision is not counted"
    );
    drop((before, elsewhere));
}

/// An audit ends when it is dropped: the next one starts from nothing, and between the two
/// nothing is recorded.
#[test]
fn an_audit_ends_when_it_is_dropped() {
    let audit = RevisionAudit::begin();
    let a = revision("a");
    assert_eq!(audit.live_count(), 1);
    drop(audit);
    let between = revision("between");
    let next = RevisionAudit::begin();
    assert_eq!(next.live_count(), 0);
    let b = revision("b");
    assert_eq!(next.live_count(), 1);
    drop((a, between, b));
}

/// An audit also counts every revision made on its thread while it runs, alive or not (so a
/// test can tell that the revisions it looks for are made where it looks).
#[test]
fn an_audit_counts_every_revision_made_while_it_runs() {
    let audit = RevisionAudit::begin();
    assert_eq!(audit.made(), 0);
    drop(revision("a"));
    let b = revision("b");
    let again = b.clone();
    assert_eq!(audit.made(), 2, "a clone is no revision made");
    let elsewhere = std::thread::spawn(|| revision("elsewhere"))
        .join()
        .expect("a thread");
    assert_eq!(audit.made(), 2, "another thread's revision is not counted");
    drop((b, again, elsewhere));
}

/// Two audits never run on one thread at once (their counts would mix).
#[test]
#[should_panic(expected = "an audit runs")]
fn a_second_audit_on_the_thread_panics() {
    let _first = RevisionAudit::begin();
    let _second = RevisionAudit::begin();
}

/// M6's `targets_of`: every node the scene composes, with the look it asked for at rest.
fn m6_targets_of(revision: &UiSceneRevision) -> std::collections::BTreeMap<NodeId, Look> {
    struct Recorder(std::cell::RefCell<std::collections::BTreeMap<NodeId, Look>>);
    impl Animator for Recorder {
        fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
            self.0.borrow_mut().insert(node, target.clone());
            None
        }
    }
    let recorder = Recorder(std::cell::RefCell::new(std::collections::BTreeMap::new()));
    let _scene = revision.scene_with(&recorder);
    recorder.0.into_inner()
}

/// m7-plan C16-5: a revision carries the looks at rest its scene was made with (M6's
/// `targets_of` of it, which made a second scene) and its tree's declared motion.
#[test]
fn a_revision_carries_its_looks_at_rest_and_its_tree_s_motion() {
    let r = revision("a title");
    assert!(!r.looks().is_empty());
    assert_eq!(r.looks(), &m6_targets_of(&r));
    assert_eq!(
        **r.motion(),
        crate::app::ui::motion_decl::MotionDecl::of(r.tree())
    );
    let m = made("a title");
    let built = koke_ui::build_from(
        &m.tree,
        m.selection.clone(),
        &facts("a title"),
        WindowSize {
            width: 200,
            height: 100,
        },
        &FixedAdvance::default(),
    );
    let motion = Arc::clone(r.motion());
    let from_built =
        UiSceneRevision::built(Arc::clone(&m.tree), built, motion, &facts("a title"), &[]);
    assert_eq!(from_built.looks(), r.looks(), "the build's looks, kept");
    assert!(Arc::ptr_eq(from_built.motion(), r.motion()), "shared");
}

/// m7-plan C16-5: while a thread defers drops, a revision whose last reference goes there is
/// kept until taken (to be dropped elsewhere: where the taken ones are dropped); a clone that
/// still lives keeps it from being taken; without deferral, and once the deferral ends, it is
/// dropped at once.
#[test]
fn a_thread_that_defers_drops_keeps_its_released_revisions_until_taken() {
    use super::{DeferredDrops, drop_hook};
    let here = std::thread::current().id();
    let at_once = revision("t");
    let id = at_once.id();
    drop_hook::watch(id);
    drop(at_once);
    assert_eq!(
        drop_hook::dropped_on(id),
        Some(here),
        "no deferral: at once"
    );

    let drops = DeferredDrops::begin();
    let kept = revision("t");
    let clone = kept.clone();
    let id = kept.id();
    drop_hook::watch(id);
    drop(kept);
    assert_eq!(drops.take().len(), 0, "a clone lives");
    drop(clone);
    assert_eq!(drop_hook::dropped_on(id), None, "kept");
    let released = drops.take();
    assert_eq!(released.len(), 1);
    assert_eq!(
        drop_hook::dropped_on(id),
        None,
        "until the taken ones are dropped"
    );
    let elsewhere = std::thread::spawn(move || drop(released));
    elsewhere.join().expect("dropped");
    let on = drop_hook::dropped_on(id).expect("dropped");
    assert_ne!(on, here, "on the thread that dropped them");

    let left = revision("t");
    let id = left.id();
    drop_hook::watch(id);
    drop(left);
    assert_eq!(drop_hook::dropped_on(id), None, "kept");
    drop(drops);
    assert_eq!(
        drop_hook::dropped_on(id),
        Some(here),
        "the deferral's end drops it"
    );
    let after = revision("t");
    let id = after.id();
    drop_hook::watch(id);
    drop(after);
    assert_eq!(drop_hook::dropped_on(id), Some(here), "at once again");
}

/// m7-plan C16-6, J-5720: the last two references of a revision dropped on two threads at once,
/// one of which defers drops (the main loop's, while a layout worker drops the other): the
/// revision is never dropped on the thread that defers, whichever of the two goes last.
#[test]
fn the_last_two_references_dropped_on_two_threads_at_once_never_drop_on_the_deferring_one() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{DeferredDrops, drop_hook};

    const ROUNDS: usize = 4000;
    let drops = DeferredDrops::begin();
    let here = std::thread::current().id();
    let mut on_here = 0;
    for _ in 0..ROUNDS {
        let ours = revision("t");
        let id = ours.id();
        drop_hook::watch(id);
        let theirs = ours.clone();
        let go = Arc::new(AtomicBool::new(false));
        let their_go = Arc::clone(&go);
        let other = std::thread::spawn(move || {
            while !their_go.load(Ordering::Acquire) {
                std::hint::spin_loop();
            }
            drop(theirs);
        });
        // Both spin to the same moment: the other thread's drop races this one's.
        std::thread::sleep(std::time::Duration::from_micros(50));
        go.store(true, Ordering::Release);
        drop(ours);
        other.join().expect("dropped");
        if drop_hook::dropped_on(id) == Some(here) {
            on_here += 1;
        }
        let released = drops.take();
        std::thread::spawn(move || drop(released))
            .join()
            .expect("dropped elsewhere");
        let _ = drop_hook::dropped_on(id);
    }
    assert_eq!(
        on_here, 0,
        "of {ROUNDS} races, the revisions dropped on the thread that defers drops"
    );
}

/// m7-plan C16-6: an audit counts what the layout jobs made on its thread build wherever they
/// run (on its own thread, the loop's, or another, the worker's), for the trees the loop builds
/// and those the worker builds, and where its revisions are dropped; the loop building a tree
/// the worker builds is seen.
#[test]
fn an_audit_counts_its_jobs_work_and_its_revisions_drops_on_either_thread() {
    use super::audit::{On, Work};
    use crate::app::ui::entity::OwnedFacts;
    use crate::app::ui::layouts::job::RevisionJob;
    use crate::app::ui::test_support::largest::{Dress, largest};
    use crate::app::ui::windows::kept::KeptSelections;

    let audit = RevisionAudit::begin();
    let small = tree();
    let large = Arc::new(largest(Dress::Bare));
    let job = |tree: &Arc<Tree>| {
        RevisionJob::new(
            Arc::clone(tree),
            Combination(0),
            PointerState::default(),
            OwnedFacts::default(),
            WindowSize {
                width: 800,
                height: 600,
            },
            None,
        )
    };
    let here = job(&small).build(&FixedAdvance::default(), &mut KeptSelections::default());
    let off = job(&large);
    let there = std::thread::spawn(move || {
        off.build_prepared(&FixedAdvance::default(), &mut KeptSelections::default())
    })
    .join()
    .expect("built");
    for work in Work::BUILT {
        assert_eq!(audit.did(work, On::Loop, On::Loop), 1, "{work:?} here");
        assert_eq!(audit.did(work, On::Worker, On::Worker), 1, "{work:?} there");
        assert_eq!(audit.did(work, On::Loop, On::Worker), 0, "{work:?}");
    }
    assert_eq!(audit.loop_built_worker_trees(), 0);

    let facts = WindowFacts::default();
    let ours = UiSceneRevision::built(Arc::clone(&small), here.built, here.motion, &facts, &[]);
    let theirs = UiSceneRevision::built(Arc::clone(&large), there.built, there.motion, &facts, &[]);
    assert_eq!((audit.made(), audit.live_count()), (2, 2));
    drop(ours);
    std::thread::spawn(move || drop(theirs))
        .join()
        .expect("dropped");
    assert_eq!(audit.dropped(On::Loop), 1);
    assert_eq!(audit.dropped(On::Worker), 1);
    assert_eq!(audit.live_count(), 0);

    let _ = job(&large).build(&FixedAdvance::default(), &mut KeptSelections::default());
    assert_eq!(
        audit.loop_built_worker_trees(),
        4,
        "a selection, a layout, a scene and a hit table of a worker's tree on the loop"
    );
}

/// T3-3: what a publication moves, worked out on the loop for a tree the worker builds, is
/// counted where it is worked out (`playback::Prepared::over`), whoever calls it: the loop's
/// worker-tree count holds it beside the trees it built.
#[test]
fn a_retarget_worked_out_on_the_loop_for_a_worker_tree_is_counted() {
    use crate::app::ui::layouts::job::RevisionJob;
    use crate::app::ui::playback::Prepared;
    use crate::app::ui::revision::audit::{On, Work};
    use crate::app::ui::test_support::largest::{Dress, largest};
    use crate::app::ui::windows::kept::KeptSelections;

    let audit = RevisionAudit::begin();
    let large = Arc::new(largest(Dress::Bare));
    let built = |width| {
        let job = RevisionJob::new(
            Arc::clone(&large),
            Combination(0),
            PointerState::default(),
            super::super::entity::OwnedFacts::default(),
            WindowSize { width, height: 600 },
            None,
        );
        std::thread::scope(|s| {
            s.spawn(|| job.build(&FixedAdvance::default(), &mut KeptSelections::default()))
                .join()
                .expect("built")
        })
    };
    let facts = WindowFacts::default();
    let (one, two) = (built(800), built(820));
    let before = UiSceneRevision::built(Arc::clone(&large), one.built, one.motion, &facts, &[]);
    let after = UiSceneRevision::built(Arc::clone(&large), two.built, two.motion, &facts, &[]);
    assert_eq!(audit.loop_built_worker_trees(), 0);
    let _ = Prepared::over(
        Some(&before),
        after.tree_arc(),
        Combination(after.combination()),
        after.looks(),
        after.layout(),
        after.motion(),
    );
    assert_eq!(audit.did(Work::Retarget, On::Loop, On::Worker), 1);
    assert_eq!(audit.loop_worked_worker_trees(), 1);
}
