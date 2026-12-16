// SPDX-License-Identifier: GPL-3.0-or-later
//! M5b K4: a surface's decode into the blend space (`SurfaceDecode`, ADR-029 decision 9) and
//! its scanout eligibility (`ScanoutEligibility`, decisions 27 and 28), from the color state
//! its last commit applied. Golden values computed outside the crate are in goldens.rs.

use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{
    AlphaMode, BlendSpace, BufferFormat, DecodeError, DisplayLuminance, ImageDescription,
    Luminances, Mat3, NamedPrimaries, Nits, OutputColor, ParametricParams, PrimariesParam,
    Representation, ScanoutBlock, ScanoutEligibility, SurfaceColorPlan, SurfaceColorState,
    SurfaceDecode, Tf, TransferFunction,
};
use proptest::prelude::*;

fn nits(v: f64) -> Nits {
    Nits::new(v).unwrap()
}

fn near(actual: f64, expected: f64, tol: f64) -> bool {
    (actual - expected).abs() <= tol * expected.abs().max(1.0)
}

fn assert_near4(actual: [f64; 4], expected: [f64; 4], tol: f64, what: &str) {
    for i in 0..4 {
        assert!(
            near(actual[i], expected[i], tol),
            "{what}: {actual:?} ≠ {expected:?}"
        );
    }
}

fn description(tf: Tf, primaries: NamedPrimaries) -> ImageDescription {
    ImageDescription::parametric(ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(primaries)),
        ..Default::default()
    })
    .unwrap()
}

fn with_luminances(tf: Tf, min: f64, max: f64, reference: f64) -> ImageDescription {
    ImageDescription::parametric(ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Srgb)),
        luminances: Some(Luminances::new(nits(min), nits(max), nits(reference)).unwrap()),
        ..Default::default()
    })
    .unwrap()
}

fn state(description: Option<ImageDescription>, format: BufferFormat) -> SurfaceColorState {
    SurfaceColorState {
        description,
        representation: Representation::default(),
        format,
    }
}

fn decode(state: SurfaceColorState) -> SurfaceDecode {
    SurfaceDecode::from_state(&state).unwrap()
}

fn tagged(description: ImageDescription) -> SurfaceDecode {
    decode(state(Some(description), BufferFormat::Unorm8Rgb))
}

fn with_alpha(description: ImageDescription, alpha: AlphaMode) -> SurfaceDecode {
    decode(SurfaceColorState {
        description: Some(description),
        representation: Representation {
            alpha,
            ..Default::default()
        },
        format: BufferFormat::Unorm8Rgb,
    })
}

fn ycbcr_state(
    description: Option<ImageDescription>,
    depth: CodeDepth,
    model: Option<YcbcrModel>,
) -> SurfaceColorState {
    SurfaceColorState {
        description,
        representation: Representation {
            ycbcr: model,
            ..Default::default()
        },
        format: BufferFormat::Ycbcr420(depth),
    }
}

/// m5b-plan 4.5 and ADR-029 decision 9 (CP-M5b-0's J-2358): the decode is the identity only
/// for gamma22 (or v1's srgb) with its maximum at the reference white, BT.709 primaries,
/// premultiplied electrical alpha, no YCbCr and a UNORM RGB format.
#[test]
fn the_identity_table() {
    let gamma22 = description(Tf::Gamma22, NamedPrimaries::Srgb);
    let rows: [(&str, SurfaceColorState, bool); 15] = [
        ("untagged XR24", state(None, BufferFormat::Unorm8Rgb), true),
        ("untagged AR30", state(None, BufferFormat::Unorm10Rgb), true),
        (
            "untagged FP16",
            state(None, BufferFormat::Float16Rgb),
            false,
        ),
        (
            "gamma22 srgb",
            state(Some(gamma22), BufferFormat::Unorm8Rgb),
            true,
        ),
        (
            "v1 srgb",
            state(
                Some(description(Tf::Srgb, NamedPrimaries::Srgb)),
                BufferFormat::Unorm8Rgb,
            ),
            true,
        ),
        (
            "gamma22 with its maximum and reference at 200",
            state(
                Some(with_luminances(Tf::Gamma22, 0.5, 200.0, 200.0)),
                BufferFormat::Unorm8Rgb,
            ),
            true,
        ),
        (
            "gamma22 set_luminances(0.2, 400, 200)",
            state(
                Some(with_luminances(Tf::Gamma22, 0.2, 400.0, 200.0)),
                BufferFormat::Unorm8Rgb,
            ),
            false,
        ),
        (
            "gamma22 FP16 (J-2358)",
            state(Some(gamma22), BufferFormat::Float16Rgb),
            false,
        ),
        (
            "gamma22 bt2020",
            state(
                Some(description(Tf::Gamma22, NamedPrimaries::Bt2020)),
                BufferFormat::Unorm8Rgb,
            ),
            false,
        ),
        (
            "gamma22 display_p3",
            state(
                Some(description(Tf::Gamma22, NamedPrimaries::DisplayP3)),
                BufferFormat::Unorm8Rgb,
            ),
            false,
        ),
        (
            "compound_power_2_4",
            state(
                Some(description(Tf::CompoundPower24, NamedPrimaries::Srgb)),
                BufferFormat::Unorm8Rgb,
            ),
            false,
        ),
        (
            "ext_linear",
            state(
                Some(description(Tf::ExtLinear, NamedPrimaries::Srgb)),
                BufferFormat::Unorm8Rgb,
            ),
            false,
        ),
        (
            "st2084_pq on UNORM8 (J-2544)",
            state(
                Some(description(Tf::St2084Pq, NamedPrimaries::Bt2020)),
                BufferFormat::Unorm8Rgb,
            ),
            false,
        ),
        (
            "NV12 untagged",
            ycbcr_state(None, CodeDepth::Bits8, None),
            false,
        ),
        (
            "windows_scrgb",
            state(
                Some(ImageDescription::windows_scrgb()),
                BufferFormat::Float16Rgb,
            ),
            false,
        ),
    ];
    for (what, state, identity) in rows {
        assert_eq!(decode(state).is_identity(), identity, "{what}");
    }
    for alpha in [AlphaMode::PremultipliedOptical, AlphaMode::Straight] {
        assert!(!with_alpha(gamma22, alpha).is_identity(), "{alpha:?}");
    }
    assert!(with_alpha(gamma22, AlphaMode::PremultipliedElectrical).is_identity());
}

/// The identity decode is no operation: the raw element's values, as they are.
#[test]
fn an_identity_decode_leaves_the_sample_as_it_is() {
    let identity = decode(state(None, BufferFormat::Unorm8Rgb));
    for sample in [
        [0.25, 0.5, 0.75, 1.0],
        [0.2, 0.1, 0.0, 0.5],
        // rgb > a: additive content keeps today's contract (ADR-029 decision 10).
        [0.8, 0.8, 0.8, 0.5],
        [0.0, 0.0, 0.0, 0.0],
    ] {
        assert_eq!(identity.apply(sample), sample);
    }
}

/// Only a surface with no description, no representation and an RGB format is untagged.
#[test]
fn untagged_means_no_color_state_at_all() {
    assert!(decode(state(None, BufferFormat::Unorm8Rgb)).is_untagged());
    assert!(decode(state(None, BufferFormat::Float16Rgb)).is_untagged());
    let gamma22 = description(Tf::Gamma22, NamedPrimaries::Srgb);
    assert!(!tagged(gamma22).is_untagged());
    assert!(!decode(ycbcr_state(None, CodeDepth::Bits8, None)).is_untagged());
    let straight = SurfaceColorState {
        description: None,
        representation: Representation {
            alpha: AlphaMode::Straight,
            ..Default::default()
        },
        format: BufferFormat::Unorm8Rgb,
    };
    assert!(!decode(straight).is_untagged());
    assert!(!decode(straight).is_identity());
}

/// CP-M5b-2 I2-2 (ADR-029 decision 22, J-2587, J-2588): untagged content is the blend space
/// as it is, an FP16 buffer's too: `apply` leaves its samples as they are (no
/// unpremultiply, no gamma round trip, no clamp of its values beyond [0, 1]), and
/// `apply_covered` scales them as a whole. A tagged FP16 buffer still decodes.
#[test]
fn untagged_fp16_samples_are_the_blend_space_as_they_are() {
    let untagged = decode(state(None, BufferFormat::Float16Rgb));
    for sample in [
        [65504.0, 0.0, 0.0, 0.5],
        [-0.5, 1.5, 125.0, 1.0],
        [0.25, 0.5, 0.75, 0.25],
    ] {
        assert_eq!(untagged.apply(sample), sample, "{sample:?}");
        assert_eq!(
            untagged.apply_covered(sample, 0.5),
            sample.map(|v| v * 0.5),
            "{sample:?}"
        );
    }
    let gamma22 = description(Tf::Gamma22, NamedPrimaries::Srgb);
    let tagged_fp16 = decode(state(Some(gamma22), BufferFormat::Float16Rgb));
    assert_ne!(
        tagged_fp16.apply([65504.0, 0.0, 0.0, 0.5]),
        [65504.0, 0.0, 0.0, 0.5],
        "a tagged FP16 buffer decodes"
    );
}

/// CP-M5b-3 J3-2 (ADR-029 decision 6): NaN and ±∞ read as 0 at every entry of a sample,
/// untagged content's too; its finite values stay as they are, beyond [0, 1] and α's
/// range included. The identity's samples are UNORM, always finite: unchanged.
#[test]
fn untagged_samples_read_non_finite_values_as_0() {
    let untagged = decode(state(None, BufferFormat::Float16Rgb));
    for (sample, read) in [
        ([f64::NAN, 0.5, 0.25, 1.0], [0.0, 0.5, 0.25, 1.0]),
        ([0.5, f64::INFINITY, -2.0, 0.5], [0.5, 0.0, -2.0, 0.5]),
        ([0.5, 0.25, f64::NEG_INFINITY, 1.0], [0.5, 0.25, 0.0, 1.0]),
        ([0.5, 0.25, 0.125, f64::NAN], [0.5, 0.25, 0.125, 0.0]),
        ([1.5, 0.25, 0.125, f64::INFINITY], [1.5, 0.25, 0.125, 0.0]),
        ([1.5, -0.25, 3.0, 2.0], [1.5, -0.25, 3.0, 2.0]),
    ] {
        assert_eq!(untagged.apply(sample), read, "{sample:?}");
        assert_eq!(
            untagged.apply_covered(sample, 0.5),
            read.map(|v| v * 0.5),
            "{sample:?}"
        );
    }
    let identity = decode(state(None, BufferFormat::Unorm8Rgb));
    let sample = [0.25, 0.5, 0.75, 1.0];
    assert_eq!(identity.apply(sample), sample);
}

/// ADR-029 decision 9: α is sanitized and clamped to [0, 1], and α = 0 is transparent black
/// whatever the color says.
#[test]
fn alpha_zero_and_non_finite_alpha_are_transparent_black() {
    let pq = description(Tf::St2084Pq, NamedPrimaries::Bt2020);
    for alpha in [
        AlphaMode::PremultipliedElectrical,
        AlphaMode::PremultipliedOptical,
        AlphaMode::Straight,
    ] {
        let d = with_alpha(pq, alpha);
        for a in [0.0, -0.0, -0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            // +∞ is no number the decode keeps either: it reads as 0.
            assert_eq!(
                d.apply([0.7, f64::NAN, 1e9, a]),
                [0.0; 4],
                "{alpha:?} α {a}"
            );
        }
        // Above 1 α is 1.
        assert_eq!(d.apply([0.5, 0.5, 0.5, 2.0]), d.apply([0.5, 0.5, 0.5, 1.0]));
    }
}

/// m5b-plan 3 の 18: the three forms of α in their order, by hand (goldens.rs has the
/// independent values): electrical `rel(rgb / a)`, optical `rel(rgb) / a`, straight `rel(rgb)`,
/// each re-encoded and premultiplied by a.
#[test]
fn the_three_alpha_forms_differ_as_their_order_says() {
    let d = with_luminances(Tf::Gamma22, 0.2, 400.0, 200.0);
    let s = (400.0 - 0.2) / (200.0 - 0.2);
    let rel = |e: f64| s * e.powf(2.2);
    let blend = |l: f64| l.powf(1.0 / 2.2);
    let (rgb, a) = ([0.25, 0.5, 0.8], 0.5);
    let electrical = rgb.map(|c| blend(rel(c / a)) * a);
    let optical = rgb.map(|c| blend(rel(c) / a) * a);
    let straight = rgb.map(|c| blend(rel(c)) * a);
    for (alpha, expected) in [
        (AlphaMode::PremultipliedElectrical, electrical),
        (AlphaMode::PremultipliedOptical, optical),
        (AlphaMode::Straight, straight),
    ] {
        let out = with_alpha(d, alpha).apply([rgb[0], rgb[1], rgb[2], a]);
        let [r, g, b] = expected;
        assert_near4(out, [r, g, b, a], 1e-12, &format!("{alpha:?}"));
    }
    // Opaque, the three are the same.
    let opaque = [0.25, 0.5, 0.8, 1.0];
    let e = with_alpha(d, AlphaMode::PremultipliedElectrical).apply(opaque);
    for alpha in [AlphaMode::PremultipliedOptical, AlphaMode::Straight] {
        assert_near4(with_alpha(d, alpha).apply(opaque), e, 1e-12, "opaque");
    }
}

/// ADR-029 decision 9: the window's opacity and the AA coverage multiply the decoded
/// premultiplied rgba as a whole (the GPU's `pc.color.a`), after the decode; they are not
/// part of the surface's α.
#[test]
fn opacity_and_coverage_scale_the_decoded_color() {
    let d = tagged(with_luminances(Tf::Gamma22, 0.2, 400.0, 200.0));
    let sample = [0.25, 0.5, 0.8, 0.5];
    let decoded = d.apply(sample);
    let covered = d.apply_covered(sample, 0.25);
    assert_near4(covered, decoded.map(|v| v * 0.25), 1e-15, "coverage");
    // Not the same as a smaller α: electrical alpha divides it out first.
    let smaller_alpha = d.apply([0.25, 0.5, 0.8, 0.125]);
    assert!(!near(covered[0], smaller_alpha[0], 1e-6));
    // Coverage is sanitized and clamped like α.
    assert_eq!(d.apply_covered(sample, f64::NAN), [0.0; 4]);
    assert_eq!(d.apply_covered(sample, 2.0), decoded);
}

/// ADR-029 decision 5: every description's reference white is blend 1.0 and its black is 0
/// (reading B), on the decode.
#[test]
fn reference_white_is_one_and_black_is_zero() {
    let cases: [(&str, ImageDescription); 6] = [
        ("gamma22", description(Tf::Gamma22, NamedPrimaries::Srgb)),
        (
            "gamma22 (0.2, 400, 200)",
            with_luminances(Tf::Gamma22, 0.2, 400.0, 200.0),
        ),
        ("bt1886", description(Tf::Bt1886, NamedPrimaries::Srgb)),
        (
            "st2084_pq",
            description(Tf::St2084Pq, NamedPrimaries::Bt2020),
        ),
        ("windows_scrgb", ImageDescription::windows_scrgb()),
        ("windows_bt2100", ImageDescription::windows_bt2100()),
    ];
    for (what, desc) in cases {
        let d = decode(state(Some(desc), BufferFormat::Float16Rgb));
        let l = desc.luminance();
        let white = desc.tf().signal(1.0, &l);
        let black = desc.tf().signal(0.0, &l);
        assert_near4(d.apply([white, white, white, 1.0]), [1.0; 4], 1e-9, what);
        let out = d.apply([black, black, black, 1.0]);
        assert!(out[..3].iter().all(|v| v.abs() < 1e-9), "{what}: {out:?}");
    }
    // The hand values of m5b-tables 4.5.2 (reading B).
    let pq = decode(state(
        Some(description(Tf::St2084Pq, NamedPrimaries::Srgb)),
        BufferFormat::Unorm10Rgb,
    ));
    let gray = |d: &SurfaceDecode, e: f64| d.apply([e, e, e, 1.0])[0];
    assert!(near(gray(&pq, 0.5806863065825558), 1.0, 1e-9));
    assert!(near(gray(&pq, 0.7518266), 2.06433, 1e-5));
    assert!(near(gray(&pq, 1.0), 5.87929, 1e-5));
    let scrgb = decode(state(
        Some(ImageDescription::windows_scrgb()),
        BufferFormat::Float16Rgb,
    ));
    assert!(near(gray(&scrgb, 1.0), 0.654906, 1e-5));
    assert!(near(gray(&scrgb, 2.5375), 1.0, 1e-12));
    assert!(near(gray(&scrgb, 125.0), 5.87922, 1e-5));
    let bt1886 = tagged(description(Tf::Bt1886, NamedPrimaries::Srgb));
    assert_eq!(gray(&bt1886, 0.0), 0.0);
    assert!(near(gray(&bt1886, 0.5), 0.480422, 1e-5));
}

/// CP-M5b-1 (e) and J-2544: values beyond [0, 1] and outside BT.709 survive the decode.
#[test]
fn out_of_range_values_survive_the_decode() {
    let fp16 = |desc: ImageDescription| decode(state(Some(desc), BufferFormat::Float16Rgb));
    let ext = fp16(description(Tf::ExtLinear, NamedPrimaries::Srgb));
    let out = ext.apply([-0.5, 2.0, 1.0, 1.0]);
    assert_near4(
        out,
        [-0.7297400528407231, 1.3703509847201236, 1.0, 1.0],
        1e-12,
        "ext_linear",
    );
    let scrgb = fp16(ImageDescription::windows_scrgb());
    let out = scrgb.apply([-0.5, 125.0, 1.0, 1.0]);
    assert!(
        near(out[0], -0.477911, 1e-5) && near(out[1], 5.87922, 1e-5),
        "{out:?}"
    );
    // FP16 with the identity description: the gamma22 values beyond [0, 1] are kept.
    let gamma22 = fp16(description(Tf::Gamma22, NamedPrimaries::Srgb));
    assert_near4(
        gamma22.apply([-0.5, 1.6, 0.3, 1.0]),
        [-0.5, 1.6, 0.3, 1.0],
        1e-12,
        "gamma22",
    );
    // BT.2020's red is negative green and blue in BT.709.
    let bt2020 = fp16(description(Tf::ExtLinear, NamedPrimaries::Bt2020));
    let out = bt2020.apply([1.0, 0.0, 0.0, 1.0]);
    let linear = out.map(|v| TransferFunction::Gamma22.decode(v));
    assert!(near(linear[0], 1.6604910021084345, 1e-9), "{linear:?}");
    assert!(near(linear[1], -0.12455047452159074, 1e-9), "{linear:?}");
    assert!(near(linear[2], -0.018150763354905303, 1e-9), "{linear:?}");
    // The blend space's limit is FP16's largest value.
    let out = ext.apply([1e12, -1e12, 0.0, 1.0]);
    assert_eq!(out[0], BlendSpace::MAX_HEADROOM);
    assert_eq!(out[1], -BlendSpace::NEG_RANGE);
}

/// Y0c 2 の 3 (J-2544): Mesa pairs HDR10_ST2084 with 8-bit formats too, so an 8-bit PQ
/// surface is decoded as PQ, not as the identity.
#[test]
fn an_8_bit_pq_surface_decodes_as_pq() {
    let d = tagged(description(Tf::St2084Pq, NamedPrimaries::Bt2020));
    assert!(!d.is_identity());
    assert_eq!(d.tf(), Tf::St2084Pq);
    let code = 148.0 / 255.0;
    let out = d.apply([code, code, code, 1.0]);
    assert!(near(out[0], 0.9987215302073812, 1e-9), "{out:?}");
}

/// ADR-029 decision 6: NaN and ±∞ in the color read as 0.
#[test]
fn non_finite_colors_read_as_zero() {
    let d = tagged(description(Tf::Gamma22, NamedPrimaries::Bt2020));
    assert_eq!(
        d.apply([f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.0]),
        d.apply([0.0, 0.0, 0.0, 1.0])
    );
}

/// m5b-plan 4.5 step 1: YCbCr to R'G'B' first (K6's model), unclamped; untagged NV12 is
/// bt709 limited with chroma at type 0 (ADR-029 decision 21).
#[test]
fn ycbcr_decodes_through_its_model() {
    let nv12 = decode(ycbcr_state(None, CodeDepth::Bits8, None));
    let y = nv12.ycbcr().unwrap();
    assert_eq!(
        y.model,
        YcbcrModel::new(YcbcrCoefficients::Bt709, YcbcrRange::Limited)
    );
    assert_eq!(y.depth, CodeDepth::Bits8);
    assert_eq!(y.chroma_location, ChromaLocation::Type0);
    let code8 = |c: f64| c / 255.0;
    let black = nv12.apply([code8(16.0), code8(128.0), code8(128.0), 1.0]);
    assert!(black[..3].iter().all(|v| v.abs() < 1e-12), "{black:?}");
    let white = nv12.apply([code8(235.0), code8(128.0), code8(128.0), 1.0]);
    assert_near4(white, [1.0; 4], 1e-12, "white");
    // Above the nominal range is kept (super-white).
    let super_white = nv12.apply([1.0, code8(128.0), code8(128.0), 1.0]);
    assert!(
        near(super_white[0], 1.091324200913242, 1e-12),
        "{super_white:?}"
    );
    // P010 with a PQ description on BT.2020: 10-bit codes.
    let p010 = decode(ycbcr_state(
        Some(description(Tf::St2084Pq, NamedPrimaries::Bt2020)),
        CodeDepth::Bits10,
        Some(YcbcrModel::new(
            YcbcrCoefficients::Bt2020,
            YcbcrRange::Limited,
        )),
    ));
    let code10 = |c: f64| c / 1023.0;
    let peak = p010.apply([code10(940.0), code10(512.0), code10(512.0), 1.0]);
    assert!(near(peak[0], 5.87928949190747, 1e-9), "{peak:?}");
    // The chroma location of the representation is kept.
    let located = decode(SurfaceColorState {
        description: None,
        representation: Representation {
            chroma_location: Some(ChromaLocation::Type2),
            ..Default::default()
        },
        format: BufferFormat::Ycbcr420(CodeDepth::Bits8),
    });
    assert_eq!(
        located.ycbcr().unwrap().chroma_location,
        ChromaLocation::Type2
    );
}

/// "Sample, then decode" (m5b-plan 5 章 K4, the interpolated colors at a boundary): the GPU
/// filters the stored values and decodes the filtered sample, and so does the reference.
/// Premultiplied electrical content has no dark fringe; straight content filtered against
/// transparent black darkens (a known difference of straight α).
#[test]
fn the_reference_decodes_the_filtered_sample() {
    let pq = description(Tf::St2084Pq, NamedPrimaries::Bt2020);
    let e = 0.75;
    let electrical = with_alpha(pq, AlphaMode::PremultipliedElectrical);
    let opaque = electrical.apply([e, 0.0, 0.0, 1.0]);
    let between = electrical.apply([e / 2.0, 0.0, 0.0, 0.5]);
    assert_near4(between, opaque.map(|v| v * 0.5), 1e-12, "electrical");
    let straight = with_alpha(pq, AlphaMode::Straight);
    let between = straight.apply([e / 2.0, 0.0, 0.0, 0.5]);
    let half_signal = straight.apply([e / 2.0, 0.0, 0.0, 1.0]);
    assert_near4(between, half_signal.map(|v| v * 0.5), 1e-12, "straight");
    assert!(between[0] < opaque[0] * 0.5);
    // YCbCr's decode is affine in the samples, so filtering before it equals filtering after
    // it in R'G'B'.
    let nv12 = decode(ycbcr_state(None, CodeDepth::Bits8, None));
    let (a, b) = ([0.3, 0.4, 0.7, 1.0], [0.8, 0.6, 0.2, 1.0]);
    let mid: Vec<f64> = (0..4).map(|i| (a[i] + b[i]) / 2.0).collect();
    let rgb = |s: [f64; 4]| nv12.apply(s);
    let filtered = rgb(mid.try_into().unwrap());
    let (ra, rb) = (rgb(a), rgb(b));
    for i in 0..3 {
        assert!(near(filtered[i], (ra[i] + rb[i]) / 2.0, 1e-12));
    }
}

/// K3's headroom (m5b-tables 4.5.3, reading B), and 1 for untagged content.
#[test]
fn headroom_is_the_descriptions() {
    assert_eq!(decode(state(None, BufferFormat::Unorm8Rgb)).headroom(), 1.0);
    let pq = description(Tf::St2084Pq, NamedPrimaries::Bt2020);
    assert_eq!(tagged(pq).headroom(), pq.headroom());
    assert!(near(tagged(pq).headroom(), 49.2623, 1e-5));
    let scrgb = ImageDescription::windows_scrgb();
    assert!(near(
        decode(state(Some(scrgb), BufferFormat::Float16Rgb)).headroom(),
        49.2611,
        1e-5
    ));
}

/// J-2440 and m5b-tables 4.5.6.1: the GPU decode's coefficients.
#[test]
fn the_gpu_coefficients_are_the_abis() {
    let bt1886 = tagged(description(Tf::Bt1886, NamedPrimaries::Srgb));
    assert_eq!(bt1886.scale(), 1.0);
    let [b, c, d] = bt1886.tf_coefficients();
    assert!(near(b, 0.02201872597, 1e-9));
    assert!(near(c, 0.9491660237, 1e-9));
    assert!(near(d, 1.00010001e-4, 1e-9));
    for (desc, scale) in [
        (description(Tf::Gamma22, NamedPrimaries::Srgb), 1.0),
        (
            with_luminances(Tf::Gamma22, 0.2, 400.0, 200.0),
            399.8 / 199.8,
        ),
        (
            description(Tf::St2084Pq, NamedPrimaries::Bt2020),
            10000.0 / 202.995,
        ),
        (ImageDescription::windows_scrgb(), 80.0 / 203.0),
    ] {
        let d = decode(state(Some(desc), BufferFormat::Float16Rgb));
        assert!(near(d.scale(), scale, 1e-12), "{desc:?}");
        assert_eq!(d.tf_coefficients(), [0.0; 3], "{desc:?}");
    }
    // BT.709 named primaries give the exact identity matrix.
    assert_eq!(
        tagged(description(Tf::St2084Pq, NamedPrimaries::Srgb)).matrix(),
        Mat3::IDENTITY
    );
}

/// color-representation-v1 (CR:198-205, CR:385-395): identity coefficients fit RGB formats
/// only, the others YCbCr only, and a chroma location needs a subsampled format.
#[test]
fn a_representation_that_does_not_fit_the_format_is_refused() {
    let rgb_with = |ycbcr, chroma_location| SurfaceColorState {
        description: None,
        representation: Representation {
            alpha: AlphaMode::PremultipliedElectrical,
            ycbcr,
            chroma_location,
        },
        format: BufferFormat::Unorm8Rgb,
    };
    let bt709 = YcbcrModel::new(YcbcrCoefficients::Bt709, YcbcrRange::Limited);
    let identity = YcbcrModel::new(YcbcrCoefficients::Identity, YcbcrRange::Full);
    assert_eq!(
        SurfaceDecode::from_state(&rgb_with(Some(bt709), None)),
        Err(DecodeError::RepresentationMismatch)
    );
    assert_eq!(
        SurfaceDecode::from_state(&rgb_with(None, Some(ChromaLocation::Type1))),
        Err(DecodeError::RepresentationMismatch)
    );
    // (identity, full) on RGB is the identity: no conversion.
    let d = decode(rgb_with(Some(identity), None));
    assert_eq!(d.ycbcr(), None);
    assert!(d.is_identity());
    assert_eq!(
        SurfaceDecode::from_state(&ycbcr_state(None, CodeDepth::Bits8, Some(identity))),
        Err(DecodeError::RepresentationMismatch)
    );
    assert!(
        rgb_with(Some(identity), None)
            .representation
            .fits(BufferFormat::Unorm8Rgb)
    );
    assert!(
        !rgb_with(Some(bt709), None)
            .representation
            .fits(BufferFormat::Float16Rgb)
    );
}

fn sdr() -> OutputColor {
    OutputColor::Sdr
}

fn hdr() -> OutputColor {
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    }
}

/// m5b-plan 3 の 22–23, ADR-029 decision 27: only an 8-bit RGB buffer with premultiplied
/// electrical α, no representation metadata and an identity decode may bypass composition,
/// and only on an output whose encode passes code values through (SDR).
#[test]
fn the_scanout_eligibility_table() {
    let gamma22 = description(Tf::Gamma22, NamedPrimaries::Srgb);
    let pq = description(Tf::St2084Pq, NamedPrimaries::Bt2020);
    let rows: [(&str, SurfaceColorState, ScanoutEligibility); 10] = [
        (
            "untagged XR24",
            state(None, BufferFormat::Unorm8Rgb),
            ScanoutEligibility::Eligible,
        ),
        (
            "gamma22 XR24",
            state(Some(gamma22), BufferFormat::Unorm8Rgb),
            ScanoutEligibility::Eligible,
        ),
        (
            "untagged AR30",
            state(None, BufferFormat::Unorm10Rgb),
            ScanoutEligibility::Ineligible(ScanoutBlock::Format),
        ),
        (
            "untagged FP16",
            state(None, BufferFormat::Float16Rgb),
            ScanoutEligibility::Ineligible(ScanoutBlock::Format),
        ),
        (
            "NV12",
            ycbcr_state(None, CodeDepth::Bits8, None),
            ScanoutEligibility::Ineligible(ScanoutBlock::Format),
        ),
        (
            "straight XR24",
            SurfaceColorState {
                description: None,
                representation: Representation {
                    alpha: AlphaMode::Straight,
                    ..Default::default()
                },
                format: BufferFormat::Unorm8Rgb,
            },
            ScanoutEligibility::Ineligible(ScanoutBlock::Alpha),
        ),
        (
            "optical XR24",
            SurfaceColorState {
                description: Some(pq),
                representation: Representation {
                    alpha: AlphaMode::PremultipliedOptical,
                    ..Default::default()
                },
                format: BufferFormat::Unorm8Rgb,
            },
            ScanoutEligibility::Ineligible(ScanoutBlock::Alpha),
        ),
        (
            "(identity, full) XR24",
            SurfaceColorState {
                description: None,
                representation: Representation {
                    ycbcr: Some(YcbcrModel::new(
                        YcbcrCoefficients::Identity,
                        YcbcrRange::Full,
                    )),
                    ..Default::default()
                },
                format: BufferFormat::Unorm8Rgb,
            },
            ScanoutEligibility::Ineligible(ScanoutBlock::Representation),
        ),
        (
            "PQ XR24",
            state(Some(pq), BufferFormat::Unorm8Rgb),
            ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged),
        ),
        (
            "gamma22 bt2020 XR24",
            state(
                Some(description(Tf::Gamma22, NamedPrimaries::Bt2020)),
                BufferFormat::Unorm8Rgb,
            ),
            ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged),
        ),
    ];
    for (what, state, expected) in rows {
        let plan = SurfaceColorPlan::new(&state).unwrap();
        assert_eq!(plan.scanout(), expected, "{what}");
        assert_eq!(plan.composite(), &decode(state), "{what}");
        assert_eq!(
            plan.scanout().on_output(&sdr().encode_plan()),
            expected,
            "{what} on SDR"
        );
        let on_hdr = plan.scanout().on_output(&hdr().encode_plan());
        let blocked = match expected {
            ScanoutEligibility::Eligible => {
                ScanoutEligibility::Ineligible(ScanoutBlock::OutputEncode)
            }
            other => other,
        };
        assert_eq!(on_hdr, blocked, "{what} on HDR");
        assert!(!on_hdr.is_eligible(), "{what} on HDR");
        assert_eq!(
            plan.scanout().on_output(&sdr().encode_plan()).is_eligible(),
            expected == ScanoutEligibility::Eligible
        );
    }
}

proptest! {
    /// The decode keeps its result inside the blend space's range for any finite sample.
    #[test]
    fn the_decode_stays_in_the_blend_spaces_range(
        tf in prop::sample::select(Tf::ALL.to_vec()),
        primaries in prop::sample::select(NamedPrimaries::ALL.to_vec()),
        rgb in prop::array::uniform3(-1e6f64..1e6),
        a in -0.5f64..1.5,
    ) {
        let d = decode(state(Some(description(tf, primaries)), BufferFormat::Float16Rgb));
        let out = d.apply([rgb[0], rgb[1], rgb[2], a]);
        let a = a.clamp(0.0, 1.0);
        prop_assert_eq!(out[3], a);
        for v in &out[..3] {
            prop_assert!(v.is_finite() && v.abs() <= BlendSpace::MAX_HEADROOM * a + 1e-9, "{out:?}");
        }
    }
}
