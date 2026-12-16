// SPDX-License-Identifier: GPL-3.0-or-later
//! M5b K5: the adaptation to an output (ADR-029 decisions 10 and 11): the closed-form
//! `ToneCurve`, the gamut map, `OutputAdapt::for_window` and its stage, and the capture's
//! `OutputColor::SdrToneMapped`. Golden values computed outside the crate are in goldens.rs;
//! the tables of m5b-tables 4.6 are pinned there too.

use koke_color::blend_models::RefWhiteExtended;
use koke_color::metrics::{Ictcp, hue_shift};
use koke_color::{
    AdaptKind, AdaptStage, AdaptTarget, BlendSpace, BufferFormat, ColorError, DisplayLuminance,
    ImageDescription, Luminances, NamedPrimaries, Nits, OutputAdapt, OutputColor, ParametricParams,
    Primaries, PrimariesParam, Representation, SurfaceColorState, SurfaceDecode, TargetGamut, Tf,
    ToneCurve, TransferFunction, rgb_to_rgb,
};
use proptest::prelude::*;

fn nits(v: f64) -> Nits {
    Nits::new(v).unwrap()
}

fn near(actual: f64, expected: f64, tol: f64) -> bool {
    (actual - expected).abs() <= tol * expected.abs().max(1.0)
}

fn hdr(peak: f64) -> OutputColor {
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(peak),
            max_frame_average: nits(peak.min(400.0)),
            min: nits(0.005),
        },
    }
}

fn target(color: OutputColor) -> AdaptTarget {
    color.adapt_target().unwrap()
}

fn params(tf: Tf, primaries: NamedPrimaries) -> ParametricParams {
    ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(primaries)),
        ..Default::default()
    }
}

fn surface(description: Option<ImageDescription>, format: BufferFormat) -> SurfaceDecode {
    SurfaceDecode::from_state(&SurfaceColorState {
        description,
        representation: Representation::default(),
        format,
    })
    .unwrap()
}

fn pq_surface(max_cll: Option<f64>) -> SurfaceDecode {
    let description = ImageDescription::parametric(ParametricParams {
        max_cll: max_cll.map(nits),
        ..params(Tf::St2084Pq, NamedPrimaries::Bt2020)
    })
    .unwrap();
    surface(Some(description), BufferFormat::Unorm10Rgb)
}

fn untagged() -> SurfaceDecode {
    surface(None, BufferFormat::Unorm8Rgb)
}

fn identity() -> SurfaceDecode {
    let d = ImageDescription::parametric(params(Tf::Gamma22, NamedPrimaries::Srgb)).unwrap();
    surface(Some(d), BufferFormat::Unorm8Rgb)
}

/// The identity whose description declares a peak (CP-M5b-2's I2-1): max_cll does not make
/// the decode leave the identity, and its declared headroom is not counted (J-2584).
fn identity_with_max_cll(max_cll: Option<f64>) -> SurfaceDecode {
    let d = ImageDescription::parametric(ParametricParams {
        max_cll: max_cll.map(nits),
        ..params(Tf::Gamma22, NamedPrimaries::Srgb)
    })
    .unwrap();
    surface(Some(d), BufferFormat::Unorm8Rgb)
}

/// The default compound_power_2_4 BT.709 description on UNORM8: managed, headroom 1.
fn compound_power() -> SurfaceDecode {
    let d =
        ImageDescription::parametric(params(Tf::CompoundPower24, NamedPrimaries::Srgb)).unwrap();
    surface(Some(d), BufferFormat::Unorm8Rgb)
}

// ---------------------------------------------------------------- the curve (T5)

/// m5b-plan 4.6's hand values.
#[test]
fn the_curve_has_the_plans_hand_values() {
    let sdr = ToneCurve::new(1.0).unwrap();
    assert_eq!(sdr.knee(), 0.8);
    assert_eq!(sdr.apply(0.8), 0.8);
    assert!(near(sdr.apply(1.0), 0.9, 1e-15));
    assert!(near(sdr.apply(2.0), 0.9714285714285714, 1e-15));
    assert!(near(sdr.apply(4.926), 0.9908, 1e-4));
    let hdr = ToneCurve::new(1000.0 / 203.0).unwrap();
    let cd = |m: f64| hdr.apply(m / 203.0) * 203.0;
    assert!(near(cd(800.0), 800.0, 1e-12));
    assert!(near(cd(1000.0), 900.0, 1e-12));
    assert!(near(cd(4000.0), 988.2, 1e-4));
    assert!(near(cd(10000.0), 995.7, 1e-4));
}

#[test]
fn the_curves_limit_is_a_finite_positive_ratio() {
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            matches!(ToneCurve::new(bad), Err(ColorError::InvalidLimit(_))),
            "{bad}"
        );
    }
    assert_eq!(ToneCurve::new(2.0).unwrap().limit(), 2.0);
}

/// m5b-plan 2.1 の 6: NaN and ±∞ are 0.
#[test]
fn the_curve_reads_non_finite_values_as_zero() {
    let c = ToneCurve::new(1.0).unwrap();
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(c.apply(x), 0.0, "{x}");
    }
    assert_eq!(c.ratio(0.0), 1.0);
    assert_eq!(c.ratio(-1.0), 1.0);
}

/// The largest linear light the blend space holds: 65504 decoded.
fn max_linear() -> f64 {
    TransferFunction::Gamma22.decode(BlendSpace::MAX_HEADROOM)
}

proptest! {
    /// m5b-plan 2.1 の 6 and 4.6: identity below the knee, monotone, C1 at the knee, and below
    /// the limit for every value the blend space holds (m5b-tables 4.6.1: f64 only).
    #[test]
    fn the_curve_is_monotone_c1_and_below_its_limit(
        limit in 0.05f64..60.0,
        a in 0.0f64..1.0,
        b in 0.0f64..1.0,
    ) {
        let c = ToneCurve::new(limit).unwrap();
        let k = c.knee();
        prop_assert!(near(k, 0.8 * limit, 1e-15));
        let x = a * k;
        prop_assert_eq!(c.apply(x), x);
        // Spread a and b over [0, max_linear] on a log scale above the knee.
        let at = |t: f64| k * (max_linear() / k).powf(t);
        let (lo, hi) = (at(a.min(b)), at(a.max(b)));
        prop_assert!(c.apply(lo) <= c.apply(hi), "{lo} {hi}");
        prop_assert!(c.apply(hi) < limit, "{hi} → {}", c.apply(hi));
        let eps = k * 1e-7;
        let slope = (c.apply(k + eps) - c.apply(k)) / eps;
        prop_assert!((slope - 1.0).abs() < 1e-6, "{slope}");
    }
}

#[test]
fn the_curve_stays_below_its_limit_at_the_blend_spaces_largest_value() {
    for limit in [1.0, 1000.0 / 203.0, 10000.0 / 203.0] {
        let c = ToneCurve::new(limit).unwrap();
        assert!(c.apply(max_linear()) < limit, "{limit}");
        assert!(c.apply(65504.0) < limit, "{limit}");
    }
}

// ---------------------------------------------------------------- the targets

#[test]
fn each_output_color_has_its_target() {
    let sdr = target(OutputColor::Sdr);
    assert_eq!((sdr.limit(), sdr.gamut()), (1.0, TargetGamut::Bt709));
    assert_eq!(sdr, AdaptTarget::sdr());
    let h = target(hdr(1000.0));
    assert!(near(h.limit(), 1000.0 / 203.0, 1e-15));
    assert_eq!(h.gamut(), TargetGamut::Bt2020);
    let capture = target(OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    });
    assert_eq!(capture, AdaptTarget::sdr());
    assert!(matches!(
        hdr(0.0).adapt_target(),
        Err(ColorError::InvalidLimit(_))
    ));
    assert_eq!(TargetGamut::Bt709.primaries(), Primaries::BT709);
    assert_eq!(TargetGamut::Bt2020.primaries(), Primaries::BT2020);
}

// ---------------------------------------------------------------- the window's kind

/// ADR-029 decision 10 (CP-M5b-0's J-2358): the curve when the window's headroom is above
/// the target's limit; otherwise the clamp, unless every surface is untagged or the identity
/// (whose pixels cannot leave the target: the identity invariant comes first).
#[test]
fn the_window_kind_table() {
    let sdr = target(OutputColor::Sdr);
    let hdr1000 = target(hdr(1000.0));
    let dim = AdaptTarget::new(80.0 / 203.0, TargetGamut::Bt2020).unwrap();
    let fp16_identity = surface(
        Some(ImageDescription::parametric(params(Tf::Gamma22, NamedPrimaries::Srgb)).unwrap()),
        BufferFormat::Float16Rgb,
    );
    let headroom2 = surface(
        Some(
            ImageDescription::parametric(ParametricParams {
                luminances: Some(Luminances::new(nits(0.2), nits(400.0), nits(200.0)).unwrap()),
                ..params(Tf::Gamma22, NamedPrimaries::Srgb)
            })
            .unwrap(),
        ),
        BufferFormat::Unorm8Rgb,
    );
    let scrgb = surface(
        Some(ImageDescription::windows_scrgb()),
        BufferFormat::Float16Rgb,
    );
    let rows: Vec<(&str, AdaptTarget, Vec<SurfaceDecode>, AdaptKind)> = vec![
        ("no surface", sdr, vec![], AdaptKind::None),
        ("untagged", sdr, vec![untagged()], AdaptKind::None),
        ("untagged, HDR", hdr1000, vec![untagged()], AdaptKind::None),
        (
            "untagged, limit below 1",
            dim,
            vec![untagged()],
            AdaptKind::None,
        ),
        (
            "identity, limit below 1",
            dim,
            vec![identity()],
            AdaptKind::None,
        ),
        (
            "untagged FP16",
            sdr,
            vec![surface(None, BufferFormat::Float16Rgb)],
            AdaptKind::None,
        ),
        (
            "identity FP16 (J-2358)",
            sdr,
            vec![fp16_identity],
            AdaptKind::ClampOnly,
        ),
        ("headroom 2 on SDR", sdr, vec![headroom2], AdaptKind::Curve),
        (
            "headroom 2 on HDR 1000",
            hdr1000,
            vec![headroom2],
            AdaptKind::ClampOnly,
        ),
        ("PQ on SDR", sdr, vec![pq_surface(None)], AdaptKind::Curve),
        (
            "PQ on HDR 1000",
            hdr1000,
            vec![pq_surface(None)],
            AdaptKind::Curve,
        ),
        (
            "PQ mastered at the display's peak (the slack of reading B)",
            hdr1000,
            vec![pq_surface(Some(1000.0))],
            AdaptKind::ClampOnly,
        ),
        (
            "PQ with max_cll 1100 on HDR 1000",
            hdr1000,
            vec![pq_surface(Some(1100.0))],
            AdaptKind::Curve,
        ),
        ("scRGB on SDR", sdr, vec![scrgb], AdaptKind::Curve),
        (
            "mpv: PQ video and an untagged OSD",
            sdr,
            vec![pq_surface(None), untagged()],
            AdaptKind::Curve,
        ),
        (
            "an identity surface beside a managed one",
            hdr1000,
            vec![identity(), headroom2],
            AdaptKind::ClampOnly,
        ),
        (
            "an identity surface with max_cll 400 beside compound_power_2_4 (I2-1)",
            sdr,
            vec![identity_with_max_cll(Some(400.0)), compound_power()],
            AdaptKind::ClampOnly,
        ),
        (
            "an identity surface with max_cll 400 alone",
            sdr,
            vec![identity_with_max_cll(Some(400.0))],
            AdaptKind::None,
        ),
    ];
    for (what, target, surfaces, kind) in rows {
        let adapt = OutputAdapt::for_window(target, &surfaces);
        assert_eq!(adapt.kind(), kind, "{what}");
        assert_eq!(adapt.target(), target, "{what}");
    }
}

/// J-2584 (CP-M5b-2's I2-1): an identity surface's declared peak does not choose the curve
/// for its window, alone or beside a managed surface: the kind and the white are those of
/// the identity without max_cll.
#[test]
fn an_identity_surfaces_declared_peak_is_not_counted() {
    let sdr = target(OutputColor::Sdr);
    let white = [1.0, 1.0, 1.0, 1.0];
    for (what, with_managed) in [("alone", false), ("beside compound_power_2_4", true)] {
        let window = |max_cll: Option<f64>| {
            let mut surfaces = vec![identity_with_max_cll(max_cll)];
            if with_managed {
                surfaces.push(compound_power());
            }
            OutputAdapt::for_window(sdr, &surfaces)
        };
        let reference = window(None);
        for max_cll in [Some(400.0), Some(10000.0)] {
            let adapt = window(max_cll);
            assert_eq!(adapt.kind(), reference.kind(), "{what} {max_cll:?}");
            assert_eq!(
                adapt.apply(white),
                reference.apply(white),
                "{what} {max_cll:?}"
            );
        }
    }
}

/// CP-M5b-0 D-2 (ADR-029 decision 10): the curve is not linear, so it is applied once after
/// the window's surfaces are composited. Blend gray 2.0 at α 0.5 over black on SDR: 8-bit
/// 127 when adapted first, 243 when composited first.
#[test]
fn the_curve_is_applied_after_the_windows_composite() {
    let curve = OutputAdapt::for_window(target(OutputColor::Sdr), &[pq_surface(None)]);
    assert_eq!(curve.kind(), AdaptKind::Curve);
    let code = |v: f64| (v * 255.0).round();
    // The top surface, premultiplied: blend 2.0 at α 0.5.
    let top = [1.0, 1.0, 1.0, 0.5];
    let adapted_top = curve.apply(top);
    let adapt_first = adapted_top[0] + (1.0 - adapted_top[3]) * 0.0;
    let composite = [top[0] + (1.0 - top[3]) * 0.0; 3];
    let composite_first = curve.apply([composite[0], composite[1], composite[2], 1.0])[0];
    assert_eq!(code(adapt_first), 127.0);
    assert_eq!(code(composite_first), 243.0);
    assert_eq!(curve.stage(1), AdaptStage::PerSurface);
    assert_eq!(curve.stage(2), AdaptStage::AfterComposite);
    let clamp = OutputAdapt::for_window(target(hdr(1000.0)), &[pq_surface(Some(1000.0))]);
    assert_eq!(clamp.stage(3), AdaptStage::PerSurface);
    let none = OutputAdapt::for_window(target(OutputColor::Sdr), &[untagged()]);
    assert_eq!(none.stage(2), AdaptStage::PerSurface);
}

// ---------------------------------------------------------------- the adaptation

/// None changes nothing; in the target's gamut and below the knee, the clamp and the curve
/// change nothing either (m5b-plan 3 の 20: the identity inside the gamut).
#[test]
fn inside_the_gamut_and_below_the_knee_nothing_changes() {
    let none = OutputAdapt::for_window(target(OutputColor::Sdr), &[untagged()]);
    let odd = [0.7, 2.0, -0.3, 0.5];
    assert_eq!(none.apply(odd), odd);
    for color in [OutputColor::Sdr, hdr(1000.0)] {
        for surfaces in [vec![pq_surface(None)], vec![pq_surface(Some(203.0))]] {
            let adapt = OutputAdapt::for_window(target(color), &surfaces);
            for pixel in [
                [0.5, 0.4, 0.3, 1.0],
                [0.25, 0.2, 0.15, 0.5],
                [0.0, 0.0, 0.0, 1.0],
            ] {
                let out = adapt.apply(pixel);
                for i in 0..4 {
                    assert!(
                        near(out[i], pixel[i], 1e-12),
                        "{color:?} {pixel:?} → {out:?}"
                    );
                }
            }
        }
    }
    let curve = OutputAdapt::for_window(target(OutputColor::Sdr), &[pq_surface(None)]);
    assert_eq!(curve.apply([0.3, 0.2, 0.1, 0.0]), [0.0; 4]);
}

fn to_linear(blend: [f64; 3]) -> [f64; 3] {
    blend.map(|v| TransferFunction::Gamma22.decode(v))
}

fn bt709_to(gamut: TargetGamut) -> koke_color::Mat3 {
    rgb_to_rgb(&Primaries::BT709, &gamut.primaries()).unwrap()
}

/// The xy chromaticity's angle around D65: what the ratio and the gamut map keep.
fn xy_angle(linear709: [f64; 3]) -> Option<f64> {
    let xyz = koke_color::Mat3([
        [0.4123907992659595, 0.357584339383878, 0.1804807884018343],
        [0.21263900587151036, 0.715168678767756, 0.07219231536073371],
        [0.01933081871559185, 0.11919477979462598, 0.9505321522496606],
    ])
    .apply(linear709);
    let sum: f64 = xyz.iter().sum();
    if sum <= 1e-9 {
        return None;
    }
    let (x, y) = (xyz[0] / sum - 0.3127, xyz[1] / sum - 0.3290);
    (x.hypot(y) > 1e-6).then(|| y.atan2(x))
}

proptest! {
    /// ADR-029 decisions 10 and 11: for any finite pixel the result is in the target's gamut
    /// and under its limit, and the xy hue around the white is kept.
    #[test]
    fn the_adaptation_lands_in_the_target_and_keeps_the_hue(
        rgb in prop::array::uniform3(-3.0f64..8.0),
        alpha in 0.01f64..1.0,
        hdr_target in any::<bool>(),
        curve in any::<bool>(),
    ) {
        let color = if hdr_target { hdr(1000.0) } else { OutputColor::Sdr };
        let surfaces = if curve { vec![pq_surface(None)] } else { vec![pq_surface(Some(100.0)), identity()] };
        let target = target(color);
        let adapt = OutputAdapt::for_window(target, &surfaces);
        prop_assert_eq!(adapt.kind(), if curve { AdaptKind::Curve } else { AdaptKind::ClampOnly });
        let pixel = [rgb[0] * alpha, rgb[1] * alpha, rgb[2] * alpha, alpha];
        let out = adapt.apply(pixel);
        prop_assert!(near(out[3], alpha, 1e-15));
        let straight = to_linear([out[0] / alpha, out[1] / alpha, out[2] / alpha]);
        let in_target = bt709_to(target.gamut()).apply(straight);
        for v in in_target {
            prop_assert!(v >= -1e-9 && v <= target.limit() * (1.0 + 1e-9), "{pixel:?} → {in_target:?}");
        }
        if let (Some(before), Some(after)) = (xy_angle(to_linear(rgb)), xy_angle(straight)) {
            let turn = (after - before).rem_euclid(std::f64::consts::TAU);
            let turn = turn.min(std::f64::consts::TAU - turn);
            prop_assert!(turn < 1e-6, "{rgb:?}: {before} → {after}");
        }
    }
}

// ---------------------------------------------------------------- three uses, one curve

/// m5b-plan 4.6 and ADR-029 decision 10: the capture, the HDR output and the SDR output
/// run the same function: equal inputs give equal values.
#[test]
fn the_three_uses_run_the_same_function() {
    let capture = OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    }
    .encode_plan();
    let sdr = OutputAdapt::for_window(target(OutputColor::Sdr), &[pq_surface(None)]);
    for blend in [
        [1.0, 1.0, 1.0],
        [5.87, 0.2, -0.4],
        [0.5, 0.4, 0.3],
        [2.5, 2.5, 2.5],
        [-0.5, 1.2, 0.1],
    ] {
        let windowed = sdr.apply([blend[0], blend[1], blend[2], 1.0]);
        assert_eq!(
            capture.apply(blend),
            [windowed[0], windowed[1], windowed[2]],
            "{blend:?}"
        );
    }
    assert_eq!(capture.tone_curve(), Some(ToneCurve::new(1.0).unwrap()));
    // The HDR output's window runs the curve of its own limit: 1000 cd/m² gray to 900.
    let h = OutputAdapt::for_window(target(hdr(1000.0)), &[pq_surface(None)]);
    let gray = TransferFunction::Gamma22.encode(1000.0 / 203.0);
    let out = h.apply([gray, gray, gray, 1.0]);
    assert!(
        near(
            TransferFunction::Gamma22.decode(out[0]) * 203.0,
            900.0,
            1e-9
        ),
        "{out:?}"
    );
    assert_eq!(
        h.target().curve().apply(1000.0 / 203.0),
        ToneCurve::new(1000.0 / 203.0)
            .unwrap()
            .apply(1000.0 / 203.0)
    );
}

/// ADR-029 decision 25: the capture's tone-mapped encode drops SDR white to linear 0.9,
/// 8-bit 243; it passes no code value through and has no inverse.
#[test]
fn the_tone_mapped_capture_encode() {
    let plan = OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: DisplayLuminance {
            peak: nits(600.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    }
    .encode_plan();
    let white = plan.apply([1.0; 3]);
    assert!(near(white[0], 0.9532375475512688, 1e-12), "{white:?}");
    assert_eq!((white[0] * 255.0).round(), 243.0);
    // Below the knee the curve is the identity; the round trip through linear light and
    // BT.2020 is all that moves a value.
    for v in [0.0, 0.25, 0.5, 0.9] {
        let out = plan.apply([v; 3]);
        assert!(out.iter().all(|&o| near(o, v, 1e-12)), "{v} → {out:?}");
    }
    assert!(!plan.code_values_pass_through());
    assert!(!plan.blends_in_code_space());
    assert_eq!(plan.pq(), None);
    assert_eq!(plan.invert([0.5; 3]), Err(ColorError::NotOneToOne));
    // Highlights roll off and keep their order; nothing leaves [0, 1].
    let grays: Vec<f64> = [0.9, 1.0, 1.5, 2.0, 3.0, 5.88, 100.0, 65504.0]
        .iter()
        .map(|&v| plan.apply([v; 3])[0])
        .collect();
    assert!(grays.windows(2).all(|w| w[0] < w[1]), "{grays:?}");
    assert!(grays.iter().all(|&v| v < 1.0));
    for blend in [[f64::NAN, -1.0, 7.0], [-65504.0, 65504.0, 0.0]] {
        let out = plan.apply(blend);
        assert!(
            out.iter().all(|v| (0.0..=1.0).contains(v)),
            "{blend:?} → {out:?}"
        );
    }
    // The SDR and PQ plans have no curve.
    assert_eq!(OutputColor::Sdr.encode_plan().tone_curve(), None);
    assert_eq!(hdr(1000.0).encode_plan().tone_curve(), None);
}

/// J-3043: a wide-gamut SDR window's capture, encoded from its layer (its decoded values),
/// is SDR's encode after the window's own adaptation toward SDR (the clamp at SDR white on
/// BT.2020's maxRGB and the gamut map into BT.709: `AdaptKind::ClampOnly`), so that it shows
/// what an SDR output shows of the window: BT.2020's primaries are mapped where SDR's encode
/// clips them channel by channel, a light past SDR white is clamped keeping its hue, and the
/// colors inside BT.709 under SDR white are SDR's. It has no curve and no inverse.
#[test]
fn the_gamut_mapped_capture_encode_is_an_sdr_outputs_picture_of_a_clamped_window() {
    let wide = surface(
        Some(ImageDescription::parametric(params(Tf::Gamma22, NamedPrimaries::Bt2020)).unwrap()),
        BufferFormat::Unorm8Rgb,
    );
    let window = OutputAdapt::for_window(target(OutputColor::Sdr), &[wide]);
    assert_eq!(window.kind(), AdaptKind::ClampOnly);
    let plan = koke_color::EncodePlan::sdr_gamut_mapped();
    let sdr = OutputColor::Sdr.encode_plan();
    let red = wide.apply([1.0, 0.0, 0.0, 1.0]);
    let red = [red[0], red[1], red[2]];
    let bright = [1.5, 0.75, 0.25];
    for blend in [
        red,
        bright,
        [1.0; 3],
        [0.5, 0.4, 0.3],
        [0.0; 3],
        [-0.25, 0.5, 1.25],
    ] {
        let shown = window.apply([blend[0], blend[1], blend[2], 1.0]);
        let shown = [shown[0], shown[1], shown[2]].map(|v| v.clamp(0.0, 1.0));
        let encoded = plan.apply(blend);
        assert!(
            encoded.iter().zip(shown).all(|(e, s)| near(*e, s, 1e-12)),
            "{blend:?}: {encoded:?}, the output shows {shown:?}"
        );
    }
    let codes = |plan: &koke_color::EncodePlan, v| plan.apply(v).map(|c| (c * 255.0).round());
    assert_ne!(codes(&plan, red), codes(&sdr, red), "BT.2020's red mapped");
    assert_ne!(codes(&plan, bright), codes(&sdr, bright), "the hue kept");
    for inside in [[1.0; 3], [0.5, 0.4, 0.3], [0.0; 3]] {
        assert_eq!(codes(&plan, inside), codes(&sdr, inside), "{inside:?}");
    }
    assert_eq!(plan.tone_curve(), None);
    assert!(!plan.code_values_pass_through());
    assert!(!plan.blends_in_code_space());
    assert_eq!(plan.pq(), None);
    assert_eq!(plan.invert([0.5; 3]), Err(ColorError::NotOneToOne));
}

// ---------------------------------------------------------------- ADR-004's G-B3, again

const OVERLAYS: [(&str, f64); 3] = [("black", 0.0), ("gray 50 %", 0.5), ("white", 1.0)];
const HIGHLIGHTS: [(&str, [f64; 3]); 2] = [("red", [1.0, 0.0, 0.0]), ("green", [0.0, 1.0, 0.0])];
const ALPHAS: [f64; 4] = [0.0, 0.25, 0.5, 0.75];

fn monotone(sequence: &[f64]) -> bool {
    let rising = sequence.windows(2).all(|w| w[1] >= w[0] - 1e-9);
    let falling = sequence.windows(2).all(|w| w[1] <= w[0] + 1e-9);
    rising || falling
}

/// The light a pixel of blend values shows on `color`, as linear BT.2020 in cd/m².
fn shown(color: OutputColor, blend: [f64; 3]) -> [f64; 3] {
    let to_2020 = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap();
    match color {
        OutputColor::Hdr10 { .. } => color
            .encode_plan()
            .apply(blend)
            .map(|v| TransferFunction::Pq.decode(v) * 10000.0),
        _ => to_2020.apply(to_linear(color.encode_plan().apply(blend)).map(|v| v * 203.0)),
    }
}

/// The hue sequences (α of [`ALPHAS`]) of every neutral overlay over every BT.2020
/// highlight, composited in the blend space and adapted after the composite (ADR-029
/// decision 10) when `adapt` says so, on `color`.
fn g_b3_sequences(color: OutputColor, adapt: bool) -> Vec<(String, Vec<f64>)> {
    let model = RefWhiteExtended::new(nits(203.0));
    let window = OutputAdapt::for_window(target(color), &[pq_surface(None)]);
    let mut out = Vec::new();
    for (highlight, unit) in HIGHLIGHTS {
        for level in [1000.0, 4000.0] {
            for (overlay, code) in OVERLAYS {
                let bottom = unit.map(|v| v * level);
                let top = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020)
                    .unwrap()
                    .apply([TransferFunction::Gamma22.decode(code) * 203.0; 3]);
                let light = |alpha: f64| {
                    let blend = model.blend(bottom, top, alpha);
                    let blend = if adapt {
                        let a = window.apply([blend[0], blend[1], blend[2], 1.0]);
                        [a[0], a[1], a[2]]
                    } else {
                        blend
                    };
                    Ictcp::from_bt2020_nits(shown(color, blend))
                };
                let before = light(0.0);
                let sequence = ALPHAS
                    .iter()
                    .map(|&alpha| hue_shift(&before, &light(alpha)))
                    .collect();
                out.push((format!("{overlay} over {highlight} {level}"), sequence));
            }
        }
    }
    out
}

/// m5b-plan 12 の 4 (a): G-B3's sequences again, now with the adaptation. Without it (M1b's
/// HDR10 output) 8 of the 12 sequences are not monotone (ADR-004's record, white over red
/// 1000 cd/m² 0, +1.39, −6.31, −26.66°). The curve after the composite does not repair the
/// blend space's weakness: 7 on a 1000 cd/m² output (white over red 1000 still turns
/// −26.50°), 4 on SDR, where the gamut map turns bright gray over green by up to −12.56°.
/// The numbers are in ADR-004's M5b addendum; this test guards them.
#[test]
fn g_b3_with_the_adaptation() {
    let raw = g_b3_sequences(hdr(10000.0), false);
    let white_over_red = &raw[2].1;
    assert_eq!(raw[2].0, "white over red 1000");
    for (got, expected) in white_over_red.iter().zip([0.0, 1.39, -6.31, -26.66]) {
        assert!((got - expected).abs() < 0.01, "{white_over_red:?}");
    }
    let count =
        |sequences: &[(String, Vec<f64>)]| sequences.iter().filter(|(_, s)| !monotone(s)).count();
    let hdr_adapted = g_b3_sequences(hdr(1000.0), true);
    let sdr_adapted = g_b3_sequences(OutputColor::Sdr, true);
    let report = |name: &str, s: &[(String, Vec<f64>)]| {
        for (what, sequence) in s {
            println!("{name}: {what}: {sequence:.2?}");
        }
    };
    report("raw", &raw);
    report("HDR 1000", &hdr_adapted);
    report("SDR", &sdr_adapted);
    assert_eq!(count(&raw), 8);
    // The guard of ADR-004 decision 7's form: the record may not get worse.
    assert!(
        count(&hdr_adapted) <= G_B3_NON_MONOTONE_HDR_1000,
        "{}",
        count(&hdr_adapted)
    );
    assert!(
        count(&sdr_adapted) <= G_B3_NON_MONOTONE_SDR,
        "{}",
        count(&sdr_adapted)
    );
    let worst = |s: &[(String, Vec<f64>)]| {
        s.iter()
            .flat_map(|(_, v)| v.iter())
            .fold(0.0f64, |m, v| m.max(v.abs()))
    };
    assert!(
        worst(&hdr_adapted) <= G_B3_WORST_HDR_1000 + 0.01,
        "{}",
        worst(&hdr_adapted)
    );
    assert!(
        worst(&sdr_adapted) <= G_B3_WORST_SDR + 0.01,
        "{}",
        worst(&sdr_adapted)
    );
}

/// The record of K5 (ADR-004's M5b addendum): non-monotone sequences of the 12, and the
/// largest hue shift, in degrees.
const G_B3_NON_MONOTONE_HDR_1000: usize = 7;
const G_B3_NON_MONOTONE_SDR: usize = 4;
const G_B3_WORST_HDR_1000: f64 = 26.50;
const G_B3_WORST_SDR: f64 = 12.56;

// ---------------------------------------------------------------- what tells two apart

/// What kokewm-core's element commits take of an adaptation (its judgment-log 146.1): its
/// kind, its limit's bits and its gamut. The rest of it (the curve's knee, the two matrices)
/// follows from them, so the three tell apart every adaptation `for_window` makes, and so does
/// its Debug text: if an adaptation ever holds more, this fails before a commit goes stale.
#[test]
fn an_adaptation_is_told_apart_by_its_kind_limit_and_gamut() {
    let mut made = Vec::new();
    for gamut in [TargetGamut::Bt709, TargetGamut::Bt2020] {
        for limit in [1.0, 1.5, 4.0, 1.0f64.next_up()] {
            let target = AdaptTarget::new(limit, gamut).unwrap();
            for surfaces in [
                vec![],
                vec![untagged()],
                vec![compound_power()],
                vec![pq_surface(None)],
            ] {
                made.push(OutputAdapt::for_window(target, &surfaces));
            }
        }
    }
    for kind in [AdaptKind::None, AdaptKind::ClampOnly, AdaptKind::Curve] {
        assert!(made.iter().any(|a| a.kind() == kind), "{kind:?} is made");
    }
    let key = |a: &OutputAdapt| (a.kind(), a.target().limit().to_bits(), a.target().gamut());
    for a in &made {
        for b in &made {
            assert_eq!(a == b, key(a) == key(b), "{a:?}\n{b:?}");
            assert_eq!(
                format!("{a:?}") == format!("{b:?}"),
                key(a) == key(b),
                "{a:?}\n{b:?}"
            );
        }
    }
}
