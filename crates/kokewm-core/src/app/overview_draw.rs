// SPDX-License-Identifier: GPL-3.0-or-later
//! The drawing and the hits of the declared overview modes (O2; m7-plan 4.6 "描き",
//! "フレーム", "当たり", "試用中の印と予算"; m7-stage4-freeze 1.4): each frame of an output on
//! which a declared mode is open, its evaluated frame becomes the output's scene
//! ([`SceneDeclared`]: `nodes`' table), fx's windows in place (each window item at its alpha,
//! on the mode's output; a window whose card the frame draws only once the card has a picture:
//! K6 of judgment-log 142) and the frame's hit list; the
//! frame's preparation resolves the nodes' pictures within today's budget of six a frame
//! (`app::thumbnails`: thumbnails, and a WINDOW node's card drawn large its window's own
//! layer, K4'); and a mode opens only through each of its draw paths' gates ([`gate`]).
//!
//! **The seam with INPUT** (O2 and O3, joined): INPUT keeps the open declared mode (the mode,
//! its live `Scene` with its driven values, its instance and the current evaluated
//! `ModeFrame`; J-6689). Each frame of its output, the render path asks this module for the
//! output's scene ([`State::scene_declared_overview`]), which has INPUT move the mode on to
//! the frame's target and evaluate it once (`State::declared_overview_frame_at`) and draws
//! that frame ([`State::open_declared_frame`]: its nodes, its source, its background and the
//! open's instance). INPUT reads back:
//!
//! | For | Here |
//! |---|---|
//! | its open path | [`State::admit_overview_paths`]`(&paths, now) -> `[`gate::Admission`] (all the mode's draw paths) |
//! | the switcher's keys | [`State::overview_paths_may_run`]`(&paths)`: whether they would, no marker written |
//! | hover and clicks | [`State::declared_overview_hits`]`(output) -> Option<&`[`HitList`]`>`: the nodes of the frame last drawn on it, with the open's instance (a list of an open before is none of this one's) |
//! | the budget's withdrawal | [`gate::paths_withdrawn`]`(&paths, &withdrawn)`: the mode ends (`End::EffectWithdrawn`) |
//! | frames | [`State::declared_draw_needs_frame`]`(output)`: thumbnails still to draw (its motions: `State::overview_needs_frame`) |
//! | the windows it carries | `OpenDeclared::carried`, with each frame (m8-plan 3.3): the lifted and the flying windows, drawn in front on the expo's path and left out of their tiles (`nodes`' table); its flights are its motions |
//!
//! | Holder | Its life |
//! |---|---|
//! | the hit list, the element ids, the namespaces | CPU; while the output shows a declared mode (the ids, while it shows the same open, of the nodes and windows its frames show: a gone node's namespace is free for a new one); dropped at the first frame without one, at a device loss ([`State::declared_draw_lost`]) and when its output goes |
//! | the windows in place set on fx | the open mode's: set from each of its frames drawn (gated by the pictures its cards had at the frame before, then by this frame's: [`State::declared_pictures_gate`]), gone when the mode ends (`app::overview`'s `Out::GiveInputBack`, J-6993) |
//! | the cards' pictures (the gate's) | CPU, per output; while the output shows the same open (its frames') |
//! | the thumbnails | the renderer's generation (`app::thumbnails`, as today's: a rebuild forgets them; INPUT ends the open mode with `End::Rebuilt`) |
//! | the faces' raw layers | `app::window_layers`, as the cube's |

pub(crate) mod gate;
pub(crate) mod hits;
pub(crate) mod nodes;

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(test)]
mod measure;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use koke_time::MonoTime;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;
use smithay::desktop::Window;

pub(crate) use hits::HitList;
use nodes::{NodeKey, OpenFrame, Planned, Shows};

use super::State;
use super::overview::declared::facts::DrawPath;
use super::overview::declared::mode::View;
use super::thumbnails::{Resolved, geometry_corner_on};
use crate::config::Rgba8;
use crate::elements::declared::{NodeContent, SceneDeclared, SceneNode, SceneNodeWindow};
use crate::elements::folded::SceneFold;
use crate::elements::layer::layer_geometry;
use crate::elements::scene::{OVERVIEW_PARTS, SceneCover, SceneWindow};
use crate::fx::InPlace;
use crate::input::OutputId;
use crate::wm::WindowId;

/// What the declared modes drew, per output.
#[derive(Debug, Default)]
pub(crate) struct DeclaredDraw {
    outputs: BTreeMap<OutputId, Drawn>,
}

/// One output's drawing of its declared mode.
#[derive(Debug)]
struct Drawn {
    /// The open's drawing it is of ([`OpenFrame::drawing`]): a turn-back keeps it.
    drawing: u32,
    hits: HitList,
    /// The paths the frame drew with.
    paths: BTreeSet<DrawPath>,
    ids: Ids,
    /// Some of its thumbnails are still to draw.
    pending: bool,
    /// The cards of the frame (its WINDOW nodes' windows), each with its element's id: the
    /// picture gate's (K6 of judgment-log 142).
    cards: Vec<(WindowId, Id)>,
    /// The windows whose cards had a picture when the open's frame last resolved its pictures
    /// (kept across the open's frames, a turn-back's too).
    pictured: BTreeSet<WindowId>,
}

/// The element ids of a mode's drawing, kept across its frames: each node's namespace, its
/// windows' thumbnails, its black and its shade, and the background. Only those of what the
/// drawing shows stay, however long it stays open while windows come and go (F3-5 of the m8 R2
/// review).
#[derive(Debug)]
struct Ids {
    parts: HashMap<NodeKey, usize>,
    thumbnails: HashMap<(NodeKey, WindowId), Id>,
    /// The thumbnails' ids the frame asked for.
    asked: HashSet<(NodeKey, WindowId)>,
    fills: HashMap<NodeKey, Id>,
    shades: HashMap<NodeKey, Id>,
    background: Id,
}

impl Default for Ids {
    fn default() -> Self {
        Self {
            parts: HashMap::new(),
            thumbnails: HashMap::new(),
            asked: HashSet::new(),
            fills: HashMap::new(),
            shades: HashMap::new(),
            background: Id::new(),
        }
    }
}

impl Ids {
    /// Node `key`'s namespace: the first one no other node of the drawing has, the first time
    /// it shows (past [`OVERVIEW_PARTS`] nodes, they share the last one).
    fn part(&mut self, key: NodeKey) -> usize {
        if let Some(&part) = self.parts.get(&key) {
            return part;
        }
        let taken: BTreeSet<usize> = self.parts.values().copied().collect();
        let part = (0..OVERVIEW_PARTS)
            .find(|part| !taken.contains(part))
            .unwrap_or(OVERVIEW_PARTS - 1);
        self.parts.insert(key, part);
        part
    }

    fn thumbnail(&mut self, key: NodeKey, window: WindowId) -> Id {
        self.asked.insert((key, window));
        (self.thumbnails.entry((key, window)))
            .or_insert_with(Id::new)
            .clone()
    }

    fn fill(&mut self, key: NodeKey) -> Id {
        self.fills.entry(key).or_insert_with(Id::new).clone()
    }

    fn shade(&mut self, key: NodeKey) -> Id {
        self.shades.entry(key).or_insert_with(Id::new).clone()
    }

    /// A frame of the drawing begins, of the nodes `kept`: the ids of the other nodes go
    /// (their namespaces free for new ones), and so do the thumbnails' ids the last frame did
    /// not ask for (a node's windows gone).
    fn keep(&mut self, kept: &BTreeSet<NodeKey>) {
        let asked = std::mem::take(&mut self.asked);
        self.parts.retain(|key, _| kept.contains(key));
        (self.thumbnails).retain(|pair, _| kept.contains(&pair.0) && asked.contains(pair));
        self.fills.retain(|key, _| kept.contains(key));
        self.shades.retain(|key, _| kept.contains(key));
    }
}

/// The least rectangle of whole physical pixels around `clip` (`clip` if it has none).
fn whole_pixels_around(
    clip: koke_geom::Rect<f64, koke_geom::OutputPhysical>,
) -> koke_geom::Rect<f64, koke_geom::OutputPhysical> {
    koke_geom::Rect::from_edges(
        clip.left().floor(),
        clip.top().floor(),
        clip.right().ceil(),
        clip.bottom().ceil(),
    )
    .unwrap_or(clip)
}

impl State {
    /// The declared mode open on output `id`, moved on to the frame of `target` and evaluated
    /// there (once a frame), as it is drawn: the seam with INPUT (the module documentation).
    fn open_declared_frame(&mut self, id: OutputId, target: MonoTime) -> Option<OpenFrame> {
        self.declared_overview_frame_at(id, target)?;
        let open = self.open_declared(id)?;
        let frame = open.frame.as_ref()?;
        Some(OpenFrame {
            nodes: frame.draws().to_vec(),
            source: open.mode.properties.source,
            background: frame.background,
            instance: open.instance,
            drawing: open.opened,
            cards: (open.mode.templates.iter()).any(|t| t.view == View::Window),
            carried: open.carried.clone(),
        })
    }

    /// What the declared mode open on output `id` draws for the frame of `target`, if one is
    /// and the output `shows` it (not while the session is locked): the mode moves on and is
    /// evaluated, then drawn ([`Self::draw_declared_frame`]). Without one, what the output kept
    /// of the last is dropped.
    pub(crate) fn scene_declared_overview(
        &mut self,
        id: OutputId,
        target: MonoTime,
        shows: bool,
    ) -> Option<SceneDeclared> {
        let open = if shows {
            self.open_declared_frame(id, target)
        } else {
            None
        };
        self.draw_declared_frame(id, open)
    }

    /// What output `id` draws of `open`, the declared mode's frame (`None`: none): its nodes nearest first over its background, while fx draws its windows in
    /// place. The frame's hits are kept for INPUT, and each path drawn uses its trial.
    /// Without one, what the output kept of the last is dropped.
    fn draw_declared_frame(
        &mut self,
        id: OutputId,
        open: Option<OpenFrame>,
    ) -> Option<SceneDeclared> {
        let Some(open) = open else {
            self.declared_draw_closed(id);
            return None;
        };
        // A turn-back is the same drawing at a new instance: its cards keep their ids (and so
        // their pictures' choices) and their pictures, so that no lifted window comes back in
        // place for its first frame; only its hits are the new instance's.
        let (mut ids, pictured) = (self.declared_draw.outputs.remove(&id))
            .filter(|drawn| drawn.drawing == open.drawing)
            .map(|drawn| (drawn.ids, drawn.pictured))
            .unwrap_or_default();
        // The windows in place before the scene's nodes: their cards' gate reads the pictures
        // the open's last frame resolved (the early answer; the frame's own is
        // `declared_pictures_gate`, D3).
        let carded = nodes::carded(&open);
        let in_place = nodes::in_place_alphas(&open);
        // The cards whose windows the mode hides or dims in place and that have no picture yet
        // go first for one (K6's gate needs the first alone).
        let waiting: BTreeSet<WindowId> = (in_place.iter())
            .flat_map(|p| p.alphas.keys().copied())
            .filter(|w| carded.contains(w) && !pictured.contains(w))
            .collect();
        self.follow_in_place(id, nodes::gated(in_place, &carded, &pictured));
        let planned = nodes::plan(&open);
        let paths = nodes::paths(&planned);
        let kept: BTreeSet<NodeKey> = planned.iter().map(|p| p.key).collect();
        ids.keep(&kept);
        let carried: Vec<WindowId> = open.carried.iter().map(|c| c.window).collect();
        let scene_nodes: Vec<SceneNode> = planned
            .iter()
            .map(|p| self.scene_node(id, p, &carried, &waiting, &mut ids))
            .collect();
        let cards = (planned.iter())
            .filter_map(|p| match p.shows {
                Shows::Window(wid) if p.path == DrawPath::Switcher => {
                    Some((wid, ids.thumbnail(p.key, wid)))
                }
                _ => None,
            })
            .collect();
        let [r, g, b, a] = Rgba8(open.background.to_be_bytes()).premultiplied();
        let background = (a > 0.0).then(|| SceneCover {
            id: ids.background.clone(),
            color: Color32F::new(r, g, b, a),
        });
        for &path in &paths {
            self.effect_drawn(id, gate::path_effect(path));
        }
        let hits: Vec<_> = (open.nodes.into_iter())
            .filter(|node| nodes::drawable(node, open.source))
            .collect();
        self.declared_draw.outputs.insert(
            id,
            Drawn {
                drawing: open.drawing,
                hits: HitList::new(open.instance, hits),
                paths,
                ids,
                pending: false,
                cards,
                pictured,
            },
        );
        Some(SceneDeclared {
            background,
            nodes: scene_nodes,
        })
    }

    /// Node `planned` of output `id`'s frame, its ids from `ids`; a group's thumbnails leave
    /// out the windows the mode `carried` (drawn by nodes of their own), and show the others at
    /// their alphas in place (none at 0: K6, D7); a card of a window that `waits` in place for
    /// its card's first picture goes first for it.
    fn scene_node(
        &self,
        id: OutputId,
        planned: &Planned,
        carried: &[WindowId],
        waits: &BTreeSet<WindowId>,
        ids: &mut Ids,
    ) -> SceneNode {
        let key = planned.key;
        let content = match (planned.path, planned.shows) {
            (DrawPath::Cube, Shows::Group(group)) => NodeContent::Face {
                windows: self.face_windows(id, group),
                panels: planned.panels,
                fill: ids.fill(key),
                fold: planned.fold.as_ref().map(|fold| SceneFold {
                    fold: Rc::clone(fold),
                    shade: ids.shade(key),
                }),
            },
            (_, shows) => NodeContent::Thumbnails {
                windows: (self.node_windows(id, shows).into_iter())
                    .filter(|(wid, _)| matches!(shows, Shows::Window(_)) || !carried.contains(wid))
                    .filter_map(|(wid, frame)| {
                        let card = matches!(shows, Shows::Window(_));
                        // A card shows its window whole; a group its windows as they are in
                        // place, none of a window lifted off it (D7).
                        let alpha = if card {
                            1.0
                        } else {
                            self.fx.in_place_alpha(wid) as f32
                        };
                        if alpha <= 0.0 {
                            return None;
                        }
                        let window = self.windows.get(wid)?.window().clone();
                        Some(SceneNodeWindow {
                            loc: self.geometry_corner_for(wid, &window, frame),
                            projection: if planned.path == DrawPath::Expo {
                                self.window_projection(wid)
                            } else {
                                None
                            },
                            decoration: self.scene_decoration(wid, &window),
                            window,
                            id: ids.thumbnail(key, wid),
                            picture: None,
                            alpha,
                            hides_in_place: card && waits.contains(&wid),
                        })
                    })
                    .collect(),
                panels: planned.panels,
                card: planned.path == DrawPath::Switcher,
            },
        };
        // A WINDOW node's card rests where its window is drawn, on the output's pixel grid
        // (`app::thumbnails`, D5): its item's rectangle, unsnapped, lies up to a pixel off its
        // picture there (half a pixel at each of the two snaps of its surface tree's origin and
        // its geometry's corner: F3-3), so the scene cuts it at whole pixels around its window's
        // frame where its picture shows it (its hits keep the item's: J-10799).
        let clip = match &content {
            NodeContent::Thumbnails {
                card: true,
                windows,
                ..
            } => whole_pixels_around(
                (windows.first())
                    .and_then(|w| self.card_frame(id, &w.window, w.loc))
                    .unwrap_or(planned.clip),
            ),
            _ => planned.clip,
        };
        SceneNode {
            part: ids.part(key),
            map: planned.map,
            clip,
            tint: planned.tint,
            content,
        }
    }

    /// Where output `id` shows the frame of `window`, a card's window whose geometry's corner
    /// rests at `loc`, in its physical px before its node's map: its geometry where the card's
    /// picture shows it ([`geometry_corner_on`], as large as its layer's), grown by its frame's
    /// insets. `None` if it cannot be placed on the output.
    fn card_frame(
        &self,
        id: OutputId,
        window: &Window,
        loc: koke_geom::Point<f64, koke_geom::GlobalLogical>,
    ) -> Option<koke_geom::Rect<f64, koke_geom::OutputPhysical>> {
        let out = self.output_frame(id)?;
        let corner = geometry_corner_on(window, loc, &out).ok()?;
        let size = layer_geometry(window.geometry(), out.scale()).size;
        let insets = self.shown_insets(window);
        let k = out.scale().as_f64();
        let (x, y) = (f64::from(corner.x()), f64::from(corner.y()));
        koke_geom::Rect::from_edges(
            x - insets.left * k,
            y - insets.top * k,
            x + f64::from(size.w) + insets.right * k,
            y + f64::from(size.h) + insets.bottom * k,
        )
        .ok()
    }

    /// The windows a node of output `id` that `shows` it draws from their pictures, front to
    /// back, each with where its frame rests.
    fn node_windows(
        &self,
        id: OutputId,
        shows: Shows,
    ) -> Vec<(WindowId, koke_geom::Point<f64, koke_geom::GlobalLogical>)> {
        match shows {
            Shows::Window(wid) => (self.windows.rect(wid))
                .map(|rect| (wid, rect.origin()))
                .into_iter()
                .collect(),
            Shows::Group(group) => match group.or_else(|| self.windows.shown_group(id)) {
                Some(group) => self.windows.shown_with(id, group),
                None => (self.windows.stacked())
                    .filter(|&(wid, _, _, shown)| shown && self.windows.output_of(wid) == Some(id))
                    .filter_map(|(wid, ..)| Some((wid, self.windows.position(wid)?)))
                    .collect(),
            },
        }
    }

    /// The live windows of a face of output `id` showing `group` (none: the group it shows),
    /// front to back, as the cube's faces have them.
    pub(super) fn face_windows(
        &self,
        id: OutputId,
        group: Option<crate::wm::groups::GroupId>,
    ) -> Vec<SceneWindow> {
        (self.node_windows(id, Shows::Group(group)).into_iter())
            .filter_map(|(wid, frame)| {
                let window = self.windows.get(wid)?.window().clone();
                let turn = self.fx.window_turn(wid);
                let visual = if turn == Default::default() {
                    None
                } else {
                    Some(crate::fx::VisualState {
                        rotation: turn.rotation,
                        tilt: turn.tilt,
                        ..crate::fx::VisualState::identity(self.windows.rect(wid)?)
                    })
                };
                Some(SceneWindow {
                    loc: self.geometry_corner_for(wid, &window, frame),
                    decoration: self.scene_decoration(wid, &window),
                    window,
                    visual,
                    layer: None,
                    crossfade: None,
                })
            })
            .collect()
    }

    /// fx draws the windows in place as `in_place` has them (`None`: as they are), the open
    /// declared mode's on output `id` as its frame drawn now has it. They are the open mode's:
    /// they end with the mode (`app::overview`, J-6993), not with this module's frames. A change
    /// asks for the next frame of the mode's output alone (its windows'), and of no capture
    /// (D12 of judgment-log 142.1).
    fn follow_in_place(&mut self, id: OutputId, in_place: Option<InPlace>) {
        if self.fx.in_place() != in_place.as_ref() {
            self.fx.set_in_place(in_place);
            self.redraw_animating(id);
        }
    }

    /// The frame's picture gate (K6; D3 of judgment-log 142.1): once the frame's preparation
    /// resolved the pictures of output `id`'s declared mode (`Self::declared_thumbnails_resolved`),
    /// a window hidden or dimmed in place whose card has no picture in this frame shows whole in
    /// `scene`, the frame of `target`, and from now on until its card has one again: no hole
    /// where it rests.
    pub(crate) fn declared_pictures_gate(
        &mut self,
        id: OutputId,
        scene: &mut crate::elements::scene::SceneSnapshot,
        target: MonoTime,
    ) {
        let Some(drawn) = self.declared_draw.outputs.get(&id) else {
            return;
        };
        let unpictured: Vec<WindowId> = (drawn.cards.iter())
            .map(|&(wid, _)| wid)
            .filter(|wid| !drawn.pictured.contains(wid))
            .filter(|&wid| self.fx.in_place_alpha(wid) < 1.0)
            .collect();
        for &wid in &unpictured {
            self.fx.whole_in_place(wid);
            let Some((window, rest)) = (self.windows.get(wid))
                .map(|record| record.window().clone())
                .zip(self.windows.rect(wid))
            else {
                continue;
            };
            let visual = self.drawn_visual(id, wid, rest, target);
            for drawn in scene.windows.iter_mut().filter(|w| w.window == window) {
                drawn.visual = (!visual.is_identity()).then(|| visual.clone());
            }
        }
    }

    /// Output `id` shows no declared mode (any more), or went: what it kept goes.
    pub(crate) fn declared_draw_closed(&mut self, id: OutputId) {
        self.declared_draw.outputs.remove(&id);
    }

    /// The device was lost: INPUT ends the open mode (`End::Rebuilt`); what was drawn of it
    /// goes (the thumbnails went with the renderer's generation).
    pub(crate) fn declared_draw_lost(&mut self) {
        let outputs: Vec<OutputId> = self.declared_draw.outputs.keys().copied().collect();
        for id in outputs {
            self.declared_draw_closed(id);
        }
    }

    /// The hits of the frame last drawn of a declared mode on `output`, if one was (with that
    /// open's instance).
    pub(crate) fn declared_overview_hits(&self, output: OutputId) -> Option<&HitList> {
        self.declared_draw.outputs.get(&output).map(|d| &d.hits)
    }

    /// Whether any output shows a declared mode.
    pub(crate) fn declared_overview_drawn(&self) -> bool {
        !self.declared_draw.outputs.is_empty()
    }

    /// Whether an overview mode shows on any output: the built-in one, or a declared one drawn.
    /// While none does, nothing keeps the overviews' pictures (`app::thumbnails`).
    pub(crate) fn overview_modes_show(&self) -> bool {
        self.overview_shown().is_some() || self.declared_overview_drawn()
    }

    /// The offscreen pool gave back images that an overview's pictures waited for
    /// (`app::thumbnails`, F2b-a-1 of the m8 R2 review): every output that shows an overview
    /// mode (a declared one, or the built-in one) draws its next frame, as one that animates
    /// does.
    pub(crate) fn redraw_overviews(&mut self) {
        let mut outputs: BTreeSet<OutputId> = self.declared_draw.outputs.keys().copied().collect();
        outputs.extend(self.overview_shown().map(|(_, output)| output));
        for id in outputs {
            self.redraw_animating(id);
        }
    }

    /// The frame's preparation resolved the pictures of output `id`'s declared mode as
    /// `resolved`: the passes of those it drew ran for its thumbnail paths (the expo's, the
    /// switcher's: their Layer and MipGen budgets; a large card's layer drawn alone, the
    /// switcher's Layer budget alone: D10 (c) of judgment-log 142.1, F3-6 of the m8 R2 review);
    /// while some are still to draw, the output needs frames.
    pub(crate) fn declared_thumbnails_resolved(&mut self, id: OutputId, resolved: Resolved) {
        let Some(drawn) = self.declared_draw.outputs.get_mut(&id) else {
            return;
        };
        drawn.pending = resolved.pending;
        drawn.pictured = (drawn.cards.iter())
            .filter(|(_, card)| resolved.pictured.contains(card))
            .map(|&(wid, _)| wid)
            .collect();
        if !resolved.drew && !resolved.drew_layers {
            return;
        }
        // Only the switcher's cards draw their windows' layers alone (F3-6 of the m8 R2 review).
        let paths: Vec<DrawPath> = (drawn.paths.iter().copied())
            .filter(|&p| p != DrawPath::Cube)
            .filter(|&p| resolved.drew || p == DrawPath::Switcher)
            .collect();
        for path in paths {
            let effect = gate::path_effect(path);
            self.effect_pass_used(id, super::effects::PassKind::Layer, effect);
            if resolved.drew {
                self.effect_pass_used(id, super::effects::PassKind::MipGen, effect);
            }
        }
    }

    /// Whether output `id` needs another frame for its declared mode's thumbnails.
    pub(crate) fn declared_draw_needs_frame(&self, id: OutputId) -> bool {
        self.declared_draw
            .outputs
            .get(&id)
            .is_some_and(|drawn| drawn.pending)
    }

    /// How many namespaces and thumbnails' ids the drawing on output `id` holds.
    #[cfg(all(test, feature = "testkit"))]
    fn declared_ids_held(&self, id: OutputId) -> Option<(usize, usize)> {
        let ids = &self.declared_draw.outputs.get(&id)?.ids;
        Some((ids.parts.len(), ids.thumbnails.len()))
    }
}
