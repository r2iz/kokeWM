// SPDX-License-Identifier: GPL-3.0-or-later
use koke_color::metrics::{Ictcp, delta_e_itp, hue_shift};

#[test]
fn neutral_colors_have_no_chroma() {
    for level in [0.0, 0.1, 203.0, 10000.0] {
        let c = Ictcp::from_bt2020_nits([level; 3]);
        assert!(c.ct.abs() < 1e-15 && c.cp.abs() < 1e-15, "{level}: {c:?}");
    }
}

#[test]
fn delta_e_itp_scale() {
    let a = Ictcp {
        i: 0.5,
        ct: 0.01,
        cp: -0.02,
    };
    assert_eq!(delta_e_itp(&a, &a), 0.0);
    // One unit of ΔE_ITP is 1/720 of I, or 2/720 of Ct (T = Ct / 2).
    let di = Ictcp {
        i: 0.5 + 1.0 / 720.0,
        ..a
    };
    assert!((delta_e_itp(&a, &di) - 1.0).abs() < 1e-9);
    let dct = Ictcp {
        ct: 0.01 + 2.0 / 720.0,
        ..a
    };
    assert!((delta_e_itp(&a, &dct) - 1.0).abs() < 1e-9);
    let dcp = Ictcp {
        cp: -0.02 + 1.0 / 720.0,
        ..a
    };
    assert!((delta_e_itp(&a, &dcp) - 1.0).abs() < 1e-9);
    assert_eq!(delta_e_itp(&a, &dcp), delta_e_itp(&dcp, &a));
}

#[test]
fn hue_angles_and_shifts_wrap() {
    let along_ct = Ictcp {
        i: 0.5,
        ct: 0.1,
        cp: 0.0,
    };
    assert_eq!(along_ct.hue_degrees(), 0.0);
    let along_cp = Ictcp {
        i: 0.5,
        ct: 0.0,
        cp: 0.1,
    };
    assert!((along_cp.hue_degrees() - 90.0).abs() < 1e-12);
    let opposite = Ictcp {
        i: 0.5,
        ct: -0.1,
        cp: 0.0,
    };
    assert_eq!(opposite.hue_degrees(), 180.0);
    assert_eq!(hue_shift(&along_ct, &opposite), 180.0);

    let from = Ictcp {
        i: 0.5,
        ct: -1.0,
        cp: 0.1,
    };
    let to = Ictcp {
        i: 0.5,
        ct: -1.0,
        cp: -0.1,
    };
    let expected = 2.0 * 0.1f64.atan2(1.0).to_degrees();
    assert!(
        (hue_shift(&from, &to) - expected).abs() < 1e-12,
        "{}",
        hue_shift(&from, &to)
    );
    assert!((hue_shift(&to, &from) + expected).abs() < 1e-12);
    assert_eq!(hue_shift(&from, &from), 0.0);
}
