// SPDX-License-Identifier: GPL-3.0-or-later
use koke_color::{TransferFunction, sanitize};
use proptest::prelude::*;

#[test]
fn sanitize_replaces_nan_and_infinities_with_zero() {
    assert_eq!(sanitize(f64::NAN), 0.0);
    assert_eq!(sanitize(f64::INFINITY), 0.0);
    assert_eq!(sanitize(f64::NEG_INFINITY), 0.0);
    for x in [0.0, -0.0, 1.0, -2.5, 65504.0, f64::MAX, f64::MIN_POSITIVE] {
        assert_eq!(sanitize(x), x);
    }
}

#[test]
fn signed_gamma22_keeps_the_sign() {
    let g = TransferFunction::Gamma22;
    assert_eq!(g.encode(0.0), 0.0);
    assert_eq!(g.decode(1.0), 1.0);
    assert_eq!(g.decode(-1.0), -1.0);
    assert!(g.decode(-0.5) < 0.0);
    assert!(g.encode(-0.25) < 0.0);
    assert_eq!(g.decode(-0.5), -g.decode(0.5));
}

#[test]
fn transfer_functions_keep_nan() {
    for tf in [
        TransferFunction::Gamma22,
        TransferFunction::Pq,
        TransferFunction::Linear,
    ] {
        assert!(tf.encode(f64::NAN).is_nan(), "{tf:?}");
        assert!(tf.decode(f64::NAN).is_nan(), "{tf:?}");
    }
}

#[test]
fn linear_is_the_identity() {
    for x in [-3.0, 0.0, 0.5, 7.0] {
        assert_eq!(TransferFunction::Linear.encode(x), x);
        assert_eq!(TransferFunction::Linear.decode(x), x);
    }
}

#[test]
fn pq_clamps_its_domain() {
    let pq = TransferFunction::Pq;
    assert_eq!(pq.encode(-1.0), pq.encode(0.0));
    assert_eq!(pq.encode(2.0), 1.0);
    assert_eq!(pq.decode(-0.5), 0.0);
    assert_eq!(pq.decode(1.5), pq.decode(1.0));
    assert_eq!(TransferFunction::PQ_PEAK.get(), 10000.0);
}

#[test]
fn pq_is_monotonic() {
    let codes: Vec<f64> = (0..=1000)
        .map(|i| TransferFunction::Pq.encode(f64::from(i) / 1000.0))
        .collect();
    assert!(codes.windows(2).all(|w| w[0] < w[1]));
}

proptest! {
    #[test]
    fn signed_gamma22_round_trips_negative_and_extended(x in -64.0f64..64.0) {
        let g = TransferFunction::Gamma22;
        let back = g.decode(g.encode(x));
        prop_assert!((back - x).abs() <= 1e-12 * x.abs().max(1.0), "{x} → {back}");
        let back = g.encode(g.decode(x));
        prop_assert!((back - x).abs() <= 1e-12 * x.abs().max(1.0), "{x} → {back}");
    }

    #[test]
    fn pq_round_trips(y in 0.0f64..=1.0) {
        let pq = TransferFunction::Pq;
        let back = pq.decode(pq.encode(y));
        prop_assert!((back - y).abs() <= 1e-12 * y.max(1e-6), "{y} → {back}");
    }
}

// M5b K1: the named transfer functions of a surface's image description (`Tf`), against the
// normative appendix of color-management-v1 (docs/research/m5b-cm-appendix.md, AP-n) and
// ADR-029 decisions 5 (reading B) and 6 (the domain of each function). The absolute light
// (`Tf::light`) and the relative value (`Tf::relative`) are pinned apart. Golden values
// computed outside the crate are in goldens.rs.

use koke_color::{Nits, SignalLuminance, Tf};

fn lum(black: f64, unit: f64, reference_white: f64) -> SignalLuminance {
    SignalLuminance::new(
        Nits::new(black).unwrap(),
        Nits::new(unit).unwrap(),
        Nits::new(reference_white).unwrap(),
    )
    .unwrap()
}

fn near(actual: f64, expected: f64, tol: f64) -> bool {
    (actual - expected).abs() <= tol * expected.abs().max(1.0)
}

#[test]
fn tf_indices_are_one_to_one_with_the_gpu_integers() {
    let indices: Vec<u32> = Tf::ALL.iter().map(|tf| tf.index()).collect();
    assert_eq!(indices, (0..Tf::ALL.len() as u32).collect::<Vec<_>>());
    for tf in Tf::ALL {
        assert_eq!(Tf::from_index(tf.index()), Some(tf));
    }
    assert_eq!(Tf::from_index(Tf::ALL.len() as u32), None);
    // A zeroed push block decodes as the blend space's own gamma 2.2 (m5b-tables 4.5.6.1).
    assert_eq!(Tf::from_index(0), Some(Tf::Gamma22));
}

/// AP-3, AP-4: BT.1886 with its default luminances (BT.2035) and another pair.
#[test]
fn bt1886_is_the_appendix_formula() {
    let tf = Tf::Bt1886;
    let default = SignalLuminance::default_for(tf);
    assert!(near(tf.light(0.0, &default), 0.01, 1e-12));
    assert!(near(tf.light(1.0, &default), 100.0, 1e-12));
    let other = lum(0.1, 200.0, 200.0);
    assert!(near(tf.light(0.0, &other), 0.1, 1e-12));
    assert!(near(tf.light(1.0, &other), 200.0, 1e-12));
    assert!(near(tf.light(0.5, &other), 41.83777314681057, 1e-12));
}

/// AP-5 and ADR-029 decision 6: E is not clamped first; max(E + b, 0) is evaluated, so a
/// signal between −b and 0 is darker than the black level (a small negative rel) and one
/// above 1 is brighter than L_W.
#[test]
fn bt1886_keeps_signals_beyond_the_unit_range() {
    let tf = Tf::Bt1886;
    let l = SignalLuminance::default_for(tf);
    assert_eq!(tf.light(-0.1, &l), 0.0);
    assert!(near(tf.relative(-0.1, &l), -1.0001000100010001e-4, 1e-12));
    let below_black = tf.light(-0.01, &l);
    assert!(0.0 < below_black && below_black < 0.01, "{below_black}");
    assert!(near(tf.relative(-0.01, &l), -7.662149808554882e-05, 1e-12));
    assert!(tf.light(1.1, &l) > 100.0);
    assert!(near(tf.relative(1.1, &l), 1.2511452238181635, 1e-12));
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(tf.relative(x, &l), 0.0, "{x}");
        assert!(near(tf.light(x, &l), 0.01, 1e-12), "{x}");
    }
}

/// AP-6: IEC 61966-2-1's piecewise function on [0, 1], continuous at its break.
#[test]
fn compound_power_2_4_is_the_iec_piecewise_function() {
    let tf = Tf::CompoundPower24;
    let l = SignalLuminance::default_for(tf);
    assert!(near(tf.relative(0.04045, &l), 0.0031308072830676823, 1e-12));
    assert!(near(tf.relative(0.5, &l), 0.21404114048223244, 1e-12));
    // The standard's two pieces meet to 2.3e-9 (its rounded break and slope).
    let below = tf.relative(0.04045 - 1e-12, &l);
    let above = tf.relative(0.04045 + 1e-12, &l);
    assert!((above - below).abs() < 3e-9, "{below} {above}");
    // ADR-029 decision 6: clamped to [0, 1] after sanitize.
    assert_eq!(tf.relative(-0.5, &l), 0.0);
    assert_eq!(tf.relative(1.5, &l), 1.0);
}

/// AP-8: gamma22 inside [0, 1] is the appendix's E^2.2; outside, kokeWM extends it signed
/// (ADR-029 decision 6), and v1's srgb decodes the same (decision 3).
#[test]
fn gamma22_decodes_the_unit_range_as_the_appendix() {
    let l = SignalLuminance::default_for(Tf::Gamma22);
    assert!(near(
        Tf::Gamma22.relative(0.5, &l),
        0.21763764082403103,
        1e-12
    ));
    assert!(near(
        Tf::Gamma22.relative(-0.5, &l),
        -0.21763764082403103,
        1e-12
    ));
    assert!(near(Tf::Gamma22.relative(1.6, &l), 1.6f64.powf(2.2), 1e-12));
    for e in [-2.0, -0.5, 0.0, 0.25, 0.5, 1.0, 1.6, 30.0] {
        assert_eq!(Tf::Srgb.relative(e, &l), Tf::Gamma22.relative(e, &l), "{e}");
        assert_eq!(Tf::Srgb.light(e, &l), Tf::Gamma22.light(e, &l), "{e}");
    }
}

/// AP-11: ext_linear keeps every finite value, negative and above 1.
#[test]
fn ext_linear_keeps_every_finite_value() {
    let tf = Tf::ExtLinear;
    let l = SignalLuminance::default_for(tf);
    for e in [-0.5, 0.0, 1.0, 2.0, 1e6, -1e6] {
        assert!(near(tf.relative(e, &l), e, 1e-12), "{e}");
    }
    assert!(near(tf.light(-0.5, &l), -39.7, 1e-12));
    assert_eq!(tf.relative(f64::NAN, &l), 0.0);
}

/// AP-16: PQ's light is 10000·O + L_B, and its relative value is 10000·O / (L_ref − L_B).
#[test]
fn pq_luminance_is_offset_by_the_minimum() {
    let tf = Tf::St2084Pq;
    let l = SignalLuminance::default_for(tf);
    assert!(near(tf.light(0.0, &l), 0.005, 1e-12));
    assert!(near(tf.light(1.0, &l), 10000.005, 1e-12));
    assert!(near(tf.relative(1.0, &l), 10000.0 / 202.995, 1e-12));
    assert!(near(tf.relative(0.5806863065825558, &l), 1.0, 1e-9));
    // [0, 1] is PQ's domain: both ends are clamped.
    assert_eq!(tf.relative(-0.5, &l), 0.0);
    assert_eq!(tf.relative(1.5, &l), tf.relative(1.0, &l));
}

/// m5b-cm-appendix 3, difference 1 (reading B): every function maps its black level to 0
/// and its reference white to 1.
#[test]
fn black_is_zero_and_reference_white_is_one_for_every_tf() {
    let cases = [
        lum(0.2, 80.0, 80.0),
        lum(0.2, 400.0, 200.0),
        lum(0.01, 100.0, 100.0),
        lum(0.0, 80.0, 203.0),
        lum(0.1, 200.0, 300.0),
    ];
    for tf in Tf::ALL {
        for l in cases
            .iter()
            .copied()
            .chain([SignalLuminance::default_for(tf)])
        {
            let l = if tf == Tf::St2084Pq {
                SignalLuminance::pq(l.black(), l.reference_white()).unwrap()
            } else {
                l
            };
            let black = tf.signal(0.0, &l);
            assert!(tf.relative(black, &l).abs() < 1e-12, "{tf:?} {l:?}");
            assert!(
                near(tf.light(black, &l), l.black().get(), 1e-9),
                "{tf:?} {l:?}"
            );
            let white = tf.signal(1.0, &l);
            if tf == Tf::CompoundPower24 && l.unit() < l.reference_white() {
                // The reference white is above the clamped [0, 1]: it has no signal.
                continue;
            }
            assert!(near(tf.relative(white, &l), 1.0, 1e-9), "{tf:?} {l:?}");
            assert!(
                near(tf.light(white, &l), l.reference_white().get(), 1e-9),
                "{tf:?} {l:?}"
            );
        }
    }
}

/// AP-2: the relative value is read against the description's reference white.
#[test]
fn signal_luminance_is_read_against_the_reference_white() {
    for reference_white in [80.0, 100.0, 203.0] {
        let l = lum(0.0, 400.0, reference_white);
        let e = Tf::ExtLinear.signal(1.0, &l);
        assert!(near(Tf::ExtLinear.light(e, &l), reference_white, 1e-12));
        assert!(near(
            Tf::ExtLinear.relative(1.0, &l),
            400.0 / reference_white,
            1e-12
        ));
    }
}

/// ADR-029 decision 6: NaN and ±∞ become 0 at the entry, whatever the function.
#[test]
fn every_tf_reads_non_finite_signals_as_zero() {
    for tf in Tf::ALL {
        let l = SignalLuminance::default_for(tf);
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(tf.relative(x, &l), tf.relative(0.0, &l), "{tf:?} {x}");
            assert_eq!(tf.light(x, &l), tf.light(0.0, &l), "{tf:?} {x}");
            assert!(tf.signal(x, &l).is_finite(), "{tf:?} {x}");
        }
    }
}

#[test]
fn every_tf_increases_over_the_unit_range() {
    for tf in Tf::ALL {
        let l = SignalLuminance::default_for(tf);
        let rel: Vec<f64> = (0..=1000)
            .map(|i| tf.relative(f64::from(i) / 1000.0, &l))
            .collect();
        assert!(rel.windows(2).all(|w| w[0] < w[1]), "{tf:?}");
    }
}

/// The PQ signal of light 0: `c1^m2`. Every signal from 0 to it decodes to 0 cd/m² above the
/// black level.
const PQ_BLACK_SIGNAL: f64 = 7.309559025783966e-7;

/// CP-M5b-1 H2-1: PQ's signals from 0 to its black's all read as the black, and the black's
/// signal is what `signal(0)` gives.
#[test]
fn pq_signals_up_to_its_black_read_as_the_black() {
    let tf = Tf::St2084Pq;
    let l = SignalLuminance::default_for(tf);
    for e in [0.0, PQ_BLACK_SIGNAL / 2.0, PQ_BLACK_SIGNAL] {
        assert_eq!(tf.relative(e, &l), 0.0, "{e}");
    }
    assert!(tf.relative(PQ_BLACK_SIGNAL * 1.01, &l) > 0.0);
    assert!(near(tf.signal(0.0, &l), PQ_BLACK_SIGNAL, 1e-12));
}

/// CP-M5b-1 H2-2: compound_power_2_4's inverse never decreases across its break, where the
/// standard's two pieces leave a gap of 2.3e-9 (J-2421).
#[test]
fn compound_power_2_4_inverse_does_not_decrease_across_its_break() {
    let tf = Tf::CompoundPower24;
    let l = SignalLuminance::default_for(tf);
    let o0 = 0.04045 / 12.92;
    let signals: Vec<f64> = [o0, o0 + 1e-12, 0.0031308072830676823]
        .iter()
        .map(|&o| tf.signal(o, &l))
        .collect();
    assert!(signals.windows(2).all(|w| w[0] <= w[1]), "{signals:?}");
}

proptest! {
    /// PQ maps every signal up to its black's, c1^m2, to light 0, so a signal below it comes
    /// back as the black's (CP-M5b-1 H2-1).
    #[test]
    fn every_tf_round_trips_the_unit_range(e in 0.0f64..=1.0) {
        for tf in Tf::ALL {
            let l = SignalLuminance::default_for(tf);
            let back = tf.signal(tf.relative(e, &l), &l);
            let expected = if tf == Tf::St2084Pq { e.max(PQ_BLACK_SIGNAL) } else { e };
            prop_assert!((back - expected).abs() <= 1e-9, "{tf:?}: {e} → {back}");
        }
    }

    #[test]
    fn extended_tfs_round_trip_beyond_the_unit_range(e in -64.0f64..64.0) {
        for tf in [Tf::Gamma22, Tf::Srgb, Tf::ExtLinear] {
            let l = SignalLuminance::default_for(tf);
            let back = tf.signal(tf.relative(e, &l), &l);
            prop_assert!((back - e).abs() <= 1e-9 * e.abs().max(1.0), "{tf:?}: {e} → {back}");
        }
    }

    #[test]
    fn bt1886_round_trips_above_its_cutoff(e in -0.02f64..2.0) {
        let l = SignalLuminance::default_for(Tf::Bt1886);
        let back = Tf::Bt1886.signal(Tf::Bt1886.relative(e, &l), &l);
        prop_assert!((back - e).abs() <= 1e-9, "{e} → {back}");
    }
}
