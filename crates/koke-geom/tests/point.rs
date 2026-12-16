// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{
    Framebuffer, GeomError, GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform,
};

#[test]
fn point_carries_non_finite_values_until_an_operation_rejects_them() {
    let nan = Point::<f64, GlobalLogical>::new(f64::NAN, 0.0);
    let inf = Point::<f64, GlobalLogical>::new(0.0, f64::INFINITY);
    assert!(nan.x().is_nan());
    assert_eq!(inf.y(), f64::INFINITY);

    let size = Size::<f64, GlobalLogical>::new(1.0, 1.0).unwrap();
    assert_eq!(Rect::new(nan, size), Err(GeomError::NotFinite));
    assert_eq!(Rect::new(inf, size), Err(GeomError::NotFinite));

    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::<i32, Framebuffer>::new(1920, 1080).unwrap(),
        Scale120::ONE,
        Transform::Normal,
    )
    .unwrap();
    assert_eq!(frame.snap(nan), Err(GeomError::NotFinite));
    assert_eq!(frame.snap(inf), Err(GeomError::NotFinite));
}
