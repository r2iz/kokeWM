// SPDX-License-Identifier: GPL-3.0-or-later
//! The easing curves: CSS cubic Béziers, tables, and Wayfire's three curves.

use koke_anim::{CubicBezier, Curve, CurveError, Lut};

/// Wayfire's smoothing functions at x = i / 20, as the installed libwf-config 0.11.0
/// computes them (`wf::animation::smoothing::{linear, circle, sigmoid}`; the probe and its
/// output are in docs/research/evidence/m4-n1-wf-curves/).
const WF_GOLDEN: [(f64, f64, f64); 21] = [
    (0.0, 0.0, 0.002478752176666358),
    (0.05, 0.3122498999199199, 0.0045074183078257475),
    (0.10, 0.43588989435406733, 0.008182804144172984),
    (0.15, 0.5267826876426369, 0.014810652856490893),
    (0.20, 0.6, 0.0266629209325873),
    (0.25, 0.6614378277661477, 0.047543430163935974),
    (0.30, 0.714142842854285, 0.08337886099639587),
    (0.35, 0.7599342076785331, 0.14220267853637222),
    (0.40, 0.8, 0.23204898619772857),
    (0.45, 0.8351646544245033, 0.35522202397643543),
    (0.50, 0.8660254037844386, 0.5012393760883331),
    (0.55, 0.8930285549745877, 0.6472567282002311),
    (0.60, 0.916515138991168, 0.7704297659789378),
    (0.65, 0.9367496997597597, 0.860276073640294),
    (0.70, 0.9539392014169457, 0.9190998911802702),
    (0.75, 0.9682458365518543, 0.9549353220127303),
    (0.80, 0.9797958971132712, 0.9758158312440791),
    (0.85, 0.9886859966642595, 0.9876680993201754),
    (0.90, 0.99498743710662, 0.9942959480324933),
    (0.95, 0.998749217771909, 0.9979713338688405),
    (1.0, 1.0, 1.0),
];

const WF_TOLERANCE: f64 = 1e-3;

fn wf_circle(x: f64) -> f64 {
    (2.0 * x - x * x).sqrt()
}

fn wf_sigmoid(x: f64) -> f64 {
    (1.0 + (-6.0f64).exp()) / (1.0 + (-12.0 * x + 6.0).exp())
}

#[test]
fn wayfires_curves_match_libwf_config_within_a_thousandth() {
    let (circle, sigmoid, linear) = (Curve::wf_circle(), Curve::wf_sigmoid(), Curve::wf_linear());
    for (x, want_circle, want_sigmoid) in WF_GOLDEN {
        assert!(
            (circle.value(x) - want_circle).abs() <= WF_TOLERANCE,
            "circle({x}) = {}, Wayfire's {want_circle}",
            circle.value(x)
        );
        assert!(
            (sigmoid.value(x) - want_sigmoid).abs() <= WF_TOLERANCE,
            "sigmoid({x}) = {}, Wayfire's {want_sigmoid}",
            sigmoid.value(x)
        );
        assert_eq!(linear.value(x), x);
    }
}

#[test]
fn wayfires_curves_match_their_formulas_everywhere_within_a_thousandth() {
    let (circle, sigmoid) = (Curve::wf_circle(), Curve::wf_sigmoid());
    for i in 0..=20_000 {
        let x = f64::from(i) / 20_000.0;
        assert!(
            (circle.value(x) - wf_circle(x)).abs() <= WF_TOLERANCE,
            "circle at {x}"
        );
        assert!(
            (sigmoid.value(x) - wf_sigmoid(x)).abs() <= WF_TOLERANCE,
            "sigmoid at {x}"
        );
    }
    // Near 0 the circle is vertical: a table could not follow it there.
    for i in 0..=1000 {
        let x = 10f64.powf(-9.0 + 9.0 * f64::from(i) / 1000.0);
        assert!(
            (circle.value(x) - wf_circle(x)).abs() <= WF_TOLERANCE,
            "circle at {x}"
        );
    }
}

#[test]
fn wayfires_circle_starts_vertical_and_ends_flat() {
    let circle = Curve::wf_circle();
    assert_eq!(circle.slope(0.0), f64::INFINITY);
    assert!(circle.slope(1.0).abs() < 1e-12);
}

/// A control point on an end makes x′ and y′ vanish together there; the slope is their
/// limit, set by the next control point that differs from it.
#[test]
fn a_bezier_with_a_control_on_its_end_takes_the_limit_slope_there() {
    let identity = CubicBezier::new(0.0, 0.0, 1.0, 1.0).unwrap();
    assert!((identity.slope(0.0) - 1.0).abs() < 1e-12);
    assert!((identity.slope(1.0) - 1.0).abs() < 1e-12);
    let ease_out = CubicBezier::new(0.0, 0.0, 0.58, 1.0).unwrap();
    assert!((ease_out.slope(0.0) - 1.0 / 0.58).abs() < 1e-12);
    assert!((ease_out.slope(1e-10) - 1.0 / 0.58).abs() < 1e-3);
    let ease_in = CubicBezier::new(0.42, 0.0, 1.0, 1.0).unwrap();
    assert!((ease_in.slope(1.0) - 1.0 / 0.58).abs() < 1e-12);
    // Both controls on the start: the tangent there points at the end.
    let both = CubicBezier::new(0.0, 0.0, 0.0, 0.0).unwrap();
    assert!((both.slope(0.0) - 1.0).abs() < 1e-12);
    // A second control straight above the start: vertical.
    let steep = CubicBezier::new(0.0, 0.0, 0.0, 0.7).unwrap();
    assert_eq!(steep.slope(0.0), f64::INFINITY);
    let circle = Curve::wf_circle();
    assert_eq!(circle.slope(0.0), f64::INFINITY);
    assert!(circle.slope(1.0).abs() < 1e-12);
}

/// CSS's `ease`, cubic-bezier(0.25, 0.1, 0.25, 1.0), by bisection on x(s) to 1e-15
/// (the scratch script of this change).
#[test]
fn a_css_bezier_matches_its_golden_values() {
    let ease = CubicBezier::new(0.25, 0.1, 0.25, 1.0).unwrap();
    for (x, want) in [
        (0.1, 0.09479630571604324),
        (0.25, 0.40851059135539586),
        (0.5, 0.802403387584857),
        (0.75, 0.9604589783489741),
        (0.9, 0.9943164774845563),
    ] {
        assert!(
            (ease.value(x) - want).abs() < 1e-9,
            "ease({x}) = {}",
            ease.value(x)
        );
    }
    let overshoot = CubicBezier::new(0.3, -0.5, 0.7, 1.5).unwrap();
    for (x, want) in [
        (0.1, -0.08079160982460196),
        (0.5, 0.5),
        (0.9, 1.080791609824602),
    ] {
        assert!((overshoot.value(x) - want).abs() < 1e-9, "overshoot({x})");
    }
    assert_eq!(ease.value(0.0), 0.0);
    assert_eq!(ease.value(1.0), 1.0);
}

#[test]
fn a_bezier_slope_is_the_derivative_of_its_value() {
    let ease = CubicBezier::new(0.25, 0.1, 0.25, 1.0).unwrap();
    let h = 1e-6;
    for i in 1..100 {
        let x = f64::from(i) / 100.0;
        let numeric = (ease.value(x + h) - ease.value(x - h)) / (2.0 * h);
        assert!(
            (ease.slope(x) - numeric).abs() < 1e-4 * numeric.abs().max(1.0),
            "slope at {x}: {} vs {numeric}",
            ease.slope(x)
        );
    }
}

#[test]
fn inputs_outside_zero_to_one_are_clamped() {
    let ease = Curve::CubicBezier(CubicBezier::new(0.25, 0.1, 0.25, 1.0).unwrap());
    assert_eq!(ease.value(-1.0), 0.0);
    assert_eq!(ease.value(2.0), 1.0);
    assert_eq!(Curve::Linear.value(-0.5), 0.0);
    assert_eq!(Curve::Linear.value(1.5), 1.0);
}

#[test]
fn a_table_joins_its_points_linearly() {
    let lut = Lut::new(&[0.0, 0.5, 0.75, 1.0]).unwrap();
    assert_eq!(lut.value(0.0), 0.0);
    assert_eq!(lut.value(1.0 / 3.0), 0.5);
    assert_eq!(lut.value(1.0), 1.0);
    assert!((lut.value(0.5) - 0.625).abs() < 1e-12);
    assert!((lut.slope(0.0) - 1.5).abs() < 1e-12);
    assert!((lut.slope(0.5) - 0.75).abs() < 1e-12);
    assert!((lut.slope(1.0) - 0.75).abs() < 1e-12);
}

#[test]
fn bad_curves_are_refused() {
    assert_eq!(
        CubicBezier::new(1.5, 0.0, 0.5, 1.0),
        Err(CurveError::ControlXOutOfRange { x: 1.5 })
    );
    assert_eq!(
        CubicBezier::new(0.5, 0.0, -0.1, 1.0),
        Err(CurveError::ControlXOutOfRange { x: -0.1 })
    );
    assert!(matches!(
        CubicBezier::new(0.5, f64::NAN, 0.5, 1.0),
        Err(CurveError::NotFinite { .. })
    ));
    assert_eq!(Lut::new(&[0.5]), Err(CurveError::LutLength { len: 1 }));
    assert_eq!(Lut::new(&[0.0; 65]), Err(CurveError::LutLength { len: 65 }));
    assert!(Lut::new(&[0.0; 64]).is_ok());
    assert!(matches!(
        Lut::new(&[0.0, f64::INFINITY]),
        Err(CurveError::NotFinite { .. })
    ));
}
