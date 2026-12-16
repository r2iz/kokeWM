// SPDX-License-Identifier: GPL-3.0-or-later
//! What a toplevel capture of a window shows (ADR-010 decision 5 and its C3 addendum 6;
//! judgment-log 144): the window's geometry and the band of its frame the capture takes around
//! it (none under `[capture] window_decoration = "none"`, or for a window kokeWM does not
//! decorate now), at the capture's scale, from the geometry's corner as the capture snaps it.
//! The buffers' size, where a cursor session or a cast's cursor is told the pointer is, and the
//! size `RecordWindow`'s parameters announce all come from here.

use koke_geom::{Framebuffer, Rect, Scale120};
use smithay::utils::{Logical, Size as SmithaySize};

use crate::decor::Insets;

/// What a capture of a window shows: its geometry, and the band it takes around it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct CaptureArea {
    geometry: SmithaySize<i32, Logical>,
    around: Insets,
}

impl CaptureArea {
    /// A capture of a window whose geometry's size is `geometry` (logical pixels), with
    /// `around` (logical pixels) of its frame around it.
    pub(crate) fn new(geometry: SmithaySize<i32, Logical>, around: Insets) -> Self {
        Self { geometry, around }
    }

    /// Whether it takes a band around the geometry (a share of the window's frame).
    pub(crate) fn has_band(&self) -> bool {
        self.around != Insets::NONE
    }

    /// Its size in the desktop's logical pixels, rounded (what `RecordWindow`'s parameters
    /// tell).
    pub(crate) fn logical_size(&self) -> (u32, u32) {
        let (across, down) = self.around.extent();
        let side = |v: i32, band: f64| {
            let v = (f64::from(v) + band).round();
            if v.is_finite() && v > 0.0 && v < f64::from(u32::MAX) {
                v as u32
            } else {
                0
            }
        };
        (side(self.geometry.w, across), side(self.geometry.h, down))
    }

    /// Its pixels at `scale`: the buffer's rectangle in physical pixels from the geometry's
    /// corner as the capture snaps it. The geometry's edges are
    /// `Scale120::logical_edge_to_physical`'s; a band's edges are the decoration's own (its box
    /// laid out from the geometry's corner less the left and top insets, `l × s` left of it, to
    /// `(w + r) × s` right of it), rounded out: a pixel the decoration partly covers is in, and
    /// the origin lies left of and above the corner. `None` when it is empty or past the
    /// coordinates.
    pub(crate) fn pixels(&self, scale: Scale120) -> Option<Rect<i32, Framebuffer>> {
        let out = |v: f64| {
            let px = scale.logical_to_physical_f64(v).ceil();
            (px.is_finite() && px >= 0.0 && px <= f64::from(i32::MAX)).then_some(px as i32)
        };
        let before = |band: f64| {
            if band > 0.0 {
                out(band)?.checked_neg()
            } else {
                Some(0)
            }
        };
        let after = |extent: i32, band: f64| {
            let edge = scale.logical_edge_to_physical(extent).ok()?;
            if band > 0.0 {
                Some(edge.max(out(f64::from(extent) + band)?))
            } else {
                Some(edge)
            }
        };
        let right = after(self.geometry.w, self.around.right)?;
        let bottom = after(self.geometry.h, self.around.bottom)?;
        let rect = Rect::from_edges(
            before(self.around.left)?,
            before(self.around.top)?,
            right,
            bottom,
        )
        .ok()?;
        let shown = scale.logical_edge_to_physical(self.geometry.w).ok()? > 0
            && scale.logical_edge_to_physical(self.geometry.h).ok()? > 0;
        (shown && !rect.is_empty()).then_some(rect)
    }

    /// The buffer pixel that shows the point `(dx, dy)` logical pixels from the geometry's
    /// corner at `scale`, if the capture shows that point. Whether it does is asked of the
    /// point's logical place (half-open, as the geometry's own rectangle, grown by the band),
    /// before it is rounded to the pixel grid (the exact product, half away from zero, as
    /// `OutputFrame::snap`); the pixel is then counted from the buffer's corner and kept inside
    /// the buffer (a point near the far edge can round onto the edge).
    pub(crate) fn pixel_of(&self, dx: f64, dy: f64, scale: Scale120) -> Option<(i32, i32)> {
        let shown = |v: f64, before: f64, extent: i32, after: f64| {
            (-before..f64::from(extent) + after).contains(&v)
        };
        let a = &self.around;
        if !shown(dx, a.left, self.geometry.w, a.right)
            || !shown(dy, a.top, self.geometry.h, a.bottom)
        {
            return None;
        }
        let pixels = self.pixels(scale)?;
        let px = |v: f64, from: i32, to: i32| {
            (scale.logical_to_physical_f64(v).round() as i32).clamp(from, to - 1) - from
        };
        Some((
            px(dx, pixels.left(), pixels.right()),
            px(dy, pixels.top(), pixels.bottom()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Point, Rect, Scale120, Size};

    use super::CaptureArea;
    use crate::decor::Insets;

    /// The emergency frame's insets (28 above, 3 on the other sides; `bent::testing::INSETS`).
    const FRAME: Insets = Insets {
        left: 3.0,
        top: 28.0,
        right: 3.0,
        bottom: 3.0,
    };

    fn geometry(w: i32, h: i32) -> CaptureArea {
        CaptureArea::new((w, h).into(), Insets::NONE)
    }

    fn scale(wire: u32) -> Scale120 {
        Scale120::from_wire(wire).expect("a scale")
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, Framebuffer> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
    }

    /// A capture of a window's geometry is the geometry at the capture's scale, its pixel
    /// (0, 0) at the geometry's corner, the point's pixel rounded as before (ADR-010 decision 5).
    #[test]
    fn a_capture_of_the_geometry_alone_is_the_geometry_at_its_scale() {
        let area = geometry(64, 48);
        assert_eq!(area.pixels(scale(180)), Some(rect(0, 0, 96, 72)));
        assert_eq!(area.pixels(Scale120::ONE), Some(rect(0, 0, 64, 48)));
        assert_eq!(area.logical_size(), (64, 48));
        assert_eq!(area.pixel_of(10.0, 20.0, scale(180)), Some((15, 30)));
        assert_eq!(area.pixel_of(10.3, 20.4, scale(180)), Some((15, 31)));
        assert_eq!(geometry(0, 48).pixels(scale(180)), None);
        assert_eq!(geometry(0, 48).pixel_of(0.0, 0.0, scale(180)), None);
    }

    /// Codex's F1 of the plan: whether the capture shows the point is asked of its logical
    /// place, half-open, before it is rounded: rounding first would let -0.1 in and 63.9 out;
    /// a point shown at the far edge is kept inside the buffer.
    #[test]
    fn a_point_is_on_the_capture_by_its_logical_place_not_its_rounded_pixel() {
        let area = geometry(64, 48);
        let s = scale(180);
        assert_eq!(area.pixel_of(-0.1, 10.0, s), None, "left of the geometry");
        assert_eq!(area.pixel_of(10.0, -0.1, s), None, "above the geometry");
        assert_eq!(
            area.pixel_of(63.9, 10.0, s),
            Some((95, 15)),
            "the last column"
        );
        assert_eq!(area.pixel_of(10.0, 47.9, s), Some((15, 71)), "the last row");
        assert_eq!(area.pixel_of(64.0, 10.0, s), None, "the right edge is out");
        assert_eq!(area.pixel_of(10.0, 48.0, s), None, "the bottom edge is out");
        assert_eq!(area.pixel_of(0.0, 0.0, s), Some((0, 0)));
        assert_eq!(area.pixel_of(f64::NAN, 0.0, s), None);
    }

    /// Codex's review of S1: a point's pixel is the exact product rounded half away from zero
    /// (as `OutputFrame::snap` rounds it), not one through the scale's float: at 1.15, 50 is
    /// 57.5 pixels (through 1.15 as a float, 57.49999999999999, rounded to 57).
    #[test]
    fn a_point_half_a_pixel_on_rounds_away_from_zero_at_a_scale_with_no_exact_float() {
        let area = geometry(64, 48);
        assert_eq!(area.pixel_of(50.0, 10.0, scale(138)), Some((58, 12)));
    }

    /// Judgment-log 144.3: a capture of a window's frame takes the band of its insets around
    /// the geometry, each edge rounded out to whole pixels (a half-covered pixel of the
    /// decoration is in), the buffer's pixel (0, 0) at the band's corner.
    #[test]
    fn a_capture_of_the_frame_takes_the_band_rounded_out() {
        let area = CaptureArea::new((64, 48).into(), FRAME);
        assert!(area.has_band());
        assert!(!geometry(64, 48).has_band());
        // 3 × 1.5 = 4.5 → 5; 28 × 1.5 = 42.
        assert_eq!(area.pixels(scale(180)), Some(rect(-5, -42, 106, 119)));
        assert_eq!(area.pixels(Scale120::ONE), Some(rect(-3, -28, 70, 79)));
        // 3 × 1.25 = 3.75 → 4; 28 × 1.25 = 35; 64 × 1.25 = 80, 48 × 1.25 = 60.
        assert_eq!(area.pixels(scale(150)), Some(rect(-4, -35, 88, 99)));
        assert_eq!(area.logical_size(), (70, 79));
    }

    /// Judgment-log 144.3: a pointer over the frame's band (the title bar, the border) is on a
    /// capture of the frame, its pixel from the band's corner; the band's outer edges are
    /// half-open as the geometry's are.
    #[test]
    fn a_pointer_over_the_title_bar_is_on_a_frame_capture() {
        let area = CaptureArea::new((64, 48).into(), FRAME);
        let s = scale(180);
        assert_eq!(area.pixel_of(10.0, -10.0, s), Some((15 + 5, -15 + 42)));
        assert_eq!(area.pixel_of(10.0, 20.0, s), Some((20, 72)));
        assert_eq!(
            area.pixel_of(-3.0, 0.0, s),
            Some((0, 42)),
            "the left edge is in"
        );
        assert_eq!(area.pixel_of(-3.1, 0.0, s), None);
        assert_eq!(
            area.pixel_of(0.0, -28.0, s),
            Some((5, 0)),
            "the top edge is in"
        );
        assert_eq!(area.pixel_of(0.0, -28.1, s), None);
        assert_eq!(
            area.pixel_of(66.9, 0.0, s),
            Some((105, 42)),
            "the last column"
        );
        assert_eq!(area.pixel_of(67.0, 0.0, s), None, "the right edge is out");
        assert_eq!(area.pixel_of(0.0, 50.9, s), Some((5, 118)), "the last row");
        assert_eq!(area.pixel_of(0.0, 51.0, s), None, "the bottom edge is out");
    }

    /// Codex's review of S4 (4): a band's far edge is the decoration's own, rounded out: the
    /// frame spans `(w + r) × s` from the geometry's corner, whatever the geometry's rounded
    /// edge (at 4/3, 64 + 3 is 89⅓ px: 90, where round(85⅓) + ceil(4) would cut the column
    /// the decoration covers a third of); a side without a band keeps the geometry's edge.
    #[test]
    fn a_frame_captures_far_edges_are_the_decorations_own_rounded_out() {
        let area = CaptureArea::new((64, 48).into(), FRAME);
        // Left 3 × 4/3 = 4; top 28 × 4/3 = 37⅓ → 38; right 67 × 4/3 = 89⅓ → 90; bottom 68.
        assert_eq!(area.pixels(scale(160)), Some(rect(-4, -38, 94, 106)));
        let top_only = CaptureArea::new(
            (64, 48).into(),
            Insets {
                top: 28.0,
                ..Insets::NONE
            },
        );
        // round(64 × 4/3) = 85 and 64 × 4/3 = 64: the geometry's edges where no band lies.
        assert_eq!(top_only.pixels(scale(160)), Some(rect(0, -38, 85, 102)));
        assert_eq!(
            geometry(64, 48).pixels(scale(160)),
            Some(rect(0, 0, 85, 64))
        );
    }
}
