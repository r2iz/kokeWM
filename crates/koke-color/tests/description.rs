// SPDX-License-Identifier: GPL-3.0-or-later
//! M5b K3: the image description of color-management-v1 as koke-color's pure type: the
//! checks of a parametric set (m5b-tables 2.2 to 2.4), the defaults the XML and its appendix
//! imply, the normalized key, the fixed Windows descriptions and the per-function luminance
//! table with its hand values (m5b-tables 4.5.2, 4.5.3; ADR-029 decisions 4, 5, 8, 15, 16).

use koke_color::{
    DescriptionError, DescriptionKind, DisplayLuminance, ImageDescription, Luminances,
    MasteringLuminance, NamedPrimaries, Nits, OutputColor, ParametricParams, Primaries,
    PrimariesParam, SignalLuminance, Tf,
};

fn nits(v: f64) -> Nits {
    Nits::new(v).unwrap()
}

fn near(actual: f64, expected: f64, tol: f64) -> bool {
    (actual - expected).abs() <= tol * expected.abs().max(1.0)
}

fn params(tf: Tf) -> ParametricParams {
    ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Srgb)),
        ..ParametricParams::default()
    }
}

fn luminances(min: f64, max: f64, reference: f64) -> Luminances {
    Luminances::new(nits(min), nits(max), nits(reference)).unwrap()
}

fn mastering(min: f64, max: f64) -> MasteringLuminance {
    MasteringLuminance::new(nits(min), nits(max)).unwrap()
}

fn triple(l: SignalLuminance) -> [f64; 3] {
    [l.black().get(), l.unit().get(), l.reference_white().get()]
}

/// The luminances of `l` are `expected` (PQ's maximum is a sum, min + 10000).
fn assert_luminances(l: SignalLuminance, expected: [f64; 3], what: &str) {
    let got = triple(l);
    for c in 0..3 {
        assert!(
            near(got[c], expected[c], 1e-15),
            "{what}: {got:?} vs {expected:?}"
        );
    }
}

fn xy(p: &Primaries) -> [[f64; 2]; 4] {
    [p.red(), p.green(), p.blue(), p.white()]
}

#[test]
fn a_complete_set_needs_a_tf_and_primaries() {
    let no_tf = ParametricParams {
        tf: None,
        ..params(Tf::Gamma22)
    };
    assert_eq!(
        ImageDescription::parametric(no_tf),
        Err(DescriptionError::NoTransferFunction)
    );
    let no_primaries = ParametricParams {
        primaries: None,
        ..params(Tf::Gamma22)
    };
    assert_eq!(
        ImageDescription::parametric(no_primaries),
        Err(DescriptionError::NoPrimaries)
    );
    assert!(ImageDescription::parametric(params(Tf::Gamma22)).is_ok());
}

/// AP-3: the defaults of the named function (CM:278-281, :352-360, :1223-1226).
#[test]
fn defaults_follow_the_named_tf() {
    let general = [0.2, 80.0, 80.0];
    let table = [
        (Tf::Gamma22, general),
        (Tf::Srgb, general),
        (Tf::CompoundPower24, general),
        (Tf::ExtLinear, general),
        (Tf::Bt1886, [0.01, 100.0, 100.0]),
        (Tf::St2084Pq, [0.005, 10000.005, 203.0]),
    ];
    assert_eq!(table.len(), Tf::ALL.len());
    for (tf, expected) in table {
        assert_luminances(
            SignalLuminance::default_for(tf),
            expected,
            &format!("{tf:?}"),
        );
        let d = ImageDescription::parametric(params(tf)).unwrap();
        assert_luminances(d.luminance(), expected, &format!("{tf:?}"));
        assert_eq!(d.tf(), tf);
        assert_eq!(d.kind(), DescriptionKind::Parametric);
    }
    let set = ImageDescription::parametric(ParametricParams {
        luminances: Some(luminances(0.5, 400.0, 200.0)),
        ..params(Tf::Bt1886)
    })
    .unwrap();
    assert_luminances(set.luminance(), [0.5, 400.0, 200.0], "set");
}

/// CM:1230-1234 and m5b-tables 2.4.1: with st2084_pq, set_luminances' max is ignored and
/// is min + 10000; a max at or below the min is then no error.
#[test]
fn pq_set_luminances_max_is_min_plus_10000() {
    for max in [5.0, 0.0, 400.0] {
        let d = ImageDescription::parametric(ParametricParams {
            luminances: Some(luminances(0.01, max, 100.0)),
            ..params(Tf::St2084Pq)
        })
        .unwrap();
        assert_luminances(
            d.luminance(),
            [0.01, 10000.01, 100.0],
            &format!("max {max}"),
        );
    }
    assert_eq!(
        ImageDescription::parametric(ParametricParams {
            luminances: Some(luminances(1.0, 1.0, 100.0)),
            ..params(Tf::Gamma22)
        }),
        Err(DescriptionError::LuminanceRange { min: 1.0, max: 1.0 })
    );
}

#[test]
fn luminance_requests_check_their_own_order() {
    for reference in [0.2, 0.1] {
        assert_eq!(
            Luminances::new(nits(0.2), nits(80.0), nits(reference)),
            Err(DescriptionError::ReferenceNotAboveMinimum {
                min: 0.2,
                reference
            })
        );
    }
    // The reference white may be above the maximum (CM:1248-1250).
    assert!(Luminances::new(nits(0.2), nits(80.0), nits(203.0)).is_ok());
    for max in [1000.0, 10.0] {
        assert_eq!(
            MasteringLuminance::new(nits(1000.0), nits(max)),
            Err(DescriptionError::MasteringLuminanceRange { min: 1000.0, max })
        );
    }
}

/// CM:1097-1098; m5b-tables 2.4.3 (J-2357): 0 is "none".
#[test]
fn max_fall_must_not_exceed_max_cll() {
    let with = |cll: f64, fall: f64| {
        ImageDescription::parametric(ParametricParams {
            max_cll: Some(nits(cll)),
            max_fall: Some(nits(fall)),
            ..params(Tf::St2084Pq)
        })
    };
    assert_eq!(
        with(400.0, 1000.0),
        Err(DescriptionError::MaxFallAboveMaxCll {
            max_cll: 400.0,
            max_fall: 1000.0
        })
    );
    assert!(with(1000.0, 400.0).is_ok());
    assert!(with(400.0, 400.0).is_ok());
    let unknown_cll = with(0.0, 1000.0).unwrap();
    assert_eq!(unknown_cll.max_cll(), None);
    assert_eq!(unknown_cll.max_fall(), Some(nits(1000.0)));
}

/// CM:1100-1106 and m5b-tables 2.2 (J-2356): version 1 alone bounds max_cll and max_fall by
/// the effective mastering range: the mastering luminance if set, else the primary one.
#[test]
fn version_1_bounds_light_levels_by_the_mastering_range() {
    let gamma22_cll_100 = |v1: bool| ParametricParams {
        max_cll: Some(nits(100.0)),
        light_levels_within_mastering: v1,
        ..params(Tf::Gamma22)
    };
    assert_eq!(
        ImageDescription::parametric(gamma22_cll_100(true)),
        Err(DescriptionError::LightLevelOutsideMastering {
            level: 100.0,
            min: 0.2,
            max: 80.0
        })
    );
    assert!(ImageDescription::parametric(gamma22_cll_100(false)).is_ok());
    let pq = |cll: f64, fall: Option<f64>| ParametricParams {
        mastering_luminance: Some(mastering(0.005, 1000.0)),
        max_cll: Some(nits(cll)),
        max_fall: fall.map(nits),
        light_levels_within_mastering: true,
        ..params(Tf::St2084Pq)
    };
    assert!(matches!(
        ImageDescription::parametric(pq(4000.0, None)),
        Err(DescriptionError::LightLevelOutsideMastering { level: 4000.0, .. })
    ));
    assert!(ImageDescription::parametric(pq(1000.0, Some(400.0))).is_ok());
    assert!(matches!(
        ImageDescription::parametric(pq(1000.0, Some(0.005))),
        Err(DescriptionError::LightLevelOutsideMastering { level: 0.005, .. })
    ));
    // 0 is "none" (J-2357), not a level at or below min L.
    assert!(ImageDescription::parametric(pq(0.0, Some(0.0))).is_ok());
    // Without mastering luminances, PQ's primary range is min .. min + 10000.
    let pq_primary = ParametricParams {
        max_cll: Some(nits(10000.0)),
        light_levels_within_mastering: true,
        ..params(Tf::St2084Pq)
    };
    assert!(ImageDescription::parametric(pq_primary).is_ok());
}

/// m5b-tables 2.3: primaries that are no gamut fail the description (`failed(unsupported)`),
/// not the connection.
#[test]
fn unusable_primaries_are_unsupported() {
    let set = |r: [f64; 2], g: [f64; 2], b: [f64; 2], w: [f64; 2]| {
        ImageDescription::parametric(ParametricParams {
            primaries: Some(PrimariesParam::Chromaticities([r, g, b, w])),
            ..params(Tf::Gamma22)
        })
    };
    let [r, g, b, w] = xy(&Primaries::BT709);
    assert!(set(r, g, b, w).is_ok());
    assert_eq!(
        set([0.2, 0.2], [0.3, 0.3], [0.4, 0.4], w),
        Err(DescriptionError::Primaries(
            koke_color::ColorError::DegeneratePrimaries
        ))
    );
    assert_eq!(
        set(r, g, b, [0.6, 0.38]),
        Err(DescriptionError::Primaries(
            koke_color::ColorError::WhitePointOutside
        ))
    );
    assert!(matches!(
        set(r, [0.3, 0.0], b, w),
        Err(DescriptionError::Primaries(
            koke_color::ColorError::InvalidChromaticity(..)
        ))
    ));
}

/// Errors that the protocol raises come before the description's failure: `create` checks
/// completeness and luminances first (CM:1093-1110).
#[test]
fn protocol_errors_come_before_unsupported_primaries() {
    let bad_primaries = Some(PrimariesParam::Chromaticities([
        [0.2, 0.2],
        [0.3, 0.3],
        [0.4, 0.4],
        [0.3127, 0.329],
    ]));
    let both = ParametricParams {
        primaries: bad_primaries,
        max_cll: Some(nits(400.0)),
        max_fall: Some(nits(1000.0)),
        ..params(Tf::St2084Pq)
    };
    assert!(matches!(
        ImageDescription::parametric(both),
        Err(DescriptionError::MaxFallAboveMaxCll { .. })
    ));
    let incomplete = ParametricParams {
        tf: None,
        primaries: bad_primaries,
        ..ParametricParams::default()
    };
    assert_eq!(
        ImageDescription::parametric(incomplete),
        Err(DescriptionError::NoTransferFunction)
    );
}

/// m5b-tables 2.4.4: the target volume is metadata. Degenerate mastering primaries count as
/// unset; mastering primaries beyond the primary gamut are accepted.
#[test]
fn mastering_primaries_are_metadata() {
    let with = |m: [[f64; 2]; 4]| {
        ImageDescription::parametric(ParametricParams {
            mastering_primaries: Some(m),
            ..params(Tf::St2084Pq)
        })
        .unwrap()
    };
    let degenerate = with([[0.2, 0.2], [0.3, 0.3], [0.4, 0.4], [0.3127, 0.329]]);
    assert_eq!(degenerate.mastering_primaries(), None);
    let wide = with(xy(&Primaries::BT2020));
    assert_eq!(wide.mastering_primaries(), Some(Primaries::BT2020));
    assert_eq!(wide.primaries(), Primaries::BT709);
}

#[test]
fn named_and_custom_primaries_are_kept_as_given() {
    let named = ImageDescription::parametric(ParametricParams {
        primaries: Some(PrimariesParam::Named(NamedPrimaries::DisplayP3)),
        ..params(Tf::Gamma22)
    })
    .unwrap();
    assert_eq!(named.named_primaries(), Some(NamedPrimaries::DisplayP3));
    assert_eq!(named.primaries(), Primaries::DISPLAY_P3);
    let custom = ImageDescription::parametric(ParametricParams {
        primaries: Some(PrimariesParam::Chromaticities(xy(&Primaries::DISPLAY_P3))),
        ..params(Tf::Gamma22)
    })
    .unwrap();
    assert_eq!(custom.named_primaries(), None);
    assert_eq!(custom.primaries(), Primaries::DISPLAY_P3);
}

/// m5b-plan 4.3: names key by name, numbers by their value rounded to the wire's precision
/// (primaries 1e-6, luminances 1e-4 cd/m²).
#[test]
fn equal_sets_have_equal_keys() {
    let key = |p: ParametricParams| ImageDescription::parametric(p).unwrap().key();
    let base = || ParametricParams {
        luminances: Some(luminances(0.2, 400.0, 200.0)),
        max_cll: Some(nits(400.0)),
        ..params(Tf::Gamma22)
    };
    assert_eq!(key(base()), key(base()));
    // Below the wire's precision.
    assert_eq!(
        key(base()),
        key(ParametricParams {
            luminances: Some(luminances(0.20000004, 400.00004, 200.0)),
            ..base()
        })
    );
    let custom = |white_x: f64| ParametricParams {
        primaries: Some(PrimariesParam::Chromaticities([
            [0.64, 0.33],
            [0.3, 0.6],
            [0.15, 0.06],
            [white_x, 0.329],
        ])),
        ..base()
    };
    assert_eq!(key(custom(0.3127)), key(custom(0.31270004)));
    assert_ne!(key(custom(0.3127)), key(custom(0.312701)));
    // A name is not its chromaticities.
    assert_ne!(key(base()), key(custom(0.3127)));
    // v1's srgb is not gamma22, though it decodes the same.
    assert_ne!(
        key(base()),
        key(ParametricParams {
            tf: Some(Tf::Srgb),
            ..base()
        })
    );
    // max_cll 0 is "none".
    assert_eq!(
        key(ParametricParams {
            max_cll: None,
            ..base()
        }),
        key(ParametricParams {
            max_cll: Some(nits(0.0)),
            ..base()
        })
    );
    // Defaults are filled in before the key: an explicit default is the default.
    assert_eq!(
        key(params(Tf::Bt1886)),
        key(ParametricParams {
            luminances: Some(luminances(0.01, 100.0, 100.0)),
            ..params(Tf::Bt1886)
        })
    );
    for differ in [
        ParametricParams {
            luminances: Some(luminances(0.2, 400.0, 201.0)),
            ..base()
        },
        ParametricParams {
            max_fall: Some(nits(100.0)),
            ..base()
        },
        ParametricParams {
            mastering_luminance: Some(mastering(0.1, 400.0)),
            ..base()
        },
        ParametricParams {
            mastering_primaries: Some(xy(&Primaries::BT2020)),
            ..base()
        },
        ParametricParams {
            tf: Some(Tf::ExtLinear),
            ..base()
        },
    ] {
        assert_ne!(key(base()), key(differ));
    }
}

/// CM:474-502 and AP-12: Windows-scRGB is ext_linear on BT.709 with 1.0 = 80 cd/m² and the
/// reference white 2.5375 = 203 cd/m², not the general ext_linear (0.2 / 80 / 80).
#[test]
fn windows_scrgb_is_not_the_general_ext_linear() {
    let scrgb = ImageDescription::windows_scrgb();
    assert_eq!(scrgb.kind(), DescriptionKind::WindowsScrgb);
    assert_eq!(scrgb.tf(), Tf::ExtLinear);
    assert_eq!(scrgb.primaries(), Primaries::BT709);
    assert_eq!(scrgb.named_primaries(), Some(NamedPrimaries::Srgb));
    assert_luminances(scrgb.luminance(), [0.0, 80.0, 203.0], "scRGB");
    let l = scrgb.luminance();
    assert!(near(
        scrgb.tf().relative(1.0, &l),
        0.39408866995073893,
        1e-12
    ));
    assert!(near(scrgb.tf().relative(2.5375, &l), 1.0, 1e-12));
    assert!(near(
        scrgb.tf().relative(125.0, &l),
        49.26108374384236,
        1e-12
    ));
    let general = ImageDescription::parametric(params(Tf::ExtLinear)).unwrap();
    assert_luminances(general.luminance(), [0.2, 80.0, 80.0], "general");
    assert_ne!(scrgb.key(), general.key());
    // Even a parametric set with scRGB's numbers is another description: its content peak
    // is its own maximum, not scRGB's 125.0.
    let lookalike = ImageDescription::parametric(ParametricParams {
        luminances: Some(luminances(0.0, 80.0, 203.0)),
        ..params(Tf::ExtLinear)
    })
    .unwrap();
    assert_ne!(scrgb.key(), lookalike.key());
    assert!(near(lookalike.headroom(), 80.0 / 203.0, 1e-12));
}

/// CM:601-620: Windows-BT.2100 is PQ on BT.2020 with the reference white 203 cd/m².
#[test]
fn windows_bt2100_is_pq_on_bt2020() {
    let d = ImageDescription::windows_bt2100();
    assert_eq!(d.kind(), DescriptionKind::WindowsBt2100);
    assert_eq!(d.tf(), Tf::St2084Pq);
    assert_eq!(d.primaries(), Primaries::BT2020);
    assert_eq!(d.named_primaries(), Some(NamedPrimaries::Bt2020));
    assert_luminances(d.luminance(), [0.005, 10000.005, 203.0], "BT.2100");
    assert_eq!(d.mastering_primaries(), None);
    assert_eq!(d.max_cll(), None);
    assert_ne!(d.key(), ImageDescription::windows_scrgb().key());
}

/// m5b-tables 4.5.3 (T2, reading B): headroom = (content peak − L_B) / (L_ref − L_B), the
/// content peak taken from max_cll, then the mastering max, then the primary max.
#[test]
fn headroom_follows_the_content_peak() {
    let pq = |p: ParametricParams| ImageDescription::parametric(p).unwrap().headroom();
    let table = [
        (
            ImageDescription::parametric(params(Tf::Gamma22))
                .unwrap()
                .headroom(),
            1.0,
        ),
        (
            ImageDescription::parametric(ParametricParams {
                luminances: Some(luminances(0.2, 400.0, 200.0)),
                ..params(Tf::Gamma22)
            })
            .unwrap()
            .headroom(),
            2.001001001001001,
        ),
        (
            ImageDescription::parametric(params(Tf::Bt1886))
                .unwrap()
                .headroom(),
            1.0,
        ),
        (
            ImageDescription::windows_scrgb().headroom(),
            49.26108374384236,
        ),
        (pq(params(Tf::St2084Pq)), 49.26229710091381),
        (
            pq(ParametricParams {
                mastering_luminance: Some(mastering(0.005, 1000.0)),
                ..params(Tf::St2084Pq)
            }),
            4.926205078942831,
        ),
        (
            pq(ParametricParams {
                mastering_luminance: Some(mastering(0.005, 1000.0)),
                max_cll: Some(nits(4000.0)),
                ..params(Tf::St2084Pq)
            }),
            19.704894209216977,
        ),
        (
            pq(ParametricParams {
                luminances: Some(luminances(0.005, 0.0, 100.0)),
                ..params(Tf::St2084Pq)
            }),
            100.0050002500125,
        ),
    ];
    for (i, (got, expected)) in table.into_iter().enumerate() {
        assert!(near(got, expected, 1e-12), "row {i}: {got} vs {expected}");
    }
}

/// m5b-tables 4.5.2 (T1, column B): the hand values of the per-function table, through the
/// description's own luminances.
#[test]
fn the_hand_values_of_the_luminance_table() {
    let rel = |d: &ImageDescription, e: f64| d.tf().relative(e, &d.luminance());
    let gamma22 = ImageDescription::parametric(ParametricParams {
        luminances: Some(luminances(0.2, 400.0, 200.0)),
        ..params(Tf::Gamma22)
    })
    .unwrap();
    assert!(near(rel(&gamma22, 1.0), 2.001001001001001, 1e-12));
    assert!(near(rel(&gamma22, 0.729574097217845), 1.0, 1e-12));
    assert_eq!(rel(&gamma22, 0.0), 0.0);
    let bt1886 = ImageDescription::parametric(params(Tf::Bt1886)).unwrap();
    assert!(rel(&bt1886, 0.0).abs() < 1e-15);
    assert!(near(rel(&bt1886, 1.0), 1.0, 1e-12));
    assert!(near(rel(&bt1886, 0.5), 0.19932920582120234, 1e-12));
    let pq = ImageDescription::parametric(params(Tf::St2084Pq)).unwrap();
    assert!(near(rel(&pq, 0.5806863065825558), 1.0, 1e-9));
    assert!(near(rel(&pq, 0.7518265511979976), 4.926205078942831, 1e-9));
    assert!(near(rel(&pq, 1.0), 49.26229710091381, 1e-12));
    let compound = ImageDescription::parametric(params(Tf::CompoundPower24)).unwrap();
    assert!(near(rel(&compound, 0.04045), 0.0031308072830676823, 1e-12));
}

/// m5b-tables 4.5.5 and 1.4 (J-2347): the HDR output's description is PQ with 0 / 10000 /
/// sdr_white, so today's encode (blend 1.0 = sdr_white) is the inverse of reading B; at
/// 80 / 203 / 300 cd/m² the white is PQ 0.48586 / 0.58069 / 0.62186 (codes 497 / 594 / 636).
#[test]
fn the_hdr_output_encode_inverts_reading_b() {
    for (sdr_white, pq, code) in [
        (80.0, 0.4858568, 497),
        (203.0, 0.5806889, 594),
        (300.0, 0.6218628, 636),
    ] {
        let output = OutputColor::Hdr10 {
            reference_white: nits(sdr_white),
            display: DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(400.0),
                min: nits(0.05),
            },
        };
        let [white, ..] = output.encode_plan().apply([1.0; 3]);
        assert!((white - pq).abs() < 5e-7, "{sdr_white}: {white}");
        assert_eq!((white * 1023.0).round() as u32, code);
        let description = ImageDescription::parametric(ParametricParams {
            luminances: Some(luminances(0.0, 10000.0, sdr_white)),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            ..params(Tf::St2084Pq)
        })
        .unwrap();
        let l = description.luminance();
        assert!(
            near(Tf::St2084Pq.relative(white, &l), 1.0, 1e-10),
            "{sdr_white}"
        );
        assert!(near(Tf::St2084Pq.relative(0.0, &l), 0.0, 1e-12));
    }
}

/// CP-M5b-1 H2-3: a luminance whose key (whole 1e-4 cd/m²) would not fit an i64 is refused
/// (`KeyValueOutOfRange`, the `invalid_luminance` protocol error), so that two different
/// values never share a key. Wayland's uints (at most 4.29e9 cd/m²) cannot reach it; the
/// public API can.
#[test]
fn a_luminance_beyond_the_keys_range_is_refused() {
    let beyond = 1e15;
    let cases = [
        (
            "max_cll",
            ParametricParams {
                max_cll: Some(nits(beyond)),
                ..params(Tf::Gamma22)
            },
        ),
        (
            "max_fall",
            ParametricParams {
                max_fall: Some(nits(beyond)),
                max_cll: Some(nits(2.0 * beyond)),
                ..params(Tf::Gamma22)
            },
        ),
        (
            "the maximum",
            ParametricParams {
                luminances: Some(luminances(0.2, beyond, 80.0)),
                ..params(Tf::Gamma22)
            },
        ),
        (
            "the reference white",
            ParametricParams {
                luminances: Some(luminances(0.2, 80.0, beyond)),
                ..params(Tf::St2084Pq)
            },
        ),
        (
            "the mastering maximum",
            ParametricParams {
                mastering_luminance: Some(mastering(0.1, beyond)),
                ..params(Tf::Gamma22)
            },
        ),
    ];
    for (what, p) in cases {
        assert!(
            matches!(
                ImageDescription::parametric(p),
                Err(DescriptionError::KeyValueOutOfRange { .. })
            ),
            "{what}: {:?}",
            ImageDescription::parametric(p)
        );
    }
    // st2084_pq ignores the maximum it was given (CM:1233-1234): nothing to key.
    assert!(
        ImageDescription::parametric(ParametricParams {
            luminances: Some(luminances(0.0, beyond, 203.0)),
            ..params(Tf::St2084Pq)
        })
        .is_ok()
    );
    // Inside the range, different values keep different keys.
    let key = |cll: f64| {
        ImageDescription::parametric(ParametricParams {
            max_cll: Some(nits(cll)),
            ..params(Tf::Gamma22)
        })
        .unwrap()
        .key()
    };
    assert_ne!(key(9e14), key(8e14));
}
