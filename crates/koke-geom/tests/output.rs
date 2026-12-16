// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{
    Framebuffer, GeomError, GlobalLogical, NonIntegralLogicalSize, OutputFrame, OutputPhysical,
    Point, Rect, Scale120, Size, Transform, validate_layout,
};
use proptest::prelude::*;

fn scale(n: u32) -> Scale120 {
    Scale120::from_wire(n).unwrap()
}

fn frame(x: i32, y: i32, w: i32, h: i32, n: u32, t: Transform) -> OutputFrame {
    OutputFrame::new(
        Point::new(x, y),
        Size::<i32, Framebuffer>::new(w, h).unwrap(),
        scale(n),
        t,
    )
    .unwrap()
}

fn grect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(l, t, r, b).unwrap()
}

#[test]
fn physical_size_applies_transform() {
    let f = frame(0, 0, 1920, 1080, 120, Transform::_90);
    assert_eq!(f.physical_size(), Size::new(1080, 1920).unwrap());
    let f = frame(0, 0, 1920, 1080, 120, Transform::Flipped180);
    assert_eq!(f.physical_size(), Size::new(1920, 1080).unwrap());
}

#[test]
fn integral_logical_size() {
    let f = frame(0, 0, 3840, 2160, 240, Transform::Normal);
    assert_eq!(f.logical_size(), Ok(Size::new(1920, 1080).unwrap()));
    let f = frame(0, 0, 2560, 1600, 150, Transform::_270);
    assert_eq!(f.logical_size(), Ok(Size::new(1280, 2048).unwrap()));
}

#[test]
fn non_integral_logical_size_is_an_error_but_can_be_rounded() {
    let f = frame(100, 0, 2560, 1600, 180, Transform::Normal);
    assert_eq!(
        f.logical_size(),
        Err(NonIntegralLogicalSize {
            physical: Size::new(2560, 1600).unwrap(),
            scale: scale(180),
        })
    );
    assert_eq!(f.logical_size_rounded(), Size::new(1707, 1067).unwrap());
    assert_eq!(
        f.logical_rect(),
        Rect::from_edges(100, 0, 1807, 1067).unwrap()
    );
}

#[test]
fn non_integral_logical_rect_overhangs_the_physical_output_until_clipped() {
    // 2560 / 1.5 = 1706.67 rounds to 1707, and 1707 * 1.5 = 2560.5 rounds to 2561
    // (likewise 1600 -> 1067 -> 1601): the converted logical rect is 1px too big.
    let f = frame(100, -50, 2560, 1600, 180, Transform::Normal);
    let physical = Rect::from_size(f.physical_size());
    let full = f.rect_to_physical(f.logical_rect().to_f64()).unwrap();
    assert_eq!(full, Rect::from_edges(0, 0, 2561, 1601).unwrap());
    assert_eq!(full.intersection(&physical), Some(physical));

    let bottom_right = grect(1800.0, 1000.0, 1807.0, 1017.0);
    let drawn = f.rect_to_physical(bottom_right).unwrap();
    assert_eq!(drawn, Rect::from_edges(2550, 1575, 2561, 1601).unwrap());
    assert_eq!(
        drawn.intersection(&physical),
        Some(Rect::from_edges(2550, 1575, 2560, 1600).unwrap())
    );
}

#[test]
fn rounding_mismatch_of_non_integral_logical_sizes_grows_with_the_scale() {
    // At scale 4: 2562 / 4 = 640.5 rounds to 641, and 641 * 4 = 2564 is 2px too big.
    let over = frame(0, 0, 2562, 8, 480, Transform::Normal);
    let full = over.rect_to_physical(over.logical_rect().to_f64()).unwrap();
    assert_eq!(full, Rect::from_edges(0, 0, 2564, 8).unwrap());
    let physical = Rect::from_size(over.physical_size());
    assert_eq!(full.intersection(&physical), Some(physical));

    // 2561 / 4 = 640.25 rounds to 640, and 640 * 4 = 2560 misses the last column.
    let short = frame(0, 0, 2561, 8, 480, Transform::Normal);
    let full = short
        .rect_to_physical(short.logical_rect().to_f64())
        .unwrap();
    assert_eq!(full, Rect::from_edges(0, 0, 2560, 8).unwrap());
}

#[test]
fn construction_overflow_is_an_error() {
    let mode = Size::<i32, Framebuffer>::new(i32::MAX, 1).unwrap();
    assert_eq!(
        OutputFrame::new(Point::new(0, 0), mode, scale(60), Transform::Normal),
        Err(GeomError::Overflow)
    );
    let mode = Size::<i32, Framebuffer>::new(1920, 1080).unwrap();
    assert_eq!(
        OutputFrame::new(
            Point::new(i32::MAX - 10, 0),
            mode,
            Scale120::ONE,
            Transform::Normal
        ),
        Err(GeomError::Overflow)
    );
}

#[test]
fn snap_is_relative_to_the_output_origin_and_rounds_half_away() {
    let f = frame(1920, -100, 2880, 1620, 180, Transform::Normal);
    assert_eq!(
        f.snap(Point::new(1921.0, -99.5)),
        Ok(Point::<i32, OutputPhysical>::new(2, 1))
    );
    assert_eq!(f.snap(Point::new(1919.0, -101.0)), Ok(Point::new(-2, -2)));
    assert_eq!(f.snap(Point::new(1920.0, -100.0)), Ok(Point::new(0, 0)));
}

#[test]
fn snap_rejects_unrepresentable_points() {
    let f = frame(0, 0, 1920, 1080, 120, Transform::Normal);
    assert_eq!(f.snap(Point::new(f64::NAN, 0.0)), Err(GeomError::NotFinite));
    assert_eq!(f.snap(Point::new(0.0, 1e12)), Err(GeomError::Overflow));
    assert_eq!(
        f.rect_to_physical(grect(0.0, 0.0, 1e12, 1.0)),
        Err(GeomError::Overflow)
    );
}

#[test]
fn rect_to_physical_rounds_each_edge() {
    let f = frame(0, 0, 2560, 1600, 150, Transform::Normal);
    // Position 1.0 -> 1.25 -> 1, width 2.0 would give 2.5 -> 3, but the
    // right edge 3.0 -> 3.75 -> 4, so the physical width is 3.
    let got = f.rect_to_physical(grect(1.0, 1.0, 3.0, 3.0)).unwrap();
    assert_eq!(got, Rect::from_edges(1, 1, 4, 4).unwrap());
}

#[test]
fn adjacent_outputs_meet_without_gap_or_overlap() {
    let left = frame(0, 0, 3840, 2160, 240, Transform::Normal);
    let right = frame(1920, 0, 2560, 1440, 150, Transform::Normal);
    assert_eq!(
        validate_layout(&[left.logical_rect(), right.logical_rect()]),
        Ok(())
    );

    let window = grect(1800.3, 100.0, 2100.7, 400.0);
    let in_left = window.intersection(&left.logical_rect().to_f64()).unwrap();
    let in_right = window.intersection(&right.logical_rect().to_f64()).unwrap();
    assert_eq!(left.rect_to_physical(in_left).unwrap().right(), 3840);
    assert_eq!(right.rect_to_physical(in_right).unwrap().left(), 0);
}

fn integral_output() -> impl Strategy<Value = (u32, i32, i32)> {
    // Scales whose denominator divides 8, so logical sizes that are multiples of 8
    // give integral physical sizes.
    (
        proptest::sample::select(vec![60u32, 90, 120, 150, 180, 210, 240, 270, 300, 360]),
        1..400i32,
        1..300i32,
    )
        .prop_map(|(n, kw, kh)| (n, kw * 8, kh * 8))
}

fn transform_strategy() -> impl Strategy<Value = Transform> {
    proptest::sample::select(Transform::ALL.to_vec())
}

proptest! {
    #[test]
    fn adjacent_rects_share_their_physical_edge(
        n in 30..=480u32,
        ox in -5000..5000i32, oy in -5000..5000i32,
        mut xs in proptest::array::uniform3(-3000.0..3000.0f64),
        mut ys in proptest::array::uniform3(-3000.0..3000.0f64),
    ) {
        xs.sort_by(f64::total_cmp);
        ys.sort_by(f64::total_cmp);
        let f = frame(ox, oy, 1000, 1000, n, Transform::Normal);
        let a = f.rect_to_physical(grect(xs[0], ys[0], xs[1], ys[1])).unwrap();
        let right_of_a = f.rect_to_physical(grect(xs[1], ys[0], xs[2], ys[1])).unwrap();
        let below_a = f.rect_to_physical(grect(xs[0], ys[1], xs[1], ys[2])).unwrap();
        prop_assert_eq!(a.right(), right_of_a.left());
        prop_assert_eq!((a.top(), a.bottom()), (right_of_a.top(), right_of_a.bottom()));
        prop_assert_eq!(a.bottom(), below_a.top());
        prop_assert_eq!((a.left(), a.right()), (below_a.left(), below_a.right()));
    }

    #[test]
    fn integer_rects_convert_edge_by_edge(
        n in 30..=480u32,
        ox in -5000..5000i32, oy in -5000..5000i32,
        l in -5000..5000i32, t in -5000..5000i32, w in 0..5000i32, h in 0..5000i32,
    ) {
        let f = frame(ox, oy, 1000, 1000, n, Transform::Normal);
        let s = scale(n);
        let r = grect(f64::from(l), f64::from(t), f64::from(l + w), f64::from(t + h));
        let want = Rect::from_edges(
            s.logical_edge_to_physical(l - ox).unwrap(),
            s.logical_edge_to_physical(t - oy).unwrap(),
            s.logical_edge_to_physical(l + w - ox).unwrap(),
            s.logical_edge_to_physical(t + h - oy).unwrap(),
        ).unwrap();
        prop_assert_eq!(f.rect_to_physical(r).unwrap(), want);
    }

    #[test]
    fn snap_is_idempotent(
        n in 1..=Scale120::MAX_WIRE,
        ox in -20000..20000i32, oy in -20000..20000i32,
        x in -40000.0..40000.0f64, y in -40000.0..40000.0f64,
    ) {
        let f = frame(ox, oy, 1000, 1000, n, Transform::Normal);
        let once = f.snap(Point::new(x, y)).unwrap();
        let twice = f.snap(f.physical_to_global(once)).unwrap();
        prop_assert_eq!(once, twice);
    }

    #[test]
    fn integral_output_logical_rect_covers_exactly_the_physical_output(
        (n, lw, lh) in integral_output(),
        t in transform_strategy(),
        ox in -10000..10000i32, oy in -10000..10000i32,
    ) {
        let logical = Size::<i32, Framebuffer>::new(lw, lh).unwrap();
        let s = scale(n);
        let mode = t.transform_size::<i32, Framebuffer, Framebuffer>(Size::new(
            s.logical_edge_to_physical(logical.w()).unwrap(),
            s.logical_edge_to_physical(logical.h()).unwrap(),
        ).unwrap());
        let f = OutputFrame::new(Point::new(ox, oy), mode, s, t).unwrap();
        prop_assert_eq!(f.logical_size().unwrap(), f.logical_size_rounded());
        let full = f.rect_to_physical(f.logical_rect().to_f64()).unwrap();
        prop_assert_eq!(full, Rect::from_size(f.physical_size()));
    }

    #[test]
    fn side_by_side_integral_outputs_split_a_window_seamlessly(
        (na, aw, ah) in integral_output(),
        (nb, bw, bh) in integral_output(),
        offset in 0.0..1.0f64,
        wx in -3000.0..3000.0f64, ww in 1.0..6000.0f64,
    ) {
        let s = |n| scale(n);
        let mode = |n: u32, w: i32, h: i32| Size::<i32, Framebuffer>::new(
            s(n).logical_edge_to_physical(w).unwrap(),
            s(n).logical_edge_to_physical(h).unwrap(),
        ).unwrap();
        let a = OutputFrame::new(Point::new(0, 0), mode(na, aw, ah), s(na), Transform::Normal).unwrap();
        let by = (offset * f64::from(ah - 1)) as i32;
        let b = OutputFrame::new(Point::new(aw, by), mode(nb, bw, bh), s(nb), Transform::Normal).unwrap();
        prop_assert_eq!(validate_layout(&[a.logical_rect(), b.logical_rect()]), Ok(()));

        let top = f64::from(by);
        let window = grect(wx.min(f64::from(aw) - 0.5), top, (wx + ww).max(f64::from(aw) + 0.5), top + 1.0);
        let pa = a.rect_to_physical(window.intersection(&a.logical_rect().to_f64()).unwrap()).unwrap();
        let pb = b.rect_to_physical(window.intersection(&b.logical_rect().to_f64()).unwrap()).unwrap();
        prop_assert_eq!(pa.right(), a.physical_size().w());
        prop_assert_eq!(pb.left(), 0);
    }
}
