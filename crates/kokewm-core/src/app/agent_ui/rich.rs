// SPDX-License-Identifier: GPL-3.0-or-later
//! The controls in real fonts: a card that asks, a card that lists what agents may do, and a
//! badge on each controlled window, as [`PANEL`] declares them. One koke-ui tree gives a
//! surface both its looks and its hit regions. Where the surfaces are, what the buttons decide
//! and whether the cards say enough to ask with is decided here.

mod check;
mod draw;
mod form;
pub(super) mod glyph;

use std::collections::BTreeMap;
use std::rc::Rc;

use koke_geom::OutputFrame;
use koke_ui::{
    Action, Align, Animator, Combination, Decoration, Fill, FixedAdvance, Hit, HitTable, Insets,
    Layout, Node, NodeId, PointerState, Selection, StateSpace, Tree, UiPoint, UiScene, WindowFacts,
    WindowSize, build,
};

use self::form::{Form, Lines};
use super::facts::Facts;
use super::layout::Marks;
use super::motion::{ButtonLook, ButtonPaints, SurfaceKey};
use super::template::{PANEL, PanelDefinition};
use super::typography::{SetLine, TextSet};
use super::words::Language;
use super::{Area, Location, View};
use crate::app::agent::{Decision, Grant, Scope};
use crate::elements::scanout::ScanoutItem;
use crate::wm::WindowId;

/// Between the cards and the output's edge.
const MARGIN: f64 = 16.;
/// The capture badge's corner.
const CORNER: f64 = 44.;

/// One tree placed on an output.
#[derive(Debug)]
struct Surface {
    badge: Option<WindowId>,
    origin: Location,
    /// Where it takes the pointer.
    cards: Vec<Area>,
    hits: HitTable,
    decisions: BTreeMap<NodeId, (Decision, Area)>,
    buttons: BTreeMap<NodeId, ButtonLook>,
    tree: Tree,
    selection: Selection,
    layout: Layout,
    /// At rest.
    scene: UiScene,
    texts: BTreeMap<NodeId, usize>,
    layers: BTreeMap<NodeId, usize>,
}

/// The buttons whose colors move, in them.
struct Moving<'a> {
    buttons: &'a BTreeMap<NodeId, ButtonLook>,
    paints: &'a ButtonPaints,
}

impl Animator for Moving<'_> {
    fn look(&self, node: NodeId, target: &koke_ui::Look) -> Option<koke_ui::Look> {
        let paint = self.paints.get(self.buttons.get(&node)?.key)?;
        Some(koke_ui::Look {
            fill: Some(Fill::Solid(paint.fill)),
            border_color: paint.edge,
            ..target.clone()
        })
    }
}

/// An output's controls, laid out. Their texts' rasters come with [`Rich::items`].
#[derive(Debug)]
pub(super) struct Rich {
    surfaces: Vec<Surface>,
    marks: Marks,
    set: TextSet,
}

impl Rich {
    /// `None` if there is nothing to show or no room to show all of it.
    pub(super) fn new(view: &View, language: Language) -> Option<Self> {
        Self::of(PANEL, view, language)
    }

    fn of(panel: &PanelDefinition, view: &View, language: Language) -> Option<Self> {
        let area = view.frame.logical_rect().to_f64();
        let marks = Marks::new(view);
        let mut lines = Lines::with_figures();
        let facts = Facts {
            view,
            language,
            narrow: false,
            accents: panel.accents,
        };
        // A badge comes and goes with the windows over it, and has less room on a small one: all
        // its texts stay in the set.
        for grant in view.panel.active.iter().filter(|g| g.controls()) {
            for size in badge_sizes(panel, view, grant) {
                refused(badge_form(panel, facts, grant, size, &mut lines))?;
            }
        }
        let main = main(panel, facts, area, &mut lines)?;
        let mut surfaces = vec![main];
        let height = f64::from(panel.badge_height);
        for spot in &marks.spots {
            let window = spot.window;
            let grant = view.panel.active.iter().find(|g| g.id == spot.grant)?;
            let place = badge_sizes(panel, view, grant)
                .into_iter()
                .find_map(|size| {
                    let width = size.width;
                    if window.width() < width + 16. || window.height() < height + 16. {
                        return None;
                    }
                    let (x, y) = (window.left() + 8., window.top() + 8.);
                    let place = Area::from_edges(x, y, x + width, y + height).ok()?;
                    let covered = (spot.above.iter())
                        .chain(surfaces.iter().flat_map(|s| &s.cards))
                        .any(|r| r.intersects(&place));
                    (!covered).then_some((size, place))
                });
            if let Some((size, place)) = place {
                let (form, root) = refused(badge_form(panel, facts, grant, size, &mut lines))?;
                let mut badge = Surface::new(form, root, place)?;
                refused(check::badge(&badge, grant.id))?;
                badge.badge = Some(spot.id);
                surfaces.push(badge);
            }
        }
        Some(Self {
            surfaces,
            marks,
            set: TextSet {
                scale: view.frame.scale(),
                lines: lines.0,
            },
        })
    }

    /// Its texts, the same whatever the time left and the pointer.
    pub(super) fn set(&self) -> &TextSet {
        &self.set
    }

    /// Its buttons' states and their colors at rest in them.
    pub(super) fn button_looks(&self) -> Vec<ButtonLook> {
        (self.surfaces.iter())
            .flat_map(|s| s.buttons.values().copied())
            .collect()
    }

    /// Its layers back to front, the items of each back to front, with `lines` the texts of
    /// [`Self::set`] and the buttons `paints` has in its colors. A layer that did not change
    /// can keep its element.
    pub(super) fn items(
        &self,
        frame: OutputFrame,
        lines: &[Rc<SetLine>],
        paints: &ButtonPaints,
    ) -> Option<Vec<Vec<ScanoutItem>>> {
        let mut layers: Vec<Vec<_>> = (self.marks.shapes(frame)?.into_iter())
            .map(|group| group.into_iter().map(ScanoutItem::Shape).collect())
            .collect();
        for surface in &self.surfaces {
            let moving = surface.moving(paints);
            let scene = moving.as_ref().unwrap_or(&surface.scene);
            layers.extend(surface.items(scene, frame, lines)?);
        }
        Some(layers)
    }

    pub(super) fn contains(&self, at: Location) -> bool {
        (self.surfaces.iter())
            .flat_map(|s| &s.cards)
            .any(|card| card.contains_point(at))
    }

    fn surface_at(&self, at: Location) -> Option<&Surface> {
        self.surfaces
            .iter()
            .find(|s| s.cards.iter().any(|card| card.contains_point(at)))
    }

    pub(super) fn badge_at(&self, at: Location) -> Option<WindowId> {
        let surface = self.surface_at(at)?;
        if surface
            .decisions
            .values()
            .any(|(_, rect)| rect.contains_point(at))
        {
            return None;
        }
        surface.badge
    }

    pub(super) fn decision(&self, at: Location) -> Option<Decision> {
        let surface = self.surface_at(at)?;
        let at = UiPoint::new(at.x() - surface.origin.x(), at.y() - surface.origin.y());
        match surface.hits.at(at)? {
            Hit::Decoration {
                action: Action::Role { node, .. },
                ..
            } => surface.decisions.get(&node).map(|(decision, _)| *decision),
            _ => None,
        }
    }

    /// The controls and their boxes.
    pub(super) fn buttons(&self) -> impl Iterator<Item = (Decision, Area)> + '_ {
        self.surfaces
            .iter()
            .flat_map(|s| s.decisions.values().copied())
    }
}

impl Surface {
    /// Lays `root` out in `room`; `None` if a card does not fit in it.
    fn new(form: Form<'_>, root: Node, room: Area) -> Option<Self> {
        let Form {
            texts,
            buttons,
            layers,
            cards,
            ..
        } = form;
        let tree = Tree::standalone(Decoration {
            insets: Insets::all(0),
            insets_cases: Vec::new(),
            space: StateSpace::default(),
            root,
        })
        .inspect_err(|e| tracing::error!(%e, "the agent controls' tree"))
        .ok()?;
        // Every text has a fixed slot, so nothing depends on how it measures.
        let built = build(
            &tree,
            Combination(0),
            &PointerState::default(),
            &WindowFacts::default(),
            WindowSize {
                width: room.width() as u32,
                height: room.height() as u32,
            },
            &FixedAdvance::default(),
        );
        let origin = room.origin();
        let area = |id: NodeId| {
            let r = built.layout.get(id)?.frame;
            let (x, y) = (origin.x(), origin.y());
            Area::from_edges(x + r.left(), y + r.top(), x + r.right(), y + r.bottom()).ok()
        };
        let cards = cards.into_iter().map(area).collect::<Option<Vec<_>>>()?;
        let fits = |card: &Area| {
            card.left() >= room.left()
                && card.top() >= room.top()
                && card.right() <= room.right()
                && card.bottom() <= room.bottom()
        };
        if !cards.iter().all(fits) {
            return None;
        }
        let decisions = (buttons.iter())
            .map(|(&id, button)| Some((id, (button.key.decision, area(id)?))))
            .collect::<Option<_>>()?;
        Some(Self {
            badge: None,
            origin,
            cards,
            hits: built.hits,
            decisions,
            buttons,
            selection: built.selection,
            layout: built.layout,
            scene: built.scene,
            tree,
            texts,
            layers,
        })
    }

    /// Its scene with `paints`, if they are of any button of its own. Colors only: its boxes
    /// and its hits stay.
    fn moving(&self, paints: &ButtonPaints) -> Option<UiScene> {
        let mut buttons = self.buttons.values();
        buttons.any(|b| paints.get(b.key).is_some()).then(|| {
            let moving = Moving {
                buttons: &self.buttons,
                paints,
            };
            UiScene::new(
                &self.tree,
                &self.selection,
                &self.layout,
                &WindowFacts::default(),
                &moving,
            )
        })
    }
}

/// `made`, or a word in the log about why the template is not shown.
fn refused<T>(made: Result<T, &'static str>) -> Option<T> {
    made.inspect_err(|why| tracing::error!(%why, "the agent controls' template"))
        .ok()
}

/// The cards at the top of the output.
fn main(
    panel: &PanelDefinition,
    facts: Facts<'_>,
    area: Area,
    lines: &mut Lines,
) -> Option<Surface> {
    let view = facts.view;
    let most = f64::from(panel.max_width);
    let width = most.min((area.width() - CORNER - 2. * MARGIN).floor());
    let height = (area.height() - 2. * MARGIN).floor();
    if width < f64::from(panel.min_width) || height < 1. {
        return None;
    }
    let x = area.left() + ((area.width() - width) / 2.).min(area.width() - CORNER - MARGIN - width);
    let y = area.top() + MARGIN;
    // On a whole pixel, so that what is hit is what is drawn.
    let snapped = view.frame.snap(Location::new(x, y)).ok()?;
    let at = view.frame.physical_to_global(snapped);
    let room = Area::from_edges(at.x(), at.y(), at.x() + width, at.y() + height).ok()?;

    let facts = Facts {
        narrow: width < most,
        ..facts
    };
    let shown = &view.panel;
    let mut parts = Vec::new();
    if let Some(request) = &shown.pending {
        parts.push((&panel.prompt, facts.request(request)));
    }
    if !shown.active.is_empty() {
        parts.push((&panel.active, facts.active()));
    }
    if let Some(notice) = &shown.notice {
        parts.push((&panel.notice, facts.notice(notice)));
    }
    if parts.is_empty() {
        return None;
    }
    let mut form = Form::new(lines, facts, SurfaceKey::Main, width);
    let mut cards = Vec::new();
    for (part, subject) in &parts {
        refused(form.expand(part, subject, &mut cards))?;
    }
    let root = form.column(panel.gap, Align::Center, cards);
    let read = std::mem::take(&mut form.read);
    let surface = Surface::new(form, root, room)?;
    refused(check::cards(&surface, shown, &read))?;
    Some(surface)
}

#[derive(Debug, Clone, Copy)]
struct BadgeSize {
    width: f64,
    /// It is less than the badge would take.
    narrow: bool,
}

/// The sizes the badge of `grant` can have, the preferred first.
fn badge_sizes(panel: &PanelDefinition, view: &View, grant: &Grant) -> Vec<BadgeSize> {
    let named = (view.panel.agents.get(&grant.peer)).is_some_and(|agent| agent.name.is_some());
    let size = |width: f32, narrow| BadgeSize {
        width: width.into(),
        narrow,
    };
    if named {
        let full = size(panel.named_badge_width, false);
        vec![full, size(panel.badge_width, true)]
    } else {
        vec![size(panel.badge_width, false)]
    }
}

/// The way back on the controlled window itself.
fn badge_form<'a>(
    panel: &PanelDefinition,
    facts: Facts<'a>,
    grant: &'a Grant,
    size: BadgeSize,
    lines: &'a mut Lines,
) -> Result<(Form<'a>, Node), &'static str> {
    let facts = Facts {
        narrow: size.narrow,
        ..facts
    };
    let key = match grant.scope {
        Scope::Window(id) => SurfaceKey::Badge(id),
        // It has none, but its texts are in the set all the same.
        Scope::Desktop => SurfaceKey::Main,
    };
    let mut form = Form::new(lines, facts, key, size.width);
    let mut cards = Vec::new();
    form.expand(&panel.badge, &facts.badge(grant), &mut cards)?;
    let root = form.column(0., Align::Stretch, cards);
    Ok((form, root))
}

#[cfg(test)]
mod tests;
