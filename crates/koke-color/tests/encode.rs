// SPDX-License-Identifier: GPL-3.0-or-later
use koke_color::{
    BlendSpace, ColorError, DisplayLuminance, Nits, OutputColor, Primaries, TransferFunction,
    rgb_to_rgb,
};
use proptest::prelude::*;

/// Code values compared after round trips through PQ. PQ's slope is unbounded at black,
/// so rounding of order 1e-15 in linear light moves a near-black code by up to ~3e-6;
/// 1e-5 is a hundredth of a 10-bit code.
const CODE_TOL: f64 = 1e-5;
/// Blend-space values after a round trip, far below FP16's precision (2^-11 relative).
const BLEND_TOL: f64 = 1e-5;

fn nits(v: f64) -> Nits {
    Nits::new(v).unwrap()
}

fn hdr10(reference_white: f64) -> OutputColor {
    OutputColor::Hdr10 {
        reference_white: nits(reference_white),
        display: DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
}

/// koke-render's M1a encode (`reference::RefFrame::finish` and `shaders/encode.frag`):
/// NaN becomes 0, then the value is clamped to [0, 1].
fn m1a_encode(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

#[test]
fn nits_must_be_finite_and_not_negative() {
    assert_eq!(nits(0.0).get(), 0.0);
    assert_eq!(nits(203.0).get(), 203.0);
    assert_eq!(Nits::new(-1.0), Err(ColorError::InvalidLuminance(-1.0)));
    assert_eq!(
        Nits::new(f64::INFINITY),
        Err(ColorError::InvalidLuminance(f64::INFINITY))
    );
    assert!(matches!(
        Nits::new(f64::NAN),
        Err(ColorError::InvalidLuminance(_))
    ));
}

#[test]
fn sdr_plan_is_m1a_encode() {
    let plan = OutputColor::Sdr.encode_plan();
    assert_eq!(plan.pq(), None);
    let values = [
        0.0,
        -0.0,
        0.2,
        0.5,
        1.0,
        1.5,
        -1.0,
        2.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        65504.0,
        -65504.0,
    ];
    for &r in &values {
        for &g in &values {
            let rgb = [r, g, 0.75];
            let got = plan.apply(rgb);
            assert_eq!(
                got.map(f64::to_bits),
                rgb.map(m1a_encode).map(f64::to_bits),
                "{rgb:?}"
            );
        }
    }
}

#[test]
fn sdr_plan_inverts_to_the_code() {
    let plan = OutputColor::Sdr.encode_plan();
    assert_eq!(plan.invert([0.0, 0.25, 1.0]), Ok([0.0, 0.25, 1.0]));
}

/// The code values of a 10-bit output: what a plane gives the display.
fn code_values() -> impl Iterator<Item = f64> {
    (0..=1023).map(|v| f64::from(v) / 1023.0)
}

/// Whether `apply` leaves every code value as it is.
fn passes_code_values_through(plan: &koke_color::EncodePlan) -> bool {
    code_values().all(|v| plan.apply([v, v, v]) == [v, v, v])
}

/// Whether blending code values gives what blending in the blend space and encoding gives:
/// `apply` is affine on code values, checked on the mix halfway between code value pairs.
fn blends_like_code_values(plan: &koke_color::EncodePlan) -> bool {
    let codes: Vec<f64> = code_values().step_by(31).collect();
    codes.iter().all(|&a| {
        codes.iter().all(|&b| {
            let encoded_mix = plan.apply([(a + b) / 2.0; 3])[0];
            let mix_of_encoded = (plan.apply([a; 3])[0] + plan.apply([b; 3])[0]) / 2.0;
            (encoded_mix - mix_of_encoded).abs() <= 1e-12
        })
    })
}

/// m5a-plan 3 の 3 and ADR-028 decision 4: the two color properties of an output's encode
/// that the plane policy reads. A plane bypasses the encode, so a client buffer's code
/// values reach the display unchanged only where the encode is the identity on code values,
/// and a cursor plane blends its code values over the primary's only where blending in
/// code space is what the encode of a blend would give.
#[test]
fn color_properties_of_sdr_and_hdr_plans() {
    let table = [
        ("SDR", OutputColor::Sdr, true, true),
        (
            "HDR10, reference white 203 cd/m²",
            hdr10(203.0),
            false,
            false,
        ),
        ("HDR10, reference white 80 cd/m²", hdr10(80.0), false, false),
        (
            "HDR10, reference white 10000 cd/m²",
            hdr10(10000.0),
            false,
            false,
        ),
    ];
    for (name, color, pass_through, blends) in table {
        let plan = color.encode_plan();
        assert_eq!(plan.code_values_pass_through(), pass_through, "{name}");
        assert_eq!(plan.blends_in_code_space(), blends, "{name}");
        assert_eq!(
            passes_code_values_through(&plan),
            pass_through,
            "{name}: the property agrees with apply"
        );
        assert_eq!(
            blends_like_code_values(&plan),
            blends,
            "{name}: the property agrees with apply"
        );
    }
}

#[test]
fn pq_plan_params() {
    let plan = hdr10(203.0).encode_plan();
    let params = plan.pq().expect("an HDR10 output encodes with PQ");
    assert_eq!(
        params.matrix,
        rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap()
    );
    assert_eq!(params.scale, 203.0 / 10000.0);
}

#[test]
fn pq_plan_scrubs_nan_and_infinities_to_zero() {
    let plan = hdr10(203.0).encode_plan();
    let black = plan.apply([0.0; 3]);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(plan.apply([bad; 3]), black, "{bad}");
        // Only the bad channel becomes 0.
        assert_eq!(
            plan.apply([bad, 1.0, 0.0]),
            plan.apply([0.0, 1.0, 0.0]),
            "{bad}"
        );
    }
}

#[test]
fn pq_plan_clamps_light_above_pq_peak() {
    let plan = hdr10(203.0).encode_plan();
    // (10000 / 203)^(1/2.2) ≈ 5.88 is PQ's peak.
    assert_eq!(plan.apply([6.0; 3]), [1.0; 3]);
    assert_eq!(plan.apply([BlendSpace::MAX_HEADROOM; 3]), [1.0; 3]);
    let black = TransferFunction::Pq.encode(0.0);
    assert_eq!(plan.apply([-BlendSpace::NEG_RANGE; 3]), [black; 3]);
}

#[test]
fn pq_plan_depends_on_reference_white() {
    let dim = hdr10(100.0).encode_plan().apply([1.0; 3]);
    let bright = hdr10(203.0).encode_plan().apply([1.0; 3]);
    assert!(dim[0] < bright[0]);
    assert!((dim[0] - TransferFunction::Pq.encode(0.01)).abs() < 1e-15);
}

#[test]
fn invert_refuses_codes_outside_the_unit_range() {
    for plan in [OutputColor::Sdr.encode_plan(), hdr10(203.0).encode_plan()] {
        assert_eq!(
            plan.invert([0.5, 1.5, 0.5]),
            Err(ColorError::CodeOutOfRange(1.5))
        );
        assert_eq!(
            plan.invert([-0.1, 0.5, 0.5]),
            Err(ColorError::CodeOutOfRange(-0.1))
        );
        assert!(matches!(
            plan.invert([0.5, 0.5, f64::NAN]),
            Err(ColorError::CodeOutOfRange(_))
        ));
    }
}

#[test]
fn a_zero_reference_white_encodes_black_and_has_no_inverse() {
    let plan = hdr10(0.0).encode_plan();
    let black = TransferFunction::Pq.encode(0.0);
    assert_eq!(plan.apply([1.0, 5.0, 100.0]), [black; 3]);
    assert_eq!(plan.invert([0.5; 3]), Err(ColorError::ZeroReferenceWhite));
}

#[test]
fn pq_invert_edges() {
    let plan = hdr10(203.0).encode_plan();
    // Codes below PQ(0) are not reached; they invert to black.
    assert_eq!(plan.invert([0.0; 3]), Ok([0.0; 3]));
    let white = plan.invert([plan.apply([1.0; 3])[0]; 3]).unwrap();
    for v in white {
        assert!((v - 1.0).abs() < 1e-12, "{v}");
    }
    let peak = plan.invert([1.0; 3]).unwrap();
    let expected = (10000.0f64 / 203.0).powf(1.0 / 2.2);
    for v in peak {
        assert!((v - expected).abs() < 1e-9, "{v} vs {expected}");
    }
}

fn reference_white() -> impl Strategy<Value = f64> {
    prop_oneof![Just(203.0), Just(80.0), Just(480.0), 80.0f64..1000.0]
}

proptest! {
    #[test]
    fn apply_inverts_invert(
        code in [0.0f64..=1.0, 0.0f64..=1.0, 0.0f64..=1.0],
        white in reference_white(),
    ) {
        let plan = hdr10(white).encode_plan();
        let blend = plan.invert(code).unwrap();
        let back = plan.apply(blend);
        let floor = TransferFunction::Pq.encode(0.0);
        for c in 0..3 {
            prop_assert!(
                (back[c] - code[c].max(floor)).abs() <= CODE_TOL,
                "{code:?} → {blend:?} → {back:?}"
            );
        }
    }

    /// Every color of the BT.2020 gamut up to PQ's peak: the blend space holds it (with
    /// negative values outside BT.709), and the encode does not clamp it.
    #[test]
    fn invert_inverts_apply_where_nothing_clamps(
        pq_linear in [0.0f64..=1.0, 0.0f64..=1.0, 0.0f64..=1.0],
        white in reference_white(),
    ) {
        let plan = hdr10(white).encode_plan();
        let to_709 = rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).unwrap();
        let display = to_709.apply(pq_linear.map(|v| v * TransferFunction::PQ_PEAK.get()));
        let blend = BlendSpace::from_display_nits(display, nits(white));
        let back = plan.invert(plan.apply(blend)).unwrap();
        for c in 0..3 {
            prop_assert!((back[c] - blend[c]).abs() <= BLEND_TOL, "{blend:?} → {back:?}");
        }
    }

    #[test]
    fn apply_gives_codes_in_the_unit_range(
        blend in [-65504.0f64..=65504.0, -65504.0f64..=65504.0, -65504.0f64..=65504.0],
        white in reference_white(),
    ) {
        for plan in [OutputColor::Sdr.encode_plan(), hdr10(white).encode_plan()] {
            for v in plan.apply(blend) {
                prop_assert!((0.0..=1.0).contains(&v), "{blend:?} → {v}");
            }
        }
    }
}
