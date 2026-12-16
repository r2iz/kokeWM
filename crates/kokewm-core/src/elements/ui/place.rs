// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a decoration lies on an output: its logical px (`koke_ui::UiSpace`, the decorated
//! box's top-left at 0) in the output's physical px, and where a text's raster goes.
//!
//! A text's box is placed by its alignment (the run's measured width, at most the box's)
//! and centred down the box (the run's line height); its raster's left edge is the box's
//! left edge on the physical grid's floor, the rest in quarters of a px (the raster's
//! subpixel offset, rounded to the nearest; a whole px up when it rounds to 4), its top
//! rounded to a whole physical px. A raster thus draws one texel a pixel where its item is
//! still.

use koke_geom::{Affine2, OutputPhysical, Point, Rect, Scale120, Size};
use koke_ui::{TextAlign, TextPaint, UiRect, UiSpace};

use crate::wm::WindowId;

/// A window's decoration on one output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UiPlace {
    /// The window.
    pub(crate) window: WindowId,
    /// Where the decorated box's top-left lies, physical px.
    pub(crate) origin: Point<f64, OutputPhysical>,
    /// The output's scale.
    pub(crate) scale: Scale120,
}

/// Where a text's raster goes: its top-left in whole physical px, and its subpixel offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TextAt {
    /// Left, physical px.
    pub(crate) x: i32,
    /// Top, physical px.
    pub(crate) y: i32,
    /// Quarters of a px right of `x` (0..=3).
    pub(crate) subpixel_x: u8,
}

impl UiPlace {
    /// `r` in the output's physical px.
    pub(crate) fn rect(&self, r: UiRect) -> Rect<f64, OutputPhysical> {
        let s = self.scale.as_f64();
        let at = Point::new(
            self.origin.x() + r.left() * s,
            self.origin.y() + r.top() * s,
        );
        let size = Size::new(r.width() * s, r.height() * s)
            .unwrap_or_else(|_| Size::new(0.0, 0.0).expect("zero is a size"));
        Rect::new(at, size).unwrap_or_else(|_| Rect::from_size(size))
    }

    /// `t` (of the decoration's logical px) as a map of the output's physical px.
    pub(crate) fn map(&self, t: &Affine2<UiSpace>) -> Affine2<OutputPhysical> {
        if t.is_identity() {
            return Affine2::identity();
        }
        let [[a, b, tx], [c, d, ty]] = t.rows();
        let s = self.scale.as_f64();
        let (ox, oy) = (self.origin.x(), self.origin.y());
        Affine2::from_rows([
            [a, b, ox + s * tx - a * ox - b * oy],
            [c, d, oy + s * ty - c * ox - d * oy],
        ])
    }

    /// Where the raster of `paint`, a text in `frame`, goes.
    pub(crate) fn text_origin(&self, frame: UiRect, paint: &TextPaint) -> TextAt {
        let s = self.scale.as_f64();
        let width = f64::from(paint.measured.width).min(frame.width()).max(0.0);
        let left = match paint.align {
            TextAlign::Start => frame.left(),
            TextAlign::Center => frame.left() + (frame.width() - width) / 2.0,
            TextAlign::End => frame.right() - width,
        };
        let top = frame.top() + (frame.height() - f64::from(paint.measured.height)) / 2.0;
        let x = self.origin.x() + left * s;
        let mut whole = x.floor();
        let mut quarters = ((x - whole) * 4.0).round() as u8;
        if quarters == 4 {
            whole += 1.0;
            quarters = 0;
        }
        TextAt {
            x: whole as i32,
            y: (self.origin.y() + top * s).round() as i32,
            subpixel_x: quarters,
        }
    }
}
