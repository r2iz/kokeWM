// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan 6.3 (W5; 3 の 22 and 23, ADR-029 decisions 27 and 28): the plane policy over
//! every combination of the output's color, the surface, a capture, the cursor and VRR. Each
//! surface's eligibility is koke-color's own (`SurfaceColorPlan::scanout` of the surface's
//! color state), so the combinations run the derivation and the policy together.
//!
//! The capture's levels are those the policy tells apart: a capture's path (the clip or the
//! tone-mapped encode of its target) is the capture's, not the output's, so both paths ride
//! as captures without the cursor; the third level embeds the cursor. The cursor "over a
//! surface" is the client's cursor surface (the pointer is on the client's window), "outside
//! a surface" the theme's image.

use koke_color::ycbcr::CodeDepth;
use koke_color::{
    BufferFormat, ImageDescription, Luminances, NamedPrimaries, ParametricParams, PrimariesParam,
    SurfaceColorPlan, SurfaceColorState, Tf,
};

use super::*;

/// The output's colors (6.3's first axis): SDR on 8-bit buffers, and HDR10 on 10-bit ones.
const OUTPUTS: [&str; 2] = ["sdr", "hdr10"];

/// The surfaces of 6.3, with their color states.
fn surfaces() -> [(&'static str, SurfaceColorState); 7] {
    let nits = |v| Nits::new(v).unwrap();
    // PQ's maximum is its minimum + 10000 cd/m²: the luminances differ by the reference.
    let pq = |reference: f64| {
        ImageDescription::parametric(ParametricParams {
            tf: Some(Tf::St2084Pq),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            luminances: Some(
                Luminances::new(nits(0.005), nits(10_000.0), nits(reference)).unwrap(),
            ),
            ..Default::default()
        })
        .unwrap()
    };
    let state = |description, format| SurfaceColorState {
        description,
        ..SurfaceColorState::untagged(format)
    };
    [
        (
            "untagged-xr24",
            SurfaceColorState::untagged(BufferFormat::Unorm8Rgb),
        ),
        // The output's own description: what a full-screen HDR10 player sets.
        (
            "pq-as-output",
            state(Some(pq(203.0)), BufferFormat::Unorm8Rgb),
        ),
        ("pq-other", state(Some(pq(100.0)), BufferFormat::Unorm8Rgb)),
        (
            "scrgb",
            state(
                Some(ImageDescription::windows_scrgb()),
                BufferFormat::Float16Rgb,
            ),
        ),
        (
            "nv12",
            SurfaceColorState::untagged(BufferFormat::Ycbcr420(CodeDepth::Bits8)),
        ),
        (
            "p010",
            state(Some(pq(203.0)), BufferFormat::Ycbcr420(CodeDepth::Bits10)),
        ),
        (
            "rgb10-sdr",
            SurfaceColorState::untagged(BufferFormat::Unorm10Rgb),
        ),
    ]
}

/// A capture's levels (6.3's third axis).
const CAPTURES: [(&str, Capture); 3] = [
    ("no-capture", Capture::None),
    ("capture-clip|tonemap", Capture::NoCursor),
    ("capture-embedded", Capture::Embedded),
];

/// The cursor's levels (6.3's fourth axis), with whether its buffer may bypass composition.
fn cursors() -> [(&'static str, CursorFacts); 4] {
    let pq = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
        ..Default::default()
    })
    .unwrap();
    let client = |description| CursorFacts::Surface {
        tree: false,
        buffer: CursorBuffer::ShmArgb8888,
        color: SurfaceColorPlan::new(&SurfaceColorState {
            description,
            ..SurfaceColorState::untagged(BufferFormat::Unorm8Rgb)
        })
        .unwrap()
        .scanout(),
        binary_alpha: true,
        buffer_size: px(32, 32),
        shown_size: px(32, 32),
    };
    [
        ("hidden", CursorFacts::Hidden),
        ("over-surface", client(None)),
        ("outside-surface", theme()),
        ("color-managed", client(Some(pq))),
    ]
}

/// VRR (6.3's last axis): off, or applied with cursor-only updates waiting for the content.
const VRR: [(&str, bool); 2] = [("vrr-off", false), ("vrr-on", true)];

#[test]
fn every_color_combination_scans_out_only_identity_color_to_an_sdr_output() {
    let mut count = 0;
    for output_color in OUTPUTS {
        for (surface, state) in surfaces() {
            let eligibility = SurfaceColorPlan::new(&state)
                .unwrap_or_else(|e| panic!("{surface}: {e}"))
                .scanout();
            for (capture_name, capture) in CAPTURES {
                for (cursor_name, cursor) in cursors() {
                    for (vrr_name, throttled) in VRR {
                        let at = format!(
                            "{output_color} {surface} {capture_name} {cursor_name} {vrr_name}"
                        );
                        let hdr_output = output_color == "hdr10";
                        let mut o = OutputFacts {
                            capture,
                            cursor_throttled: throttled,
                            ..output()
                        };
                        if hdr_output {
                            o.encode = hdr();
                            o.depth = Depth::Bits10;
                        }
                        let source = window(eligibility);
                        let f = FrameFacts {
                            cursor,
                            primary_candidate: Some(source),
                            overlay_candidates: vec![source],
                            ..frame()
                        };
                        let wish = decide(&o, &f);
                        check(&wish, hdr_output, eligibility, capture, cursor, &at);
                        count += 1;
                    }
                }
            }
        }
    }
    assert_eq!(count, 2 * 7 * 3 * 4 * 2);
}

/// 6.3's checks: no plane scans a client buffer out on an HDR output; on an SDR output only
/// an eligible surface is tried, and only without a capture; the cursor is on the cursor plane
/// only on an SDR output, without an embedding capture, if its buffer is eligible.
fn check(
    wish: &PlaneWish,
    hdr_output: bool,
    eligibility: ScanoutEligibility,
    capture: Capture,
    cursor: CursorFacts,
    at: &str,
) {
    let verdicts: Vec<Candidate> = wish
        .scanout
        .primary_candidate
        .iter()
        .chain(&wish.scanout.overlay_candidates)
        .copied()
        .collect();
    let tried = verdicts.contains(&Candidate::Try);
    let scanout_allowed = !hdr_output && capture == Capture::None;
    if hdr_output {
        assert!(!wish.flags.primary && !wish.flags.overlay, "{at}: {wish:?}");
        if capture == Capture::None {
            assert_eq!(
                wish.scanout.primary,
                ScanoutReason::Encode(EncodeBlock::Hdr),
                "{at}"
            );
        }
        assert!(!tried, "{at}: {verdicts:?}");
    }
    if capture != Capture::None {
        assert!(!wish.flags.primary && !wish.flags.overlay, "{at}");
        assert!(!tried, "{at}");
    }
    match eligibility {
        ScanoutEligibility::Eligible => {
            assert_eq!(tried, scanout_allowed, "{at}: {verdicts:?}");
            assert_eq!(wish.flags.primary, scanout_allowed, "{at}");
        }
        ScanoutEligibility::Ineligible(block) => {
            let not = Candidate::Not(CandidateReason::Ineligible(block));
            assert_eq!(verdicts, [not, not], "{at}");
            assert!(!wish.flags.primary, "{at}");
        }
    }

    let cursor_eligible = match cursor {
        CursorFacts::Hidden => None,
        CursorFacts::Policy { .. } => unreachable!("no cursor of the policy's in this table"),
        CursorFacts::Theme { .. } => Some(ScanoutEligibility::Eligible),
        CursorFacts::Surface { color, .. } => Some(color),
    };
    let expected = match cursor_eligible {
        None => CursorReason::Hidden,
        Some(_) if capture == Capture::Embedded => CursorReason::EmbeddedCapture,
        Some(_) if hdr_output => CursorReason::HdrOutput,
        Some(ScanoutEligibility::Eligible) => CursorReason::Plane,
        Some(ScanoutEligibility::Ineligible(block)) => {
            CursorReason::Misfit(CursorMisfit::Ineligible(block))
        }
    };
    assert_eq!(wish.cursor.reason, expected, "{at}");
    assert_eq!(wish.flags.cursor, expected == CursorReason::Plane, "{at}");
    if wish.flags.skip_cursor_only_updates {
        assert!(wish.flags.cursor, "{at}");
    }
}

/// The surfaces' eligibility (6.3's "見ること"): only the untagged 8-bit RGB one may bypass
/// composition; a PQ surface even with the output's own description, scRGB, YUV and RGB10
/// are always composited.
#[test]
fn only_the_untagged_rgb8_surface_of_six_three_is_eligible() {
    let eligible: Vec<&str> = surfaces()
        .into_iter()
        .filter(|(_, state)| {
            SurfaceColorPlan::new(state)
                .unwrap()
                .scanout()
                .is_eligible()
        })
        .map(|(name, _)| name)
        .collect();
    assert_eq!(eligible, ["untagged-xr24"]);
    let [_, untagged, ..] = cursors();
    assert!(
        matches!(
            untagged.1,
            CursorFacts::Surface {
                color: ScanoutEligibility::Eligible,
                ..
            }
        ),
        "the untagged client cursor"
    );
    let [.., colored] = cursors();
    assert!(matches!(
        colored.1,
        CursorFacts::Surface {
            color: ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged),
            ..
        }
    ));
}
