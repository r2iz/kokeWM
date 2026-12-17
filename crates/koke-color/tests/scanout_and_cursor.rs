// SPDX-License-Identifier: GPL-3.0-or-later
//! CPU-reference tests for RGB10 SDR and HDR10 PQ/BT.2020 direct scanout eligibility,
//! PQ + SDR white continuity, and HDR10 hardware cursor pixel encoding.

use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{
    AdaptKind, AlphaMode, BufferFormat, DisplayLuminance, HdrCursorEncoder, ImageDescription,
    Luminances, MasteringLuminance, NamedPrimaries, Nits, OutputAdapt, OutputColor,
    ParametricParams, PrimariesParam, Representation, ScanoutBlock, ScanoutEligibility,
    ScanoutTarget, SurfaceColorPlan, SurfaceColorState, Tf, TransferFunction,
};

fn nits(v: f64) -> Nits {
    Nits::new(v).expect("valid nits")
}

fn display(peak: f64, avg: f64, min: f64) -> DisplayLuminance {
    DisplayLuminance {
        peak: nits(peak),
        max_frame_average: nits(avg),
        min: nits(min),
    }
}

fn hdr10_target(reference_white: f64, peak: f64) -> ScanoutTarget {
    ScanoutTarget::Hdr10 {
        reference_white: nits(reference_white),
        display: display(peak, (peak * 0.6).min(peak), 0.005),
    }
}

fn hdr10_output(reference_white: f64, peak: f64) -> OutputColor {
    OutputColor::Hdr10 {
        reference_white: nits(reference_white),
        display: display(peak, (peak * 0.6).min(peak), 0.005),
    }
}

fn pq_description(
    primaries: NamedPrimaries,
    black: f64,
    reference: f64,
    max_cll: Option<f64>,
    mastering_max: Option<f64>,
) -> ImageDescription {
    ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(primaries)),
        luminances: Some(Luminances::new(nits(black), nits(10_000.0), nits(reference)).unwrap()),
        mastering_luminance: mastering_max
            .map(|max| MasteringLuminance::new(nits(black), nits(max)).unwrap()),
        max_cll: max_cll.map(nits),
        ..ParametricParams::default()
    })
    .unwrap()
}

fn state(
    format: BufferFormat,
    description: Option<ImageDescription>,
    representation: Representation,
) -> SurfaceColorState {
    SurfaceColorState {
        description,
        representation,
        format,
    }
}

fn plan(s: SurfaceColorState) -> SurfaceColorPlan {
    SurfaceColorPlan::new(&s).expect("valid surface color state")
}

#[test]
fn sdr_rgb10_eligibility_accepts_identity_10bit_and_rejects_others() {
    let untagged_10 = plan(SurfaceColorState::untagged(BufferFormat::Unorm10Rgb));
    assert_eq!(
        untagged_10.scanout_for(ScanoutTarget::Sdr10),
        ScanoutEligibility::Eligible
    );
    // 10-bit surface is NOT eligible for 8-bit SDR scanout.
    assert_eq!(
        untagged_10.scanout_for(ScanoutTarget::Sdr8),
        ScanoutEligibility::Ineligible(ScanoutBlock::Format)
    );
    // Existing default 8-bit helper stays unchanged.
    assert_eq!(
        untagged_10.scanout(),
        ScanoutEligibility::Ineligible(ScanoutBlock::Format)
    );

    // Tagged gamma22 and srgb BT.709 with default luminance are identity-compatible.
    for tf in [Tf::Gamma22, Tf::Srgb] {
        let desc = ImageDescription::parametric(ParametricParams {
            tf: Some(tf),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Srgb)),
            ..ParametricParams::default()
        })
        .unwrap();
        let p = plan(state(
            BufferFormat::Unorm10Rgb,
            Some(desc),
            Representation::default(),
        ));
        assert_eq!(
            p.scanout_for(ScanoutTarget::Sdr10),
            ScanoutEligibility::Eligible,
            "{tf:?}"
        );
    }

    // 8-bit, FP16, NV12, P010 are rejected on Sdr10.
    for fmt in [
        BufferFormat::Unorm8Rgb,
        BufferFormat::Float16Rgb,
        BufferFormat::Ycbcr420(CodeDepth::Bits8),
        BufferFormat::Ycbcr420(CodeDepth::Bits10),
    ] {
        let p = plan(SurfaceColorState::untagged(fmt));
        assert_eq!(
            p.scanout_for(ScanoutTarget::Sdr10),
            ScanoutEligibility::Ineligible(ScanoutBlock::Format),
            "{fmt:?}"
        );
    }

    // Non-BT.709 primaries or PQ transfer function are rejected on Sdr10.
    let p3 = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::Gamma22),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::DisplayP3)),
        ..ParametricParams::default()
    })
    .unwrap();
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(p3),
            Representation::default()
        ))
        .scanout_for(ScanoutTarget::Sdr10),
        ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)
    );

    // Straight / optical alpha and representation metadata are rejected.
    for alpha in [AlphaMode::Straight, AlphaMode::PremultipliedOptical] {
        let p = plan(state(
            BufferFormat::Unorm10Rgb,
            None,
            Representation {
                alpha,
                ..Representation::default()
            },
        ));
        assert_eq!(
            p.scanout_for(ScanoutTarget::Sdr10),
            ScanoutEligibility::Ineligible(ScanoutBlock::Alpha)
        );
    }
    let with_meta = plan(state(
        BufferFormat::Unorm10Rgb,
        None,
        Representation {
            alpha: AlphaMode::PremultipliedElectrical,
            ycbcr: Some(YcbcrModel::new(
                YcbcrCoefficients::Identity,
                YcbcrRange::Full,
            )),
            chroma_location: None,
        },
    ));
    assert_eq!(
        with_meta.scanout_for(ScanoutTarget::Sdr10),
        ScanoutEligibility::Ineligible(ScanoutBlock::Representation)
    );
}

#[test]
fn hdr10_eligibility_accepts_ordinary_pq_bt2020_and_output_preferred_clients() {
    let target = hdr10_target(203.0, 1000.0);

    // 1. Client mirroring the compositor's preferred HDR10 description (L_B = 0.0).
    let preferred = pq_description(
        NamedPrimaries::Bt2020,
        0.0,
        203.0,
        Some(1000.0),
        Some(1000.0),
    );
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(preferred),
            Representation::default()
        ))
        .scanout_for(target),
        ScanoutEligibility::Eligible
    );

    // 2. Ordinary PQ client using protocol defaults (L_B = 0.005, L_ref = 203.0) with max_cll <= peak.
    let ordinary_cll = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
        max_cll: Some(nits(1000.0)),
        ..ParametricParams::default()
    })
    .unwrap();
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(ordinary_cll),
            Representation::default()
        ))
        .scanout_for(target),
        ScanoutEligibility::Eligible
    );

    // 3. Ordinary PQ client setting mastering_luminance <= display peak (without max_cll).
    let ordinary_mastering = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
        mastering_luminance: Some(MasteringLuminance::new(nits(0.005), nits(800.0)).unwrap()),
        ..ParametricParams::default()
    })
    .unwrap();
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(ordinary_mastering),
            Representation::default()
        ))
        .scanout_for(target),
        ScanoutEligibility::Eligible
    );

    // 4. Custom output SDR white (e.g. 300 nits): client matching 300 nits passes.
    let custom_target = hdr10_target(300.0, 1000.0);
    let custom_pq = pq_description(NamedPrimaries::Bt2020, 0.005, 300.0, Some(900.0), None);
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(custom_pq),
            Representation::default()
        ))
        .scanout_for(custom_target),
        ScanoutEligibility::Eligible
    );
}

#[test]
fn hdr10_eligibility_rejects_mismatched_format_primaries_tf_luminance_headroom_and_alpha() {
    let target = hdr10_target(203.0, 1000.0);
    let good_desc = pq_description(NamedPrimaries::Bt2020, 0.005, 203.0, Some(1000.0), None);

    // Non-10-bit RGB formats (8-bit, FP16, NV12, P010) must never bypass composition on HDR10.
    for fmt in [
        BufferFormat::Unorm8Rgb,
        BufferFormat::Float16Rgb,
        BufferFormat::Ycbcr420(CodeDepth::Bits8),
        BufferFormat::Ycbcr420(CodeDepth::Bits10),
    ] {
        let rep = if matches!(fmt, BufferFormat::Ycbcr420(_)) {
            Representation {
                alpha: AlphaMode::PremultipliedElectrical,
                ycbcr: Some(YcbcrModel::new(
                    YcbcrCoefficients::Bt2020,
                    YcbcrRange::Limited,
                )),
                chroma_location: Some(ChromaLocation::Type0),
            }
        } else {
            Representation::default()
        };
        assert_eq!(
            plan(state(fmt, Some(good_desc), rep)).scanout_for(target),
            ScanoutEligibility::Ineligible(ScanoutBlock::Format),
            "{fmt:?}"
        );
    }

    // Windows scRGB (FP16 ext_linear) must be rejected.
    assert_eq!(
        plan(state(
            BufferFormat::Float16Rgb,
            Some(ImageDescription::windows_scrgb()),
            Representation::default()
        ))
        .scanout_for(target),
        ScanoutEligibility::Ineligible(ScanoutBlock::Format)
    );

    // Untagged 10-bit SDR buffer on HDR10 output must NOT scan out directly (wrong color/TF).
    assert_eq!(
        plan(SurfaceColorState::untagged(BufferFormat::Unorm10Rgb)).scanout_for(target),
        ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)
    );

    // Non-PQ transfer functions on HDR10 must be rejected.
    for tf in [
        Tf::Gamma22,
        Tf::Srgb,
        Tf::CompoundPower24,
        Tf::ExtLinear,
        Tf::Bt1886,
    ] {
        let desc = ImageDescription::parametric(ParametricParams {
            tf: Some(tf),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            ..ParametricParams::default()
        })
        .unwrap();
        assert_eq!(
            plan(state(
                BufferFormat::Unorm10Rgb,
                Some(desc),
                Representation::default()
            ))
            .scanout_for(target),
            ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged),
            "{tf:?}"
        );
    }

    // Non-BT.2020 primaries with PQ must be rejected.
    for primaries in [NamedPrimaries::Srgb, NamedPrimaries::DisplayP3] {
        let desc = pq_description(primaries, 0.005, 203.0, Some(1000.0), None);
        assert_eq!(
            plan(state(
                BufferFormat::Unorm10Rgb,
                Some(desc),
                Representation::default()
            ))
            .scanout_for(target),
            ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged),
            "{primaries:?}"
        );
    }

    // Mismatched reference white (100, 202, 204, 300 vs 203) must be rejected.
    for ref_white in [100.0, 202.0, 204.0, 300.0] {
        let desc = pq_description(NamedPrimaries::Bt2020, 0.005, ref_white, Some(1000.0), None);
        assert_eq!(
            plan(state(
                BufferFormat::Unorm10Rgb,
                Some(desc),
                Representation::default()
            ))
            .scanout_for(target),
            ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged),
            "ref_white={ref_white}"
        );
    }

    // Elevated black lift (e.g. L_B = 1.0 nits changes decode scale by ~0.5%) must be rejected.
    let lifted = pq_description(NamedPrimaries::Bt2020, 1.0, 203.0, Some(1000.0), None);
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(lifted),
            Representation::default()
        ))
        .scanout_for(target),
        ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)
    );

    // Content headroom above display peak (requires tone curve) must be rejected.
    let too_bright = pq_description(NamedPrimaries::Bt2020, 0.005, 203.0, Some(4000.0), None);
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(too_bright),
            Representation::default()
        ))
        .scanout_for(target),
        ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)
    );

    // No explicit content or mastering bound.
    let win_bt2100 = plan(state(
        BufferFormat::Unorm10Rgb,
        Some(ImageDescription::windows_bt2100()),
        Representation::default(),
    ));
    assert_eq!(
        win_bt2100.scanout_for(target),
        ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)
    );
    assert_eq!(
        win_bt2100.scanout_for(hdr10_target(203.0, 10_000.0)),
        ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)
    );

    // Non-premultiplied-electrical alpha and representation metadata must be rejected.
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(good_desc),
            Representation {
                alpha: AlphaMode::Straight,
                ..Representation::default()
            }
        ))
        .scanout_for(target),
        ScanoutEligibility::Ineligible(ScanoutBlock::Alpha)
    );
    assert_eq!(
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(good_desc),
            Representation {
                alpha: AlphaMode::PremultipliedElectrical,
                ycbcr: Some(YcbcrModel::new(
                    YcbcrCoefficients::Identity,
                    YcbcrRange::Full,
                )),
                chroma_location: None,
            }
        ))
        .scanout_for(target),
        ScanoutEligibility::Ineligible(ScanoutBlock::Representation)
    );
}

/// CPU-reference continuity test for PQ + SDR white across reference whites and luminance levels.
/// Verifies that every surface admitted by `scanout_for(Hdr10)` produces the exact same 10-bit
/// PQ code values through the full CPU composition pipeline (decode -> adapt -> encode) as
/// direct scanout, and stays continuous across the SDR white boundary.
#[test]
fn cpu_reference_pq_and_sdr_white_continuity() {
    for &ref_white in &[80.0, 203.0, 300.0, 480.0] {
        for &peak in &[400.0, 1000.0, 4000.0] {
            if peak < ref_white {
                continue;
            }
            let output = hdr10_output(ref_white, peak);
            let target = hdr10_target(ref_white, peak);
            let encode = output.encode_plan();
            let adapt_target = output.adapt_target().unwrap();

            // Reference SDR white encoded on this HDR10 output.
            let sdr_white_code = encode.apply([1.0, 1.0, 1.0]);
            let pq_at_ref_white = TransferFunction::Pq.encode(ref_white / 10_000.0);
            for c in sdr_white_code {
                assert!(
                    (c - pq_at_ref_white).abs() < 1e-6,
                    "ref_white={ref_white}: encoded SDR white {c} != PQ({ref_white}/10000) {pq_at_ref_white}"
                );
            }

            for &black in &[0.0, 0.005] {
                let desc =
                    pq_description(NamedPrimaries::Bt2020, black, ref_white, Some(peak), None);
                let p = plan(state(
                    BufferFormat::Unorm10Rgb,
                    Some(desc),
                    Representation::default(),
                ));
                assert_eq!(
                    p.scanout_for(target),
                    ScanoutEligibility::Eligible,
                    "ref_white={ref_white} peak={peak} black={black}"
                );
                let decode = p.composite();
                let adapt = OutputAdapt::for_window(adapt_target, [decode]);
                assert_ne!(adapt.kind(), AdaptKind::Curve);

                // Every 10-bit gray code up to display peak must round-trip with 0-LSB error.
                let peak_code =
                    (TransferFunction::Pq.encode(peak / 10_000.0) * 1023.0).floor() as u32;
                let mut prev = -1.0_f64;
                for code in 0..=peak_code {
                    let e = f64::from(code) / 1023.0;
                    let decoded = decode.apply([e, e, e, 1.0]);
                    let adapted = adapt.apply(decoded);
                    let encoded = encode.apply([adapted[0], adapted[1], adapted[2]]);
                    for ch in encoded {
                        let diff_lsb = (ch - e).abs() * 1023.0;
                        assert!(
                            diff_lsb < 0.05,
                            "ref_white={ref_white} peak={peak} black={black} code={code}: \
                             expected {e}, got {ch} (diff={diff_lsb} LSB)"
                        );
                    }
                    assert!(encoded[0] >= prev, "non-monotonic PQ ramp at code {code}");
                    prev = encoded[0];
                }

                // Saturated BT.2020 primaries at SDR white and at display peak must round-trip.
                for &nits_level in &[ref_white * 0.5, ref_white, peak * 0.99] {
                    let e = TransferFunction::Pq.encode(nits_level / 10_000.0);
                    for rgb in [[e, 0.0, 0.0], [0.0, e, 0.0], [0.0, 0.0, e], [e, e, e]] {
                        let decoded = decode.apply([rgb[0], rgb[1], rgb[2], 1.0]);
                        let adapted = adapt.apply(decoded);
                        let encoded = encode.apply([adapted[0], adapted[1], adapted[2]]);
                        for (got, want) in encoded.into_iter().zip(rgb) {
                            assert!(
                                (got - want).abs() * 1023.0 < 0.05,
                                "primary mismatch at {nits_level} nits: got={got} want={want}"
                            );
                        }
                    }
                }

                // Continuity right across the SDR white boundary (0.99x, 1.00x, 1.01x ref_white).
                let around_white = [0.99, 1.0, 1.01].map(|k| {
                    let e = TransferFunction::Pq.encode((ref_white * k).min(peak) / 10_000.0);
                    let d = decode.apply([e, e, e, 1.0]);
                    let a = adapt.apply(d);
                    encode.apply([a[0], a[1], a[2]])[0]
                });
                assert!(around_white[0] < around_white[1]);
                assert!(around_white[1] <= around_white[2]);
                assert!(
                    (around_white[1] - sdr_white_code[0]).abs() * 1023.0 < 0.05,
                    "PQ at SDR white does not match composited SDR white"
                );
            }
        }
    }

    // Negative continuity check: mismatched reference white (100 vs 203) diverges strongly
    // in CPU composition, confirming why the scanout gate rejects it.
    let output = hdr10_output(203.0, 1000.0);
    let encode = output.encode_plan();
    let adapt_target = output.adapt_target().unwrap();
    let wrong_ref = pq_description(NamedPrimaries::Bt2020, 0.005, 100.0, Some(400.0), None);
    let p = plan(state(
        BufferFormat::Unorm10Rgb,
        Some(wrong_ref),
        Representation::default(),
    ));
    assert_eq!(
        p.scanout_for(hdr10_target(203.0, 1000.0)),
        ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)
    );
    let e = TransferFunction::Pq.encode(203.0 / 10_000.0);
    let d = p.composite().apply([e, e, e, 1.0]);
    let a = OutputAdapt::for_window(adapt_target, [p.composite()]).apply(d);
    let composed = encode.apply([a[0], a[1], a[2]])[0];
    assert!(
        (composed - e).abs() * 1023.0 > 50.0,
        "mismatched reference white must produce a large luminance shift in composition"
    );
}

#[test]
fn hdr_cursor_encoder_checks_binary_alpha_and_matches_encode_plan() {
    // Non-PQ plans have no HDR cursor encoder.
    assert!(HdrCursorEncoder::from_encode(&OutputColor::Sdr.encode_plan()).is_none());
    let tone_mapped = OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: display(1000.0, 600.0, 0.005),
    };
    assert!(HdrCursorEncoder::from_encode(&tone_mapped.encode_plan()).is_none());

    // Default 203 nits: opaque white encodes to 8-bit 148 (matches ADR-009 / pre_encoded_cursor_report).
    let encode_203 = hdr10_output(203.0, 1000.0).encode_plan();
    let enc_203 = HdrCursorEncoder::from_encode(&encode_203).expect("PQ encoder");
    assert_eq!(
        enc_203.encode_pixel_argb8888([99, 88, 77, 0]),
        Some([0, 0, 0, 0])
    );
    assert_eq!(
        enc_203.encode_pixel_argb8888([0, 0, 0, 255]),
        Some([0, 0, 0, 255])
    );
    assert_eq!(
        enc_203.encode_pixel_argb8888([255, 255, 255, 255]),
        Some([148, 148, 148, 255])
    );
    assert_eq!(enc_203.encode_pixel_argb8888([128, 128, 128, 128]), None);

    // Custom UI reference whites strictly increase encoded white code.
    let whites: Vec<u8> = [80.0, 120.0, 203.0, 300.0, 480.0]
        .into_iter()
        .map(|rw| {
            let enc =
                HdrCursorEncoder::from_encode(&hdr10_output(rw, 1000.0).encode_plan()).unwrap();
            let [b, g, r, a] = enc.encode_pixel_argb8888([255, 255, 255, 255]).unwrap();
            assert_eq!((b, g, r, a), (b, b, b, 255));
            b
        })
        .collect();
    assert!(whites.windows(2).all(|w| w[0] < w[1]), "{whites:?}");

    // Bit-exact parity between HdrCursorEncoder and EncodePlan::apply across all 256 grays
    // and a 3D grid of opaque BT.709 colors (including saturated R/G/B).
    let quant = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    for g in 0..=255u8 {
        let got = enc_203.encode_pixel_argb8888([g, g, g, 255]).unwrap();
        let f = f64::from(g) / 255.0;
        let [r, gr, b] = encode_203.apply([f, f, f]).map(quant);
        assert_eq!(got, [b, gr, r, 255], "gray {g}");
    }
    let steps = [0u8, 1, 32, 64, 128, 192, 254, 255];
    for &r in &steps {
        for &g in &steps {
            for &b in &steps {
                let got = enc_203.encode_pixel_argb8888([b, g, r, 255]).unwrap();
                let [er, eg, eb] = encode_203
                    .apply([
                        f64::from(r) / 255.0,
                        f64::from(g) / 255.0,
                        f64::from(b) / 255.0,
                    ])
                    .map(quant);
                assert_eq!(got, [eb, eg, er, 255], "rgb ({r},{g},{b})");
            }
        }
    }

    // Batch encoding succeeds on binary alpha and fails cleanly on fractional alpha.
    let mut dst = [0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 255, 255];
    assert!(enc_203.encode_argb8888(&mut dst).is_some());
    assert_eq!(&dst[0..4], &[0, 0, 0, 0]);
    assert_eq!(&dst[4..8], &[148, 148, 148, 255]);
    // Pure BT.709 red mapped into BT.2020 has non-zero green and blue channels.
    assert!(dst[10] > dst[9] && dst[9] > 0 && dst[11] == 255);

    for alpha in [1, 128, 254] {
        let mut fractional = [255, 255, 255, 255, 0, 0, 0, alpha];
        assert!(enc_203.encode_argb8888(&mut fractional).is_none());
    }
    assert!(enc_203.encode_argb8888(&mut [0, 0, 0]).is_none());
}

#[test]
fn hdr10_direct_trusts_declared_peak_and_composition_clamps_a_false_declaration() {
    let output = hdr10_output(203., 1000.);
    let target = hdr10_target(203., 1000.);
    let source = |cll| {
        plan(state(
            BufferFormat::Unorm10Rgb,
            Some(pq_description(NamedPrimaries::Bt2020, 0., 203., cll, None)),
            Representation::default(),
        ))
    };
    for cll in [None, Some(0.), Some(1000.01), Some(4000.)] {
        assert!(!source(cll).scanout_for(target).is_eligible(), "{cll:?}");
    }
    let video = source(Some(1000.));
    assert!(video.scanout_for(target).is_eligible());
    let decode = video.composite();
    let adapt = OutputAdapt::for_window(output.adapt_target().unwrap(), [decode]);
    assert_eq!(adapt.kind(), AdaptKind::ClampOnly);
    for (code, expected) in [(594, [594; 3]), (769, [769; 3]), (1023, [1023, 769, 1023])] {
        let c = f64::from(code) / 1023.;
        let [r, g, b, _] = adapt.apply(decode.apply([c, c, c, 1.]));
        let composited = (output.encode_plan().apply([r, g, b])[0] * 1023.).round() as i32;
        let shown = [false, true, false].map(|captured| {
            if !captured && video.scanout_for(target).is_eligible() {
                code
            } else {
                composited
            }
        });
        assert_eq!(shown, expected);
    }
}
