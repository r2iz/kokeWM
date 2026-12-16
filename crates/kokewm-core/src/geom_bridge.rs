// SPDX-License-Identifier: GPL-3.0-or-later
//! Conversions between koke-geom and Smithay geometry (ADR-012 decision 7). The only place
//! that converts; format conversions live in `vk_smithay::formats`.
//!
//! Smithay's `Physical` is koke-geom's `OutputPhysical` (and, for a mode's size,
//! `Framebuffer`), Smithay's `Logical` positions and sizes (of outputs and windows) are
//! koke-geom's `GlobalLogical` and Smithay's `Buffer` is koke-geom's `Buffer`. Smithay values
//! that koke-geom cannot represent (negative sizes, non-finite or overflowing edges) are
//! errors.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "some conversions have no production caller yet")
)]

use koke_geom::{
    Buffer, Coord, Framebuffer, GeomError, GlobalLogical, OutputLogical, OutputPhysical, Point,
    Rect, Scale120, Size, Transform,
};
use smithay::utils::{
    Buffer as SmithayBuffer, Coordinate, Logical, Physical, Point as SmithayPoint, Rectangle,
    Scale as SmithayScale, Size as SmithaySize, Transform as SmithayTransform,
};

/// A physical output point as a Smithay `Physical` point.
pub(crate) fn point_to_smithay(p: Point<i32, OutputPhysical>) -> SmithayPoint<i32, Physical> {
    (p.x(), p.y()).into()
}

/// A Smithay `Physical` point as a physical output point.
pub(crate) fn point_from_smithay(p: SmithayPoint<i32, Physical>) -> Point<i32, OutputPhysical> {
    Point::new(p.x, p.y)
}

/// A physical output size as a Smithay `Physical` size.
pub(crate) fn size_to_smithay(s: Size<i32, OutputPhysical>) -> SmithaySize<i32, Physical> {
    (s.w(), s.h()).into()
}

/// A Smithay `Physical` size as a physical output size.
pub(crate) fn size_from_smithay(
    s: SmithaySize<i32, Physical>,
) -> Result<Size<i32, OutputPhysical>, GeomError> {
    Size::new(s.w, s.h)
}

/// A physical output rectangle as a Smithay `Physical` rectangle.
pub(crate) fn rect_to_smithay(r: Rect<i32, OutputPhysical>) -> Rectangle<i32, Physical> {
    Rectangle::new((r.left(), r.top()).into(), (r.width(), r.height()).into())
}

/// A Smithay `Physical` rectangle as a physical output rectangle.
pub(crate) fn rect_from_smithay(
    r: Rectangle<i32, Physical>,
) -> Result<Rect<i32, OutputPhysical>, GeomError> {
    rect_from(r)
}

/// A desktop point (such as an output's position) as a Smithay `Logical` point.
pub(crate) fn global_point_to_smithay(p: Point<i32, GlobalLogical>) -> SmithayPoint<i32, Logical> {
    (p.x(), p.y()).into()
}

/// A Smithay `Logical` point as a desktop point (or as a logical offset, such as where a
/// window's geometry starts in its surface tree).
pub(crate) fn global_point_from_smithay(
    p: SmithayPoint<i32, Logical>,
) -> Point<i32, GlobalLogical> {
    Point::new(p.x, p.y)
}

/// An unrounded desktop position as a Smithay `Logical` point, each coordinate rounded half
/// away from zero (ADR-012 decision 2).
pub(crate) fn global_point_to_smithay_rounded(
    p: Point<f64, GlobalLogical>,
) -> Result<SmithayPoint<i32, Logical>, GeomError> {
    Ok((round_to_i32(p.x())?, round_to_i32(p.y())?).into())
}

fn round_to_i32(v: f64) -> Result<i32, GeomError> {
    if !v.is_finite() {
        return Err(GeomError::NotFinite);
    }
    let rounded = v.round();
    if rounded < f64::from(i32::MIN) || rounded > f64::from(i32::MAX) {
        return Err(GeomError::Overflow);
    }
    Ok(rounded as i32)
}

/// An unrounded desktop position (such as the pointer's) as a Smithay `Logical` point.
pub(crate) fn global_point_f64_to_smithay(
    p: Point<f64, GlobalLogical>,
) -> SmithayPoint<f64, Logical> {
    (p.x(), p.y()).into()
}

/// A Smithay `Logical` point (such as the pointer's location) as an unrounded desktop
/// position.
pub(crate) fn global_point_f64_from_smithay(
    p: SmithayPoint<f64, Logical>,
) -> Point<f64, GlobalLogical> {
    Point::new(p.x, p.y)
}

/// A logical size (of a window or an output) as a Smithay `Logical` size.
pub(crate) fn global_size_to_smithay(s: Size<i32, GlobalLogical>) -> SmithaySize<i32, Logical> {
    (s.w(), s.h()).into()
}

/// A size the policy decided (unrounded) as the Smithay `Logical` size a configure asks
/// for, each side rounded half away from zero (ADR-012 decision 2).
pub(crate) fn global_size_to_smithay_rounded(
    s: Size<f64, GlobalLogical>,
) -> Result<SmithaySize<i32, Logical>, GeomError> {
    Ok((round_to_i32(s.w())?, round_to_i32(s.h())?).into())
}

/// A Smithay `Logical` size (such as a window's geometry) as a logical size.
pub(crate) fn global_size_from_smithay(
    s: SmithaySize<i32, Logical>,
) -> Result<Size<i32, GlobalLogical>, GeomError> {
    Size::new(s.w, s.h)
}

/// A desktop rectangle, or one in a surface's logical coordinates (where a popup may go,
/// from its parent's origin), as a Smithay `Logical` rectangle.
pub(crate) fn global_rect_to_smithay(r: Rect<i32, GlobalLogical>) -> Rectangle<i32, Logical> {
    Rectangle::new((r.left(), r.top()).into(), (r.width(), r.height()).into())
}

/// A Smithay `Logical` rectangle in an output's own coordinates (a layer map's zone) as an
/// output-local logical rectangle.
pub(crate) fn output_rect_from_smithay(
    r: Rectangle<i32, Logical>,
) -> Result<Rect<i32, OutputLogical>, GeomError> {
    rect_from(r)
}

/// A mode's size as the size of a Smithay `Mode`, which Smithay tags `Physical` although it
/// is in the mode's orientation (before the output's transform).
pub(crate) fn mode_size_to_smithay(s: Size<i32, Framebuffer>) -> SmithaySize<i32, Physical> {
    (s.w(), s.h()).into()
}

/// A buffer size as a Smithay buffer size.
pub(crate) fn buffer_size_to_smithay(s: Size<i32, Buffer>) -> SmithaySize<i32, SmithayBuffer> {
    (s.w(), s.h()).into()
}

/// A Smithay buffer size as a buffer size.
pub(crate) fn buffer_size_from_smithay(
    s: SmithaySize<i32, SmithayBuffer>,
) -> Result<Size<i32, Buffer>, GeomError> {
    Size::new(s.w, s.h)
}

/// A buffer rectangle as a Smithay buffer rectangle.
pub(crate) fn buffer_rect_to_smithay(r: Rect<i32, Buffer>) -> Rectangle<i32, SmithayBuffer> {
    Rectangle::new((r.left(), r.top()).into(), (r.width(), r.height()).into())
}

/// A Smithay buffer rectangle as a koke-geom buffer rectangle.
pub(crate) fn buffer_rect_from_smithay(
    r: Rectangle<i32, SmithayBuffer>,
) -> Result<Rect<i32, Buffer>, GeomError> {
    rect_from(r)
}

/// A Smithay fractional buffer rectangle (a texture source) as a koke-geom one.
pub(crate) fn buffer_src_from_smithay(
    r: Rectangle<f64, SmithayBuffer>,
) -> Result<Rect<f64, Buffer>, GeomError> {
    rect_from(r)
}

fn rect_from<N, K, S>(r: Rectangle<N, K>) -> Result<Rect<N, S>, GeomError>
where
    N: Coord + Coordinate,
{
    Rect::new(Point::new(r.loc.x, r.loc.y), Size::new(r.size.w, r.size.h)?)
}

/// A koke-geom transform as a Smithay transform.
pub(crate) fn transform_to_smithay(t: Transform) -> SmithayTransform {
    match t {
        Transform::Normal => SmithayTransform::Normal,
        Transform::_90 => SmithayTransform::_90,
        Transform::_180 => SmithayTransform::_180,
        Transform::_270 => SmithayTransform::_270,
        Transform::Flipped => SmithayTransform::Flipped,
        Transform::Flipped90 => SmithayTransform::Flipped90,
        Transform::Flipped180 => SmithayTransform::Flipped180,
        Transform::Flipped270 => SmithayTransform::Flipped270,
    }
}

/// A Smithay transform as a koke-geom transform.
pub(crate) fn transform_from_smithay(t: SmithayTransform) -> Transform {
    match t {
        SmithayTransform::Normal => Transform::Normal,
        SmithayTransform::_90 => Transform::_90,
        SmithayTransform::_180 => Transform::_180,
        SmithayTransform::_270 => Transform::_270,
        SmithayTransform::Flipped => Transform::Flipped,
        SmithayTransform::Flipped90 => Transform::Flipped90,
        SmithayTransform::Flipped180 => Transform::Flipped180,
        SmithayTransform::Flipped270 => Transform::Flipped270,
    }
}

/// An exact fractional scale as a Smithay output scale (`Scale::Fractional`).
pub(crate) fn scale_to_smithay(s: Scale120) -> smithay::output::Scale {
    smithay::output::Scale::Fractional(s.as_f64())
}

/// An output's scale as the scale Smithay's render elements are made at (both axes).
pub(crate) fn render_scale_to_smithay(s: Scale120) -> SmithayScale<f64> {
    SmithayScale::from(s.as_f64())
}

#[cfg(test)]
mod tests {
    use koke_geom::{
        Buffer, Framebuffer, GeomError, GlobalLogical, OutputLogical, Point, Rect, Scale120, Size,
        Transform,
    };
    use smithay::utils::{Logical, Rectangle, Transform as SmithayTransform};

    use super::*;

    #[test]
    fn physical_geometry_round_trips() {
        let rect = Rect::from_edges(-3, 4, 10, 20).expect("a valid rectangle");

        let smithay = rect_to_smithay(rect);

        assert_eq!(smithay, Rectangle::new((-3, 4).into(), (13, 16).into()));
        assert_eq!(rect_from_smithay(smithay), Ok(rect));
        assert_eq!(point_to_smithay(Point::new(-3, 4)), (-3, 4).into());
        assert_eq!(point_from_smithay((-3, 4).into()), Point::new(-3, 4));
        let size = Size::new(13, 16).expect("a valid size");
        assert_eq!(size_to_smithay(size), (13, 16).into());
        assert_eq!(size_from_smithay((13, 16).into()), Ok(size));
    }

    #[test]
    fn buffer_geometry_round_trips() {
        let rect: Rect<i32, Buffer> = Rect::from_edges(2, 3, 6, 8).expect("a valid rectangle");
        let size: Size<i32, Buffer> = Size::new(4, 5).expect("a valid size");

        let smithay = buffer_rect_to_smithay(rect);

        assert_eq!(smithay, Rectangle::new((2, 3).into(), (4, 5).into()));
        assert_eq!(buffer_rect_from_smithay(smithay), Ok(rect));
        assert_eq!(buffer_size_to_smithay(size), (4, 5).into());
        assert_eq!(buffer_size_from_smithay((4, 5).into()), Ok(size));
    }

    #[test]
    fn overflowing_smithay_rectangles_are_rejected() {
        let far = Rectangle::new((i32::MAX, 0).into(), (1, 1).into());

        assert_eq!(rect_from_smithay(far), Err(GeomError::Overflow));
    }

    #[test]
    fn buffer_rectangles_keep_their_edges() {
        let rect = buffer_rect_from_smithay(Rectangle::new((2, 3).into(), (4, 5).into()))
            .expect("a valid rectangle");
        let src = buffer_src_from_smithay(Rectangle::new((0.5, 1.25).into(), (4.0, 2.5).into()))
            .expect("a valid rectangle");

        assert_eq!(
            rect,
            Rect::from_edges(2, 3, 6, 8).expect("a valid rectangle")
        );
        assert_eq!(
            src,
            Rect::from_edges(0.5, 1.25, 4.5, 3.75).expect("a valid rectangle")
        );
        assert_eq!(
            buffer_src_from_smithay(Rectangle::new((f64::NAN, 0.0).into(), (1.0, 1.0).into())),
            Err(GeomError::NotFinite)
        );
    }

    #[test]
    fn global_points_and_mode_sizes_convert() {
        let origin: Point<i32, GlobalLogical> = Point::new(-1920, 360);
        let mode: Size<i32, Framebuffer> = Size::new(1080, 1920).expect("a valid size");

        let logical: SmithayPoint<i32, Logical> = global_point_to_smithay(origin);
        let mode: SmithaySize<i32, Physical> = mode_size_to_smithay(mode);

        assert_eq!(logical, (-1920, 360).into());
        assert_eq!(mode, (1080, 1920).into(), "the mode's orientation is kept");
    }

    #[test]
    fn logical_sizes_and_points_convert() {
        let size: Size<i32, GlobalLogical> = Size::new(640, 480).expect("a valid size");

        assert_eq!(global_size_to_smithay(size), (640, 480).into());
        assert_eq!(global_size_from_smithay((640, 480).into()), Ok(size));
        // Smithay's constructors only debug-assert against negative sizes; its fields are
        // public.
        let mut negative: SmithaySize<i32, Logical> = (0, 480).into();
        negative.w = -1;
        assert_eq!(
            global_size_from_smithay(negative),
            Err(GeomError::NegativeSize),
            "not clamped"
        );
        assert_eq!(global_point_from_smithay((-3, 4).into()), Point::new(-3, 4));
    }

    #[test]
    fn unrounded_global_points_round_half_away_from_zero() {
        let rounded = |x, y| global_point_to_smithay_rounded(Point::new(x, y));

        assert_eq!(rounded(0.5, -0.5), Ok((1, -1).into()));
        assert_eq!(rounded(2.49, -2.51), Ok((2, -3).into()));
        assert_eq!(
            rounded(f64::from(i32::MIN), f64::from(i32::MAX)),
            Ok((i32::MIN, i32::MAX).into())
        );
        assert_eq!(rounded(f64::NAN, 0.0), Err(GeomError::NotFinite));
        assert_eq!(rounded(0.0, f64::INFINITY), Err(GeomError::NotFinite));
        assert_eq!(rounded(0.0, 3e9), Err(GeomError::Overflow));
        assert_eq!(rounded(-2147483648.6, 0.0), Err(GeomError::Overflow));
    }

    /// Z18: the size a configure asks for, of a size the policy decided, has each side
    /// rounded half away from zero (decision 2); a side past i32 is an error. A koke-geom
    /// size is finite and not negative: those are refused when it is made, before any
    /// conversion.
    #[test]
    fn unrounded_global_sizes_round_half_away_from_zero() {
        let rounded = |w, h| global_size_to_smithay_rounded(Size::new(w, h).expect("a size"));

        assert_eq!(rounded(0.5, 1.5), Ok((1, 2).into()));
        assert_eq!(rounded(2.49, 2.5), Ok((2, 3).into()));
        assert_eq!(rounded(0.0, 0.49), Ok((0, 0).into()));
        assert_eq!(rounded(f64::from(i32::MAX), 0.0), Ok((i32::MAX, 0).into()));
        assert_eq!(rounded(2_147_483_647.5, 0.0), Err(GeomError::Overflow));
        assert_eq!(rounded(0.0, 3e9), Err(GeomError::Overflow));
        type Unrounded = Size<f64, GlobalLogical>;
        assert_eq!(Unrounded::new(-0.5, 0.0), Err(GeomError::NegativeSize));
        assert_eq!(Unrounded::new(f64::NAN, 0.0), Err(GeomError::NotFinite));
        assert_eq!(
            Unrounded::new(0.0, f64::INFINITY),
            Err(GeomError::NotFinite)
        );
    }

    /// Z18: an unrounded desktop offset (the pointer from an input method popup's corner)
    /// passes as it is, negative or not; a Smithay offset back is exact.
    #[test]
    fn unrounded_global_offsets_pass_unchanged() {
        let offset: Point<f64, GlobalLogical> = Point::new(-0.5, 2.25);

        assert_eq!(global_point_f64_to_smithay(offset), (-0.5, 2.25).into());
        assert_eq!(global_point_f64_from_smithay((-0.5, 2.25).into()), offset);
        assert_eq!(
            global_point_from_smithay((-3, 7).into()).to_f64(),
            Point::new(-3.0, 7.0)
        );
    }

    /// Z18: a desktop rectangle (or one in a surface's logical coordinates, such as where
    /// a popup may go) as a Smithay `Logical` rectangle, its edges kept.
    #[test]
    fn global_rectangles_convert_to_smithay() {
        let rect: Rect<i32, GlobalLogical> =
            Rect::from_edges(-20, 5, 100, 75).expect("a valid rectangle");

        assert_eq!(
            global_rect_to_smithay(rect),
            Rectangle::<i32, Logical>::new((-20, 5).into(), (120, 70).into())
        );
        let empty: Rect<i32, GlobalLogical> =
            Rect::from_edges(3, 4, 3, 4).expect("an empty rectangle");
        assert_eq!(
            global_rect_to_smithay(empty),
            Rectangle::<i32, Logical>::new((3, 4).into(), (0, 0).into())
        );
    }

    /// Z18: a Smithay `Logical` rectangle in an output's own coordinates (a layer map's
    /// zone) as an output-local logical rectangle; one koke-geom cannot hold is an error.
    #[test]
    fn output_local_rectangles_convert_from_smithay() {
        let zone = Rectangle::<i32, Logical>::new((0, 30).into(), (1280, 770).into());

        assert_eq!(
            output_rect_from_smithay(zone),
            Ok(Rect::<i32, OutputLogical>::from_edges(0, 30, 1280, 800).expect("a rectangle"))
        );
        let mut negative = zone;
        negative.size.h = -1;
        assert_eq!(
            output_rect_from_smithay(negative),
            Err(GeomError::NegativeSize)
        );
        let far = Rectangle::<i32, Logical>::new((i32::MAX, 0).into(), (1, 1).into());
        assert_eq!(output_rect_from_smithay(far), Err(GeomError::Overflow));
    }

    /// Z18: an output's scale as the scale its render elements are made at: the same float
    /// on both axes, exact for every n/120.
    #[test]
    fn render_scales_are_exact_for_n_over_120() {
        for wire in 1..=Scale120::MAX_WIRE {
            let scale = Scale120::from_wire(wire).expect("a valid scale");

            let smithay = render_scale_to_smithay(scale);

            let exact = f64::from(wire) / 120.0;
            assert_eq!((smithay.x, smithay.y), (exact, exact), "{wire}");
        }
    }

    #[test]
    fn transforms_map_one_to_one() {
        let smithay = [
            SmithayTransform::Normal,
            SmithayTransform::_90,
            SmithayTransform::_180,
            SmithayTransform::_270,
            SmithayTransform::Flipped,
            SmithayTransform::Flipped90,
            SmithayTransform::Flipped180,
            SmithayTransform::Flipped270,
        ];

        for (t, s) in Transform::ALL.into_iter().zip(smithay) {
            assert_eq!(transform_to_smithay(t), s, "{t:?}");
            assert_eq!(transform_from_smithay(s), t, "{s:?}");
        }
    }

    #[test]
    fn scale_is_fractional_and_exact_for_n_over_120() {
        for wire in 1..=Scale120::MAX_WIRE {
            let scale = Scale120::from_wire(wire).expect("a valid scale");

            let smithay = scale_to_smithay(scale);

            assert!(
                matches!(smithay, smithay::output::Scale::Fractional(f) if f == f64::from(wire) / 120.0),
                "{wire}: {smithay:?}"
            );
        }
    }
}
