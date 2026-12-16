// SPDX-License-Identifier: GPL-3.0-or-later
//! What a revision's publication moves, worked out before it is published (m7-plan C16-5,
//! CX1-10; J-5922, J-5918 (ii)): over which revision ([`Prepared::base`]: the one the window
//! shows when it was asked for), whether the window's size changed, and what changes of each
//! node: each changed channel of a node's look at rest, with the value it moves from and to and
//! its animation, or that it goes to its new value at once; the boxes that moved, appeared and
//! left (FLIP), each with the animation of its box or at once; the nodes whose tracks changed.
//! The layout worker works it out with the revision of a tree too large for the loop; the loop
//! works out the others' at their publication.
//!
//! It holds no values that move: the springs' values and velocities are sampled where it is
//! published, on the main loop, from what the window draws then, and the loop applies the
//! changes in their order (`playback::window`), reading no look. Published over another
//! revision than its base (another lane's publication came between), it is of no use: the
//! entity asks for the revision again over the one shown (`app::ui::entity`), and the
//! playback never moves from a base it does not show.

use std::collections::BTreeMap;
use std::sync::Arc;

use koke_ui::{
    Animation, Combination, Flip, Laid, Layout, Look, Moved, NodeId, Property, Tree, UiRect,
};

use koke_anim::VectorSpace;

use super::channel::{Channel, Numbers, Shape};
use crate::app::ui::motion_decl::MotionDecl;
use crate::app::ui::revision::{UiRevisionId, UiSceneRevision};

/// A window's publication's own part (its pins, its insets, the draw path and the pointer), in
/// [`Prepared::work`]'s units (inferred: about 4 µs).
const PUBLICATION_OWN: usize = 16;
/// The changes that go at once a unit of [`Prepared::work`] (inferred).
const AT_ONCE_PER_UNIT: usize = 64;
/// The nodes a publication worked out where it is published walks a unit of
/// [`Prepared::work`] (inferred: comparing two looks and a box).
const WALKED_PER_UNIT: usize = 4;

/// What a window's publication applies on the main loop (J-5918 (i): the size of the loop's
/// publication unit, `ui_clock::UnitKind::Publication`), in [`Prepared::work`]'s units: its own
/// part, and what was `prepared` or, worked out where it is published, its `nodes` walked; a
/// publication of another tree than its base's (or over none) walks its `nodes` too.
pub(crate) fn publication_work(prepared: Option<&Prepared>, nodes: usize) -> usize {
    let walked = nodes.div_ceil(WALKED_PER_UNIT);
    PUBLICATION_OWN
        + match prepared {
            // A new tree's publication walks it on the main loop (the playback's first
            // decoration, the draw path's and the pins' new tree; J-6004, J-6014).
            Some(p) if p.new_tree => p.work() + walked,
            Some(p) => p.work(),
            None => walked,
        }
}

/// A publication worked out over its base (the table of
/// [`self`](crate::app::ui::playback::prepared)).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Prepared {
    base: Option<UiRevisionId>,
    /// Its tree is not its base's (or it has no base).
    new_tree: bool,
    resized: bool,
    flip: Flip,
    moves: Vec<Retarget>,
    /// The numbers of [`Self::moves`], each sized to them (J-6023, L2-3).
    numbers: Vec<f64>,
    at_once: Vec<(NodeId, Channel)>,
    motion_changed: Vec<NodeId>,
    appeared: Vec<Option<(UiRect, Animation)>>,
    moved: Vec<Option<Animation>>,
    left: Vec<(Laid, Option<Animation>)>,
}

/// A channel of a node that moves to its new value, as its animation has it: from where it is
/// drawn if it moves already in this shape, else from `from` (the base's look at rest). Its
/// numbers are its publication's ([`Prepared::moves`]).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Retarget {
    pub(super) id: NodeId,
    pub(super) channel: Channel,
    pub(super) shape: Shape,
    from: Span,
    to: Span,
    pub(super) animation: Animation,
}

/// Where a channel's numbers lie in its publication's store: those after them are zero.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Span {
    start: u32,
    len: u8,
}

impl Span {
    /// `numbers` put in `store`, less their trailing zeros.
    fn put(store: &mut Vec<f64>, numbers: &Numbers) -> Self {
        let len = numbers
            .0
            .iter()
            .rposition(|v| v.to_bits() != 0)
            .map_or(0, |i| i + 1);
        let start = u32::try_from(store.len()).expect("a publication's numbers fit in u32");
        store.extend_from_slice(&numbers.0[..len]);
        Self {
            start,
            len: u8::try_from(len).expect("at most 32 numbers"),
        }
    }

    /// The numbers it holds of `store`.
    fn read(self, store: &[f64]) -> Numbers {
        let mut n = Numbers::ZERO;
        let start = self.start as usize;
        n.0[..usize::from(self.len)].copy_from_slice(&store[start..start + usize::from(self.len)]);
        n
    }
}

impl Prepared {
    /// The publication over `base` (none: over no revision of a tree) of a revision of `tree`
    /// in `combination` whose looks at rest are `looks`, laid out as `layout`, whose tree
    /// declares `motion`.
    pub(crate) fn over(
        base: Option<&UiSceneRevision>,
        tree: &Arc<Tree>,
        #[cfg_attr(not(test), expect(unused_variables))] combination: Combination,
        looks: &BTreeMap<NodeId, Look>,
        layout: &Layout,
        motion: &Arc<MotionDecl>,
    ) -> Self {
        #[cfg(test)]
        if base.is_some()
            && let Some(audit) = crate::app::ui::revision::audit::current()
        {
            audit.did(
                crate::app::ui::revision::audit::Work::Retarget,
                tree,
                combination,
            );
        }
        let Some(base) = base else {
            return Self {
                base: None,
                new_tree: true,
                resized: false,
                flip: Flip::default(),
                moves: Vec::new(),
                numbers: Vec::new(),
                at_once: Vec::new(),
                motion_changed: Vec::new(),
                appeared: Vec::new(),
                moved: Vec::new(),
                left: Vec::new(),
            };
        };
        let before = base.looks();
        let (mut moves, mut at_once, mut numbers) = (Vec::new(), Vec::new(), Vec::new());
        for (id, new) in looks {
            let (Some(old), Some(decl)) = (before.get(id), motion.get(id)) else {
                continue;
            };
            if same_at_rest(old, new) {
                continue;
            }
            for channel in Channel::ALL {
                let (Some((old_shape, from)), Some((shape, to))) =
                    (channel.read(old), channel.read(new))
                else {
                    at_once.push((*id, channel));
                    continue;
                };
                if old_shape == shape && from == to {
                    continue;
                }
                let animation = decl.animation(channel.property());
                if old_shape != shape || matches!(animation, Animation::None) {
                    at_once.push((*id, channel));
                    continue;
                }
                moves.push(Retarget {
                    id: *id,
                    channel,
                    shape,
                    from: Span::put(&mut numbers, &from),
                    to: Span::put(&mut numbers, &to),
                    animation: animation.clone(),
                });
            }
        }
        let motion_changed = if Arc::ptr_eq(base.motion(), motion) {
            Vec::new()
        } else {
            motion
                .motion_changed(base.motion())
                .into_iter()
                .filter(|id| looks.contains_key(id))
                .collect()
        };
        let resized = base.layout().outer().size() != layout.outer().size();
        let flip = layout.flip_from(base.layout());
        let boxed = |decl: &MotionDecl, id: &NodeId| {
            let animation = decl
                .get(id)
                .map_or(&Animation::None, |d| d.animation(Property::Layout));
            (!resized && !matches!(animation, Animation::None)).then(|| animation.clone())
        };
        let appeared = flip
            .appeared
            .iter()
            .map(|id| Some((layout.get(*id)?.frame, boxed(motion, id)?)))
            .collect();
        let moved = flip.moved.iter().map(|m| boxed(motion, &m.id)).collect();
        let old_decl = base.motion();
        let gone: std::collections::BTreeSet<NodeId> = flip.left.iter().map(|l| l.id).collect();
        let left = flip
            .left
            .iter()
            .filter(|l| {
                let parent = old_decl.get(&l.id).and_then(|d| d.parent);
                !parent.is_some_and(|p| gone.contains(&p))
            })
            .map(|l| (*l, boxed(old_decl, &l.id)))
            .collect();
        Self {
            base: Some(base.id()),
            new_tree: !Arc::ptr_eq(base.tree_arc(), tree),
            resized,
            flip,
            moves,
            numbers,
            at_once,
            motion_changed,
            appeared,
            moved,
            left,
        }
    }

    /// The revision it was worked out over.
    pub(crate) fn base(&self) -> Option<UiRevisionId> {
        self.base
    }

    /// What its publication applies on the main loop, in units of about a channel's retarget
    /// (J-5918 (i)): each channel that moves and each box that moves, fades in or fades out one;
    /// the channels and boxes that go at once and the nodes whose tracks are held a sixty-fourth
    /// each (each only looked up among the window's moving nodes).
    pub(crate) fn work(&self) -> usize {
        let boxes = self.appeared.iter().map(Option::is_some);
        let boxes = boxes
            .chain(self.moved.iter().map(Option::is_some))
            .chain(self.left.iter().map(|(_, a)| a.is_some()));
        let (mut moving, mut at_once) = (self.moves.len(), self.at_once.len());
        for animated in boxes {
            if animated {
                moving += 1;
            } else {
                at_once += 1;
            }
        }
        moving + (at_once + self.motion_changed.len()).div_ceil(AT_ONCE_PER_UNIT)
    }

    /// Whether the window's size changed (the boxes do not move: G2-08).
    pub(super) fn resized(&self) -> bool {
        self.resized
    }

    /// The boxes that moved, appeared and left.
    #[cfg(test)]
    pub(super) fn flip(&self) -> &Flip {
        &self.flip
    }

    /// The channels that move, in the order of the nodes and of [`Channel::ALL`], each with the
    /// numbers it moves from and to.
    pub(super) fn moves(&self) -> impl Iterator<Item = (&Retarget, Numbers, Numbers)> {
        self.moves
            .iter()
            .map(|m| (m, m.from.read(&self.numbers), m.to.read(&self.numbers)))
    }

    /// The channels that go to their new values at once.
    pub(super) fn at_once(&self) -> &[(NodeId, Channel)] {
        &self.at_once
    }

    /// The nodes of both revisions whose looks at rest differ in more than their box, in order.
    #[cfg(test)]
    pub(super) fn changed(&self) -> Vec<NodeId> {
        let mut changed: Vec<NodeId> = self
            .moves
            .iter()
            .map(|m| m.id)
            .chain(self.at_once.iter().map(|(id, _)| *id))
            .collect();
        changed.sort_unstable();
        changed.dedup();
        changed
    }

    /// The nodes of the new revision both trees declare whose tracks changed.
    pub(super) fn motion_changed(&self) -> &[NodeId] {
        &self.motion_changed
    }

    /// The nodes laid out now and not before, each with its box and the animation it fades in
    /// with (none: at once).
    pub(super) fn appeared(&self) -> impl Iterator<Item = (NodeId, Option<&(UiRect, Animation)>)> {
        self.flip
            .appeared
            .iter()
            .copied()
            .zip(self.appeared.iter().map(Option::as_ref))
    }

    /// The boxes that moved, each with the animation it moves with (none: at once).
    pub(super) fn moved(&self) -> impl Iterator<Item = (&Moved, Option<&Animation>)> {
        self.flip
            .moved
            .iter()
            .zip(self.moved.iter().map(Option::as_ref))
    }

    /// The nodes that left whose parent stayed, each in its last box with the animation it
    /// fades out with (none: it goes at once).
    pub(super) fn left_roots(&self) -> &[(Laid, Option<Animation>)] {
        &self.left
    }

    /// Every node that left.
    pub(super) fn left(&self) -> &[Laid] {
        &self.flip.left
    }
}

/// Whether two looks at rest are the same but for their boxes (which FLIP moves).
fn same_at_rest(a: &Look, b: &Look) -> bool {
    let Look {
        frame: _,
        fill,
        border_width,
        border_color,
        corner_radius,
        opacity,
        color,
        shadows,
        backdrop,
        offset,
        scale,
        rotation,
        tint,
        text_shadows,
    } = a;
    *fill == b.fill
        && *border_width == b.border_width
        && *border_color == b.border_color
        && *corner_radius == b.corner_radius
        && *opacity == b.opacity
        && *color == b.color
        && *shadows == b.shadows
        && *backdrop == b.backdrop
        && *offset == b.offset
        && *scale == b.scale
        && *rotation == b.rotation
        && *tint == b.tint
        && *text_shadows == b.text_shadows
}
