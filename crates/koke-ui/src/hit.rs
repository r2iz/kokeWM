// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pointer is on (m6-plan 3.34, 4.3a; ADR-031 decision 10): the present nodes'
//! laid-out boxes, their corners rounded, children over their parents and later siblings
//! over earlier ones. Hits follow the layout's boxes only: no draw-only transform, FLIP box
//! or binding moves them (ADR-027 decision 5).
//!
//! | On | Hit |
//! |---|---|
//! | the client area | [`Hit::ClientArea`]; in a cut-out corner an ancestor's resize band can still be hit through wrappers without an action, and so where the drawn client leaves out a point its box has ([`HitTable::cutout_at`]: a corner radius on its way, a sliver along the arc) |
//! | a [`Role::ResizeEdge`] node's band: `edge_band` px in from each of its edges; along an edge, the last [`CORNER_REACH`] px (or the band, when wider) are the corner's; where a box's two opposite bands or corner reaches overlap (a box narrower than twice them), the nearer edge's (on a tie, the left or the top), so that opposite edges never come together | [`Action::Resize`] of its edges: one, or a corner's two |
//! | any other node | that node, and the nearest role on its way to the root ([`Action::Role`]; a resize edge node's role acts in its bands only) |

use crate::layout::{Layout, UiPoint, UiRect};
use crate::limits::{CORNER_REACH, DEFAULT_EDGE_BAND, MAX_EDGE_BAND};
use crate::node::{Content, Edges, NodeId, Role};
use crate::resolve::Selection;
use crate::rounded::{client_radii, fit_radii, inside_corners, uniform_radius};
use crate::tree::Tree;

/// What a press or a drag on a node does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Nothing of kokeWM's (hover styles still apply).
    None,
    /// The role of `node` (the node hit or its nearest ancestor with a role).
    Role {
        /// The role.
        role: Role,
        /// Its node.
        node: NodeId,
    },
    /// A resize of `edges` (one edge, or a corner's two), on `node`'s band.
    Resize {
        /// The edges.
        edges: Edges,
        /// The resize edge node.
        node: NodeId,
    },
}

/// What a point of a decoration is on.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    /// The window's content.
    ClientArea,
    /// A node of the decoration.
    Decoration {
        /// The topmost node there.
        node: NodeId,
        /// What a press there does.
        action: Action,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Region {
    node: NodeId,
    parent: Option<usize>,
    frame: UiRect,
    radii: [f64; 4],
    client_area: bool,
    band: Option<(Edges, f64)>,
    role: Action,
}

impl Region {
    fn resize_edges_at(&self, p: UiPoint) -> Option<Edges> {
        self.band
            .and_then(|(edges, width)| band_edges(self.frame, edges, width, p))
    }
}

/// The present nodes' hit shapes, in paint order.
#[derive(Clone, Debug, PartialEq)]
pub struct HitTable {
    regions: Vec<Region>,
    bounds: Option<UiRect>,
}

impl HitTable {
    /// The hit shapes of `tree` as `selection` and `layout` have it.
    pub fn new(tree: &Tree, selection: &Selection, layout: &Layout) -> Self {
        let mut regions: Vec<Region> = Vec::with_capacity(layout.nodes().len());
        let mut placed: Vec<Option<usize>> = Vec::with_capacity(tree.len());
        let mut bounds: Option<(f64, f64, f64, f64)> = None;
        for visit in tree.walk() {
            let node = visit.node;
            let (Some(selected), Some(laid)) = (selection.at(visit.index), layout.get(node.id))
            else {
                placed.push(None);
                continue;
            };
            let parent = visit.parent.and_then(|p| placed[p]);
            let inherited = parent.map_or(Action::None, |p| regions[p].role);
            let role = match node.role {
                Some(Role::ResizeEdge) | None => inherited,
                Some(role) => Action::Role {
                    role,
                    node: node.id,
                },
            };
            let band = (node.role == Some(Role::ResizeEdge)).then(|| {
                let edges = node.edges.filter(|e| !e.is_empty()).unwrap_or(Edges::ALL);
                let width = node
                    .edge_band
                    .unwrap_or(DEFAULT_EDGE_BAND)
                    .min(MAX_EDGE_BAND);
                (edges, f64::from(width))
            });
            let frame = laid.frame;
            bounds = Some(match bounds {
                None => (frame.left(), frame.top(), frame.right(), frame.bottom()),
                Some((l, t, r, b)) => (
                    l.min(frame.left()),
                    t.min(frame.top()),
                    r.max(frame.right()),
                    b.max(frame.bottom()),
                ),
            });
            let radius = f64::from(selected.style.corner_radius);
            let client_area = node.content == Content::ClientArea;
            let radii = if client_area {
                let ancestors = std::iter::successors(parent, |&i| regions[i].parent);
                let radii = client_radii(
                    frame,
                    radius,
                    ancestors.map(|i| (regions[i].frame, regions[i].radii[0])),
                );
                fit_radii(frame, radii.map(f64::from))
            } else {
                [uniform_radius(frame, radius); 4]
            };
            placed.push(Some(regions.len()));
            regions.push(Region {
                node: node.id,
                parent,
                frame,
                radii,
                client_area,
                band,
                role,
            });
        }
        let bounds = bounds.map(|(l, t, r, b)| crate::layout::rect(l, t, r - l, b - t));
        Self { regions, bounds }
    }

    /// Bounding rectangle covering every region's frame in this table, if any.
    pub fn bounds(&self) -> Option<UiRect> {
        self.bounds
    }

    /// What `p` is on, if anything of the decoration.
    pub fn at(&self, p: UiPoint) -> Option<Hit> {
        self.hit_of(self.topmost(p, false)?, p)
    }

    /// What `p` is on where the drawn client area leaves it out although its box has it (a
    /// corner radius on its way to another, or a sliver between the box's arc and the pixels
    /// drawn): as at a point of a cut-out corner, what is behind the client area there.
    pub fn cutout_at(&self, p: UiPoint) -> Option<Hit> {
        self.hit_of(self.topmost(p, true)?, p)
    }

    fn hit_of(&self, at: usize, p: UiPoint) -> Option<Hit> {
        let region = &self.regions[at];
        if region.client_area {
            return Some(Hit::ClientArea);
        }
        let action = region
            .resize_edges_at(p)
            .map_or(region.role, |edges| Action::Resize {
                edges,
                node: region.node,
            });
        Some(Hit::Decoration {
            node: region.node,
            action,
        })
    }

    /// The nodes the pointer at `p` is on, for their hover styles: the topmost node there
    /// and its ancestors, root first (none on the client area).
    pub fn hovered_at(&self, p: UiPoint) -> Vec<NodeId> {
        self.path_to(self.topmost(p, false))
    }

    /// [`Self::hovered_at`] where the drawn client area leaves `p` out although its box has
    /// it: the nodes of what [`Self::cutout_at`] hits.
    pub fn cutout_hovered_at(&self, p: UiPoint) -> Vec<NodeId> {
        self.path_to(self.topmost(p, true))
    }

    /// The region `top` and its ancestors, root first (none on the client area).
    fn path_to(&self, top: Option<usize>) -> Vec<NodeId> {
        let Some(top) = top else {
            return Vec::new();
        };
        if self.regions[top].client_area {
            return Vec::new();
        }
        let mut path = Vec::new();
        let mut at = Some(top);
        while let Some(i) = at {
            path.push(self.regions[i].node);
            at = self.regions[i].parent;
        }
        path.reverse();
        path
    }

    /// One line a region, in paint order: its node, box, corner radii, band and role.
    pub fn describe(&self) -> String {
        let mut out = String::new();
        for r in &self.regions {
            let what = if r.client_area {
                "client-area".to_owned()
            } else {
                match r.role {
                    Action::Role { role, node } => format!("role {role:?} of {}", node.0),
                    _ => "no role".to_owned(),
                }
            };
            let band = r.band.map_or(String::new(), |(edges, width)| {
                format!(
                    " band {} {}",
                    crate::golden::edges(edges),
                    crate::golden::num(width)
                )
            });
            let rounding = if r.radii == [r.radii[0]; 4] {
                crate::golden::num(r.radii[0])
            } else {
                crate::golden::radii(r.radii)
            };
            out += &format!(
                "{} {} r{}{} {}\n",
                r.node.0,
                crate::golden::frame(r.frame),
                rounding,
                band,
                what
            );
        }
        out
    }

    /// The region `p` is on; where `client_cut`, no client area has it.
    fn topmost(&self, p: UiPoint, client_cut: bool) -> Option<usize> {
        if !self.bounds.is_some_and(|b| b.contains_point(p)) {
            return None;
        }
        let mut cutout_ancestor = None;
        let mut passive_hit = None;
        for (i, region) in self.regions.iter().enumerate().rev() {
            let in_frame = region.frame.contains_point(p);
            let inside = in_frame
                && !(client_cut && region.client_area)
                && inside_corners(region.frame, region.radii, p);
            if cutout_ancestor == Some(i) {
                // Concentric client and frame arcs leave the cutout outside both shapes.
                if in_frame && region.resize_edges_at(p).is_some() {
                    return Some(i);
                }
                cutout_ancestor = region.parent;
                if region.role == Action::None {
                    if inside {
                        passive_hit.get_or_insert(i);
                    }
                    continue;
                }
            }
            if inside {
                return Some(i);
            }
            if in_frame && region.client_area {
                cutout_ancestor = region.parent;
            }
        }
        passive_hit
    }
}

/// The edges of `frame`'s band of `width` that `p` (inside `frame`) is on: at most one of
/// each axis.
fn band_edges(frame: UiRect, edges: Edges, width: f64, p: UiPoint) -> Option<Edges> {
    let (x, y) = (p.x(), p.y());
    let across = |within| {
        nearer(
            (edges.left, x - frame.left()),
            (edges.right, frame.right() - x),
            within,
        )
    };
    let down = |within| {
        nearer(
            (edges.top, y - frame.top()),
            (edges.bottom, frame.bottom() - y),
            within,
        )
    };
    let reach = width.max(f64::from(CORNER_REACH));
    let (on_across, on_down) = (across(width), down(width));
    let horizontal = match on_down {
        Some(_) => on_across.or_else(|| across(reach)),
        None => on_across,
    };
    let vertical = match on_across {
        Some(_) => on_down.or_else(|| down(reach)),
        None => on_down,
    };
    let on = Edges {
        left: horizontal == Some(Side::Start),
        right: horizontal == Some(Side::End),
        top: vertical == Some(Side::Start),
        bottom: vertical == Some(Side::End),
    };
    (!on.is_empty()).then_some(on)
}

/// One side of an axis of a box.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Side {
    /// The left or the top.
    Start,
    /// The right or the bottom.
    End,
}

/// Which of an axis' two edges, each `(declared, distance in)`, a point is on within
/// `within` of: a start edge's band is the distances below `within`, an end edge's those up
/// to it (the box's last pixel is its edge's). Both: the nearer, on a tie the start.
fn nearer(start: (bool, f64), end: (bool, f64), within: f64) -> Option<Side> {
    let on_start = start.0 && start.1 < within;
    let on_end = end.0 && end.1 <= within;
    match (on_start, on_end) {
        (true, true) if end.1 < start.1 => Some(Side::End),
        (true, _) => Some(Side::Start),
        (false, true) => Some(Side::End),
        (false, false) => None,
    }
}
