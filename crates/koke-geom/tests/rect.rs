// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{Framebuffer, GeomError, GlobalLogical, OutputPhysical, Point, Rect, Size};

type R = Rect<i32, OutputPhysical>;

#[test]
fn size_rejects_negative_and_non_finite_extents() {
    assert_eq!(
        Size::<i32, OutputPhysical>::new(-1, 0),
        Err(GeomError::NegativeSize)
    );
    assert_eq!(
        Size::<i32, OutputPhysical>::new(0, -1),
        Err(GeomError::NegativeSize)
    );
    assert_eq!(
        Size::<f64, GlobalLogical>::new(f64::NAN, 1.0),
        Err(GeomError::NotFinite)
    );
    assert_eq!(
        Size::<f64, GlobalLogical>::new(f64::INFINITY, 1.0),
        Err(GeomError::NotFinite)
    );
    assert_eq!(
        Size::<f64, GlobalLogical>::new(-0.5, 1.0),
        Err(GeomError::NegativeSize)
    );
}

#[test]
fn empty_size_and_rect_are_allowed() {
    let s = Size::<i32, OutputPhysical>::new(0, 5).unwrap();
    assert!(s.is_empty());
    let r = R::new(Point::new(3, 4), s).unwrap();
    assert!(r.is_empty());
    assert_eq!((r.left(), r.right()), (3, 3));
    assert!(!R::from_edges(0, 0, 1, 1).unwrap().is_empty());
}

#[test]
fn rect_edges_are_half_open() {
    let r = R::from_edges(10, 20, 30, 50).unwrap();
    assert_eq!((r.width(), r.height()), (20, 30));
    assert_eq!(r.origin(), Point::new(10, 20));
    assert_eq!(r.size(), Size::new(20, 30).unwrap());
    assert!(r.contains_point(Point::new(10, 20)));
    assert!(r.contains_point(Point::new(29, 49)));
    assert!(!r.contains_point(Point::new(30, 20)));
    assert!(!r.contains_point(Point::new(10, 50)));
}

#[test]
fn rect_rejects_inverted_edges() {
    assert_eq!(R::from_edges(5, 0, 4, 1), Err(GeomError::NegativeSize));
    assert_eq!(R::from_edges(0, 5, 1, 4), Err(GeomError::NegativeSize));
}

#[test]
fn rect_overflow_is_an_error() {
    let one = Size::new(1, 1).unwrap();
    assert_eq!(
        R::new(Point::new(i32::MAX, 0), one),
        Err(GeomError::Overflow)
    );
    assert_eq!(
        R::new(Point::new(0, i32::MAX), one),
        Err(GeomError::Overflow)
    );
    assert!(R::new(Point::new(i32::MAX - 1, 0), one).is_ok());
    assert_eq!(
        R::from_edges(i32::MIN, 0, i32::MAX, 1),
        Err(GeomError::Overflow)
    );
    assert_eq!(
        Rect::<f64, GlobalLogical>::from_edges(-f64::MAX, 0.0, f64::MAX, 1.0),
        Err(GeomError::Overflow)
    );
    assert_eq!(
        Rect::<f64, GlobalLogical>::from_edges(f64::NAN, 0.0, 1.0, 1.0),
        Err(GeomError::NotFinite)
    );
}

#[test]
fn f64_rect_keeps_its_edges_exactly() {
    let r = Rect::<f64, GlobalLogical>::from_edges(0.1, 0.0, 0.3, 1.0).unwrap();
    assert_eq!(r.left(), 0.1);
    assert_eq!(r.right(), 0.3);
}

#[test]
fn f64_rect_from_origin_and_size_is_defined_by_its_edges() {
    type F = Rect<f64, GlobalLogical>;
    let r = F::new(Point::new(0.1, 0.0), Size::new(0.2, 1.0).unwrap()).unwrap();
    let same_edges = F::from_edges(r.left(), r.top(), r.right(), r.bottom()).unwrap();
    assert_eq!(r, same_edges);
    assert_eq!(r.width(), r.right() - r.left());
    assert_eq!(r.size(), same_edges.size());
}

#[test]
fn f64_rect_whose_width_is_absorbed_by_rounding_is_empty() {
    type F = Rect<f64, GlobalLogical>;
    let r = F::new(Point::new(1e17, 0.0), Size::new(1.0, 1.0).unwrap()).unwrap();
    assert_eq!(r.width(), r.right() - r.left());
    assert_eq!(r.left(), r.right());
    assert!(r.is_empty());
}

#[test]
fn intersection_requires_positive_area() {
    let a = R::from_edges(0, 0, 10, 10).unwrap();
    let b = R::from_edges(5, 5, 15, 15).unwrap();
    assert_eq!(
        a.intersection(&b),
        Some(R::from_edges(5, 5, 10, 10).unwrap())
    );
    assert!(a.intersects(&b));

    let touching = R::from_edges(10, 0, 20, 10).unwrap();
    assert_eq!(a.intersection(&touching), None);
    assert!(!a.intersects(&touching));

    let empty_inside = R::from_edges(3, 3, 3, 8).unwrap();
    assert!(!a.intersects(&empty_inside));
}

#[test]
fn from_size_starts_at_origin() {
    let r = R::from_size(Size::new(7, 9).unwrap());
    assert_eq!(r, R::from_edges(0, 0, 7, 9).unwrap());
}

#[test]
fn a_fractional_rect_grows_and_rounds_out_to_the_pixels_it_touches() {
    let r = Rect::<f64, Framebuffer>::from_edges(1.25, -2.5, 3.0, 4.75).unwrap();
    let g = r.grown(1.0).unwrap();
    assert_eq!(
        (g.left(), g.top(), g.right(), g.bottom()),
        (0.25, -3.5, 4.0, 5.75)
    );
    let shrunk = r.grown(-0.5).unwrap();
    assert_eq!(shrunk.width(), 0.75);
    assert_eq!(r.grown(-2.0), Err(GeomError::NegativeSize));
    assert_eq!(r.grown(f64::NAN), Err(GeomError::NotFinite));
    let px = r.round_out().unwrap();
    assert_eq!(
        (px.left(), px.top(), px.right(), px.bottom()),
        (1, -3, 3, 5)
    );
    let whole = Rect::<f64, Framebuffer>::from_edges(2.0, 3.0, 4.0, 5.0).unwrap();
    assert_eq!(
        whole.round_out().unwrap(),
        Rect::from_edges(2, 3, 4, 5).unwrap()
    );
    let far = Rect::<f64, Framebuffer>::from_edges(0.0, 0.0, 3e9, 1.0).unwrap();
    assert_eq!(far.round_out(), Err(GeomError::Overflow));
}

#[test]
fn a_fractional_rect_rounds_in_to_the_pixels_it_covers_whole() {
    let r = Rect::<f64, Framebuffer>::from_edges(1.25, -2.5, 3.0, 4.75).unwrap();
    assert_eq!(r.round_in(), Some(Rect::from_edges(2, -2, 3, 4).unwrap()));
    let thin = Rect::<f64, Framebuffer>::from_edges(1.25, 0.0, 1.75, 4.0).unwrap();
    assert_eq!(thin.round_in(), None);
    let far = Rect::<f64, Framebuffer>::from_edges(0.0, 0.0, 3e9, 1.0).unwrap();
    assert_eq!(far.round_in(), None);
}

#[test]
fn subtracting_a_hole_leaves_up_to_four_disjoint_bands() {
    let r = Rect::<i32, Framebuffer>::from_edges(0, 0, 10, 8).unwrap();
    let rect = |l, t, rr, b| Rect::<i32, Framebuffer>::from_edges(l, t, rr, b).unwrap();
    assert_eq!(
        r.subtract(&rect(2, 3, 7, 5)),
        vec![
            rect(0, 0, 10, 3),
            rect(0, 5, 10, 8),
            rect(0, 3, 2, 5),
            rect(7, 3, 10, 5)
        ]
    );
    assert_eq!(r.subtract(&rect(-5, -5, 20, 20)), vec![]);
    assert_eq!(r.subtract(&rect(20, 20, 30, 30)), vec![r]);
    assert_eq!(r.subtract(&rect(0, 0, 10, 4)), vec![rect(0, 4, 10, 8)]);
    assert_eq!(r.subtract(&rect(3, 3, 3, 5)), vec![r], "an empty hole");
    let area = |v: &[Rect<i32, Framebuffer>]| v.iter().map(|r| r.width() * r.height()).sum::<i32>();
    assert_eq!(area(&r.subtract(&rect(2, 3, 7, 5))), 80 - 10);
}

/// m7 dog2 A2: a rectangle kept inside another moves the shortest way, keeps its size, and
/// starts where the other starts along a side where it is larger.
#[test]
fn a_rect_kept_inside_another_moves_the_shortest_way() {
    let rect = |x: f64, y: f64, w: f64, h: f64| {
        Rect::<f64, GlobalLogical>::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
    };
    let usable = rect(100.0, 30.0, 1000.0, 800.0);
    assert_eq!(
        rect(200.0, 100.0, 64.0, 48.0).kept_inside(&usable),
        rect(200.0, 100.0, 64.0, 48.0),
        "inside already"
    );
    assert_eq!(
        rect(1080.0, 820.0, 64.0, 48.0).kept_inside(&usable),
        rect(1036.0, 782.0, 64.0, 48.0),
        "past the bottom right"
    );
    assert_eq!(
        rect(-50.0, 0.0, 64.0, 48.0).kept_inside(&usable),
        rect(100.0, 30.0, 64.0, 48.0),
        "past the top left"
    );
    assert_eq!(
        rect(500.0, 500.0, 1200.0, 900.0).kept_inside(&usable),
        rect(100.0, 30.0, 1200.0, 900.0),
        "larger: at its corner"
    );
    assert_eq!(
        rect(500.0, 900.0, 1200.0, 40.0).kept_inside(&usable),
        rect(100.0, 790.0, 1200.0, 40.0),
        "wider only"
    );
}
