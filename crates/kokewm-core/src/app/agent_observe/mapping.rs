// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a pixel of an observation's image lies on what was observed. Pure.
//!
//! `logical = (pixel - origin_px) * 120 / scale_120`, in the coordinates agent input takes:
//! from the window geometry's corner, or on the desktop.

use koke_geom::{GlobalLogical, Point, Rect, Scale120};
use smithay::utils::{Physical, Rectangle};

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ImageMapping {
    pub(crate) scale: Scale120,
    /// Where the logical origin lies in the image; outside it for a desktop whose origin no
    /// output shows.
    pub(crate) origin_px: (f64, f64),
    pub(crate) logical_size: (f64, f64),
    pub(crate) image_size: (u32, u32),
}

impl ImageMapping {
    /// The image of a window's uncut raw layer, which covers `rect` of the surface tree's
    /// physical space, where the window's geometry (of `logical_size`) is at `geometry`.
    pub(super) fn of_window(
        rect: Rectangle<i32, Physical>,
        geometry: Rectangle<i32, Physical>,
        logical_size: (f64, f64),
        scale: Scale120,
    ) -> Self {
        let from = |corner: i32, edge: i32| f64::from(corner) - f64::from(edge);
        Self {
            scale,
            origin_px: (
                from(geometry.loc.x, rect.loc.x),
                from(geometry.loc.y, rect.loc.y),
            ),
            logical_size,
            image_size: (rect.size.w.max(0) as u32, rect.size.h.max(0) as u32),
        }
    }

    /// The picture of `area` of the desktop, of `image_size` pixels.
    pub(super) fn of_desktop(
        area: Rect<i32, GlobalLogical>,
        image_size: (u32, u32),
        scale: Scale120,
    ) -> Self {
        // Not `-left * scale`: that is -0 for a desktop at the origin.
        let origin = |edge: i32| 0.0 - f64::from(edge) * scale.as_f64();
        Self {
            scale,
            origin_px: (origin(area.left()), origin(area.top())),
            logical_size: (f64::from(area.width()), f64::from(area.height())),
            image_size,
        }
    }

    /// The logical point under the image's `(x, y)`; none outside the image.
    pub(super) fn logical(&self, (x, y): (f64, f64)) -> Option<Point<f64, GlobalLogical>> {
        let (width, height) = self.image_size;
        let within = |v: f64, extent: u32| (0.0..f64::from(extent)).contains(&v);
        if !within(x, width) || !within(y, height) {
            return None;
        }
        let logical =
            |v: f64, origin: f64| (v - origin) * 120.0 / f64::from(self.scale.wire().get());
        Some(Point::new(
            logical(x, self.origin_px.0),
            logical(y, self.origin_px.1),
        ))
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::Size;

    use super::*;

    fn scale(wire: u32) -> Scale120 {
        Scale120::from_wire(wire).unwrap()
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn area(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
    }

    #[test]
    fn a_windows_pixels_map_from_its_geometrys_corner_at_each_scale() {
        for (wire, px) in [(120, 100), (150, 125), (180, 150), (240, 200)] {
            let mapping = ImageMapping::of_window(
                rect(0, 0, 4 * px, 2 * px),
                rect(0, 0, 4 * px, 2 * px),
                (400.0, 200.0),
                scale(wire),
            );
            let at = f64::from(px);
            assert_eq!(mapping.logical((at, at)), Some(Point::new(100.0, 100.0)));
            assert_eq!(mapping.logical((0.0, 0.0)), Some(Point::new(0.0, 0.0)));
        }
    }

    /// A client's shadow or a popup reaching past the top-left moves the geometry into the
    /// image; the pixels before it are at negative logical coordinates.
    #[test]
    fn a_popup_past_the_corner_moves_the_origin_into_the_image() {
        let mapping = ImageMapping::of_window(
            rect(-30, -15, 300, 200),
            rect(6, 3, 240, 160),
            (160.0, 106.0),
            scale(180),
        );
        assert_eq!(mapping.origin_px, (36.0, 18.0));
        assert_eq!(mapping.logical((36.0, 18.0)), Some(Point::new(0.0, 0.0)));
        assert_eq!(mapping.logical((0.0, 0.0)), Some(Point::new(-24.0, -12.0)));
    }

    #[test]
    fn a_desktop_with_a_negative_origin_maps_onto_its_own_coordinates() {
        let mapping =
            ImageMapping::of_desktop(area(-1280, -101, 2560, 901), (3200, 1126), scale(150));
        assert_eq!(mapping.origin_px, (1600.0, 126.25));
        assert_eq!(
            mapping.logical((0.0, 0.0)),
            Some(Point::new(-1280.0, -101.0))
        );
        assert_eq!(
            mapping.logical((1600.0, 126.25)),
            Some(Point::new(0.0, 0.0))
        );
        let at_origin = ImageMapping::of_desktop(area(0, 0, 10, 10), (10, 10), scale(120));
        assert!(at_origin.origin_px.0.is_sign_positive());
    }

    #[test]
    fn only_the_images_own_pixels_map() {
        let mapping = ImageMapping::of_desktop(area(0, 0, 10, 5), (10, 5), scale(120));
        assert!(mapping.logical((9.99, 4.99)).is_some());
        for at in [
            (10.0, 0.0),
            (0.0, 5.0),
            (-0.01, 0.0),
            (f64::NAN, 0.0),
            (0.0, f64::INFINITY),
        ] {
            assert_eq!(mapping.logical(at), None, "{at:?}");
        }
    }
}
