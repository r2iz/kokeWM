// SPDX-License-Identifier: GPL-3.0-or-later
use koke_color::{BlendSpace, Nits, Primaries, TransferFunction};
use proptest::prelude::*;

fn nits(v: f64) -> Nits {
    Nits::new(v).unwrap()
}

#[test]
fn the_blend_space_is_adr_004s() {
    assert_eq!(BlendSpace::PRIMARIES, Primaries::BT709);
    assert_eq!(BlendSpace::TRANSFER, TransferFunction::Gamma22);
    // The FP16 scene keeps everything FP16 holds, both ways.
    assert_eq!(BlendSpace::MAX_HEADROOM, 65504.0);
    assert_eq!(BlendSpace::NEG_RANGE, 65504.0);
}

#[test]
fn one_is_reference_white_and_values_are_signed_gamma22() {
    let white = nits(203.0);
    assert_eq!(
        BlendSpace::to_display_nits([1.0, 0.0, -1.0], white),
        [203.0, 0.0, -203.0]
    );
    let half = BlendSpace::to_display_nits([0.5; 3], white);
    let expected = 0.5f64.powf(2.2) * 203.0;
    for v in half {
        assert!((v - expected).abs() < 1e-12, "{v} vs {expected}");
    }
    let bright = BlendSpace::from_display_nits([1000.0; 3], white);
    let expected = (1000.0f64 / 203.0).powf(1.0 / 2.2);
    for v in bright {
        assert!((v - expected).abs() < 1e-12, "{v} vs {expected}");
    }
    assert!(BlendSpace::from_display_nits([-10.0, 0.0, 0.0], white)[0] < 0.0);
}

proptest! {
    #[test]
    fn display_nits_round_trip(
        rgb in [-10.0f64..10.0, -10.0f64..10.0, -10.0f64..10.0],
        white in 1.0f64..1000.0,
    ) {
        let white = nits(white);
        let back = BlendSpace::from_display_nits(BlendSpace::to_display_nits(rgb, white), white);
        for c in 0..3 {
            prop_assert!(
                (back[c] - rgb[c]).abs() <= 1e-12 * rgb[c].abs().max(1.0),
                "{rgb:?} → {back:?}"
            );
        }
    }
}
