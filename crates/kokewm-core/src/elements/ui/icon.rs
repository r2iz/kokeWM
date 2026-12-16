// SPDX-License-Identifier: GPL-3.0-or-later
//! The built-in icons' strokes (m6-plan 4.3: `UiIcon { close, maximize, restore, minimize }`;
//! U6: Wayfire's look, as the theme drew its buttons' glyphs until U6): on the middle half of
//! their box, 1.5 logical px wide (at least a physical px): close a cross, maximize a
//! square's outline, restore two squares (the back one up and right), minimize a bar
//! through the middle.

use koke_geom::{OutputPhysical, Point, Rect, Size};
use koke_ui::Icon;
use smithay::backend::renderer::Color32F;

use crate::elements::effect::{Radii, RoundedArea, SdfShape};

/// A glyph's strokes' width, logical px (m4-plan E7's theme).
const WIDTH: f64 = 1.5;

/// The strokes of `icon` in `rect` (physical px) on an output of `scale`, in `color`.
pub(crate) fn strokes(
    icon: Icon,
    rect: Rect<f64, OutputPhysical>,
    scale: f64,
    color: Color32F,
) -> Vec<SdfShape> {
    let width = (WIDTH * scale).max(1.0);
    let segment = |from: Point<f64, OutputPhysical>, to| SdfShape::Segment {
        from,
        to,
        width,
        color,
    };
    let square = |rect| SdfShape::Border {
        area: RoundedArea {
            rect,
            radii: Radii::SQUARE,
        },
        width,
        color,
    };
    let (w, h) = (rect.width(), rect.height());
    let (left, top) = (rect.left() + w / 4.0, rect.top() + h / 4.0);
    let (right, bottom) = (rect.left() + 3.0 * w / 4.0, rect.top() + 3.0 * h / 4.0);
    let p = |x, y| Point::new(x, y);
    match icon {
        Icon::Close => vec![
            segment(p(left, top), p(right, bottom)),
            segment(p(right, top), p(left, bottom)),
        ],
        Icon::Maximize => vec![square(
            Rect::from_edges(left, top, right, bottom).unwrap_or(rect),
        )],
        Icon::Minimize => {
            let middle = rect.top() + h / 2.0;
            vec![segment(p(left, middle), p(right, middle))]
        }
        Icon::Restore => {
            let side = w.min(h) * 0.4;
            let shift = w.min(h) * 0.1;
            let at = |x, y| Rect::new(Point::new(x, y), Size::new(side, side).ok()?).ok();
            [at(left + shift, top), at(left, top + shift)]
                .into_iter()
                .flatten()
                .map(square)
                .collect()
        }
    }
}
