// SPDX-License-Identifier: GPL-3.0-or-later
//! The controls in real fonts: a card that asks, a card that lists what agents may do, and a
//! badge on each controlled window. One koke-ui tree gives a surface both its looks and its
//! hit regions.

mod draw;
mod form;
mod glyph;
mod theme;

use std::collections::BTreeMap;
use std::rc::Rc;

use koke_geom::OutputFrame;
use koke_ui::{
    Action, Align, Combination, Decoration, Direction, FixedAdvance, Hit, HitTable, Insets, Node,
    NodeId, PointerState, Sides, StateSpace, Style, TextAlign, Tree, UiPoint, UiScene, WindowFacts,
    WindowSize, build,
};

use self::form::{Form, Lines, Looks, Rank, Slot};
use self::glyph::Glyph;
use super::layout::Marks;
use super::typography::{Fit, Phrase, Role, SetLine, TextLine, TextSet};
use super::words::Language;
use super::{Area, Location, View};
use crate::app::agent::{Decision, Grant, Remaining, Scope};
use crate::elements::scanout::ScanoutItem;

const WIDTH: f64 = 540.;
const NARROWEST: f64 = 416.;
const PADDING: f64 = 24.;
/// Between the cards and the output's edge.
const MARGIN: f64 = 16.;
/// The capture badge's corner.
const CORNER: f64 = 44.;
const BADGE: (f64, f64) = (300., 40.);
/// Shown while a prompt's time is not known.
const FULL: Remaining = Remaining {
    secs: 30,
    total: 30,
};

/// One tree placed on an output.
#[derive(Debug)]
struct Surface {
    origin: Location,
    /// Where it takes the pointer.
    cards: Vec<Area>,
    hits: HitTable,
    decisions: BTreeMap<NodeId, (Decision, Area)>,
    scene: UiScene,
    texts: BTreeMap<NodeId, usize>,
    layers: BTreeMap<NodeId, usize>,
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
        let area = view.frame.logical_rect().to_f64();
        let marks = Marks::new(view);
        let mut lines = Lines::with_figures();
        // A badge comes and goes with the windows over it: its texts stay in the set.
        for grant in view.panel.active.iter().filter(|g| g.controls()) {
            badge_texts(&mut lines, grant, language);
        }
        let main = main(view, language, area, &mut lines)?;
        let mut surfaces = vec![main];
        for spot in &marks.spots {
            let (window, (width, height)) = (spot.window, BADGE);
            if window.width() < width + 16. || window.height() < height + 16. {
                continue;
            }
            let (x, y) = (window.left() + 8., window.top() + 8.);
            let place = Area::from_edges(x, y, x + width, y + height).ok()?;
            let covered = (spot.above.iter())
                .chain(surfaces.iter().flat_map(|s| &s.cards))
                .any(|r| r.intersects(&place));
            let grant = view.panel.active.iter().find(|g| g.id == spot.grant)?;
            if !covered {
                surfaces.push(badge(view, language, grant, place, &mut lines)?);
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

    /// Its layers back to front, the items of each back to front, with `lines` the texts of
    /// [`Self::set`]. A layer that did not change can keep its element.
    pub(super) fn items(
        &self,
        frame: OutputFrame,
        lines: &[Rc<SetLine>],
    ) -> Option<Vec<Vec<ScanoutItem>>> {
        let mut layers: Vec<Vec<_>> = (self.marks.shapes(frame)?.into_iter())
            .map(|group| group.into_iter().map(ScanoutItem::Shape).collect())
            .collect();
        for surface in &self.surfaces {
            layers.extend(surface.items(frame, lines)?);
        }
        Some(layers)
    }

    pub(super) fn contains(&self, at: Location) -> bool {
        (self.surfaces.iter())
            .flat_map(|s| &s.cards)
            .any(|card| card.contains_point(at))
    }

    pub(super) fn decision(&self, at: Location) -> Option<Decision> {
        let surface =
            (self.surfaces.iter()).find(|s| s.cards.iter().any(|card| card.contains_point(at)))?;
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
            decisions,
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
        let fits = |card: &Area| card.bottom() <= room.bottom() && card.right() <= room.right();
        if !cards.iter().all(fits) {
            return None;
        }
        let decisions = (decisions.into_iter())
            .map(|(id, decision)| Some((id, (decision, area(id)?))))
            .collect::<Option<_>>()?;
        Some(Self {
            origin,
            cards,
            hits: built.hits,
            decisions,
            scene: built.scene,
            texts,
            layers,
        })
    }
}

fn looks(view: &View) -> Looks {
    Looks {
        cue: view.cue,
        armed: view.panel.armed,
    }
}

fn accent(grant: &Grant) -> koke_ui::Color {
    match (grant.controls(), grant.scope) {
        (false, _) => theme::VIEW,
        (true, Scope::Window(_)) => theme::CONTROL,
        (true, Scope::Desktop) => theme::DESKTOP,
    }
}

fn glyph(grant: &Grant) -> Glyph {
    match (grant.controls(), grant.scope) {
        (false, _) => Glyph::Eye,
        (true, Scope::Window(_)) => Glyph::Pointer,
        (true, Scope::Desktop) => Glyph::Display,
    }
}

fn sides(vertical: f64, horizontal: f64) -> Sides {
    Sides {
        top: vertical as f32,
        bottom: vertical as f32,
        left: horizontal as f32,
        right: horizontal as f32,
    }
}

/// The cards at the top of the output.
fn main(view: &View, language: Language, area: Area, lines: &mut Lines) -> Option<Surface> {
    let panel = &view.panel;
    let width = WIDTH.min((area.width() - CORNER - 2. * MARGIN).floor());
    let height = (area.height() - 2. * MARGIN).floor();
    if width < NARROWEST || height < 1. {
        return None;
    }
    let x = area.left() + ((area.width() - width) / 2.).min(area.width() - CORNER - MARGIN - width);
    let y = area.top() + MARGIN;
    // On a whole pixel, so that what is hit is what is drawn.
    let snapped = view.frame.snap(Location::new(x, y)).ok()?;
    let at = view.frame.physical_to_global(snapped);
    let room = Area::from_edges(at.x(), at.y(), at.x() + width, at.y() + height).ok()?;

    let mut form = Form::new(lines, looks(view));
    let f = &mut form;
    let mut cards = Vec::new();
    if let Some(request) = &panel.pending {
        cards.push(prompt(f, view, language, request, width));
    }
    if !panel.active.is_empty() {
        cards.push(list(f, view, language, width));
    }
    if let Some(notice) = &panel.notice {
        let slot = Slot::new(Role::Body, 300., theme::TEXT).ellipsis();
        let dot = f.dot(theme::QUIET);
        let text = f.text(language.notice(notice), slot);
        let row = f.row(12., vec![dot, text]);
        cards.push(f.card(356., None, sides(12., 18.), 19., theme::HAIRLINE, row));
    }
    if cards.is_empty() {
        return None;
    }
    let style = Style {
        align_items: Some(Align::Center),
        ..Style::default()
    };
    let root = f.styled(Direction::Column, 10., style, cards);
    Surface::new(form, root, room)
}

fn prompt(f: &mut Form<'_>, view: &View, language: Language, request: &Grant, width: f64) -> Node {
    let active = &view.panel.active;
    let color = accent(request);
    let inner = width - 2. * PADDING;
    let conflict = active.iter().any(|g| g.ended_by(request.bid()));

    let beside = inner - 48. - 16.;
    // The title is never cut, so a narrow output has a smaller one.
    let title = if width < WIDTH {
        Role::Name
    } else {
        Role::Title
    };
    let mut heading = vec![f.text(
        language.title(request),
        Slot::new(title, beside, theme::TEXT),
    )];
    for line in wrap(&request.label, beside, Role::Caption.size()) {
        // It has its room: the slot only lets a font without the dots say it otherwise.
        let slot = Slot::new(Role::Caption, beside, theme::QUIET).ellipsis();
        heading.push(f.text(dotted(&line), slot));
    }
    let heading = f.column(3., heading);
    let tile = f.tile(glyph(request), 48., color);
    let mut parts = vec![f.row(16., vec![tile, heading])];
    parts.push(target(f, view, language, request, inner));

    let mut facts = Vec::new();
    for (i, fact) in language.permits(request, active).iter().enumerate() {
        let color = if i == 0 { theme::TEXT } else { theme::QUIET };
        for line in wrap(&fact.native, inner, Role::Body.size()) {
            let line = Phrase::fixed(line.clone(), line);
            facts.push(f.text(line, Slot::new(Role::Body, inner, color)));
        }
    }
    parts.push(f.column(4., facts));
    if conflict {
        let slot = Slot::new(Role::Caption, inner - 24., theme::DESKTOP);
        let text = f.text(language.conflict(), slot);
        let tint = |part| theme::mix(theme::SURFACE, theme::DESKTOP, part);
        parts.push(f.inset(tint(0.1), tint(0.3), sides(9., 12.), text));
    }

    let left = view.panel.left.get(&request.id).copied().unwrap_or(FULL);
    let bar = f.bar(inner, left.fraction(), color);
    let lasts = f.text(
        language.lasts(),
        Slot::new(Role::Caption, inner - 110., theme::QUIET),
    );
    let seconds = f.seconds(language.seconds_left(), left);
    let under = f.spread(vec![lasts, seconds]);
    parts.push(f.column(8., vec![bar, under]));

    let deny = ((inner - 12.) * 0.38).round();
    let buttons = vec![
        f.button(language.deny(), Decision::Deny, Rank::Plain, (deny, 46.)),
        f.button(
            language.allow(request, conflict),
            Decision::Allow,
            Rank::Main(color),
            (inner - 12. - deny, 46.),
        ),
    ];
    parts.push(f.row(12., buttons));
    let content = f.column(18., parts);
    let edge = theme::mix(theme::HAIRLINE, color, 0.35);
    f.card(width, None, sides(PADDING, PADDING), 22., edge, content)
}

/// What the request is about: the app's own name for itself, then the whole identity.
fn target(f: &mut Form<'_>, view: &View, language: Language, request: &Grant, inner: f64) -> Node {
    let room = inner - 2. * 14. - 40. - 14.;
    let (picture, name, identity) = match request.scope {
        Scope::Desktop => (
            Glyph::Display,
            language.whole_desktop(),
            vec![language.all_displays()],
        ),
        Scope::Window(_) => (
            Glyph::Window,
            Phrase::outside(&app_name(view, request.scope)),
            wrap(&identity(view, request.scope), room, Role::Caption.size())
                .iter()
                .map(|line| Phrase::outside(line))
                .collect(),
        ),
    };
    let mut texts = vec![f.text(name, Slot::new(Role::Name, room, theme::TEXT).ellipsis())];
    for line in identity {
        texts.push(f.text(line, Slot::new(Role::Caption, room, theme::QUIET)));
    }
    let texts = f.column(2., texts);
    let tile = f.tile(picture, 40., theme::QUIET);
    let row = f.row(14., vec![tile, texts]);
    f.inset(theme::WELL, theme::HAIRLINE, sides(12., 14.), row)
}

/// Our own texts around names: the dots between them are hyphens where a font has none.
fn dotted(text: &str) -> Phrase {
    Phrase {
        ascii: Phrase::outside(&text.replace(" · ", " - ")).ascii,
        ..Phrase::outside(text)
    }
}

/// Which window it is, all of it.
fn identity(view: &View, scope: Scope) -> String {
    match scope {
        Scope::Desktop => String::new(),
        Scope::Window(id) => match view.windows[&id].0.as_str() {
            label if label == format!("Window {id}") => label.to_owned(),
            label => format!("Window {id}, {label}"),
        },
    }
}

/// The app ID in the target's label (`<identifier> <app ID>`), or the label if it has none.
fn app_name(view: &View, scope: Scope) -> String {
    let Scope::Window(id) = scope else {
        return String::new();
    };
    let label = &view.windows[&id].0;
    match label.split_once(' ') {
        Some((_, app)) if !app.is_empty() && *label != format!("Window {id}") => app.to_owned(),
        _ => label.clone(),
    }
}

/// What agents may do now, each with its way back.
fn list(f: &mut Form<'_>, view: &View, language: Language, width: f64) -> Node {
    let panel = &view.panel;
    let inner = width - 32.;
    let mut rows = Vec::new();
    // One grant's own button returns all there is.
    if panel.active.len() > 1 {
        let color = panel.active.iter().map(accent);
        let color = color
            .clone()
            .find(|c| *c != theme::VIEW)
            .unwrap_or(theme::VIEW);
        let dot = f.dot(color);
        let slot = Slot::new(Role::Button, inner - 20. - 120. - 12., theme::TEXT);
        let summary = f.text(language.summary(&panel.active), slot);
        let summary = f.row(12., vec![dot, summary]);
        let size = (120., 32.);
        let all = f.button(language.take_all(), Decision::TakeAll, Rank::Plain, size);
        rows.push(f.spread(vec![summary, all]));
    }
    for grant in &panel.active {
        rows.push(entry(f, view, language, grant, inner));
    }
    let edge = match &panel.active[..] {
        [only] => theme::mix(theme::HAIRLINE, accent(only), 0.45),
        _ => theme::HAIRLINE,
    };
    let content = f.column(10., rows);
    f.card(width, None, sides(12., 16.), 20., edge, content)
}

fn entry(f: &mut Form<'_>, view: &View, language: Language, grant: &Grant, inner: f64) -> Node {
    let panel = &view.panel;
    let ends = (panel.pending.as_ref()).is_some_and(|next| grant.ended_by(next.bid()));
    let color = if ends { theme::DESKTOP } else { accent(grant) };
    let time = 3. * theme::FIGURE + 4.;
    let button = 116.;
    let room = inner - 34. - time - button - 3. * 12.;
    let (name, place) = match grant.scope {
        Scope::Desktop => (language.whole_desktop(), String::new()),
        Scope::Window(id) => (
            Phrase::outside(&app_name(view, grant.scope)),
            format!("{id} · "),
        ),
    };
    let doing = if ends {
        language.ends()
    } else {
        language.doing(grant)
    };
    let about = |doing: &str| dotted(&format!("{doing} · {place}{}", grant.label));
    let about = Phrase {
        native: about(&doing.native).native,
        ascii: about(&doing.ascii).ascii,
    };
    let texts = vec![
        f.text(name, Slot::new(Role::Button, room, theme::TEXT).ellipsis()),
        f.text(about, Slot::new(Role::Caption, room, color).ellipsis()),
    ];
    let texts = f.column(1., texts);
    let tile = f.tile(glyph(grant), 34., accent(grant));
    let clock = f.clock(panel.left.get(&grant.id).copied());
    let decision = match &panel.active[..] {
        [only] if only.controls() && only.scope == Scope::Desktop => Decision::TakeAll,
        _ => Decision::Take(grant.id),
    };
    let take = f.button(language.take(grant), decision, Rank::Plain, (button, 32.));
    f.row(12., vec![tile, texts, clock, take])
}

const BADGE_TEXT: f64 = BADGE.0 - 14. - 8. - 10. - 10. - 104. - 6.;

fn badge_slot() -> Slot {
    Slot::new(Role::Caption, BADGE_TEXT, theme::TEXT).ellipsis()
}

fn badge_texts(lines: &mut Lines, grant: &Grant, language: Language) {
    let slot = badge_slot();
    lines.add(TextLine {
        phrase: language.badge(grant.peer),
        role: slot.role,
        room: slot.width,
        fit: slot.fit,
    });
    lines.add(TextLine {
        phrase: language.take(grant),
        role: Role::Button,
        room: 104. - 12.,
        fit: Fit::Whole,
    });
}

/// The way back on the controlled window itself.
fn badge(
    view: &View,
    language: Language,
    grant: &Grant,
    place: Area,
    lines: &mut Lines,
) -> Option<Surface> {
    let mut form = Form::new(lines, looks(view));
    let f = &mut form;
    let dot = f.dot(accent(grant));
    let text = f.text(
        language.badge(grant.peer),
        badge_slot().aligned(TextAlign::Start),
    );
    let size = (104., 28.);
    let take = f.button(
        language.take(grant),
        Decision::Take(grant.id),
        Rank::Main(accent(grant)),
        size,
    );
    let row = f.row(10., vec![dot, text, take]);
    let padding = Sides {
        left: 14.,
        right: 6.,
        ..Sides::default()
    };
    let edge = theme::mix(theme::HAIRLINE, accent(grant), 0.6);
    let card = f.card(BADGE.0, Some(BADGE.1), padding, 14., edge, row);
    let root = f.column(0., vec![card]);
    Surface::new(form, root, place)
}

/// `text` in lines that fit `room` at `size` in any usual sans-serif, none of it left out.
/// It breaks after a space or a mark where one is near the end.
fn wrap(text: &str, room: f64, size: f64) -> Vec<String> {
    let advance = |c: char| match c {
        'M' | 'W' | 'm' | 'w' | '@' | '%' => 1.0,
        'A'..='Z' | '&' | '+' | '<' | '=' | '>' | '~' | '#' => 0.84,
        ' ' | '.' | ',' | ':' | '\'' | 'f' | 'i' | 'j' | 'l' | 'r' | 't' => 0.44,
        c if c.is_ascii() => 0.66,
        _ => 1.02,
    };
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0.;
    for c in text.chars() {
        let next = advance(c) * size;
        if used + next > room && !line.is_empty() {
            let marks = [' ', '.', '-', '_', '、', '。'];
            let cut = line.rmatch_indices(marks).next();
            let cut = cut.map(|(i, mark)| i + mark.len());
            let cut = cut.filter(|&i| i < line.len() && i * 2 > line.len());
            let rest = cut.map_or_else(String::new, |i| line.split_off(i));
            lines.push(std::mem::replace(&mut line, rest));
            used = line.chars().map(|c| advance(c) * size).sum();
        }
        line.push(c);
        used += next;
    }
    lines.push(line);
    lines
}

#[cfg(test)]
mod tests;
