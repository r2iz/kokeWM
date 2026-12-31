// SPDX-License-Identifier: GPL-3.0-or-later
//! One window's decoration as published (m6-plan 4.12, 3.30, 3.54): the tree, the insets,
//! the boxes, the scene at rest and the hit table, made together from one tree, selection
//! and layout, and never changed after.
//!
//! | Who | Reads |
//! |---|---|
//! | the draw path | [`UiSceneRevision::scene`] while nothing moves, [`UiSceneRevision::scene_with`] while draw-only motion runs (its values live outside the revision and never change it) |
//! | the hit path | [`UiSceneRevision::hits`] only (layout boxes, no motion; ADR-027 decision 5) |
//! | the damage history | [`UiSceneRevision::id`]: a new id is a new revision, whose elements are diffed against the old one's; the elements themselves key on `(window, NodeId, Part)`, which stays across revisions |
//!
//! Guarantees: a revision never changes (every accessor of a revision and its clones returns
//! the same value for its whole life); any change of tree, selection (state, hover, press),
//! layout or window facts is a new revision with a new id; ids never repeat within the
//! process. Equal contents do not mean equal ids.
//!
//! `UiEntity` (U5) holds the current and the pending revision and decides when a pending one
//! becomes current; this type knows nothing of configures.
//!
//! A revision also carries what its publication moves to (m7-plan C16-5): every present node's
//! look at rest ([`UiSceneRevision::looks`], recorded as its scene was made, on the layout
//! worker for a tree too large for the loop) and what its tree declares of motion
//! ([`UiSceneRevision::motion`], shared by the revisions of one tree).
//!
//! | Where a revision's last reference goes | Its parts are dropped |
//! |---|---|
//! | on a thread that defers drops ([`DeferredDrops`]: the main loop's, while the decorations run) | later, where the holder of the [`Released`] they were taken in drops them (the layout worker's thread: `app::ui::layouts::worker`) |
//! | elsewhere | at once |
//!
//! The last reference is the one whose drop ends the revision, on whichever thread that is: two
//! references dropped at once on two threads never leave the parts on a thread that defers
//! drops (J-5720).
//!
//! So do the trees a declaration, a lane's proposal or a hand-over's hold keeps ([`HeldTree`]),
//! and what else the loop lets go of that is as large ([`drop_off_loop`]): a reference dropped
//! on a thread that defers drops goes with the released revisions, where the tree's last
//! reference may end (the largest tree's last drop takes milliseconds: J-5721, J-5801).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use koke_ui::{
    Animator, Built, HitTable, Insets, Layout, Look, NodeId, Selection, StateSet, Tree, UiScene,
    WindowFacts,
};

use super::motion_decl::MotionDecl;
use crate::capture::{Names, SharedNames};

/// A revision's identity: fresh for every [`UiSceneRevision::new`], never repeated within the
/// process, increasing in the order revisions are made.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct UiRevisionId(u64);

impl UiRevisionId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// Its number, as `kokectl debug ui` tells it.
    pub(crate) fn get(self) -> u64 {
        self.0
    }
}

/// An immutable decoration revision; cloning it is cheap (one `Arc`) and shares every part.
/// It is `Send + Sync`.
#[derive(Clone)]
pub(crate) struct UiSceneRevision {
    inner: Arc<Inner>,
}

struct Inner {
    id: UiRevisionId,
    /// None only while the revision ends ([`Inner`]'s drop takes them).
    parts: Option<Parts>,
}

/// What a revision is made of: what its end drops, where the thread it ends on says.
struct Parts {
    tree: Arc<Tree>,
    selection: Selection,
    layout: Layout,
    facts: OwnedFacts,
    names: SharedNames,
    scene: UiScene,
    hits: HitTable,
    looks: BTreeMap<NodeId, Look>,
    motion: Arc<MotionDecl>,
    reach: f64,
    cacheable_static: bool,
    has_backdrop: bool,
    /// Where the tests see it dropped.
    #[cfg(test)]
    _watch: Watch,
}

/// What a thread that defers drops keeps for [`DeferredDrops::take`].
#[expect(dead_code, reason = "each is kept only to be dropped where the bin is")]
enum Garbage {
    /// A released revision's parts.
    Revision(Box<Parts>),
    /// A reference of a tree a holder let go of.
    Tree(LetGoTree),
    /// Anything else the loop lets go of ([`drop_off_loop`]).
    Other(Box<dyn Send>),
}

impl Inner {
    fn parts(&self) -> &Parts {
        self.parts.as_ref().expect("a live revision has its parts")
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(parts) = self.parts.take() {
            defer(Garbage::Revision(Box::new(parts)));
        }
    }
}

/// A tree a declaration, a lane's proposal or a hand-over's hold keeps (J-5721): its drop on a
/// thread that defers drops goes to the layout worker with the released revisions, where the
/// tree's last reference may end; elsewhere it is dropped at once. It reads as the tree's
/// `Arc`.
pub(crate) struct HeldTree(LetGoTree);

/// A tree's reference on its way to its drop; the tests count a large tree's last drop by the
/// thread it happens on.
struct LetGoTree {
    tree: Option<Arc<Tree>>,
    #[cfg(test)]
    audit: Option<audit::Handle>,
}

impl HeldTree {
    /// Holds `tree`.
    pub(crate) fn new(tree: Arc<Tree>) -> Self {
        Self(LetGoTree {
            tree: Some(tree),
            #[cfg(test)]
            audit: audit::current(),
        })
    }

    /// The tree's `Arc`.
    pub(crate) fn arc(&self) -> &Arc<Tree> {
        self.0
            .tree
            .as_ref()
            .expect("a held tree is held until dropped")
    }

    /// The reference itself, held no more (for a holder whose drop defers on its own: a
    /// revision).
    pub(crate) fn into_arc(mut self) -> Arc<Tree> {
        self.0
            .tree
            .take()
            .expect("a held tree is held until dropped")
    }
}

impl std::ops::Deref for HeldTree {
    type Target = Arc<Tree>;

    fn deref(&self) -> &Arc<Tree> {
        self.arc()
    }
}

impl Clone for HeldTree {
    fn clone(&self) -> Self {
        Self::new(Arc::clone(self.arc()))
    }
}

impl std::fmt::Debug for HeldTree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HeldTree")
            .field(&self.0.tree.as_ref().map(|t| t.len()))
            .finish()
    }
}

impl Drop for HeldTree {
    fn drop(&mut self) {
        if self.0.tree.is_some() {
            defer(Garbage::Tree(LetGoTree {
                tree: self.0.tree.take(),
                #[cfg(test)]
                audit: self.0.audit.take(),
            }));
        }
    }
}

impl Drop for LetGoTree {
    fn drop(&mut self) {
        let Some(tree) = self.tree.take() else {
            return;
        };
        #[cfg(test)]
        if let Some(audit) = &self.audit
            && Arc::strong_count(&tree) == 1
            && tree.len() > koke_ui::limits::SYNC_LAYOUT_NODES
        {
            audit.dropped_large_tree();
        }
        drop(tree);
    }
}

/// Lets go of `garbage`, as large to drop as a tree, on this thread: where a thread that defers
/// drops sends its released revisions, else at once.
pub(crate) fn drop_off_loop<T: Send + 'static>(garbage: T) {
    defer(Garbage::Other(Box::new(garbage)));
}

/// A revision's parts as the tests see them dropped: the audit's count and the drop hook.
#[cfg(test)]
struct Watch {
    id: UiRevisionId,
    audit: Option<audit::Handle>,
}

#[cfg(test)]
impl Drop for Watch {
    fn drop(&mut self) {
        drop_hook::dropped(self.id);
        if let Some(audit) = &self.audit {
            audit.dropped_revision();
        }
    }
}

struct OwnedFacts {
    states: StateSet,
    title: String,
    app_id: String,
}

impl UiSceneRevision {
    /// The revision of `tree` as `selection` has it, laid out as `layout` (which must be
    /// `koke_ui::layout` of a `LayoutInput` made from the same tree and selection), for a
    /// window of `facts` (kept, so that [`Self::scene_with`] shows the same texts). Builds the
    /// scene at rest (recording its looks), the hit table and the tree's declared motion;
    /// mints a fresh id.
    pub(crate) fn new(
        tree: Arc<Tree>,
        selection: Selection,
        layout: Layout,
        facts: &WindowFacts<'_>,
    ) -> Self {
        debug_assert_eq!(
            layout.insets(),
            tree.insets(selection.combination()),
            "the layout is of this tree and selection"
        );
        let recorder = Looks::default();
        let scene = UiScene::new(&tree, &selection, &layout, facts, &recorder);
        let hits = HitTable::new(&tree, &selection, &layout);
        #[cfg(test)]
        if let Some(audit) = audit::current() {
            for work in [audit::Work::Scene, audit::Work::Hits] {
                audit.did(work, &tree, selection.combination());
            }
        }
        let motion = Arc::new(MotionDecl::of(&tree));
        Self::whole(
            tree,
            Built {
                selection,
                layout,
                scene,
                hits,
                looks: recorder.0.into_inner(),
            },
            motion,
            facts,
            &[],
        )
    }

    /// The revision of `tree` as `built` has it (`koke_ui::build` of the tree for a window of
    /// `facts`, on the layout worker or in the loop: `layouts::job`), `motion` what the tree
    /// declares (`MotionDecl::of` it): its scene, hit table and looks as built; mints a fresh
    /// id. `told` are the names the tree itself may have been made under ([`Self::names`]).
    pub(crate) fn built(
        tree: Arc<Tree>,
        built: Built,
        motion: Arc<MotionDecl>,
        facts: &WindowFacts<'_>,
        told: &[Arc<Names>],
    ) -> Self {
        debug_assert!(built.selection.is_of_tree(&tree), "built of this tree");
        debug_assert_eq!(
            built.layout.insets(),
            tree.insets(built.selection.combination()),
            "the layout is of this tree and selection"
        );
        Self::whole(tree, built, motion, facts, told)
    }

    fn whole(
        tree: Arc<Tree>,
        built: Built,
        motion: Arc<MotionDecl>,
        facts: &WindowFacts<'_>,
        told: &[Arc<Names>],
    ) -> Self {
        let Built {
            selection,
            layout,
            scene,
            hits,
            looks,
        } = built;
        let names = Arc::new(Names::new(facts.app_id, facts.title));
        let former = told.iter().filter(|told| **told != names).cloned();
        let names = former.chain([Arc::clone(&names)]).collect();
        let facts = OwnedFacts {
            states: facts.states,
            title: facts.title().to_owned(),
            app_id: facts.app_id.to_owned(),
        };
        let id = UiRevisionId::next();
        #[cfg(test)]
        let audit = audit::current();
        #[cfg(test)]
        if let Some(audit) = &audit {
            audit.made_revision();
        }
        let reach = crate::app::decoration::decoration_reach(&scene);
        let cacheable_static =
            crate::app::ui::paint::decorations::is_cacheable_static_scene(&scene);
        let has_backdrop = scene
            .items()
            .iter()
            .any(|item| matches!(item.paint, koke_ui::Paint::Backdrop(_)));
        let inner = Arc::new(Inner {
            id,
            parts: Some(Parts {
                tree,
                selection,
                layout,
                facts,
                names,
                scene,
                hits,
                looks,
                motion,
                reach,
                cacheable_static,
                has_backdrop,
                #[cfg(test)]
                _watch: Watch { id, audit },
            }),
        });
        Self { inner }
    }

    /// Its identity; equal ids mean the same revision (a clone).
    pub(crate) fn id(&self) -> UiRevisionId {
        self.inner.id
    }

    /// The tree it was made from.
    pub(crate) fn tree(&self) -> &Tree {
        &self.inner.parts().tree
    }

    /// The tree it was made from, shared.
    pub(crate) fn tree_arc(&self) -> &Arc<Tree> {
        &self.inner.parts().tree
    }

    /// Every node its scene composes (present, under a drawn parent, not the client area),
    /// with its look at rest: what the node's motion moves to.
    pub(crate) fn looks(&self) -> &BTreeMap<NodeId, Look> {
        &self.inner.parts().looks
    }

    /// What its tree declares of its nodes' motion.
    pub(crate) fn motion(&self) -> &Arc<MotionDecl> {
        &self.inner.parts().motion
    }

    /// The selection it was made from.
    #[cfg(test)]
    pub(crate) fn selection(&self) -> &Selection {
        &self.inner.parts().selection
    }

    /// The combination of its tree's state space it shows (`koke_ui::Combination`).
    pub(crate) fn combination(&self) -> u8 {
        self.inner.parts().selection.combination().0
    }

    /// The window's state atoms it was made for (a UI fill's state word: m7-plan 4.7).
    pub(crate) fn states(&self) -> koke_ui::StateSet {
        self.inner.parts().facts.states
    }

    /// The names that count for its texts (ADR-045): those of the facts it was made for, whole,
    /// and those its tree may have been made under.
    pub(crate) fn names(&self) -> &SharedNames {
        &self.inner.parts().names
    }

    /// The insets around the client area, logical px.
    pub(crate) fn insets(&self) -> Insets {
        self.inner.parts().layout.insets()
    }

    /// The laid-out boxes (what FLIP starts from).
    pub(crate) fn layout(&self) -> &Layout {
        &self.inner.parts().layout
    }

    /// How far past its frame the decoration at rest may draw, logical px.
    pub(crate) fn reach(&self) -> f64 {
        self.inner.parts().reach
    }

    /// Whether the scene at rest holds only pure static items cacheable across frames.
    pub(crate) fn is_cacheable_static(&self) -> bool {
        self.inner.parts().cacheable_static
    }

    /// Whether the scene at rest contains any backdrop item.
    pub(crate) fn has_backdrop(&self) -> bool {
        self.inner.parts().has_backdrop
    }

    /// What to draw with no motion: the draw path's input while nothing moves.
    pub(crate) fn scene(&self) -> &UiScene {
        &self.inner.parts().scene
    }

    /// What to draw with `animator`'s draw-only values (equal to [`Self::scene`] for
    /// [`AtRest`](koke_ui::AtRest)); the revision is unchanged.
    pub(crate) fn scene_with(&self, animator: &dyn Animator) -> UiScene {
        let inner = self.inner.parts();
        #[cfg(test)]
        if let Some(audit) = audit::current() {
            audit.did(
                audit::Work::MotionScene,
                &inner.tree,
                inner.selection.combination(),
            );
        }
        let facts = WindowFacts {
            states: inner.facts.states,
            title: &inner.facts.title,
            app_id: &inner.facts.app_id,
        };
        UiScene::new(
            &inner.tree,
            &inner.selection,
            &inner.layout,
            &facts,
            animator,
        )
    }

    /// What the pointer is on: the hit path's only input.
    pub(crate) fn hits(&self) -> &HitTable {
        &self.inner.parts().hits
    }

    /// Its text form (`koke_ui::describe`; `kokectl debug ui`): a title by its length only.
    pub(crate) fn describe(&self) -> String {
        let inner = self.inner.parts();
        let facts = WindowFacts {
            states: inner.facts.states,
            title: &inner.facts.title,
            app_id: &inner.facts.app_id,
        };
        koke_ui::describe(
            &inner.tree,
            &inner.selection,
            &inner.layout,
            &inner.hits,
            &inner.scene,
            &facts,
        )
    }
}

/// Leaves every node at rest and keeps the looks the scene asked for.
#[derive(Default)]
struct Looks(RefCell<BTreeMap<NodeId, Look>>);

impl Animator for Looks {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        self.0.borrow_mut().insert(node, target.clone());
        None
    }
}

/// The most a thread keeps for [`DeferredDrops::take`] (revisions, trees and the rest); past it
/// they are dropped at once (a loop lets go of a few a window).
const MAX_DEFERRED: usize = 4096;

thread_local! {
    /// What was let go of on this thread while it defers drops ([`DeferredDrops`]).
    static DEFERRED: RefCell<Option<Vec<Garbage>>> = const { RefCell::new(None) };
    /// How many [`DeferredDrops`] live on this thread.
    static DEFERRING: Cell<usize> = const { Cell::new(0) };
}

/// Keeps `garbage` for [`DeferredDrops::take`] while this thread defers drops (and has room);
/// else drops it at once.
fn defer(garbage: Garbage) {
    let _ = DEFERRED.try_with(move |deferred| {
        let mut deferred = deferred.try_borrow_mut();
        match deferred.as_mut().ok().and_then(|d| d.as_mut()) {
            Some(bin) if bin.len() < MAX_DEFERRED => bin.push(garbage),
            _ => drop(garbage),
        }
    });
}

/// Revisions whose last references went on a thread that defers drops, and the trees and the
/// rest let go of there: dropped where this is dropped (it may cross threads).
#[must_use = "dropped where it is dropped"]
pub(crate) struct Released(Vec<Garbage>);

impl Released {
    /// How many revisions.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0
            .iter()
            .filter(|g| matches!(g, Garbage::Revision(_)))
            .count()
    }

    /// Whether none.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Released {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Released").field(&self.0.len()).finish()
    }
}

/// While one lives on a thread, a revision whose last reference goes there is kept, to be
/// taken ([`Self::take`]) and dropped elsewhere (the main loop's: a released revision of a large
/// tree costs 36–133 µs to drop, its tree not counted: P0-5). Once the last on the thread is
/// dropped, what is still kept is dropped and drops are at once again.
pub(crate) struct DeferredDrops(std::marker::PhantomData<*const ()>);

impl DeferredDrops {
    /// Starts deferring this thread's drops of revisions.
    pub(crate) fn begin() -> Self {
        DEFERRING.with(|n| n.set(n.get() + 1));
        DEFERRED.with_borrow_mut(|d| {
            d.get_or_insert_with(Vec::new);
        });
        Self(std::marker::PhantomData)
    }

    /// How many revisions released on this thread are kept.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        DEFERRED.with_borrow(|d| {
            d.as_ref().map_or(0, |d| {
                d.iter()
                    .filter(|g| matches!(g, Garbage::Revision(_)))
                    .count()
            })
        })
    }

    /// How many of the rest let go of on this thread ([`drop_off_loop`]) are kept.
    #[cfg(test)]
    pub(crate) fn kept_let_go(&self) -> usize {
        DEFERRED.with_borrow(|d| {
            d.as_ref().map_or(0, |d| {
                d.iter().filter(|g| matches!(g, Garbage::Other(_))).count()
            })
        })
    }

    /// The revisions released on this thread since the last call.
    pub(crate) fn take(&self) -> Released {
        Released(DEFERRED.with_borrow_mut(|d| d.as_mut().map(std::mem::take).unwrap_or_default()))
    }
}

impl Drop for DeferredDrops {
    fn drop(&mut self) {
        let last = DEFERRING.with(|n| {
            n.set(n.get().saturating_sub(1));
            n.get() == 0
        });
        if last {
            let kept = DEFERRED.with_borrow_mut(Option::take);
            drop(kept);
        }
    }
}

impl std::fmt::Debug for DeferredDrops {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeferredDrops")
    }
}

impl std::fmt::Debug for UiSceneRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiSceneRevision")
            .field("id", &self.inner.id)
            .field("nodes", &self.inner.parts().tree.len())
            .finish_non_exhaustive()
    }
}

/// The decorations' work and revisions an audit's thread (the main loop's, in a test) saw made,
/// and where: on its own thread or another (the layout worker's), for trees the loop builds or
/// the worker builds (`koke_ui::presence`); and how many of its revisions are still alive
/// anywhere (a revision that outlives its use is a leak) and where the others were dropped. It
/// holds none of them. A layout job made on the audit's thread is counted on whichever thread
/// it runs ([`audit`]).
#[cfg(test)]
pub(crate) struct RevisionAudit {
    handle: audit::Handle,
}

#[cfg(test)]
impl RevisionAudit {
    /// Starts recording what this thread, and the layout jobs it makes, do, until the audit is
    /// dropped.
    ///
    /// # Panics
    /// If an audit already runs on this thread.
    pub(crate) fn begin() -> Self {
        Self {
            handle: audit::begin(),
        }
    }

    /// How many of the revisions made since [`Self::begin`] are still alive.
    pub(crate) fn live_count(&self) -> usize {
        self.handle.live()
    }

    /// How many revisions were made since [`Self::begin`], alive or not.
    pub(crate) fn made(&self) -> usize {
        self.handle.made()
    }

    /// How many of them were dropped on `on`.
    pub(crate) fn dropped(&self, on: audit::On) -> usize {
        self.handle.dropped(on)
    }

    /// How many trees of more than `koke_ui::limits::SYNC_LAYOUT_NODES` nodes ended on `on`
    /// as a holder of the audit's thread let go of their last reference ([`HeldTree`]).
    pub(crate) fn large_trees_dropped(&self, on: audit::On) -> usize {
        self.handle.large_trees_dropped(on)
    }

    /// How many times `work` was done on `on` for a tree `placed` builds.
    pub(crate) fn did(&self, work: audit::Work, on: audit::On, placed: audit::On) -> usize {
        self.handle.count(work, on, placed)
    }

    /// The selections, layouts, scenes at rest and hit tables the audit's thread made of trees
    /// the worker builds (none, m7-plan C16-4: the loop never builds a large tree).
    pub(crate) fn loop_built_worker_trees(&self) -> usize {
        audit::Work::BUILT
            .iter()
            .map(|w| self.did(*w, audit::On::Loop, audit::On::Worker))
            .sum()
    }

    /// The next layout job made on the audit's thread ends the thread that runs it (the
    /// layout worker's: as a crash of it would; L2-1).
    pub(crate) fn end_the_worker_s_next_job(&self) {
        self.handle.end_next_job();
    }

    /// [`Self::loop_built_worker_trees`] and the publications' retargets the audit's thread
    /// worked out for trees the worker builds (none: J-5998 prepares them on the worker).
    pub(crate) fn loop_worked_worker_trees(&self) -> usize {
        self.loop_built_worker_trees()
            + self.did(audit::Work::Retarget, audit::On::Loop, audit::On::Worker)
    }
}

#[cfg(test)]
impl Drop for RevisionAudit {
    fn drop(&mut self) {
        audit::end();
    }
}

#[cfg(test)]
pub(crate) mod audit;

/// The tests' hook on where revisions are dropped: the thread each watched one was dropped on.
#[cfg(test)]
pub(crate) mod drop_hook {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::thread::ThreadId;

    use super::UiRevisionId;

    static WATCHED: Mutex<Option<HashMap<UiRevisionId, Option<ThreadId>>>> = Mutex::new(None);

    fn with<T>(f: impl FnOnce(&mut HashMap<UiRevisionId, Option<ThreadId>>) -> T) -> T {
        let mut watched = WATCHED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(watched.get_or_insert_with(HashMap::new))
    }

    /// Watches where revision `id` is dropped.
    pub(crate) fn watch(id: UiRevisionId) {
        with(|w| w.insert(id, None));
    }

    /// The thread watched revision `id` was dropped on (none: not yet), and forgets it once
    /// dropped.
    pub(crate) fn dropped_on(id: UiRevisionId) -> Option<ThreadId> {
        with(|w| {
            let on = w.get(&id).copied().flatten();
            if on.is_some() {
                w.remove(&id);
            }
            on
        })
    }

    pub(super) fn dropped(id: UiRevisionId) {
        with(|w| {
            if let Some(on) = w.get_mut(&id) {
                *on = Some(std::thread::current().id());
            }
        });
    }
}

#[cfg(test)]
mod tests;
