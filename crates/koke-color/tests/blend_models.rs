// SPDX-License-Identifier: GPL-3.0-or-later
use koke_color::blend_models::{LinearLight, PeakRelative, RefWhiteExtended};
use koke_color::{
    BlendModel, ColorError, DisplayLuminance, Nits, OutputColor, Primaries, TransferFunction,
    rgb_to_rgb,
};
use proptest::prelude::*;

/// As in encode.rs: a hundredth of a 10-bit code, above PQ's rounding at black.
const CODE_TOL: f64 = 1e-5;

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

fn assert_near(actual: [f64; 3], expected: [f64; 3], tol: f64) {
    for c in 0..3 {
        assert!(
            (actual[c] - expected[c]).abs() <= tol * expected[c].abs().max(1.0),
            "{actual:?} vs {expected:?}"
        );
    }
}

fn models() -> Vec<Box<dyn BlendModel>> {
    vec![
        Box::new(RefWhiteExtended::new(nits(203.0))),
        Box::new(PeakRelative::new(&Primaries::BT2020, nits(1107.1)).unwrap()),
        Box::new(LinearLight),
    ]
}

#[test]
fn no_coverage_keeps_the_bottom_and_full_coverage_shows_the_top() {
    let bottom = [800.0, 30.0, 5.0];
    let top = [10.0, 400.0, 90.0];
    for model in models() {
        assert_near(model.composite(bottom, top, 0.0), bottom, 1e-12);
        assert_near(model.composite(bottom, top, 1.0), top, 1e-12);
    }
}

#[test]
fn half_coverage_of_white_over_black() {
    let white = [203.0; 3];
    let ref_white = RefWhiteExtended::new(nits(203.0));
    // Mid gray in gamma 2.2: 0.5^2.2 of white.
    assert_near(
        ref_white.composite([0.0; 3], white, 0.5),
        [0.5f64.powf(2.2) * 203.0; 3],
        1e-12,
    );
    assert_near(ref_white.blend([0.0; 3], white, 0.5), [0.5; 3], 1e-12);
    assert_near(
        LinearLight.composite([0.0; 3], white, 0.5),
        [101.5; 3],
        1e-12,
    );
    // KWin's 1.0 is the peak, so the same blend gives another gray.
    let peak = PeakRelative::new(&Primaries::BT2020, nits(1000.0)).unwrap();
    let expected = (0.5 * (0.203f64).powf(1.0 / 2.2)).powf(2.2) * 1000.0;
    assert_near(peak.composite([0.0; 3], white, 0.5), [expected; 3], 1e-12);
}

#[test]
fn ref_white_extended_keeps_light_above_reference_white() {
    let model = RefWhiteExtended::new(nits(203.0));
    assert_near(
        model.composite([0.0; 3], [4000.0, 1000.0, 0.0], 1.0),
        [4000.0, 1000.0, 0.0],
        1e-12,
    );
}

#[test]
fn peak_relative_clamps_light_above_the_peak() {
    let model = PeakRelative::new(&Primaries::BT2020, nits(1000.0)).unwrap();
    assert_near(
        model.composite([0.0; 3], [4000.0, 1000.0, 0.0], 1.0),
        [1000.0, 1000.0, 0.0],
        1e-12,
    );
}

#[test]
fn peak_relative_clamps_light_outside_the_output_gamut() {
    // BT.2020 green is negative in red and blue of BT.709: those channels clamp to 0, and
    // the output's own green comes back.
    let model = PeakRelative::new(&Primaries::BT709, nits(100.0)).unwrap();
    let to_2020 = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap();
    assert_near(
        model.composite([0.0; 3], [0.0, 100.0, 0.0], 1.0),
        to_2020.apply([0.0, 100.0, 0.0]),
        1e-12,
    );
}

#[test]
fn peak_relative_needs_a_d65_output() {
    let d50 = Primaries::new([0.64, 0.33], [0.30, 0.60], [0.15, 0.06], [0.3457, 0.3585]).unwrap();
    assert_eq!(
        PeakRelative::new(&d50, nits(100.0)),
        Err(ColorError::WhitePointMismatch)
    );
}

proptest! {
    /// The gate and the GPU use one definition: kokeWM's composite, PQ-encoded as display
    /// light, is what the output's encode makes of the blend-space composite.
    #[test]
    fn ref_white_extended_composite_is_what_the_encode_shows(
        bottom in [0.0f64..10000.0, 0.0f64..10000.0, 0.0f64..10000.0],
        top in [0.0f64..10000.0, 0.0f64..10000.0, 0.0f64..10000.0],
        alpha in 0.0f64..=1.0,
        white in prop_oneof![Just(203.0), 80.0f64..1000.0],
    ) {
        let model = RefWhiteExtended::new(nits(white));
        let light = model.composite(bottom, top, alpha);
        let expected = light.map(|v| {
            TransferFunction::Pq.encode((v / TransferFunction::PQ_PEAK.get()).clamp(0.0, 1.0))
        });
        let encoded = hdr10(white).encode_plan().apply(model.blend(bottom, top, alpha));
        for c in 0..3 {
            prop_assert!(
                (encoded[c] - expected[c]).abs() <= CODE_TOL,
                "{bottom:?} {top:?} {alpha}: {encoded:?} vs {expected:?}"
            );
        }
    }

    /// On an SDR output KWin's 1.0 is SDR white, and its blend is kokeWM's for BT.709
    /// content that SDR shows.
    #[test]
    fn peak_relative_on_sdr_is_ref_white_extended_for_sdr_content(
        bottom in [0.0f64..=1.0, 0.0f64..=1.0, 0.0f64..=1.0],
        top in [0.0f64..=1.0, 0.0f64..=1.0, 0.0f64..=1.0],
        alpha in 0.0f64..=1.0,
        white in 80.0f64..500.0,
    ) {
        let to_2020 = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap();
        let light = |rgb: [f64; 3]| to_2020.apply(rgb.map(|v| v * white));
        let kokewm = RefWhiteExtended::new(nits(white)).composite(light(bottom), light(top), alpha);
        let kwin = PeakRelative::new(&Primaries::BT709, nits(white))
            .unwrap()
            .composite(light(bottom), light(top), alpha);
        for c in 0..3 {
            prop_assert!((kokewm[c] - kwin[c]).abs() <= 1e-9 * white, "{kokewm:?} vs {kwin:?}");
        }
    }
}
