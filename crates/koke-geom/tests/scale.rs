// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{Scale120, ScaleError};
use proptest::prelude::*;
use std::num::NonZeroU32;

fn scale(n: u32) -> Scale120 {
    Scale120::from_wire(n).unwrap()
}

/// Reference rounding through f64: `edge * num / den` is exact enough that
/// `f64::round` (half away from zero) gives the true result for these ranges.
fn reference(edge: i32, num: u32, den: u32) -> i32 {
    (f64::from(edge) * f64::from(num) / f64::from(den)).round() as i32
}

#[test]
fn from_wire_accepts_only_one_to_max() {
    assert_eq!(
        Scale120::from_wire(0),
        Err(ScaleError::OutOfRange { wire: 0 })
    );
    assert_eq!(
        Scale120::from_wire(Scale120::MAX_WIRE + 1),
        Err(ScaleError::OutOfRange {
            wire: Scale120::MAX_WIRE + 1
        })
    );
    assert_eq!(scale(1).wire().get(), 1);
    assert_eq!(scale(Scale120::MAX_WIRE).wire().get(), 1920);
    assert_eq!(Scale120::ONE, scale(120));
}

#[test]
fn as_f64_and_ceil_int() {
    assert_eq!(scale(180).as_f64(), 1.5);
    assert_eq!(Scale120::ONE.ceil_int(), NonZeroU32::new(1).unwrap());
    assert_eq!(scale(121).ceil_int().get(), 2);
    assert_eq!(scale(240).ceil_int().get(), 2);
    assert_eq!(scale(1).ceil_int().get(), 1);
    assert_eq!(scale(Scale120::MAX_WIRE).ceil_int().get(), 16);
}

#[test]
fn golden_table_for_common_scales() {
    // (edge, [1.0, 1.25, 1.5, 1.75, 2.0])
    let table: &[(i32, [i32; 5])] = &[
        (0, [0, 0, 0, 0, 0]),
        (1, [1, 1, 2, 2, 2]),
        (2, [2, 3, 3, 4, 4]),
        (3, [3, 4, 5, 5, 6]),
        (7, [7, 9, 11, 12, 14]),
        (1280, [1280, 1600, 1920, 2240, 2560]),
        (1920, [1920, 2400, 2880, 3360, 3840]),
        (-1, [-1, -1, -2, -2, -2]),
        (-2, [-2, -3, -3, -4, -4]),
        (-3, [-3, -4, -5, -5, -6]),
    ];
    let scales = [120, 150, 180, 210, 240].map(scale);
    for &(edge, expected) in table {
        for (s, want) in scales.iter().zip(expected) {
            assert_eq!(
                s.logical_edge_to_physical(edge),
                Ok(want),
                "edge {edge} at {}/120",
                s.wire()
            );
        }
    }
}

#[test]
fn golden_physical_to_logical() {
    assert_eq!(scale(150).physical_edge_to_logical(2560), Ok(2048));
    assert_eq!(scale(180).physical_edge_to_logical(2560), Ok(1707));
    assert_eq!(scale(210).physical_edge_to_logical(2560), Ok(1463));
    assert_eq!(scale(240).physical_edge_to_logical(3), Ok(2)); // 1.5 rounds up
    assert_eq!(scale(240).physical_edge_to_logical(-3), Ok(-2)); // -1.5 rounds away
    assert_eq!(scale(240).physical_edge_to_logical(-1), Ok(-1)); // -0.5 rounds away
}

#[test]
fn negative_edges_round_half_away_from_zero() {
    let s = scale(180);
    assert_eq!(s.logical_edge_to_physical(-1), Ok(-2)); // -1.5
    assert_eq!(s.logical_edge_to_physical(-5), Ok(-8)); // -7.5
    let s = scale(150);
    assert_eq!(s.logical_edge_to_physical(-2), Ok(-3)); // -2.5
    assert_eq!(s.logical_edge_to_physical(-6), Ok(-8)); // -7.5
}

#[test]
fn exhaustive_edges_match_reference_and_are_monotonic_and_odd() {
    for n in 30..=480 {
        let s = scale(n);
        let mut prev_phys = i32::MIN;
        let mut prev_log = i32::MIN;
        for edge in -16384..=16384 {
            let phys = s.logical_edge_to_physical(edge).unwrap();
            let log = s.physical_edge_to_logical(edge).unwrap();
            assert_eq!(phys, reference(edge, n, 120), "l->p n={n} edge={edge}");
            assert_eq!(log, reference(edge, 120, n), "p->l n={n} edge={edge}");
            assert!(phys >= prev_phys && log >= prev_log, "monotonic n={n}");
            assert_eq!(s.logical_edge_to_physical(-edge), Ok(-phys));
            prev_phys = phys;
            prev_log = log;
        }
    }
}

#[test]
fn edge_conversion_overflow_is_an_error() {
    assert_eq!(
        scale(240).logical_edge_to_physical(i32::MAX),
        Err(ScaleError::Overflow)
    );
    assert_eq!(
        scale(240).logical_edge_to_physical(i32::MIN),
        Err(ScaleError::Overflow)
    );
    assert_eq!(
        scale(60).physical_edge_to_logical(i32::MAX),
        Err(ScaleError::Overflow)
    );
    assert_eq!(
        Scale120::ONE.logical_edge_to_physical(i32::MIN),
        Ok(i32::MIN)
    );
    assert_eq!(scale(1).logical_edge_to_physical(i32::MAX), Ok(17_895_697));
}

#[test]
fn from_f64_rounded_takes_the_nearest_wire_value() {
    assert_eq!(Scale120::from_f64_rounded(1.0), Ok(Scale120::ONE));
    assert_eq!(Scale120::from_f64_rounded(1.5), Ok(scale(180)));
    assert_eq!(Scale120::from_f64_rounded(1.25), Ok(scale(150)));
    assert_eq!(Scale120::from_f64_rounded(2.0), Ok(scale(240)));
    assert_eq!(Scale120::from_f64_rounded(1.33), Ok(scale(160)), "159.6");
    assert_eq!(Scale120::from_f64_rounded(4.0 / 3.0), Ok(scale(160)));
    assert_eq!(Scale120::from_f64_rounded(1.0 / 120.0), Ok(scale(1)));
    assert_eq!(Scale120::from_f64_rounded(16.0), Ok(scale(1920)));
    assert_eq!(
        Scale120::from_f64_rounded(0.75 / 120.0),
        Ok(scale(1)),
        "0.75"
    );
    assert_eq!(
        Scale120::from_f64_rounded(16.004),
        Ok(scale(1920)),
        "1920.48"
    );
}

/// A wire value of exactly n + 0.5 rounds away from zero, like the edge conversions (the
/// values are sixteenths, so `value × 120` is exact).
#[test]
fn from_f64_rounded_rounds_half_away_from_zero() {
    assert_eq!(Scale120::from_f64_rounded(1.0 / 16.0), Ok(scale(8)), "7.5");
    assert_eq!(
        Scale120::from_f64_rounded(25.0 / 16.0),
        Ok(scale(188)),
        "187.5"
    );
}

#[test]
fn from_f64_rounded_refuses_what_is_not_a_scale() {
    for value in [
        0.0,
        -1.0,
        0.4 / 120.0,
        16.005,
        1e300,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        let refused = Scale120::from_f64_rounded(value);
        assert!(
            matches!(refused, Err(ScaleError::NotRepresentable { value: v }) if v.to_bits() == value.to_bits()),
            "{value}: {refused:?}"
        );
    }
    assert_eq!(
        Scale120::from_f64_rounded(-1.0)
            .expect_err("not a scale")
            .to_string(),
        "scale -1 does not round to a wire value in 1..=1920"
    );
}

proptest! {
    #[test]
    fn from_f64_rounded_inverts_as_f64(wire in 1u32..=Scale120::MAX_WIRE) {
        let s = scale(wire);
        prop_assert_eq!(Scale120::from_f64_rounded(s.as_f64()), Ok(s));
    }

    #[test]
    fn from_f64_rounded_is_within_half_a_step(value in 0.01f64..16.0) {
        let s = Scale120::from_f64_rounded(value).expect("a scale in range");
        prop_assert!((s.as_f64() - value).abs() <= 0.5 / 120.0 + 1e-12);
    }
}
