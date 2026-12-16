// SPDX-License-Identifier: GPL-3.0-or-later
//! What a tree declares of its nodes' motion (m6-plan 4.3a, the implicit animations, the
//! tracks and the bindings): each node's animation of each property (its own for the
//! property, else its or its nearest ancestor's `animation`, else none: at once), its tracks
//! and its bindings, and its parent.
//!
//! It is of a tree alone, so a revision carries it and the revisions of the same tree share
//! it (m7-plan C16-5: made once a tree, on the layout worker for a tree too large for the
//! loop: `app::ui::layouts::job`).

use std::collections::BTreeMap;

use koke_ui::{Animation, Binding, Motion, NodeId, Property, Track, Tree};

/// The properties a node's animations are of, in the order [`NodeDecl::animation`] keeps
/// them.
const PROPERTIES: [Property; 10] = [
    Property::Fill,
    Property::Border,
    Property::Color,
    Property::Opacity,
    Property::CornerRadius,
    Property::Shadows,
    Property::Transform,
    Property::Backdrop,
    Property::Layout,
    Property::TextShadows,
];

/// One node's motion as declared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NodeDecl {
    animations: [Animation; 10],
    /// Its tracks.
    pub(crate) motion: Option<Motion>,
    /// Its bindings.
    pub(crate) bindings: Vec<Binding>,
    /// Its parent.
    pub(crate) parent: Option<NodeId>,
}

impl NodeDecl {
    /// The animation `property` changes with.
    pub(crate) fn animation(&self, property: Property) -> &Animation {
        let i = PROPERTIES
            .iter()
            .position(|p| *p == property)
            .expect("every property is listed");
        &self.animations[i]
    }

    /// Its tracks of `trigger`.
    pub(crate) fn tracks(&self, trigger: koke_ui::Trigger) -> impl Iterator<Item = &Track> {
        self.motion
            .iter()
            .flat_map(|m| &m.tracks)
            .filter(move |t| t.trigger == trigger)
    }
}

/// Every node's declared motion of a tree, by id, with the nodes that have bindings and those
/// that have tracks (what a pointer, a focus or an appearance reads: never every node).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MotionDecl {
    nodes: BTreeMap<NodeId, NodeDecl>,
    bound: Vec<NodeId>,
    tracked: Vec<NodeId>,
}

impl MotionDecl {
    /// What `tree` declares.
    pub(crate) fn of(tree: &Tree) -> Self {
        let mut inherited: Vec<Option<Animation>> = Vec::with_capacity(tree.len());
        let mut ids: Vec<NodeId> = Vec::with_capacity(tree.len());
        let mut nodes = BTreeMap::new();
        for visit in tree.walk() {
            let node = visit.node;
            let from_parent = visit.parent.and_then(|p| inherited[p].clone());
            let own = node.animation.clone().or(from_parent);
            let animations = PROPERTIES.map(|property| {
                node.animations
                    .iter()
                    .find(|a| a.property == property)
                    .map(|a| a.animation.clone())
                    .or_else(|| own.clone())
                    .unwrap_or(Animation::None)
            });
            nodes.insert(
                node.id,
                NodeDecl {
                    animations,
                    motion: node.motion.clone(),
                    bindings: node.bindings.clone(),
                    parent: visit.parent.map(|p| ids[p]),
                },
            );
            inherited.push(own);
            ids.push(node.id);
        }
        let bound = nodes
            .iter()
            .filter(|(_, d)| !d.bindings.is_empty())
            .map(|(id, _)| *id)
            .collect();
        let tracked = nodes
            .iter()
            .filter(|(_, d)| d.motion.is_some())
            .map(|(id, _)| *id)
            .collect();
        Self {
            nodes,
            bound,
            tracked,
        }
    }

    /// Node `id`'s.
    pub(crate) fn get(&self, id: &NodeId) -> Option<&NodeDecl> {
        self.nodes.get(id)
    }

    /// The nodes with bindings, by id.
    pub(crate) fn bound(&self) -> impl Iterator<Item = (NodeId, &NodeDecl)> {
        self.bound
            .iter()
            .filter_map(|id| Some((*id, self.nodes.get(id)?)))
    }

    /// The nodes that declare tracks (a `motion`), by id.
    pub(crate) fn tracked(&self) -> &[NodeId] {
        &self.tracked
    }

    /// The nodes both declare whose tracks (`motion`) are not the same as in `before`.
    pub(crate) fn motion_changed(&self, before: &MotionDecl) -> Vec<NodeId> {
        let either: std::collections::BTreeSet<NodeId> = self
            .tracked
            .iter()
            .chain(&before.tracked)
            .copied()
            .collect();
        either
            .into_iter()
            .filter(|id| match (before.nodes.get(id), self.nodes.get(id)) {
                (Some(old), Some(new)) => old.motion != new.motion,
                _ => false,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
