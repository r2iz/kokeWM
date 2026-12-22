// SPDX-License-Identifier: GPL-3.0-or-later
//! An agent's pointer: a notched arrowhead with no tail, so that its form alone tells it
//! from the user's, the agent's number as the panel says it, and then the agent's name.

#[cfg(test)]
mod tests;

use koke_geom::OutputFrame;

use super::paint::{Paint, accent, opaque};
use super::template::{CursorInk, PANEL};
use super::typography::{Fit, Phrase, SetLine, TextLine, TextSet};
use super::{Area, Location};
use crate::app::agent::AgentName;
use crate::elements::effect::SdfShape;
use crate::elements::scanout::{ScanoutItem, ScanoutShapeElement};

#[derive(Debug, Clone)]
pub(super) struct Painted {
    /// The arrowhead and the number, in shapes alone.
    pub(super) pointer: ScanoutShapeElement,
    /// Behind it.
    pub(super) name: Option<ScanoutShapeElement>,
}

/// What `name` is asked for in, to be drawn on `frame`.
pub(super) fn name_text(frame: OutputFrame, name: &AgentName) -> TextSet {
    let look = &PANEL.cursor.name;
    TextSet {
        scale: frame.scale(),
        lines: vec![TextLine {
            phrase: Phrase::outside(name.as_str()),
            role: look.font,
            room: look.most,
            fit: Fit::Ellipsis,
        }],
    }
}

/// The pointer of agent `peer`, called `name`, with its hotspot at `at` and a ring of opacity
/// `ring`; `None` on an output that does not contain it. Near the right and bottom edges it
/// turns inward around the hotspot; where a name has no room on either side it is left out.
pub(super) fn paint(
    frame: OutputFrame,
    at: Location,
    peer: u64,
    desktop: bool,
    ring: u8,
    name: Option<&SetLine>,
) -> Option<Painted> {
    let (shapes, name) = items(frame, at, peer, desktop, ring, name)?;
    Some(Painted {
        pointer: ScanoutShapeElement::group(shapes)?,
        name: name
            .and_then(ScanoutShapeElement::mixed)
            .map(ScanoutShapeElement::dispensable),
    })
}

/// The pointer's shapes and what is behind them, each back to front.
fn items(
    frame: OutputFrame,
    at: Location,
    peer: u64,
    desktop: bool,
    ring: u8,
    name: Option<&SetLine>,
) -> Option<(Vec<SdfShape>, Option<Vec<ScanoutItem>>)> {
    let output = frame.logical_rect().to_f64();
    if !output.contains_point(at) {
        return None;
    }
    let cursor = &PANEL.cursor;
    let accent = accent(desktop);
    let color = |ink| match ink {
        CursorInk::Fixed(rgb) => opaque(rgb),
        CursorInk::Accent => accent,
    };
    let mut paint = Paint::new(frame);
    if ring > 0 {
        let opacity = f32::from(ring) / f32::from(u8::MAX);
        for band in cursor.ring.bands {
            let area = Area::from_edges(
                at.x() - band.radius,
                at.y() - band.radius,
                at.x() + band.radius,
                at.y() + band.radius,
            );
            let color = color(band.ink) * opacity;
            paint.border(area.ok()?, band.radius, band.width, color)?;
        }
    }

    let badge = &cursor.badge;
    let label = peer.to_string();
    let text = Paint::dots_size(&label, badge.dot);
    let size = [0, 1].map(|i| text[i] + 2. * badge.padding[i]);
    let before = [at.x() - output.left(), at.y() - output.top()];
    let after = [output.right() - at.x(), output.bottom() - at.y()];
    let look = &cursor.name;
    // With how much longer it makes the number's box, without the margin around both.
    let name = name
        .map(|line| (line, look.gap + line.width + look.end))
        .filter(|&(_, longer)| {
            before[0].max(after[0]) >= badge.at[0] + size[0] + longer + look.margin
        });
    let whole = [size[0] + name.map_or(0., |(_, longer)| longer), size[1]];
    let margin = name.map_or(0., |_| look.margin);
    // How far it goes from the hotspot on each axis.
    let reach = [0, 1].map(|i| {
        (cursor.strokes.iter())
            .map(|s| s.from[i].max(s.to[i]) + s.width / 2.)
            .fold(badge.at[i] + whole[i] + margin, f64::max)
    });
    let [sx, sy] = [0, 1].map(|i| {
        if after[i] < reach[i] && before[i] > after[i] {
            -1.
        } else {
            1.
        }
    });
    let place = |[x, y]: [f64; 2]| Location::new(at.x() + sx * x, at.y() + sy * y);

    for stroke in cursor.strokes {
        let (from, to) = (place(stroke.from), place(stroke.to));
        paint.line(from, to, stroke.width, color(stroke.ink));
    }

    let near = place(badge.at);
    let far = place([0, 1].map(|i| badge.at[i] + whole[i]));
    // The number comes first on either side of the hotspot.
    let (left, top) = (near.x().min(far.x()), near.y().min(far.y()));
    let rect = Area::from_edges(left, top, left + size[0], top + size[1]).ok()?;
    paint.fill(rect, badge.radius, color(badge.fill))?;
    paint.border(rect, badge.radius, badge.border, color(badge.edge))?;
    let text_at = Location::new(left + badge.padding[0], top + badge.padding[1]);
    paint.dots(text_at, badge.dot, &label, color(badge.ink))?;

    let behind = name.and_then(|(line, longer)| {
        let m = look.margin;
        let around = Area::from_edges(
            left - m,
            top - m,
            rect.right() + longer + m,
            rect.bottom() + m,
        )
        .ok()?;
        let mut paint = Paint::new(frame);
        paint.fill(around, look.radius, color(look.fill))?;
        let mut items: Vec<_> = paint.shapes.into_iter().map(ScanoutItem::Shape).collect();
        let text_at = Location::new(rect.right() + look.gap, top + (size[1] - line.height) / 2.);
        let corner = frame.snap(text_at).ok()?;
        items.push(ScanoutItem::Texture {
            texture: line.texture.clone(),
            at: (corner.x(), corner.y()).into(),
            tint: color(look.ink),
        });
        Some(items)
    });
    Some((paint.shapes, behind))
}
