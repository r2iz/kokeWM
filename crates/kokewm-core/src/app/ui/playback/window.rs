// SPDX-License-Identifier: GPL-3.0-or-later
//! One window's draw-only motion (the table of [`super`]): its nodes' channels, FLIP boxes,
//! tracks and bindings, the nodes fading out of the revision they left, and the inputs its
//! bindings read. A live cursor's tree plays by the same model under its own rule
//! ([`PlayRule`]; m8-plan 3.2, J-8432).
//!
//! | Rule | Hovered | Pressed | CLICK | The pointer drives a binding |
//! |---|---|---|---|---|
//! | [`PlayRule::Decoration`] | the nodes the pointer is on | the nodes the press is on | a release on a hovered node | while the pointer is on its node |
//! | [`PlayRule::Cursor`] | none | every node, while a press is held | every release but a cancel's (a cancel releases alone) | while the pointer is anywhere |
//!
//! An angle's binding reads its source's [`Heading`], which advances as the input comes; the
//! value it drove last is kept with it then too, so that what an output draws at its time
//! never hangs on the order the outputs draw in (J-8433).
//!
//! A binding with a chase or a spin back (judgment-log 132.3) draws by `koke_ui::animate`'s
//! bound model: its chase starts again at each input that changes the value it drives, from
//! the value drawn then (an input that leaves it as it was lets the chase go on); its way back
//! starts from the value drawn; its source coming on again lets its way back go on until the
//! source reads (an angle's first angle), which unwinds near the way back's value, the chase
//! starting from there. A chase moves within its binding's slot (no motion of the budget) and
//! asks for frames until it lands.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use koke_time::MonoTime;
use koke_ui::animate::{Ending, FlipBox, Heading, Input, Reading, TrackPlay, Transition, Velocity};
use koke_ui::{
    Animation, Animator, BindTarget, Binding, BindingSource, InputComponent, Look, NodeId,
    PointerState, Property, SpringSpec, Trigger, UiPoint, UiRect, UiScene,
};

use super::Budget;
use super::channel::{self, Channel, Numbers, Shape};
use super::prepared::{Prepared, Retarget};
use crate::app::ui::budget::Holding;
use crate::app::ui::motion_decl::MotionDecl;
use crate::app::ui::revision::{UiRevisionId, UiSceneRevision};

/// A binding's target, as the tables of a window's bindings order them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct Bound(BindTarget);

impl Bound {
    fn rank(self) -> u8 {
        match self.0 {
            BindTarget::OffsetX => 0,
            BindTarget::OffsetY => 1,
            BindTarget::Scale => 2,
            BindTarget::ScaleX => 3,
            BindTarget::ScaleY => 4,
            BindTarget::Rotation => 5,
            BindTarget::Opacity => 6,
            BindTarget::FillMix => 7,
            BindTarget::ColorMix => 8,
            BindTarget::ShadowMix => 9,
            BindTarget::TextShadowMix => 10,
        }
    }
}

impl PartialOrd for Bound {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Bound {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
    }
}

/// One node's motion.
#[derive(Clone, Debug, Default)]
struct NodeMotion {
    /// The channels moving to its target, each with the shape it moves in.
    channels: BTreeMap<Channel, (Shape, Transition<Numbers>)>,
    /// Its drawn box while it moves, fades in or fades out (FLIP).
    flip: Option<FlipBox>,
    /// Its tracks, one a property.
    tracks: Vec<TrackPlay>,
    /// Its bindings' values on their way back to the declared ones.
    returns: BTreeMap<Bound, Returning>,
}

/// A binding's value on its way back to the declared one: the binding it was of (drawn by
/// it though a redeclaration took it away), and its way back (a spring or a spin back).
#[derive(Clone, Debug)]
struct Returning {
    binding: Binding,
    transition: Transition<f64>,
}

impl NodeMotion {
    fn is_still(&self, now: MonoTime) -> bool {
        self.channels.values().all(|(_, t)| t.is_done(now))
            && self.flip.as_ref().is_none_or(|f| f.is_done(now))
            && self.tracks.iter().all(|t| t.is_done(now))
            && self.returns.values().all(|r| r.transition.is_done(now))
    }

    fn moving(&self, now: MonoTime) -> usize {
        self.channels
            .values()
            .filter(|(_, t)| !t.is_done(now))
            .count()
            + usize::from(self.flip.as_ref().is_some_and(|f| !f.is_done(now)))
            + self
                .returns
                .values()
                .filter(|r| !r.transition.is_done(now))
                .count()
    }
}

/// The nodes that left a revision and fade out where it laid them.
#[derive(Clone, Debug)]
struct Fading {
    /// The revision they left.
    revision: UiSceneRevision,
    /// The nodes that fade (a left node whose parent stayed).
    roots: BTreeSet<NodeId>,
    /// Every left node drawn (the roots and their subtrees), each with the root it fades
    /// with (it goes with that root).
    members: BTreeMap<NodeId, NodeId>,
    /// The roots' ancestors (drawn as their transforms alone).
    ancestors: BTreeSet<NodeId>,
}

/// Where an input of the bindings is.
#[derive(Clone, Debug, Default)]
struct Source {
    origin: [f64; 2],
    at: [f64; 2],
    velocity: Velocity,
}

impl Source {
    fn starting(at: [f64; 2], now: MonoTime) -> Self {
        let mut velocity = Velocity::new();
        velocity.push(now, at);
        Self {
            origin: at,
            at,
            velocity,
        }
    }

    fn moved(&mut self, at: [f64; 2], now: MonoTime) {
        self.at = at;
        self.velocity.push(now, at);
    }
}

/// The pointer on the decoration, as the bindings and the triggers read it.
#[derive(Clone, Debug, Default)]
struct Pointer {
    at: Option<UiPoint>,
    velocity: Velocity,
    hovered: Vec<NodeId>,
    pressed: Vec<NodeId>,
    press_at: Option<[f64; 2]>,
    /// Its velocity's direction.
    heading: Heading,
    /// The press's offset's direction (none while no press is held).
    press_heading: Heading,
}

impl Pointer {
    /// Its headings read the input at `now`, as it comes (J-8433): the velocity's while it is
    /// somewhere, the press's offset's while a press is held (a new one each press).
    fn aim(&mut self, now: MonoTime) {
        let Some(at) = self.at else {
            return;
        };
        let velocity = self.velocity.at(now);
        let aimed = |offset| Input {
            offset,
            velocity,
            angle: None,
        };
        self.heading
            .read(BindingSource::Pointer, aimed([0.0, 0.0]), now);
        match self.press_at {
            Some(origin) => {
                self.press_heading.read(
                    BindingSource::Press,
                    aimed([at.x() - origin[0], at.y() - origin[1]]),
                    now,
                );
            }
            None => self.press_heading = Heading::new(),
        }
    }
}

/// Whose rules a motion plays its tree's pointer by (the table of [`self`](self)).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum PlayRule {
    /// A window's decoration's.
    #[default]
    Decoration,
    /// A live cursor's tree's (m8-plan 3.2, m8-stage5-freeze 1.4).
    Cursor,
}

impl PlayRule {
    /// The nodes hovered with the pointer on `state`'s.
    fn hovered(self, state: &PointerState) -> Vec<NodeId> {
        match self {
            Self::Decoration => state.hovered.clone(),
            Self::Cursor => Vec::new(),
        }
    }

    /// The nodes pressed with the pointer on `state`'s, of `shown`'s.
    fn pressed(self, state: &PointerState, shown: Option<&UiSceneRevision>) -> Vec<NodeId> {
        match self {
            Self::Decoration => state.pressed.clone(),
            Self::Cursor if state.pressed.is_empty() => Vec::new(),
            Self::Cursor => shown.map_or_else(Vec::new, |s| s.looks().keys().copied().collect()),
        }
    }

    /// The nodes of a release of `released` that click, `hovered` those hovered then.
    fn clicked(self, released: &[NodeId], hovered: &[NodeId]) -> Vec<NodeId> {
        match self {
            Self::Decoration => released
                .iter()
                .copied()
                .filter(|n| hovered.contains(n))
                .collect(),
            Self::Cursor => released.to_vec(),
        }
    }

    /// Whether a cancel releases the nodes pressed (no CLICK).
    fn releases_on_cancel(self) -> bool {
        self == Self::Cursor
    }

    /// Whether the pointer drives `node`'s bindings of it.
    fn drives(self, pointer: &Pointer, node: NodeId) -> bool {
        pointer.at.is_some()
            && match self {
                Self::Decoration => pointer.hovered.contains(&node),
                Self::Cursor => true,
            }
    }
}

/// One window's draw-only motion. Its nodes' targets are the shown revision's looks at rest,
/// and what they declare of motion its tree's (`UiSceneRevision::looks`, `motion`).
#[derive(Clone, Debug, Default)]
pub(crate) struct WindowMotion {
    rule: PlayRule,
    nodes: BTreeMap<NodeId, NodeMotion>,
    shown: Option<UiSceneRevision>,
    fading: Vec<Fading>,
    pointer: Pointer,
    drag: Option<Source>,
    resize: Option<Source>,
    active: BTreeSet<(NodeId, Bound)>,
    /// The values the active bindings of an angle drove at the last input (each unwinds to
    /// the turn nearest its own).
    angles: BTreeMap<(NodeId, Bound), f64>,
    /// The chases of the active bindings that chase (each in its binding's slot).
    chases: BTreeMap<(NodeId, Bound), Transition<f64>>,
    /// Cached scene for a revision whose held motions are all at rest from `MonoTime` onward.
    settled_scene: RefCell<Option<(UiRevisionId, MonoTime, Arc<UiScene>)>>,
}

impl WindowMotion {
    /// No motion, played by `rule`.
    pub(crate) fn playing(rule: PlayRule) -> Self {
        Self {
            rule,
            ..Self::default()
        }
    }

    /// The window shows `revision` from `now` on (published; its previous revision is the
    /// one this motion was of, if any), what it moves `prepared` over the revision shown (if
    /// it was prepared over that one: else, or none, worked out here); its fades hold at most
    /// `room` of the budget (each the revision it left whole: [`Self::fading_holding`]); a
    /// left node past it goes at once. Whether `prepared` was of use.
    pub(crate) fn published(
        &mut self,
        revision: &UiSceneRevision,
        prepared: Option<Prepared>,
        now: MonoTime,
        room: Holding,
        budget: &mut Budget,
    ) -> bool {
        self.invalidate_settled();
        let last = self.readings(now);
        let Some(before) = self.shown.take() else {
            // The window's first decoration since it mapped (or since it showed none): its
            // nodes appear with it, at rest.
            self.nodes.clear();
            self.fading.clear();
            self.shown = Some(revision.clone());
            let looks = revision.looks();
            let all: Vec<NodeId> = revision
                .motion()
                .tracked()
                .iter()
                .copied()
                .filter(|id| looks.contains_key(id))
                .collect();
            self.trigger(&all, Trigger::Appear, now, budget);
            return prepared.is_some_and(|p| p.base().is_none());
        };
        let (prepared, of_use) = match prepared {
            Some(p) if p.base() == Some(before.id()) => (p, true),
            other => {
                if let Some(stale) = other {
                    tracing::debug!(
                        "a decoration's publication was prepared over another revision than the one shown"
                    );
                    crate::app::ui::revision::drop_off_loop(stale);
                }
                let p = Prepared::over(
                    Some(&before),
                    revision.tree_arc(),
                    koke_ui::Combination(revision.combination()),
                    revision.looks(),
                    revision.layout(),
                    revision.motion(),
                );
                (p, false)
            }
        };
        let new_looks = revision.looks();
        let decl = Arc::clone(revision.motion());
        let old_decl = Arc::clone(before.motion());
        // What was worked out over the shown revision is applied in its order, no look read:
        // the springs sampled where they are drawn now (J-5922, J-5918 (ii)).
        if !self.nodes.is_empty() {
            for (id, channel) in prepared.at_once() {
                if let Some(m) = self.nodes.get_mut(id) {
                    m.channels.remove(channel);
                }
            }
        }
        for (planned, from, to) in prepared.moves() {
            let m = self.nodes.entry(planned.id).or_default();
            retarget(m, planned, from, to, now, budget);
        }
        // A changed motion (`set_motion`) stops the node's tracks where they are.
        for id in prepared.motion_changed() {
            if let Some(m) = self.nodes.get_mut(id) {
                for t in &mut m.tracks {
                    *t = t.held_at(now);
                }
            }
        }
        if prepared.resized() {
            // The fades of earlier publications lie in boxes of the old size (G2-08).
            self.fading.clear();
        }
        let mut appeared = Vec::new();
        for (id, boxed) in prepared.appeared() {
            if self.come_back(id, revision, now, &decl) {
                continue;
            }
            appeared.push(id);
            let Some((frame, anim)) = boxed else {
                if let Some(m) = self.nodes.get_mut(&id) {
                    m.flip = None;
                }
                continue;
            };
            let m = self.nodes.entry(id).or_default();
            m.flip = None;
            if budget.take_motion() {
                m.flip = Some(FlipBox::appearing(*frame, now, anim));
            }
        }
        for (moved, anim) in prepared.moved() {
            let Some(anim) = anim else {
                if let Some(m) = self.nodes.get_mut(&moved.id) {
                    m.flip = None;
                }
                continue;
            };
            let m = self.nodes.entry(moved.id).or_default();
            match &mut m.flip {
                Some(f) => f.move_to(moved.to, now, anim),
                None if budget.take_motion() => {
                    let mut f = FlipBox::at(moved.from);
                    f.move_to(moved.to, now, anim);
                    m.flip = Some(f);
                }
                None => {}
            }
        }
        let mut fades = Vec::new();
        for (laid, anim) in prepared.left_roots() {
            match anim {
                Some(anim) => fades.push((laid, anim)),
                None => {
                    self.nodes.remove(&laid.id);
                }
            }
        }
        // The fades hold the revision they left whole (its tree, layout, scene and hits:
        // CP-M6-4 H5-P1), once however many of its nodes fade: past the room, the left nodes
        // go at once, as ones that do not fade (G2-04).
        let held = self.fading_holding();
        let fits = self.fading.iter().any(|f| f.revision.id() == before.id()) || {
            let cost = holding_of(&before);
            cost.nodes <= room.nodes.saturating_sub(held.nodes)
                && cost.regions <= room.regions.saturating_sub(held.regions)
        };
        let mut roots = BTreeSet::new();
        for (laid, anim) in fades {
            let m = self.nodes.entry(laid.id).or_default();
            match &mut m.flip {
                Some(f) if fits => f.leave(now, anim),
                None if fits && budget.take_motion() => {
                    let mut f = FlipBox::at(laid.frame);
                    f.leave(now, anim);
                    m.flip = Some(f);
                }
                _ => {
                    self.nodes.remove(&laid.id);
                    continue;
                }
            }
            roots.insert(laid.id);
        }
        if !roots.is_empty() {
            let left: BTreeSet<NodeId> = prepared.left().iter().map(|l| l.id).collect();
            let members = subtrees(&old_decl, &roots, &left);
            let ancestors = roots
                .iter()
                .flat_map(|r| ancestors(&old_decl, *r))
                .collect();
            self.fading.push(Fading {
                revision: before.clone(),
                roots,
                members,
                ancestors,
            });
        }
        // A plan of a large tree's publication holds a retarget per changed channel: let go off
        // the loop, as a tree is (L2-3).
        crate::app::ui::revision::drop_off_loop(prepared);
        let fading = &self.fading;
        self.nodes.retain(|id, _| {
            new_looks.contains_key(id) || fading.iter().any(|f| f.members.contains_key(id))
        });
        self.shown = Some(revision.clone());
        self.trigger(&appeared, Trigger::Appear, now, budget);
        self.refresh_bindings(now, budget, &last);
        self.follow(now, &last);
        self.prune();
        of_use
    }

    /// The window shows no decoration of a tree any more (bare, the emergency frame): no
    /// motion is left.
    pub(super) fn cleared(&mut self) {
        *self = Self {
            rule: self.rule,
            pointer: std::mem::take(&mut self.pointer),
            drag: self.drag.take(),
            resize: self.resize.take(),
            ..Self::default()
        };
    }

    /// A node that faded out of an earlier revision is laid out again: it comes back from
    /// where it is drawn, its fade turned back. Whether it was fading.
    fn come_back(
        &mut self,
        id: NodeId,
        revision: &UiSceneRevision,
        now: MonoTime,
        decl: &MotionDecl,
    ) -> bool {
        let Some(group) = self.fading.iter_mut().find(|f| f.members.contains_key(&id)) else {
            return false;
        };
        let root = group.roots.remove(&id);
        group.members.remove(&id);
        if root {
            // Its subtree is the shown revision's again, or appears there anew.
            group.members.retain(|_, r| *r != id);
        }
        self.fading.retain(|f| !f.roots.is_empty());
        if !root {
            return false;
        }
        let anim = decl
            .get(&id)
            .map_or(&Animation::None, |d| d.animation(Property::Layout));
        if let (Some(m), Some(laid)) = (self.nodes.get_mut(&id), revision.layout().get(id))
            && let Some(f) = &mut m.flip
        {
            f.move_to(laid.frame, now, anim);
        }
        true
    }

    /// The pointer is at `at` (none: off the decoration; a live cursor's: on the desktop)
    /// on `state`'s nodes at `now`, as its rule reads them: the triggers of the nodes it
    /// entered, left, pressed and released, in that order, and the bindings it starts and
    /// ends.
    pub(crate) fn pointer(
        &mut self,
        at: Option<UiPoint>,
        state: &PointerState,
        now: MonoTime,
        budget: &mut Budget,
    ) {
        self.follow_pointer(at, state, now, budget, true);
    }

    /// [`Self::pointer`] with no trigger: the pointer is there from `now` on as if it had
    /// been (a live cursor that shows again while a press is held: its press started unseen).
    pub(crate) fn resume(
        &mut self,
        at: Option<UiPoint>,
        state: &PointerState,
        now: MonoTime,
        budget: &mut Budget,
    ) {
        self.follow_pointer(at, state, now, budget, false);
    }

    fn follow_pointer(
        &mut self,
        at: Option<UiPoint>,
        state: &PointerState,
        now: MonoTime,
        budget: &mut Budget,
        triggers: bool,
    ) {
        self.invalidate_settled();
        let last = self.readings(now);
        if let Some(p) = at {
            self.pointer.velocity.push(now, [p.x(), p.y()]);
        }
        self.pointer.at = at;
        let before = std::mem::take(&mut self.pointer);
        let hovered = self.rule.hovered(state);
        let pressed_now = self.rule.pressed(state, self.shown.as_ref());
        let entered: Vec<NodeId> = diff(&hovered, &before.hovered);
        let left: Vec<NodeId> = diff(&before.hovered, &hovered);
        let pressed: Vec<NodeId> = diff(&pressed_now, &before.pressed);
        let released: Vec<NodeId> = diff(&before.pressed, &pressed_now);
        let clicked: Vec<NodeId> = self.rule.clicked(&released, &hovered);
        let press_at = if pressed_now.is_empty() {
            None
        } else if before.pressed.is_empty() {
            at.map(|p| [p.x(), p.y()])
        } else {
            before.press_at
        };
        self.pointer = Pointer {
            hovered,
            pressed: pressed_now,
            press_at,
            ..before
        };
        self.pointer.aim(now);
        if triggers {
            self.trigger(&entered, Trigger::HoverEnter, now, budget);
            self.trigger(&left, Trigger::HoverLeave, now, budget);
            self.trigger(&pressed, Trigger::Press, now, budget);
            self.trigger(&released, Trigger::Release, now, budget);
            self.trigger(&clicked, Trigger::Click, now, budget);
        }
        self.refresh_bindings(now, budget, &last);
        self.follow(now, &last);
    }

    /// The window gained or lost the focus at `now`.
    pub(super) fn focus(&mut self, focused: bool, now: MonoTime, budget: &mut Budget) {
        self.invalidate_settled();
        let trigger = if focused {
            Trigger::FocusGain
        } else {
            Trigger::FocusLoss
        };
        let all: Vec<NodeId> = self
            .shown
            .as_ref()
            .map(|s| s.motion().tracked().to_vec())
            .unwrap_or_default();
        self.trigger(&all, trigger, now, budget);
    }

    /// The window's interactive move is at `at` (none: it ended), at `now`.
    pub(super) fn dragged(&mut self, at: Option<[f64; 2]>, now: MonoTime, budget: &mut Budget) {
        self.invalidate_settled();
        let last = self.readings(now);
        follow(&mut self.drag, at, now);
        self.refresh_bindings(now, budget, &last);
        self.follow(now, &last);
    }

    /// The window's interactive resize is at `size` (none: it ended), at `now`.
    pub(super) fn resized(&mut self, size: Option<[f64; 2]>, now: MonoTime, budget: &mut Budget) {
        self.invalidate_settled();
        let last = self.readings(now);
        follow(&mut self.resize, size, now);
        self.refresh_bindings(now, budget, &last);
        self.follow(now, &last);
    }

    /// The interaction is cancelled at `now` (the grab cancelled, a lock, the VT left): the
    /// bindings go back from the values drawn with no velocity (or by their spin backs); under
    /// the cursor's rule the nodes pressed are released, with no CLICK.
    pub(crate) fn cancelled(&mut self, now: MonoTime, budget: &mut Budget) {
        self.invalidate_settled();
        for (node, target) in std::mem::take(&mut self.active) {
            if let (Some(drawn), Some(binding)) = (
                self.drawn(node, target, now),
                self.binding(node, target).cloned(),
            ) {
                let (to, spring) = self.back(node, target);
                let transition = binding.going_back(drawn, to, now, Ending::Cancel, spring);
                self.go_back(node, target, binding, transition, budget);
            }
        }
        if self.rule.releases_on_cancel() {
            let released = std::mem::take(&mut self.pointer.pressed);
            self.trigger(&released, Trigger::Release, now, budget);
        }
        self.pointer.hovered.clear();
        self.pointer.pressed.clear();
        self.pointer.at = None;
        self.pointer.heading = Heading::new();
        self.pointer.press_heading = Heading::new();
        self.drag = None;
        self.resize = None;
        self.refresh_bindings(now, budget, &BTreeMap::new());
        self.angles.clear();
    }

    /// Whether a binding follows an input now (a redraw follows every input).
    pub(super) fn follows_input(&self) -> bool {
        !self.active.is_empty()
    }

    /// Whether anything moves at simulation time `now` (a frame is asked for).
    pub(crate) fn moves(&self, now: MonoTime) -> bool {
        self.nodes.values().any(|m| !m.is_still(now))
            || self.chases.values().any(|c| !c.is_done(now))
            || self.active.iter().any(|(node, target)| {
                self.binding(*node, *target).is_some_and(|b| {
                    matches!(
                        b.component,
                        InputComponent::VelocityX
                            | InputComponent::VelocityY
                            | InputComponent::Speed
                    ) && self
                        .source_velocity(b.source)
                        .and_then(Velocity::still_from)
                        .is_some_and(|until| now < until)
                })
            })
    }

    /// How many values move at `now`, and how many tracks.
    pub(crate) fn census(&self, now: MonoTime) -> (usize, usize) {
        let moving = self.nodes.values().map(|m| m.moving(now)).sum();
        let tracks = self
            .nodes
            .values()
            .flat_map(|m| &m.tracks)
            .filter(|t| !t.is_done(now))
            .count();
        (moving, tracks)
    }

    /// How many bindings follow an input.
    pub(crate) fn bindings(&self) -> usize {
        self.active.len()
    }

    /// The nodes fading out (their subtrees included).
    pub(super) fn fading_nodes(&self) -> usize {
        self.fading.iter().map(|f| f.members.len()).sum()
    }

    /// What the fades hold of the budget: each revision they left whole, once (its tree's
    /// nodes and its layout's hit regions; CP-M6-4 H5-P1).
    pub(super) fn fading_holding(&self) -> Holding {
        let mut seen = BTreeSet::new();
        self.fading
            .iter()
            .filter(|f| seen.insert(f.revision.id()))
            .fold(Holding::default(), |sum, f| {
                sum.plus(holding_of(&f.revision))
            })
    }

    /// Drops what came to rest by `now`: the channels, boxes and returns at their targets, and
    /// the nodes that faded out; whether any did fade out.
    pub(crate) fn settle(&mut self, now: MonoTime) -> bool {
        let fading = self.fading_nodes();
        let held = self.fading_holding();
        let mut gone = BTreeSet::new();
        for group in &mut self.fading {
            let faded: Vec<NodeId> = group
                .roots
                .iter()
                .copied()
                .filter(|r| {
                    self.nodes
                        .get(r)
                        .and_then(|m| m.flip.as_ref())
                        .is_none_or(|f| f.is_gone(now))
                })
                .collect();
            for root in faded {
                group.roots.remove(&root);
                group.members.retain(|id, r| {
                    let stays = *r != root;
                    if !stays {
                        gone.insert(*id);
                    }
                    stays
                });
            }
        }
        self.fading.retain(|f| !f.roots.is_empty());
        let mut changed = false;
        for id in gone {
            if !self
                .shown
                .as_ref()
                .is_some_and(|s| s.looks().contains_key(&id))
                && self.nodes.remove(&id).is_some()
            {
                changed = true;
            }
        }
        for m in self.nodes.values_mut() {
            let channels_len = m.channels.len();
            m.channels.retain(|_, (_, t)| !t.is_done(now));
            changed |= m.channels.len() != channels_len;
            if m.flip
                .as_ref()
                .is_some_and(|f| f.is_done(now) && !f.is_gone(now))
            {
                m.flip = None;
                changed = true;
            }
            let returns_len = m.returns.len();
            m.returns.retain(|_, r| !r.transition.is_done(now));
            changed |= m.returns.len() != returns_len;
        }
        let nodes_len = self.nodes.len();
        self.prune();
        changed |= self.nodes.len() != nodes_len;
        let fading_changed = self.fading_nodes() != fading || self.fading_holding() != held;
        if changed || fading_changed {
            self.invalidate_settled();
        }
        fading_changed
    }

    fn invalidate_settled(&mut self) {
        *self.settled_scene.get_mut() = None;
    }

    /// Forgets the nodes with no motion (but those fading).
    fn prune(&mut self) {
        self.nodes.retain(|id, m| {
            !(m.channels.is_empty()
                && m.flip.is_none()
                && m.tracks.is_empty()
                && m.returns.is_empty())
                || self.fading.iter().any(|f| f.members.contains_key(id))
        });
    }

    /// What the draw path draws the shown revision with at `t` (a frame's target
    /// presentation time); `None`: nothing moves.
    pub(crate) fn animator(&self, t: MonoTime) -> Option<Animated<'_>> {
        (!self.nodes.is_empty() || !self.active.is_empty()).then_some(Animated {
            motion: self,
            t,
            fading: None,
        })
    }

    /// The scene of `revision` with this motion applied at `t`, reusing the cached settled
    /// scene once all active motions and tracks are at rest. Returns `None` when the revision
    /// can be drawn directly at rest.
    pub(crate) fn scene(&self, revision: &UiSceneRevision, t: MonoTime) -> Option<Arc<UiScene>> {
        if self.nodes.is_empty() && self.active.is_empty() {
            return None;
        }
        let still = self.active.is_empty() && !self.moves(t);
        if still
            && let Some((rev_id, settled_from, ref scene)) = *self.settled_scene.borrow()
            && rev_id == revision.id()
            && t >= settled_from
        {
            return Some(Arc::clone(scene));
        }
        let scene = Arc::new(revision.scene_with(&Animated {
            motion: self,
            t,
            fading: None,
        }));
        if still {
            *self.settled_scene.borrow_mut() = Some((revision.id(), t, Arc::clone(&scene)));
        }
        Some(scene)
    }

    /// The revisions the fading nodes left, each with what draws only them at `t`.
    pub(super) fn fading(&self, t: MonoTime) -> Vec<(&UiSceneRevision, Animated<'_>)> {
        self.fading
            .iter()
            .map(|f| {
                (
                    &f.revision,
                    Animated {
                        motion: self,
                        t,
                        fading: Some(f),
                    },
                )
            })
            .collect()
    }

    /// Starts `trigger`'s tracks of `nodes` at `now`; past the budget, a track jumps to its
    /// end.
    fn trigger(&mut self, nodes: &[NodeId], trigger: Trigger, now: MonoTime, budget: &mut Budget) {
        let Some(decl) = self.shown.as_ref().map(|s| Arc::clone(s.motion())) else {
            return;
        };
        for id in nodes {
            let Some(d) = decl.get(id) else {
                continue;
            };
            let tracks: Vec<_> = d.tracks(trigger).cloned().collect();
            if tracks.is_empty() {
                continue;
            }
            let m = self.nodes.entry(*id).or_default();
            for track in &tracks {
                let Some(kind) = track.segments.first().map(|s| s.value.kind()) else {
                    continue;
                };
                let at = m.tracks.iter().position(|t| t.kind() == kind);
                let before = at.map(|i| &m.tracks[i]);
                let play = if budget.take_track() {
                    TrackPlay::start(track, now, before)
                } else {
                    track.segments.last().map(|s| TrackPlay::held(s.value))
                };
                let Some(play) = play else {
                    continue;
                };
                match at {
                    Some(i) => m.tracks[i] = play,
                    None => m.tracks.push(play),
                }
            }
        }
    }

    /// The bindings that follow an input now: those whose source is on (a hovered node's
    /// pointer, a pressed node's press, the window's move or resize), within the budget;
    /// one whose source went off goes back to its declared value from the value it drew (with
    /// its rate, or by its spin back). One that takes over (a chase or a spin back) keeps its
    /// way back as its source comes on ([`Self::take_over`]).
    fn refresh_bindings(
        &mut self,
        now: MonoTime,
        budget: &mut Budget,
        last: &BTreeMap<(NodeId, Bound), (Reading, Binding)>,
    ) {
        let decl = self.shown.as_ref().map(|s| Arc::clone(s.motion()));
        let wanted: BTreeSet<(NodeId, Bound)> = decl
            .iter()
            .flat_map(|decl| decl.bound())
            .flat_map(|(id, d)| d.bindings.iter().map(move |b| (id, b)))
            .filter(|(id, b)| self.source_on(*id, b.source))
            .map(|(id, b)| (id, Bound(b.target)))
            .collect();
        let ended: Vec<_> = self.active.difference(&wanted).copied().collect();
        for (node, target) in ended {
            if let Some((drawn, was)) = last.get(&(node, target)).cloned() {
                let (to, spring) = self.back(node, target);
                // A binding the declaration still has was released (its input went off), with
                // its rate; one a redeclaration took away is cancelled, still (G2-07). The one
                // that drew the value goes back by its spin back, else (an angle's from the
                // turn nearest its declared value) on the spring.
                let (binding, ending) = match self.binding(node, target) {
                    Some(b) => (b.clone(), Ending::Release),
                    None => (was.clone(), Ending::Cancel),
                };
                let transition = was.going_back(drawn, to, now, ending, spring);
                self.go_back(node, target, binding, transition, budget);
            }
            self.active.remove(&(node, target));
            budget.release_binding();
        }
        for key in wanted {
            if !self.active.contains(&key) && budget.take_binding() {
                self.active.insert(key);
                let takes_over = self.binding(key.0, key.1).is_some_and(Binding::takes_over);
                if !takes_over && let Some(m) = self.nodes.get_mut(&key.0) {
                    m.returns.remove(&key.1);
                }
            }
        }
        let chasing: BTreeSet<(NodeId, Bound)> = self
            .chases
            .keys()
            .copied()
            .filter(|&(node, target)| {
                self.active.contains(&(node, target))
                    && self.binding(node, target).is_some_and(Binding::chases)
            })
            .collect();
        self.chases.retain(|key, _| chasing.contains(key));
    }

    /// `node`'s value of `binding` goes back to its declared one on `transition`, if the
    /// budget has room for one more moving value (else it is there at once: G2-06); a node
    /// the shown revision no longer has goes with its binding.
    fn go_back(
        &mut self,
        node: NodeId,
        target: Bound,
        binding: Binding,
        transition: Transition<f64>,
        budget: &mut Budget,
    ) {
        if !self
            .shown
            .as_ref()
            .is_some_and(|s| s.looks().contains_key(&node))
        {
            return;
        }
        let m = self.nodes.entry(node).or_default();
        if m.returns.contains_key(&target) || budget.take_motion() {
            m.returns.insert(
                target,
                Returning {
                    binding,
                    transition,
                },
            );
        } else {
            m.returns.remove(&target);
        }
    }

    /// What every active binding draws at `now`, with the binding (before its source or the
    /// declaration changes: a release goes on from the value last drawn).
    fn readings(&self, now: MonoTime) -> BTreeMap<(NodeId, Bound), (Reading, Binding)> {
        self.active
            .iter()
            .filter_map(|&(node, target)| {
                Some((
                    (node, target),
                    (
                        self.drawn(node, target, now)?,
                        self.binding(node, target)?.clone(),
                    ),
                ))
            })
            .collect()
    }

    /// What the active bindings keep at an input at `now`, once they were refreshed (`last`:
    /// what they drew before it): the ways back taken over are handed on where their sources
    /// read, the angles hold what they drive, and the chases start again.
    fn follow(&mut self, now: MonoTime, last: &BTreeMap<(NodeId, Bound), (Reading, Binding)>) {
        self.take_over(now);
        self.hold_angles(now);
        self.restart_chases(now, last);
    }

    /// The active bindings still drawing the way back they took over (their source read
    /// nothing: an angle's no first angle) whose source reads at `now`: an angle's unwinds near
    /// the way back's value then and is held, the chase starts from the way back's value and
    /// rate, and the way back is dropped (judgment-log 132.3's J-9046).
    fn take_over(&mut self, now: MonoTime) {
        let waiting: Vec<(NodeId, Bound)> = self
            .active
            .iter()
            .copied()
            .filter(|&(node, target)| self.returning(node, target).is_some())
            .collect();
        for (node, target) in waiting {
            let Some(binding) = self.binding(node, target).cloned() else {
                continue;
            };
            let angle = binding.component == InputComponent::Angle;
            if angle && self.angle(binding.source).is_none() {
                continue;
            }
            let Some(driven) = self.reading(node, target, now) else {
                continue;
            };
            let Some(back) = self
                .nodes
                .get_mut(&node)
                .and_then(|m| m.returns.remove(&target))
            else {
                continue;
            };
            if angle {
                self.angles.insert((node, target), driven.value);
            }
            if binding.chases() {
                let chase = binding.chase(drawn_at(&back.transition, now), driven.value, now);
                self.chases.insert((node, target), chase);
            }
        }
    }

    /// The values the active bindings of an angle drive at `now`, kept as they are at this
    /// input (the next unwinds near them); none for one still drawing the way back it took
    /// over.
    fn hold_angles(&mut self, now: MonoTime) {
        if self.active.is_empty() && self.angles.is_empty() {
            return;
        }
        let held: BTreeMap<(NodeId, Bound), f64> = self
            .active
            .iter()
            .filter(|&&(node, target)| {
                self.binding(node, target)
                    .is_some_and(|b| b.component == InputComponent::Angle)
                    && self.returning(node, target).is_none()
            })
            .filter_map(|&(node, target)| {
                Some(((node, target), self.reading(node, target, now)?.value))
            })
            .collect();
        self.angles = held;
    }

    /// Each active binding that chases (none still drawing the way back it took over) whose
    /// value driven at `now` changed starts its chase again then from the value drawn: its
    /// chase's, else what it drew before the input (`last`), else its declared value.
    fn restart_chases(
        &mut self,
        now: MonoTime,
        last: &BTreeMap<(NodeId, Bound), (Reading, Binding)>,
    ) {
        let chasing: Vec<(NodeId, Bound)> = self
            .active
            .iter()
            .copied()
            .filter(|&(node, target)| {
                self.returning(node, target).is_none()
                    && self.binding(node, target).is_some_and(Binding::chases)
            })
            .collect();
        for key in chasing {
            let (node, target) = key;
            let (Some(binding), Some(driven)) = (
                self.binding(node, target).cloned(),
                self.reading(node, target, now),
            ) else {
                continue;
            };
            let drawn = match self.chases.get(&key) {
                Some(chase) if chase.target() == driven.value => continue,
                Some(chase) => drawn_at(chase, now),
                None => last.get(&key).map_or(
                    Reading {
                        value: self.back(node, target).0,
                        rate: 0.0,
                    },
                    |(drawn, _)| *drawn,
                ),
            };
            self.chases
                .insert(key, binding.chase(drawn, driven.value, now));
        }
    }

    fn source_on(&self, node: NodeId, source: BindingSource) -> bool {
        match source {
            BindingSource::Pointer => self.rule.drives(&self.pointer, node),
            BindingSource::Press => self.pointer.pressed.contains(&node),
            BindingSource::WindowDrag => self.drag.is_some(),
            BindingSource::WindowResize => self.resize.is_some(),
        }
    }

    fn binding(&self, node: NodeId, target: Bound) -> Option<&Binding> {
        self.shown
            .as_ref()?
            .motion()
            .get(&node)?
            .bindings
            .iter()
            .find(|b| b.target == target.0)
    }

    fn source_velocity(&self, source: BindingSource) -> Option<&Velocity> {
        match source {
            BindingSource::Pointer | BindingSource::Press => Some(&self.pointer.velocity),
            BindingSource::WindowDrag => self.drag.as_ref().map(|s| &s.velocity),
            BindingSource::WindowResize => self.resize.as_ref().map(|s| &s.velocity),
        }
    }

    /// What `node`'s active binding of `target` draws at `t`: its chase, else the way back it
    /// took over while its source reads nothing, else what it reads.
    fn drawn(&self, node: NodeId, target: Bound, t: MonoTime) -> Option<Reading> {
        if let Some(chase) = self.chases.get(&(node, target)) {
            return Some(drawn_at(chase, t));
        }
        if let Some(back) = self.returning(node, target) {
            return Some(drawn_at(&back.transition, t));
        }
        self.reading(node, target, t)
    }

    /// `node`'s value of `target` on its way back, if any.
    fn returning(&self, node: NodeId, target: Bound) -> Option<&Returning> {
        self.nodes.get(&node)?.returns.get(&target)
    }

    /// What `node`'s binding of `target` reads at `t`, while its source is on (an angle's
    /// near the value it drove at the last input, else near the way back it took over, else
    /// near its declared value).
    fn reading(&self, node: NodeId, target: Bound, t: MonoTime) -> Option<Reading> {
        let b = self.binding(node, target)?;
        let frame = self.shown.as_ref()?.layout().get(node)?.frame;
        let input = self.input(b.source, frame, t)?;
        let half = [frame.width() / 2.0, frame.height() / 2.0];
        let before = match (b.component, self.angles.get(&(node, target))) {
            (InputComponent::Angle, Some(value)) => *value,
            (InputComponent::Angle, None) => self
                .returning(node, target)
                .map_or_else(|| self.back(node, target).0, |r| r.transition.sample(t)),
            _ => 0.0,
        };
        Some(b.drive(input, half, before))
    }

    /// The angle `source`'s heading read last (a window's move and resize read none:
    /// koke-policy refuses one there).
    fn angle(&self, source: BindingSource) -> Option<Reading> {
        match source {
            BindingSource::Pointer => self.pointer.heading.reading(),
            BindingSource::Press => self.pointer.press_heading.reading(),
            BindingSource::WindowDrag | BindingSource::WindowResize => None,
        }
    }

    fn input(&self, source: BindingSource, frame: UiRect, t: MonoTime) -> Option<Input> {
        let p = &self.pointer;
        let angle = self.angle(source);
        let (offset, velocity) = match source {
            BindingSource::Pointer => {
                let at = p.at?;
                let (cx, cy) = (
                    frame.left() + frame.width() / 2.0,
                    frame.top() + frame.height() / 2.0,
                );
                ([at.x() - cx, at.y() - cy], p.velocity.at(t))
            }
            BindingSource::Press => {
                let (at, origin) = (p.at?, p.press_at?);
                ([at.x() - origin[0], at.y() - origin[1]], p.velocity.at(t))
            }
            BindingSource::WindowDrag | BindingSource::WindowResize => {
                let s = if source == BindingSource::WindowDrag {
                    self.drag.as_ref()?
                } else {
                    self.resize.as_ref()?
                };
                (
                    [s.at[0] - s.origin[0], s.at[1] - s.origin[1]],
                    s.velocity.at(t),
                )
            }
        };
        Some(Input {
            offset,
            velocity,
            angle,
        })
    }

    /// Where `node`'s binding of `target` goes back to (its declared value), with the spring
    /// it goes back on without a spin back: its property's spring, else SMOOTH.
    fn back(&self, node: NodeId, Bound(target): Bound) -> (f64, SpringSpec) {
        let shown = self.shown.as_ref();
        let to = shown
            .and_then(|s| s.looks().get(&node))
            .map_or(0.0, |look| declared(look, target));
        let spring = match shown
            .and_then(|s| s.motion().get(&node))
            .map(|d| d.animation(bound_property(target)))
        {
            Some(Animation::Spring(spec)) => *spec,
            _ => SpringSpec::SMOOTH,
        };
        (to, spring)
    }
}

/// What a window's motion draws at one time: the shown revision's nodes (`fading` none), or
/// one revision's fading nodes alone.
pub(crate) struct Animated<'a> {
    motion: &'a WindowMotion,
    t: MonoTime,
    fading: Option<&'a Fading>,
}

impl Animator for Animated<'_> {
    fn affects(&self, node: NodeId) -> bool {
        self.fading.is_some()
            || self.motion.nodes.contains_key(&node)
            || self.motion.active.iter().any(|(n, _)| *n == node)
    }

    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        if let Some(f) = self.fading {
            if f.members.contains_key(&node) && !f.roots.contains(&node) {
                return None;
            }
            if !f.roots.contains(&node) {
                let mut look = target.clone();
                if f.ancestors.contains(&node) {
                    // Its transform alone: its paints are the shown revision's.
                    look.fill = None;
                    look.border_width = 0.0;
                    look.shadows.clear();
                    look.backdrop = None;
                } else {
                    look.scale.x = 0.0;
                }
                return Some(look);
            }
        }
        let motion = self.motion;
        let t = self.t;
        let m = motion.nodes.get(&node);
        // The active bindings read their input; the others on their way back are drawn by the
        // binding they were of. A return whose binding a redeclaration took away (G2-07) is
        // drawn first; the declared ones follow in the declaration's order (a later `Scale`
        // overrides an earlier `ScaleX`).
        let declared = motion
            .shown
            .as_ref()
            .and_then(|s| s.motion().get(&node))
            .map_or(&[][..], |d| &d.bindings[..]);
        let mut bound: Vec<(&Binding, f64)> = m
            .map(|m| {
                m.returns
                    .iter()
                    .filter(|(key, _)| !declared.iter().any(|b| Bound(b.target) == **key))
                    .map(|(_, r)| (&r.binding, r.transition.sample(t)))
                    .collect()
            })
            .unwrap_or_default();
        for b in declared {
            let key = Bound(b.target);
            if motion.active.contains(&(node, key)) {
                if let Some(r) = motion.drawn(node, key, t) {
                    bound.push((b, r.value));
                }
            } else if let Some(r) = m.and_then(|m| m.returns.get(&key)) {
                bound.push((&r.binding, r.transition.sample(t)));
            }
        }
        if m.is_none() && bound.is_empty() {
            return None;
        }
        let mut look = target.clone();
        if let Some(m) = m {
            for (ch, (shape, transition)) in &m.channels {
                if ch.read(target).is_some_and(|(s, _)| s == *shape) {
                    ch.write(&mut look, transition.sample(t));
                }
            }
            if let Some(f) = &m.flip {
                look.frame = f.frame(t);
                look.opacity *= f.opacity(t) as f32;
            }
        }
        for (b, v) in bound {
            bind(&mut look, b, v);
        }
        if let Some(m) = m {
            for track in &m.tracks {
                track.sample(t).overlay(&mut look);
            }
        }
        channel::clamp(&mut look);
        Some(look)
    }
}

/// Moves `m`'s channel of `planned` to its new value as its animation has it: from where it is
/// drawn, with its velocity, when it moves already in that shape; else from the value it had
/// at rest, at once if the budget is spent.
fn retarget(
    m: &mut NodeMotion,
    planned: &Retarget,
    from: Numbers,
    to: Numbers,
    now: MonoTime,
    budget: &mut Budget,
) {
    let channel = planned.channel;
    if let Some((s, transition)) = m.channels.get_mut(&channel)
        && *s == planned.shape
    {
        transition.retarget(&planned.animation, to, now, channel.precision());
        budget.capped(transition.capped());
        return;
    }
    if !budget.take_motion() {
        m.channels.remove(&channel);
        return;
    }
    let transition = Transition::new(
        &planned.animation,
        from,
        <Numbers as koke_anim::VectorSpace>::ZERO,
        to,
        now,
        channel.precision(),
    );
    budget.capped(transition.capped());
    m.channels
        .insert(channel, (planned.shape.clone(), transition));
}

/// What `transition` draws at `t`: its value and its rate.
fn drawn_at(transition: &Transition<f64>, t: MonoTime) -> Reading {
    Reading {
        value: transition.sample(t),
        rate: transition.velocity(t),
    }
}

/// The ids of `a` not in `b`.
fn diff(a: &[NodeId], b: &[NodeId]) -> Vec<NodeId> {
    a.iter().copied().filter(|n| !b.contains(n)).collect()
}

/// A source at `at` at `now`, or ended (`None`).
fn follow(source: &mut Option<Source>, at: Option<[f64; 2]>, now: MonoTime) {
    match (source.as_mut(), at) {
        (_, None) => *source = None,
        (Some(s), Some(at)) => s.moved(at, now),
        (None, Some(at)) => *source = Some(Source::starting(at, now)),
    }
}

/// `roots` and their descendants among `left`, each with its root.
fn subtrees(
    decl: &MotionDecl,
    roots: &BTreeSet<NodeId>,
    left: &BTreeSet<NodeId>,
) -> BTreeMap<NodeId, NodeId> {
    left.iter()
        .filter_map(|id| {
            let mut at = Some(*id);
            while let Some(n) = at {
                if roots.contains(&n) {
                    return Some((*id, n));
                }
                at = decl.get(&n).and_then(|d| d.parent);
            }
            None
        })
        .collect()
}

/// `node`'s ancestors.
fn ancestors(decl: &MotionDecl, node: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut at = decl.get(&node).and_then(|d| d.parent);
    while let Some(n) = at {
        out.push(n);
        at = decl.get(&n).and_then(|d| d.parent);
    }
    out
}

/// The property a binding's target moves (whose spring it goes back with).
fn bound_property(target: BindTarget) -> Property {
    match target {
        BindTarget::OffsetX
        | BindTarget::OffsetY
        | BindTarget::Scale
        | BindTarget::ScaleX
        | BindTarget::ScaleY
        | BindTarget::Rotation => Property::Transform,
        BindTarget::Opacity => Property::Opacity,
        BindTarget::FillMix => Property::Fill,
        BindTarget::ColorMix => Property::Color,
        BindTarget::ShadowMix => Property::Shadows,
        BindTarget::TextShadowMix => Property::TextShadows,
    }
}

/// `target`'s declared value in `look` (a mix's is none: 0).
fn declared(look: &Look, target: BindTarget) -> f64 {
    let f = f64::from;
    match target {
        BindTarget::OffsetX => f(look.offset.x),
        BindTarget::OffsetY => f(look.offset.y),
        BindTarget::Scale | BindTarget::ScaleX => f(look.scale.x),
        BindTarget::ScaleY => f(look.scale.y),
        BindTarget::Rotation => f(look.rotation),
        BindTarget::Opacity => f(look.opacity),
        BindTarget::FillMix
        | BindTarget::ColorMix
        | BindTarget::ShadowMix
        | BindTarget::TextShadowMix => 0.0,
    }
}

/// `look` with `binding`'s target at `value` (in place of its implicit animation's).
fn bind(look: &mut Look, binding: &Binding, value: f64) {
    let v = value as f32;
    match binding.target {
        BindTarget::OffsetX => look.offset.x = v,
        BindTarget::OffsetY => look.offset.y = v,
        BindTarget::Scale => {
            look.scale.x = v;
            look.scale.y = v;
        }
        BindTarget::ScaleX => look.scale.x = v,
        BindTarget::ScaleY => look.scale.y = v,
        BindTarget::Rotation => look.rotation = v,
        BindTarget::Opacity => look.opacity = v,
        BindTarget::FillMix => channel::mix(look, Channel::Fill, binding.mix_to, value),
        BindTarget::ColorMix => channel::mix(look, Channel::Color, binding.mix_to, value),
        BindTarget::ShadowMix => channel::mix(look, Channel::Shadows, binding.mix_to, value),
        BindTarget::TextShadowMix => {
            channel::mix(look, Channel::TextShadows, binding.mix_to, value);
        }
    }
}

/// What `revision` holds of the budget while a fade keeps it: its tree's nodes and its
/// layout's hit regions (as a window's shown revision does: `app::ui::entity`).
fn holding_of(revision: &UiSceneRevision) -> Holding {
    Holding {
        nodes: revision.tree().len(),
        regions: revision.layout().nodes().len(),
    }
}
