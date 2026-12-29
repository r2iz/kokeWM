// SPDX-License-Identifier: GPL-3.0-or-later
use koke_color::{ColorError, Mat3, PCS_WHITE, Primaries, rgb_to_pcs, rgb_to_rgb};

/// ITU-R BT.2087-0 (linear BT.709 → BT.2020), printed to 4 decimals.
const BT2087: [[f64; 3]; 3] = [
    [0.6274, 0.3293, 0.0433],
    [0.0691, 0.9195, 0.0114],
    [0.0164, 0.0880, 0.8956],
];
/// ITU-R BT.2407 (linear BT.2020 → BT.709), printed to 4 decimals.
const BT2407: [[f64; 3]; 3] = [
    [1.6605, -0.5876, -0.0728],
    [-0.1246, 1.1329, -0.0083],
    [-0.0182, -0.1006, 1.1187],
];

fn assert_matrix_near(m: &Mat3, expected: &[[f64; 3]; 3], tol: f64) {
    for (r, (row, expected)) in m.0.iter().zip(expected).enumerate() {
        for (c, (v, e)) in row.iter().zip(expected).enumerate() {
            assert!((v - e).abs() <= tol, "[{r}][{c}] is {v} but expected {e}");
        }
    }
}

#[test]
fn bt709_to_bt2020_is_bt2087() {
    let m = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap();
    assert_matrix_near(&m, &BT2087, 0.5e-4 + 1e-12);
}

#[test]
fn bt2020_to_bt709_is_bt2407() {
    let m = rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).unwrap();
    assert_matrix_near(&m, &BT2407, 0.5e-4 + 1e-12);
}

#[test]
fn the_conversions_are_inverses() {
    let there = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap();
    let back = rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).unwrap();
    assert_matrix_near(&(back * there), &Mat3::IDENTITY.0, 1e-14);
    assert_matrix_near(&(there * back), &Mat3::IDENTITY.0, 1e-14);
    assert_matrix_near(&there.inverse().unwrap(), &back.0, 1e-14);
}

#[test]
fn white_stays_white() {
    let m = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap();
    for v in m.apply([1.0; 3]) {
        assert!((v - 1.0).abs() < 1e-15, "{v}");
    }
}

#[test]
fn same_primaries_give_the_identity() {
    let m = rgb_to_rgb(&Primaries::BT2020, &Primaries::BT2020).unwrap();
    assert_matrix_near(&m, &Mat3::IDENTITY.0, 1e-15);
}

#[test]
fn different_white_points_are_refused() {
    let d50 = Primaries::new([0.64, 0.33], [0.30, 0.60], [0.15, 0.06], [0.3457, 0.3585]).unwrap();
    assert_eq!(d50.white(), [0.3457, 0.3585]);
    assert_eq!(
        rgb_to_rgb(&Primaries::BT709, &d50),
        Err(ColorError::WhitePointMismatch)
    );
}

#[test]
fn unusable_chromaticities_are_refused() {
    let ok = [0.3, 0.6];
    for bad in [
        [0.3, 0.0],
        [0.3, -0.1],
        [f64::NAN, 0.3],
        [0.3, f64::INFINITY],
    ] {
        for p in [
            Primaries::new(bad, ok, ok, ok),
            Primaries::new(ok, bad, ok, ok),
            Primaries::new(ok, ok, bad, ok),
            Primaries::new(ok, ok, ok, bad),
        ] {
            assert!(
                matches!(p, Err(ColorError::InvalidChromaticity(..))),
                "{bad:?}: {p:?}"
            );
        }
    }
}

#[test]
fn collinear_primaries_are_singular() {
    let p = Primaries::new([0.2, 0.2], [0.3, 0.3], [0.4, 0.4], [0.3127, 0.3290]).unwrap();
    assert_eq!(
        rgb_to_rgb(&p, &Primaries::BT709),
        Err(ColorError::SingularMatrix)
    );
}

#[test]
fn mat3_products_and_inverse() {
    let a = Mat3([[2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [1.0, 0.0, 1.0]]);
    assert_eq!(a.apply([1.0, 1.0, 1.0]), [2.0, 3.0, 2.0]);
    assert_eq!(Mat3::IDENTITY * a, a);
    let inv = a.inverse().unwrap();
    assert_matrix_near(&(a * inv), &Mat3::IDENTITY.0, 1e-15);
    let b = Mat3([[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
    // `a * b` applies `b` first.
    assert_eq!(
        (a * b).apply([1.0, 0.0, 0.0]),
        a.apply(b.apply([1.0, 0.0, 0.0]))
    );
    let singular = Mat3([[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 0.0, 1.0]]);
    assert_eq!(singular.inverse(), Err(ColorError::SingularMatrix));
}

// M5b K2: named primaries, the one validating constructor and Bradford adaptation (ADR-029
// decisions 7 and 8; m5b-tables 4.5.4). Golden matrices computed outside the crate are in
// goldens.rs.

use koke_color::{NamedPrimaries, rgb_to_rgb_adapted};

const D65: [f64; 2] = [0.3127, 0.3290];
const DCI_WHITE: [f64; 2] = [0.314, 0.351];

/// Linear sRGB → linear Display P3 as commonly quoted to 7 decimals (not checked against a
/// printed standard offline; goldens.rs holds the RP 177 values to 1e-12).
const SRGB_TO_DISPLAY_P3: [[f64; 3]; 3] = [
    [0.8224621, 0.1775380, 0.0],
    [0.0331941, 0.9668058, 0.0],
    [0.0170827, 0.0723974, 0.9105199],
];

fn xy(p: &Primaries) -> [[f64; 2]; 4] {
    [p.red(), p.green(), p.blue(), p.white()]
}

#[test]
fn named_primaries_are_the_published_chromaticities() {
    let p3 = [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]];
    assert_eq!(xy(&Primaries::DISPLAY_P3), [p3[0], p3[1], p3[2], D65]);
    assert_eq!(xy(&Primaries::DCI_P3), [p3[0], p3[1], p3[2], DCI_WHITE]);
    let named = [
        (NamedPrimaries::Srgb, Primaries::BT709),
        (NamedPrimaries::Bt2020, Primaries::BT2020),
        (NamedPrimaries::DciP3, Primaries::DCI_P3),
        (NamedPrimaries::DisplayP3, Primaries::DISPLAY_P3),
    ];
    assert_eq!(NamedPrimaries::ALL.len(), named.len());
    for (name, primaries) in named {
        assert!(NamedPrimaries::ALL.contains(&name));
        assert_eq!(name.primaries(), primaries);
        let [r, g, b, w] = xy(&primaries);
        assert_eq!(Primaries::validated(r, g, b, w), Ok(primaries), "{name:?}");
    }
}

#[test]
fn bt709_to_display_p3_is_the_quoted_matrix() {
    let m = rgb_to_rgb_adapted(&Primaries::BT709, &Primaries::DISPLAY_P3).unwrap();
    assert_matrix_near(&m, &SRGB_TO_DISPLAY_P3, 1e-6);
}

#[test]
fn equal_whites_need_no_adaptation() {
    for (from, to) in [
        (Primaries::BT709, Primaries::BT2020),
        (Primaries::BT2020, Primaries::BT709),
        (Primaries::DISPLAY_P3, Primaries::BT709),
    ] {
        assert_eq!(rgb_to_rgb_adapted(&from, &to), rgb_to_rgb(&from, &to));
    }
    let same = rgb_to_rgb_adapted(&Primaries::DCI_P3, &Primaries::DCI_P3).unwrap();
    assert_matrix_near(&same, &Mat3::IDENTITY.0, 1e-15);
}

#[test]
fn adaptation_takes_white_to_white() {
    for (from, to) in [
        (Primaries::DCI_P3, Primaries::BT709),
        (Primaries::BT709, Primaries::DCI_P3),
        (Primaries::DCI_P3, Primaries::BT2020),
    ] {
        let m = rgb_to_rgb_adapted(&from, &to).unwrap();
        for v in m.apply([1.0; 3]) {
            assert!((v - 1.0).abs() < 1e-12, "{from:?} → {to:?}: {v}");
        }
        let back = rgb_to_rgb_adapted(&to, &from).unwrap();
        assert_matrix_near(&(back * m), &Mat3::IDENTITY.0, 1e-12);
    }
    // The plain conversion still refuses the different whites.
    assert_eq!(
        rgb_to_rgb(&Primaries::DCI_P3, &Primaries::BT709),
        Err(ColorError::WhitePointMismatch)
    );
}

#[test]
fn adaptation_refuses_degenerate_primaries() {
    let p = Primaries::new([0.2, 0.2], [0.3, 0.3], [0.4, 0.4], DCI_WHITE).unwrap();
    assert_eq!(
        rgb_to_rgb_adapted(&p, &Primaries::BT709),
        Err(ColorError::SingularMatrix)
    );
}

/// ADR-029 decision 8: `Primaries::validated` is the one check of set_primaries, the
/// mastering primaries and the EDID (W6); `new` keeps its weaker contract.
#[test]
fn validated_primaries_refuse_what_cannot_be_a_gamut() {
    let [r, g, b, w] = xy(&Primaries::BT709);
    assert_eq!(Primaries::validated(r, g, b, w), Ok(Primaries::BT709));
    let out_of_range = [
        [-0.01, 0.3],
        [1.01, 0.3],
        [0.3, 0.0],
        [0.3, -0.1],
        [0.3, 1.01],
        [0.6, 0.41],
        [f64::NAN, 0.3],
        [0.3, f64::INFINITY],
    ];
    for bad in out_of_range {
        for p in [
            Primaries::validated(bad, g, b, w),
            Primaries::validated(r, bad, b, w),
            Primaries::validated(r, g, bad, w),
            Primaries::validated(r, g, b, bad),
        ] {
            assert!(
                matches!(p, Err(ColorError::InvalidChromaticity(..))),
                "{bad:?}: {p:?}"
            );
        }
    }
    // x = 0, y = 1 and x + y = 1 are on the edge of the range and accepted there.
    assert!(Primaries::validated([0.7, 0.3], [0.0, 1.0], [0.15, 0.06], w).is_ok());
}

#[test]
fn validated_primaries_refuse_a_degenerate_triangle() {
    let w = D65;
    // Collinear, and a sliver whose area is below the threshold.
    for (r, g, b) in [
        ([0.2, 0.2], [0.3, 0.3], [0.4, 0.4]),
        ([0.30, 0.32], [0.32, 0.34], [0.3127, 0.3290 + 1e-4]),
    ] {
        assert_eq!(
            Primaries::validated(r, g, b, w),
            Err(ColorError::DegeneratePrimaries),
            "{r:?} {g:?} {b:?}"
        );
    }
    // `new` still accepts collinear primaries (its matrix is singular).
    assert!(Primaries::new([0.2, 0.2], [0.3, 0.3], [0.4, 0.4], w).is_ok());
}

#[test]
fn validated_primaries_need_the_white_strictly_inside() {
    let [r, g, b, _] = xy(&Primaries::BT709);
    // Outside, on the red–green edge, and on a vertex.
    let edge = [(r[0] + g[0]) / 2.0, (r[1] + g[1]) / 2.0];
    for white in [[0.6, 0.38], edge, r] {
        assert_eq!(
            Primaries::validated(r, g, b, white),
            Err(ColorError::WhitePointOutside),
            "{white:?}"
        );
    }
    assert!(Primaries::validated(r, g, b, [0.4, 0.4]).is_ok());
}

/// sRGB's colorants in the connection space, as the ICC's own sRGB profiles have them
/// (s15Fixed16: 0.4361, 0.2225, 0.0139; ...).
#[test]
fn bt709_in_a_profiles_connection_space_is_srgbs_colorants() {
    let m = rgb_to_pcs(&Primaries::BT709).unwrap().0;
    let known = [
        [0.4361, 0.3851, 0.1431],
        [0.2225, 0.7169, 0.0606],
        [0.0139, 0.0971, 0.7141],
    ];
    for (row, known) in m.iter().zip(known) {
        for (v, known) in row.iter().zip(known) {
            assert!((v - known).abs() < 3e-4, "{m:?}");
        }
    }
    let white = Mat3(m).apply([1.0; 3]);
    assert!(
        white
            .iter()
            .zip(PCS_WHITE)
            .all(|(a, b)| (a - b).abs() < 1e-12)
    );
}
