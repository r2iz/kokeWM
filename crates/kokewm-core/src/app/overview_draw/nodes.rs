// SPDX-License-Identifier: GPL-3.0-or-later
//! A declared mode's evaluated frame as its output draws it (O2; m7-plan 4.6 "描き"): which
//! nodes the scene draws and how, and what fx draws in place. Pure: no state, no renderer.
//!
//! | A node of the frame | What the output draws |
//! |---|---|
//! | GROUP over GROUP_ROW | a face on the cube's path (J-6658): its group's live windows, the panels if it shows them, black |
//! | GROUP over another source | the expo's path: its group's windows from their thumbnails (a GROUP of no item: the group the output shows), each at its alpha in place (none at 0: K6), the panels if it shows them |
//! | WINDOW | the switcher's path: its window from its thumbnail (a card drawn large: its layer, K4'); its window is hidden in place only once its card has a picture (K6's gate) |
//! | WINDOWS_IN_PLACE | nothing in the scene: fx's windows in place, each window item at its alpha ([`in_place_alphas`], [`gated`]) |
//! | a GROUP of a window item, a WINDOW of a group item | nothing, and no hit (no view of that item) |
//! | a window the mode carries ([`Carried`]: lifted, or flying to its tile) | in front of every node, on its GROUP view's path (the expo's; m8-plan 3.3, J-8442): that window from its thumbnail; no hit; the GROUP nodes leave it out |
//!
//! Each drawn node keeps its frame's map, clip and tint (premultiplied); the output draws them
//! nearest first (the frame is far to near: a painter's algorithm, no depth buffer).

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use koke_geom::{Homography, OutputPhysical, Rect};

use crate::app::overview::declared::facts::{DrawPath, draw_path};
use crate::app::overview::declared::mode::{ItemId, Source, View};
use crate::app::overview::declared::scene::{Node, Tint};
use crate::app::policy::bridge::{policy_window, window};
use crate::elements::fold::Fold;
use crate::fx::InPlace;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

/// What the output draws of the declared mode open on it, for one frame: the seam with
/// INPUT, which keeps the open mode and its evaluated frame (the module documentation of
/// `app::overview_draw`).
#[derive(Clone, Debug)]
pub(crate) struct OpenFrame {
    /// The evaluated frame's nodes, far to near (`ModeFrame::draws`).
    pub(crate) nodes: Vec<Node>,
    /// The mode's source.
    pub(crate) source: Source,
    /// RGBA8 behind the nodes (`ModeFrame::background`).
    pub(crate) background: u32,
    /// The open's instance (kokeWM's, new for each open and each turn-back): its hits'.
    pub(crate) instance: u32,
    /// The instance the open began with, which a turn-back keeps: what the output keeps its
    /// drawing of the open by (its element ids and its cards' pictures).
    pub(crate) drawing: u32,
    /// Its mode declares a WINDOW template (it shows its windows on cards): it brings no window
    /// in front (D4 (a)), whichever of its cards a frame draws.
    pub(crate) cards: bool,
    /// The windows it carries, nearest first ([`Carried`]).
    pub(crate) carried: Vec<Carried>,
}

/// A window an open mode draws on its own, in front of its nodes: the one the pointer
/// carries, or one flying to its tile (m8-plan 3.3; INPUT's `open::carry`).
#[derive(Copy, Clone, Debug)]
pub(crate) struct Carried {
    pub(crate) window: WindowId,
    /// The GROUP template whose tile it came from or flies to: its draw path's.
    pub(crate) template: usize,
    /// Its map onto the output.
    pub(crate) map: Homography<OutputPhysical, OutputPhysical>,
    /// Its clip on the output.
    pub(crate) clip: Rect<f64, OutputPhysical>,
    pub(crate) tint: Tint,
}

/// A node's name across frames: its template's place and its item.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct NodeKey {
    pub(crate) template: usize,
    pub(crate) item: Option<ItemId>,
}

/// What a drawn node shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    /// A group's shown windows on the output; `None`: the group the output shows.
    Group(Option<GroupId>),
    /// One window.
    Window(WindowId),
}

/// One node the output draws.
#[derive(Clone, Debug)]
pub(crate) struct Planned {
    pub(crate) key: NodeKey,
    pub(crate) path: DrawPath,
    pub(crate) shows: Shows,
    /// Its map onto the output.
    pub(crate) map: Homography<OutputPhysical, OutputPhysical>,
    /// The bent face of the cube it is, in place of the map.
    pub(crate) fold: Option<Rc<Fold>>,
    /// Its clip on the output.
    pub(crate) clip: Rect<f64, OutputPhysical>,
    /// `[b·a, b·a, b·a, a]`.
    pub(crate) tint: [f32; 4],
    pub(crate) panels: bool,
}

/// The nodes of `frame` its output draws, nearest first (the module's table): the windows it
/// carries, then its nodes.
pub(crate) fn plan(frame: &OpenFrame) -> Vec<Planned> {
    let carried = (frame.carried.iter()).filter_map(|c| carried(c, frame.source));
    carried
        .chain((frame.nodes.iter().rev()).filter_map(|node| planned(node, frame.source)))
        .collect()
}

/// `carried` as the output draws it: on the path of its template's GROUP view, which a mode
/// that carries windows draws from thumbnails (none over a group row: J-8442).
fn carried(carried: &Carried, source: Source) -> Option<Planned> {
    let path = draw_path(View::Group, source).filter(|&path| path == DrawPath::Expo)?;
    Some(Planned {
        key: NodeKey {
            template: carried.template,
            item: Some(ItemId::Window(policy_window(carried.window))),
        },
        path,
        shows: Shows::Window(carried.window),
        map: carried.map,
        fold: None,
        clip: carried.clip,
        tint: premultiplied(carried.tint),
        panels: false,
    })
}

/// The draw paths `planned` nodes use: each passes its trial and budget, and each frame that
/// draws one uses its trial.
pub(crate) fn paths(planned: &[Planned]) -> BTreeSet<DrawPath> {
    planned.iter().map(|p| p.path).collect()
}

/// Whether `node` of a mode over `source` is drawn or hit at all: the scene's nodes are, but a
/// GROUP of a window item and a WINDOW of a group item (the module's table).
pub(crate) fn drawable(node: &Node, source: Source) -> bool {
    node.view == View::WindowsInPlace || planned(node, source).is_some()
}

/// `node` as the output draws it, if the scene draws it.
fn planned(node: &Node, source: Source) -> Option<Planned> {
    let path = draw_path(node.view, source)?;
    let item = node.item.map(|(_, id)| id);
    let shows = match (node.view, item) {
        (View::Group, None) => Shows::Group(None),
        (View::Group, Some(ItemId::Group(group))) => Shows::Group(Some(group)),
        (View::Window, Some(ItemId::Window(id))) => Shows::Window(window(id)),
        _ => return None,
    };
    Some(Planned {
        key: NodeKey {
            template: node.template,
            item,
        },
        path,
        shows,
        map: node.map,
        fold: node.fold.clone(),
        clip: node.clip,
        tint: premultiplied(node.tint),
        panels: node.panels,
    })
}

/// `tint` as a premultiplied multiplier: `[b·a, b·a, b·a, a]`.
pub(crate) fn premultiplied(tint: Tint) -> [f32; 4] {
    let a = tint.alpha as f32;
    let b = tint.brightness as f32 * a;
    [b, b, b, a]
}

/// The windows in place of `frame` (fx draws them, not the scene; K6 of judgment-log 142,
/// replacing J-6754's emphasis): each window item's at the largest alpha of its
/// WINDOWS_IN_PLACE nodes, every window the frame names no alpha for as it is (the windows of
/// other outputs, the items without such a node); in front the window of alpha 1 when every
/// other item's is below 1 (one at least) and its mode declares no WINDOW template (D4 (a):
/// the fast switcher's chosen one; a mode that shows its windows on cards keeps their
/// stacking, whichever of its cards a frame draws: judgment-log 142.10). A node of no item
/// names none. `None` when every window shows whole (a round of one window too: J-6991).
pub(crate) fn in_place_alphas(frame: &OpenFrame) -> Option<InPlace> {
    let mut alphas: BTreeMap<WindowId, f64> = BTreeMap::new();
    for node in (frame.nodes.iter()).filter(|node| node.view == View::WindowsInPlace) {
        if let Some((_, ItemId::Window(id))) = node.item {
            let alpha = node.tint.alpha.clamp(0.0, 1.0);
            let most = alphas.entry(window(id)).or_insert(alpha);
            *most = most.max(alpha);
        }
    }
    let whole: Vec<WindowId> = (alphas.iter())
        .filter(|&(_, &alpha)| alpha >= 1.0)
        .map(|(&id, _)| id)
        .collect();
    let front = match whole[..] {
        [one] if !frame.cards && !carded(frame).contains(&one) => Some(one),
        _ => None,
    };
    alphas.retain(|_, alpha| *alpha < 1.0);
    (!alphas.is_empty()).then_some(InPlace { alphas, front })
}

/// The windows of the window items whose WINDOW nodes `frame` draws (their cards).
pub(crate) fn carded(frame: &OpenFrame) -> BTreeSet<WindowId> {
    (frame.nodes.iter())
        .filter(|node| node.view == View::Window)
        .filter_map(|node| match node.item {
            Some((_, ItemId::Window(id))) => Some(window(id)),
            _ => None,
        })
        .collect()
}

/// `in_place` as the picture gate lets it (K6; D3 and D8 of judgment-log 142.1): a window whose
/// card the frame draws (`carded`) shows whole in place until its card has a picture
/// (`pictured`), so that no hole shows where it rests; the windows of modes without cards
/// (the fast switcher) are not held. `None` when no window is left to dim.
pub(crate) fn gated(
    in_place: Option<InPlace>,
    carded: &BTreeSet<WindowId>,
    pictured: &BTreeSet<WindowId>,
) -> Option<InPlace> {
    let mut in_place = in_place?;
    (in_place.alphas).retain(|id, _| !carded.contains(id) || pictured.contains(id));
    (!in_place.alphas.is_empty()).then_some(in_place)
}
