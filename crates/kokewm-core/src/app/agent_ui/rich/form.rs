// SPDX-License-Identifier: GPL-3.0-or-later
//! Builds a surface's tree: which node says which text, answers which decision and is
//! repainted with which others. Every text has a slot of a fixed size, so that where the
//! controls are does not depend on the fonts, the time left or the pointer.

use std::collections::BTreeMap;

use koke_ui::{
    Align, Color, Content, Direction, Fill, Justify, Length, Node, NodeId, Role as Act, Shadow,
    Sides, Style, Text, TextAlign,
};

use super::glyph::Glyph;
use super::theme;
use crate::app::agent::{Cue, Decision, Remaining};
use crate::app::agent_ui::typography::{Fit, Phrase, Role, TextLine};

/// The texts of one output, each once.
#[derive(Debug, Default)]
pub(super) struct Lines(pub(super) Vec<TextLine>);

impl Lines {
    pub(super) fn add(&mut self, line: TextLine) -> usize {
        self.0.iter().position(|l| *l == line).unwrap_or_else(|| {
            self.0.push(line);
            self.0.len() - 1
        })
    }

    fn figure(&mut self, c: char) -> usize {
        self.add(TextLine {
            phrase: Phrase::fixed(c, c),
            role: Role::Caption,
            room: 24.,
            fit: Fit::Whole,
        })
    }

    /// A clock's figures are always there, so that a second later nothing is asked for.
    pub(super) fn with_figures() -> Self {
        let mut lines = Self::default();
        for c in "0123456789:".chars() {
            lines.figure(c);
        }
        lines
    }
}

/// How a control looks now.
#[derive(Debug, Clone, Copy)]
pub(super) struct Looks {
    pub(super) cue: Option<Cue>,
    pub(super) armed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rank {
    /// Filled with the accent.
    Main(Color),
    Plain,
}

pub(super) struct Slot {
    pub(super) role: Role,
    pub(super) fit: Fit,
    pub(super) width: f64,
    pub(super) align: TextAlign,
    pub(super) color: Color,
}

impl Slot {
    pub(super) fn new(role: Role, width: f64, color: Color) -> Self {
        Self {
            role,
            fit: Fit::Whole,
            width,
            align: TextAlign::Start,
            color,
        }
    }

    pub(super) fn ellipsis(self) -> Self {
        Self {
            fit: Fit::Ellipsis,
            ..self
        }
    }

    pub(super) fn aligned(self, align: TextAlign) -> Self {
        Self { align, ..self }
    }
}

pub(super) struct Form<'a> {
    pub(super) lines: &'a mut Lines,
    looks: Looks,
    next: u32,
    layer: usize,
    last_layer: usize,
    pub(super) texts: BTreeMap<NodeId, usize>,
    pub(super) decisions: BTreeMap<NodeId, Decision>,
    pub(super) layers: BTreeMap<NodeId, usize>,
    pub(super) cards: Vec<NodeId>,
}

pub(super) fn px(v: f64) -> Option<Length> {
    Some(Length::Px(v as f32))
}

impl<'a> Form<'a> {
    pub(super) fn new(lines: &'a mut Lines, looks: Looks) -> Self {
        Self {
            lines,
            looks,
            next: 0,
            layer: 0,
            last_layer: 0,
            texts: BTreeMap::new(),
            decisions: BTreeMap::new(),
            layers: BTreeMap::new(),
            cards: Vec::new(),
        }
    }

    fn node(&mut self, content: Content, style: Style, children: Vec<Node>) -> Node {
        self.next += 1;
        self.layers.insert(NodeId(self.next), self.layer);
        // Nothing gives way: what has no room shows as too tall, and is not shown.
        let style = Style {
            shrink: Some(0.),
            ..style
        };
        Node {
            children,
            ..Node::new(self.next, content).with_style(style)
        }
    }

    /// What `make` makes is repainted apart from the rest.
    fn apart(&mut self, make: impl FnOnce(&mut Self) -> Node) -> Node {
        let outer = self.layer;
        self.last_layer += 1;
        self.layer = self.last_layer;
        let node = make(self);
        self.layer = outer;
        node
    }

    pub(super) fn column(&mut self, gap: f64, children: Vec<Node>) -> Node {
        self.styled(Direction::Column, gap, Style::default(), children)
    }

    pub(super) fn row(&mut self, gap: f64, children: Vec<Node>) -> Node {
        let style = Style {
            align_items: Some(Align::Center),
            ..Style::default()
        };
        self.styled(Direction::Row, gap, style, children)
    }

    /// Its first children at one end, its last at the other.
    pub(super) fn spread(&mut self, children: Vec<Node>) -> Node {
        let style = Style {
            align_items: Some(Align::Center),
            justify_content: Some(Justify::SpaceBetween),
            ..Style::default()
        };
        self.styled(Direction::Row, 0., style, children)
    }

    pub(super) fn styled(
        &mut self,
        direction: Direction,
        gap: f64,
        style: Style,
        children: Vec<Node>,
    ) -> Node {
        let style = Style {
            direction: Some(direction),
            gap: Some(gap as f32),
            ..style
        };
        self.node(Content::Box, style, children)
    }

    /// An opaque card, which takes the pointer from what is under it.
    pub(super) fn card(
        &mut self,
        width: f64,
        height: Option<f64>,
        padding: Sides,
        radius: f32,
        edge: Color,
        content: Node,
    ) -> Node {
        let shadow = |color, radius, offset_y| Shadow {
            color,
            radius,
            offset_x: 0.,
            offset_y,
            spread: 0.,
            blend: None,
        };
        let style = Style {
            justify_content: Some(Justify::Center),
            width: px(width),
            height: height.and_then(px),
            padding: Some(padding),
            corner_radius: Some(radius),
            fill: Some(Fill::Solid(theme::SURFACE)),
            border_width: Some(1.),
            border_color: Some(edge),
            shadows: Some(vec![
                shadow(Color(0x0000_0066), 44., 16.),
                shadow(Color(0x0000_004D), 9., 2.),
            ]),
            ..Style::default()
        };
        let node = self.styled(Direction::Column, 0., style, vec![content]);
        self.cards.push(node.id);
        node
    }

    /// A box in the card, tinted.
    pub(super) fn inset(
        &mut self,
        fill: Color,
        edge: Color,
        padding: Sides,
        content: Node,
    ) -> Node {
        let style = Style {
            padding: Some(padding),
            corner_radius: Some(14.),
            fill: Some(Fill::Solid(fill)),
            border_width: Some(1.),
            border_color: Some(edge),
            ..Style::default()
        };
        self.styled(Direction::Column, 0., style, vec![content])
    }

    pub(super) fn text(&mut self, phrase: Phrase, slot: Slot) -> Node {
        if phrase.native.is_empty() {
            return self.space(slot.width, slot.role.line_height());
        }
        let native = phrase.native.clone();
        let line = self.lines.add(TextLine {
            phrase,
            role: slot.role,
            room: slot.width,
            fit: slot.fit,
        });
        self.line(native, line, slot)
    }

    fn line(&mut self, native: String, line: usize, slot: Slot) -> Node {
        let style = Style {
            width: px(slot.width),
            height: px(slot.role.line_height()),
            font_size: Some(slot.role.size() as f32),
            color: Some(slot.color),
            text_align: Some(slot.align),
            ..Style::default()
        };
        let node = self.node(Content::Text(Text::Literal(native)), style, Vec::new());
        self.texts.insert(node.id, line);
        node
    }

    pub(super) fn space(&mut self, width: f64, height: f64) -> Node {
        let style = Style {
            width: px(width),
            height: px(height),
            ..Style::default()
        };
        self.node(Content::Box, style, Vec::new())
    }

    fn figures(&mut self, figures: &str, color: Color) -> Vec<Node> {
        let cell = |c| if c == ':' { 4. } else { theme::FIGURE };
        figures
            .chars()
            .map(|c| {
                if c == ' ' {
                    return self.space(theme::FIGURE, Role::Caption.line_height());
                }
                let line = self.lines.figure(c);
                let slot = Slot::new(Role::Caption, cell(c), color).aligned(TextAlign::Center);
                self.line(c.to_string(), line, slot)
            })
            .collect()
    }

    /// The seconds left to decide, between two texts.
    pub(super) fn seconds(&mut self, (before, after): (Phrase, Phrase), left: Remaining) -> Node {
        self.apart(|f| {
            let slot = |width| Slot::new(Role::Caption, width, theme::TEXT);
            let mut cells = vec![f.text(before, slot(28.).aligned(TextAlign::End))];
            let figures = f.figures(&format!("{:>2}", left.secs.min(99)), theme::TEXT);
            cells.push(f.row(0., figures));
            // It ends where the bar does. A wider font reaches into the gap before it.
            let width = if after.native.is_ascii() { 26. } else { 12. };
            let native = after.native.clone();
            let line = f.lines.add(TextLine {
                phrase: after,
                role: Role::Caption,
                room: 48.,
                fit: Fit::Whole,
            });
            cells.push(f.line(native, line, slot(width).aligned(TextAlign::End)));
            f.row(3., cells)
        })
    }

    /// The minutes and seconds left of a grant.
    pub(super) fn clock(&mut self, left: Option<Remaining>) -> Node {
        self.apart(|f| {
            let figures = left.map_or_else(
                || "   ".to_owned(),
                |left| format!("{}:{:02}", (left.secs / 60).min(9), left.secs % 60),
            );
            let cells = f.figures(&figures, theme::QUIET);
            let style = Style {
                width: px(3. * theme::FIGURE + 4.),
                align_items: Some(Align::Center),
                ..Style::default()
            };
            f.styled(Direction::Row, 0., style, cells)
        })
    }

    pub(super) fn bar(&mut self, width: f64, fraction: f64, color: Color) -> Node {
        self.apart(|f| {
            let style = |width, fill| Style {
                width: px(width),
                height: px(4.),
                corner_radius: Some(2.),
                fill: Some(Fill::Solid(fill)),
                ..Style::default()
            };
            let filled = (width * fraction.clamp(0., 1.)).max(4.);
            let done = f.styled(Direction::Row, 0., style(filled, color), Vec::new());
            f.styled(Direction::Row, 0., style(width, theme::TRACK), vec![done])
        })
    }

    /// A glyph on a tile of its color.
    pub(super) fn tile(&mut self, glyph: Glyph, side: f64, color: Color) -> Node {
        let picture = self.node(
            Content::Image(glyph.key(color)),
            Style {
                width: px((side * 0.58).round()),
                height: px((side * 0.58).round()),
                ..Style::default()
            },
            Vec::new(),
        );
        let style = Style {
            width: px(side),
            height: px(side),
            align_items: Some(Align::Center),
            justify_content: Some(Justify::Center),
            corner_radius: Some((side * 0.28) as f32),
            fill: Some(Fill::Solid(theme::mix(theme::SURFACE, color, 0.17))),
            ..Style::default()
        };
        self.styled(Direction::Row, 0., style, vec![picture])
    }

    pub(super) fn dot(&mut self, color: Color) -> Node {
        let style = Style {
            width: px(8.),
            height: px(8.),
            corner_radius: Some(4.),
            fill: Some(Fill::Solid(color)),
            ..Style::default()
        };
        self.styled(Direction::Row, 0., style, Vec::new())
    }

    pub(super) fn button(
        &mut self,
        phrase: Phrase,
        decision: Decision,
        rank: Rank,
        (width, height): (f64, f64),
    ) -> Node {
        let cue = self.looks.cue.filter(|c| c.decision == decision);
        let asleep = decision == Decision::Allow && !self.looks.armed;
        let (rest, ink) = match rank {
            Rank::Main(accent) => (accent, theme::INK),
            Rank::Plain => (theme::RAISED, theme::TEXT),
        };
        let (fill, ink) = match cue {
            _ if asleep => (theme::mix(theme::SURFACE, rest, 0.3), theme::QUIET),
            Some(cue) if cue.pressed => (theme::mix(rest, Color(0x0000_00FF), 0.22), ink),
            Some(_) => (theme::mix(rest, Color::WHITE, 0.16), ink),
            None => (rest, ink),
        };
        self.apart(|f| {
            let slot = Slot::new(Role::Button, width - 12., ink).aligned(TextAlign::Center);
            let label = f.text(phrase, slot);
            let style = Style {
                width: px(width),
                height: px(height),
                align_items: Some(Align::Center),
                justify_content: Some(Justify::Center),
                corner_radius: Some(if height > 36. { 12. } else { 9. }),
                fill: Some(Fill::Solid(fill)),
                border_width: Some(1.),
                border_color: Some(theme::mix(fill, Color::WHITE, 0.12)),
                ..Style::default()
            };
            let node = f
                .styled(Direction::Row, 0., style, vec![label])
                .with_role(Act::Custom);
            f.decisions.insert(node.id, decision);
            node
        })
    }
}
