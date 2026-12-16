// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m7-plan C16-2): [`koke_ui::build`], one window's resting decoration from its inputs,
//! is the main loop's path of M6 (`app::ui::windows` and `app::ui::revision`: the selection,
//! a kept one when it is of the inputs, the snapshot, the layout, the scene at rest and the
//! hit table; `app::ui::playback`'s targets, every present node's look at rest, recorded
//! from the scene), on generated trees and on the four dressed largest trees; and the
//! marker-only pre-count ([`koke_ui::presence`]) is the selection's presence and the
//! snapshot's place, on generated trees, the dressed trees and trees at the bounds of the
//! frame's layout (256 nodes, a cost of `SYNC_LAYOUT_COST`).

mod generated;
mod largest;

use std::cell::RefCell;
use std::collections::BTreeMap;

use koke_ui::limits::{SYNC_LAYOUT_COST, SYNC_LAYOUT_NODES};
use koke_ui::{
    Animator, AtRest, Built, Combination, Content, Decoration, FixedAdvance, HitTable, Layout,
    LayoutInput, Look, Mask, Node, NodeId, Place, PointerState, Selection, StateSet, Text,
    TextMeasure, Tree, UiScene, WindowFacts, WindowSize, build, build_from, layout, presence,
};

use generated::Rand;
use largest::{Dress, FOCUSED, HOVERED, MEASURED, largest};

/// What the main loop of M6 makes of the same inputs, part by part.
struct MainLoop {
    selection: Selection,
    layout: Layout,
    scene: UiScene,
    hits: HitTable,
    looks: BTreeMap<NodeId, Look>,
}

/// M6's `app::ui::playback::window::targets_of` (gone since m7-plan C16-5: a revision keeps its
/// build's looks): every look the scene asks the animator for.
fn targets_of(
    tree: &Tree,
    selection: &Selection,
    layout: &Layout,
    facts: &WindowFacts<'_>,
) -> BTreeMap<NodeId, Look> {
    struct Recorder(RefCell<BTreeMap<NodeId, Look>>);
    impl Animator for Recorder {
        fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
            self.0.borrow_mut().insert(node, target.clone());
            None
        }
    }
    let recorder = Recorder(RefCell::new(BTreeMap::new()));
    let _scene = UiScene::new(tree, selection, layout, facts, &recorder);
    recorder.0.into_inner()
}

/// The main loop's path: `selection` (new or kept), `LayoutInput::new`, `layout`,
/// `UiSceneRevision::new` (the scene at rest, the hit table), and the targets.
fn main_loop(
    tree: &Tree,
    selection: Selection,
    facts: &WindowFacts<'_>,
    size: WindowSize,
    measure: &dyn TextMeasure,
) -> MainLoop {
    let input = LayoutInput::new(tree, &selection, facts, size, measure);
    let laid = layout(&input);
    let scene = UiScene::new(tree, &selection, &laid, facts, &AtRest);
    let hits = HitTable::new(tree, &selection, &laid);
    let looks = targets_of(tree, &selection, &laid, facts);
    MainLoop {
        selection,
        layout: laid,
        scene,
        hits,
        looks,
    }
}

/// Whether two selections select alike: the combination, the presence and every node's
/// resolved style.
fn same_selection(tree: &Tree, a: &Selection, b: &Selection) -> bool {
    a.combination() == b.combination()
        && a.present() == b.present()
        && (0..tree.len()).all(|i| a.at(i) == b.at(i))
}

fn assert_built(tree: &Tree, built: &Built, main: &MainLoop, what: &str) {
    assert!(
        same_selection(tree, &built.selection, &main.selection),
        "{what}: the selection"
    );
    assert_eq!(built.layout, main.layout, "{what}: the layout");
    assert!(built.scene == main.scene, "{what}: the scene");
    assert!(built.hits == main.hits, "{what}: the hit table");
    assert_eq!(built.looks, main.looks, "{what}: the looks");
}

fn facts(rand: &mut Rand) -> (StateSet, String, String) {
    let title = ["", "kokeWM", "a title long enough to be cut by its box"][rand.below(3) as usize];
    (
        StateSet::default(),
        title.to_owned(),
        format!("app{}", rand.below(9)),
    )
}

#[test]
fn build_is_the_main_loop_s_path_on_generated_trees() {
    let mut rand = Rand::new(0x00C1_6200_0000_0001);
    let measure = FixedAdvance::default();
    let mut looked = 0;
    for case in 0..300 {
        let nodes = 2 + rand.below(if case % 10 == 0 { 400 } else { 80 }) as usize;
        let tree = generated::tree(&mut rand, nodes);
        let combination = generated::combination(&mut rand);
        let pointer = generated::pointer(&mut rand, nodes);
        let (states, title, app_id) = facts(&mut rand);
        let facts = WindowFacts {
            states,
            title: &title,
            app_id: &app_id,
        };
        let size = WindowSize {
            width: 40 + rand.below(800) as u32,
            height: 20 + rand.below(400) as u32,
        };
        let built = build(&tree, combination, &pointer, &facts, size, &measure);
        let main = main_loop(
            &tree,
            Selection::new(&tree, combination, &pointer),
            &facts,
            size,
            &measure,
        );
        assert_built(&tree, &built, &main, &format!("case {case}"));
        looked += built.looks.len();
    }
    assert!(looked > 1000, "the trees have looks to compare: {looked}");
}

#[test]
fn build_is_the_main_loop_s_path_on_the_dressed_largest_trees() {
    let measure = FixedAdvance::default();
    let facts = WindowFacts::default();
    for dress in Dress::ALL {
        let tree = largest(dress);
        for combination in [MEASURED, FOCUSED] {
            for hovered in [vec![], vec![NodeId(HOVERED[0])]] {
                let pointer = PointerState {
                    hovered,
                    pressed: vec![],
                };
                let size = WindowSize {
                    width: 1000,
                    height: 600,
                };
                let built = build(&tree, combination, &pointer, &facts, size, &measure);
                let main = main_loop(
                    &tree,
                    Selection::new(&tree, combination, &pointer),
                    &facts,
                    size,
                    &measure,
                );
                let what = format!("{dress:?} {combination:?} {:?}", pointer.hovered);
                assert_built(&tree, &built, &main, &what);
            }
        }
    }
}

/// The main loop keeps a selection that is of the inputs (`Selection::is_of`): built from it,
/// the decoration is the one built anew.
#[test]
fn a_build_from_a_kept_selection_is_the_build_anew() {
    let mut rand = Rand::new(0x00C1_6200_0000_0002);
    let measure = FixedAdvance::default();
    let facts = WindowFacts::default();
    let mut kept_used = 0;
    for case in 0..200 {
        let nodes = 2 + rand.below(60) as usize;
        let tree = generated::tree(&mut rand, nodes);
        let combination = generated::combination(&mut rand);
        let before = generated::pointer(&mut rand, nodes);
        let now = generated::pointer(&mut rand, nodes);
        let kept = Selection::new(&tree, combination, &before);
        if !kept.is_of(&tree, combination, &now) {
            continue;
        }
        kept_used += 1;
        let size = WindowSize {
            width: 300 + case,
            height: 100,
        };
        let anew = build(&tree, combination, &now, &facts, size, &measure);
        let from_kept = build_from(&tree, kept.clone(), &facts, size, &measure);
        let main = main_loop(&tree, kept, &facts, size, &measure);
        assert_built(&tree, &from_kept, &main, &format!("case {case}, kept"));
        assert_eq!(anew.layout, from_kept.layout, "case {case}");
        assert!(anew.scene == from_kept.scene, "case {case}");
        assert!(anew.hits == from_kept.hits, "case {case}");
        assert_eq!(anew.looks, from_kept.looks, "case {case}");
    }
    assert!(
        kept_used > 20,
        "kept selections were of the inputs: {kept_used}"
    );
}

/// A built decoration may cross to the main loop: it is `Send`.
#[test]
fn a_built_decoration_is_send() {
    fn send<T: Send + 'static>() {}
    send::<Built>();
}

fn assert_pre_count(tree: &Tree, combination: Combination, what: &str) -> Place {
    let counted = presence(tree, combination);
    let selection = Selection::new(tree, combination, &PointerState::default());
    let input = LayoutInput::new(
        tree,
        &selection,
        &WindowFacts::default(),
        WindowSize {
            width: 300,
            height: 100,
        },
        &FixedAdvance::default(),
    );
    assert_eq!(counted.present, selection.present(), "{what}: present");
    assert_eq!(counted.present, input.nodes(), "{what}: laid out");
    assert_eq!(counted.cost, input.cost(), "{what}: cost");
    let built_at = if tree.len() > SYNC_LAYOUT_NODES {
        Place::Worker
    } else {
        input.place()
    };
    assert_eq!(counted.place, built_at, "{what}: place");
    counted.place
}

#[test]
fn the_pre_count_is_the_selection_s_presence_and_the_snapshot_s_place() {
    let mut rand = Rand::new(0x00C1_6200_0000_0003);
    let mut places = [0usize; 2];
    for case in 0..1000 {
        let nodes = 2 + rand.below(if case % 10 == 0 { 600 } else { 120 }) as usize;
        let tree = generated::tree(&mut rand, nodes);
        let combination = generated::combination(&mut rand);
        let place = assert_pre_count(&tree, combination, &format!("case {case}"));
        places[usize::from(place == Place::Worker)] += 1;
    }
    assert!(places[1] > 10, "some trees go to the worker: {places:?}");
    for dress in Dress::ALL {
        let tree = largest(dress);
        for combination in [MEASURED, FOCUSED] {
            let place = assert_pre_count(&tree, combination, &format!("{dress:?}"));
            assert_eq!(place, Place::Worker, "{dress:?}");
        }
    }
}

/// A tree of the root, the client area, `wide` texts beside it (depth 2), a chain of boxes
/// (depths 2 to 7) whose innermost box holds `deep` texts (depth 8), the last of them
/// present only where `last` holds, and, when `odd`, a text under the chain's first box
/// (depth 3).
fn bound_tree(wide: usize, deep: usize, odd: bool, last: Option<Mask>) -> Tree {
    let mut next = 100u32;
    let mut id = || {
        next += 1;
        next
    };
    let text = |id: u32| Node::new(id, Content::Text(Text::Literal(format!("t{id}"))));
    let mut children = vec![Node::new(2, Content::ClientArea)];
    children.extend((0..wide).map(|_| text(id())));
    let mut leaves: Vec<Node> = (0..deep).map(|_| text(id())).collect();
    if let (Some(mask), Some(leaf)) = (last, leaves.last_mut()) {
        leaf.present = Some(mask);
    }
    let mut chain = Node::boxed(id(), leaves);
    for _ in 0..5 {
        chain = Node::boxed(id(), vec![chain]);
    }
    if odd {
        chain.children.push(text(id()));
    }
    children.push(chain);
    Tree::new(Decoration {
        root: Node::boxed(1, children),
        space: koke_ui::StateSpace {
            atoms: vec![koke_ui::Atom::State(koke_ui::StateAtom::Focused)],
        },
        ..Decoration::default()
    })
    .expect("a valid tree")
}

/// What a [`bound_tree`] costs in `combination` and how many nodes it lays out there.
fn cost_and_nodes(tree: &Tree, combination: Combination) -> (usize, usize) {
    let selection = Selection::new(tree, combination, &PointerState::default());
    let input = LayoutInput::new(
        tree,
        &selection,
        &WindowFacts::default(),
        WindowSize::default(),
        &FixedAdvance::default(),
    );
    (input.cost(), input.nodes())
}

#[test]
fn the_pre_count_holds_at_the_frame_s_bounds_of_nodes_and_cost() {
    let only_focused = Some(Mask::of([FOCUSED.0]));
    // Nodes: the root, the client area, the wide texts, the chain's 6 boxes and its texts:
    // 8 + 246 + 2 = 256. Cost: 1 + 2 + 2 a wide text + (2 + 3 + 4 + 5 + 6 + 7) for the chain
    // + 8 a deep text (+ 3 the odd one).
    let nodes_bound = bound_tree(246, 2, false, None);
    assert_eq!(nodes_bound.len(), SYNC_LAYOUT_NODES);
    let (cost, nodes) = cost_and_nodes(&nodes_bound, MEASURED);
    assert_eq!(nodes, SYNC_LAYOUT_NODES);
    // Cost 538: in the frame by its nodes, and by its cost under J-4260's bound (768); since
    // J-5994's (384) no tree of 256 nodes costs within it (a flat one costs 511; J-5995).
    let by_cost = if cost <= SYNC_LAYOUT_COST {
        Place::Frame
    } else {
        Place::Worker
    };
    assert_eq!(
        assert_pre_count(&nodes_bound, MEASURED, "256 nodes"),
        by_cost
    );
    // 257 nodes, the last absent unless focused: laid out in the frame unfocused, built on the
    // worker whatever the combination (CX1-4).
    let past_nodes = bound_tree(247, 2, false, only_focused);
    assert_eq!(past_nodes.len(), SYNC_LAYOUT_NODES + 1);
    assert_eq!(cost_and_nodes(&past_nodes, MEASURED).1, SYNC_LAYOUT_NODES);
    assert_eq!(
        cost_and_nodes(&past_nodes, FOCUSED).1,
        SYNC_LAYOUT_NODES + 1
    );
    for combination in [MEASURED, FOCUSED] {
        assert_eq!(
            assert_pre_count(&past_nodes, combination, "257 nodes"),
            Place::Worker
        );
    }

    // 30 + 2 + k x 8 = the bound; the (k + 1)th deep text, where focused, costs 8 more.
    assert_eq!((SYNC_LAYOUT_COST - 32) % 8, 0, "a bound such trees reach");
    let deep = (SYNC_LAYOUT_COST - 32) / 8;
    let cost_bound = bound_tree(1, deep + 1, false, only_focused);
    let (cost, nodes) = cost_and_nodes(&cost_bound, MEASURED);
    assert_eq!(cost, SYNC_LAYOUT_COST, "at the bound");
    assert!(nodes <= SYNC_LAYOUT_NODES, "{nodes}");
    assert_eq!(
        assert_pre_count(&cost_bound, MEASURED, "at the bound"),
        Place::Frame
    );
    assert_eq!(cost_and_nodes(&cost_bound, FOCUSED).0, SYNC_LAYOUT_COST + 8);
    assert_eq!(
        assert_pre_count(&cost_bound, FOCUSED, "8 past the bound"),
        Place::Worker
    );

    // 30 + 3 + k x 8: one past the bound, of far fewer than 256 nodes.
    let past = bound_tree(0, deep, true, None);
    let (cost, nodes) = cost_and_nodes(&past, MEASURED);
    assert_eq!(cost, SYNC_LAYOUT_COST + 1);
    assert!(nodes <= SYNC_LAYOUT_NODES, "{nodes}");
    for combination in [MEASURED, FOCUSED] {
        assert_eq!(
            assert_pre_count(&past, combination, "one past the bound"),
            Place::Worker
        );
    }
}

/// CX1-4: a tree of [`MAX_NODES`](koke_ui::limits::MAX_NODES) nodes of which two are present
/// (the root and the client area: the rest under a box absent unless focused) is built on the
/// worker, though its layout would fit the frame: its selection resolves every node's style and
/// its declared motion reads every node, absent or not. A tree of at most
/// [`SYNC_LAYOUT_NODES`] nodes is placed by its layout alone.
#[test]
fn a_large_tree_of_few_present_nodes_is_built_on_the_worker() {
    let absent = Node {
        present: Some(Mask::of([FOCUSED.0])),
        ..Node::boxed(
            3,
            (4..=koke_ui::limits::MAX_NODES as u32)
                .map(|id| Node::new(id, Content::Text(Text::Literal(format!("t{id}")))))
                .collect(),
        )
    };
    let tree = Tree::new(Decoration {
        root: Node::boxed(1, vec![Node::new(2, Content::ClientArea), absent]),
        space: koke_ui::StateSpace {
            atoms: vec![koke_ui::Atom::State(koke_ui::StateAtom::Focused)],
        },
        ..Decoration::default()
    })
    .expect("a valid tree");
    assert_eq!(tree.len(), koke_ui::limits::MAX_NODES);
    let counted = presence(&tree, MEASURED);
    assert_eq!(counted.present, 2);
    assert_eq!(
        cost_and_nodes(&tree, MEASURED).1,
        2,
        "its layout fits the frame"
    );
    assert_eq!(counted.place, Place::Worker, "built on the worker");

    let small = bound_tree(
        1,
        (SYNC_LAYOUT_COST - 32) / 8 + 1,
        false,
        Some(Mask::of([FOCUSED.0])),
    );
    assert!(small.len() <= SYNC_LAYOUT_NODES);
    assert_eq!(presence(&small, MEASURED).place, Place::Frame);
}
