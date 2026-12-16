// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{Framebuffer, GeomError, OutputPhysical, Rect, Size, Transform};
use proptest::prelude::*;

fn fb_rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
    Rect::from_edges(l, t, r, b).unwrap()
}

fn phys_rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, OutputPhysical> {
    Rect::from_edges(l, t, r, b).unwrap()
}

#[test]
fn transform_size_swaps_axes_for_quarter_turns() {
    let s = Size::<i32, Framebuffer>::new(1920, 1080).unwrap();
    for t in Transform::ALL {
        let out: Size<i32, OutputPhysical> = t.transform_size(s);
        let swapped = matches!(
            t,
            Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
        );
        let want = if swapped { (1080, 1920) } else { (1920, 1080) };
        assert_eq!((out.w(), out.h()), want, "{t:?}");
    }
}

#[test]
fn invert_is_an_involution_and_matches_wl_output_semantics() {
    for t in Transform::ALL {
        assert_eq!(t.invert().invert(), t);
    }
    assert_eq!(Transform::_90.invert(), Transform::_270);
    assert_eq!(Transform::Flipped90.invert(), Transform::Flipped270);
    assert_eq!(Transform::Flipped.invert(), Transform::Flipped);
}

#[test]
fn golden_framebuffer_corner_positions() {
    // The top-left framebuffer pixel of a 1920x1080 mode, per output transform.
    // Matches Smithay's renderers, which map physical -> framebuffer with the
    // inverted wl_output transform.
    let mode = Size::<i32, Framebuffer>::new(1920, 1080).unwrap();
    let px = fb_rect(0, 0, 1, 1);
    let cases = [
        (Transform::Normal, (0, 0)),
        (Transform::_90, (1079, 0)),
        (Transform::_180, (1919, 1079)),
        (Transform::_270, (0, 1919)),
        (Transform::Flipped, (1919, 0)),
        (Transform::Flipped90, (0, 0)),
        (Transform::Flipped180, (0, 1079)),
        (Transform::Flipped270, (1079, 1919)),
    ];
    for (t, (x, y)) in cases {
        let got = t.transform_rect_in(px, mode).unwrap();
        assert_eq!(got, phys_rect(x, y, x + 1, y + 1), "{t:?}");
    }
}

#[test]
fn golden_physical_corner_positions_in_framebuffer() {
    // Smithay's pixman renderer maps physical -> framebuffer with
    // `output_transform.invert().transform_rect_in(rect, physical_size)`.
    let phys = Size::<i32, OutputPhysical>::new(1080, 1920).unwrap();
    let px = phys_rect(0, 0, 1, 1);
    let cases = [
        (Transform::_90, (0, 1079)),
        (Transform::_270, (1919, 0)),
        (Transform::Flipped90, (0, 0)),
        (Transform::Flipped270, (1919, 1079)),
    ];
    for (t, (x, y)) in cases {
        let got = t.inverse_transform_rect_in(px, phys).unwrap();
        assert_eq!(got, fb_rect(x, y, x + 1, y + 1), "{t:?}");
    }
}

#[test]
fn golden_asymmetric_rect_for_every_transform() {
    // Derived by hand from Smithay rev 928d4a9, independently of this crate's code:
    // - src/output.rs:520-545: the damage tracker's `output_size` is the mode
    //   (framebuffer) size.
    // - src/backend/renderer/damage/mod.rs:863-874: it renders with
    //   `output_transform.invert()`.
    // - src/backend/renderer/pixman/mod.rs:880-882 and 416: the frame maps a
    //   physical rect P to the framebuffer with
    //   `transform.invert().transform_rect_in(P, transform.transform_size(mode))`.
    // - src/utils/geometry.rs:1895-1966: `invert`, `transform_size` and the
    //   `transform_rect_in` location formulas.
    // Each row is the unique P inside the physical output that this formula maps
    // onto the framebuffer rect `fb`; `fb` has distinct x, y, w, h and margins
    // (x=1, y=2, w=5, h=3, right margin 7, bottom margin 4) in a 13x9 mode.
    let mode = Size::<i32, Framebuffer>::new(13, 9).unwrap();
    let fb = fb_rect(1, 2, 6, 5);
    let cases = [
        (Transform::Normal, (13, 9), (1, 2, 6, 5)),
        (Transform::_90, (9, 13), (4, 1, 7, 6)),
        (Transform::_180, (13, 9), (7, 4, 12, 7)),
        (Transform::_270, (9, 13), (2, 7, 5, 12)),
        (Transform::Flipped, (13, 9), (7, 2, 12, 5)),
        (Transform::Flipped90, (9, 13), (2, 1, 5, 6)),
        (Transform::Flipped180, (13, 9), (1, 4, 6, 7)),
        (Transform::Flipped270, (9, 13), (4, 7, 7, 12)),
    ];
    for (t, (pw, ph), (l, top, r, b)) in cases {
        let physical = Size::<i32, OutputPhysical>::new(pw, ph).unwrap();
        assert_eq!(t.transform_size(mode), physical, "{t:?}");
        let want = phys_rect(l, top, r, b);
        assert_eq!(t.transform_rect_in(fb, mode), Ok(want), "{t:?} forward");
        assert_eq!(
            t.inverse_transform_rect_in(want, physical),
            Ok(fb),
            "{t:?} back"
        );
    }
}

#[test]
fn golden_quarter_turn_rect() {
    let mode = Size::<i32, Framebuffer>::new(1920, 1080).unwrap();
    let r = fb_rect(100, 10, 400, 60); // 300 x 50
    let got = Transform::_90.transform_rect_in(r, mode).unwrap();
    assert_eq!(got, phys_rect(1020, 100, 1070, 400));
}

#[test]
fn transform_overflow_is_an_error() {
    let mode = Size::<i32, Framebuffer>::new(1920, 1080).unwrap();
    let far = fb_rect(i32::MIN, 0, i32::MIN + 10, 10);
    assert_eq!(
        Transform::_180.transform_rect_in(far, mode),
        Err(GeomError::Overflow)
    );
    let phys = Size::<i32, OutputPhysical>::new(1080, 1920).unwrap();
    let far = phys_rect(i32::MIN, 0, i32::MIN + 10, 10);
    assert_eq!(
        Transform::_90.inverse_transform_rect_in(far, phys),
        Err(GeomError::Overflow)
    );
}

fn transform_strategy() -> impl Strategy<Value = Transform> {
    proptest::sample::select(Transform::ALL.to_vec())
}

proptest! {
    #[test]
    fn rect_round_trips_through_transform(
        t in transform_strategy(),
        w in 1..4000i32, h in 1..4000i32,
        fx in 0.0..1.0f64, fy in 0.0..1.0f64, fw in 0.0..1.0f64, fh in 0.0..1.0f64,
    ) {
        let mode = Size::<i32, Framebuffer>::new(w, h).unwrap();
        let l = (fx * f64::from(w)) as i32;
        let top = (fy * f64::from(h)) as i32;
        let r = l + ((fw * f64::from(w - l)) as i32);
        let b = top + ((fh * f64::from(h - top)) as i32);
        let rect = fb_rect(l, top, r, b);

        let phys = t.transform_rect_in(rect, mode).unwrap();
        let container = t.transform_size(mode);
        prop_assert!(phys.left() >= 0 && phys.top() >= 0);
        prop_assert!(phys.right() <= container.w() && phys.bottom() <= container.h());
        prop_assert_eq!(
            i64::from(phys.width()) * i64::from(phys.height()),
            i64::from(rect.width()) * i64::from(rect.height())
        );
        prop_assert_eq!(t.inverse_transform_rect_in(phys, container).unwrap(), rect);
    }

    #[test]
    fn full_framebuffer_maps_to_full_physical_output(
        t in transform_strategy(), w in 0..8000i32, h in 0..8000i32,
    ) {
        let mode = Size::<i32, Framebuffer>::new(w, h).unwrap();
        let phys = t.transform_rect_in(Rect::from_size(mode), mode).unwrap();
        prop_assert_eq!(phys, Rect::from_size(t.transform_size(mode)));
    }
}
