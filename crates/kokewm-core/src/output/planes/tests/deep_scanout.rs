// SPDX-License-Identifier: GPL-3.0-or-later
//! Plane policy tests for the three opt-in deep-scanout stages:
//! 1. 10-bit SDR RGB direct scanout (`[scanout] rgb10 = true`)
//! 2. HDR10 PQ/BT.2020 direct scanout (`[scanout] hdr10 = true`)
//! 3. HDR10 hardware cursor (`[cursor] hdr_plane = true`)

use koke_color::{ScanoutBlock, ScanoutEligibility};
use koke_geom::Transform;

use super::{ELIGIBLE, NOT_RGB8, PLANE, frame, hdr, output, px, sdr, window};
use crate::output::planes::{
    Candidate, CandidateReason, Capture, CursorBuffer, CursorFacts, CursorMisfit, CursorPath,
    CursorReason, DecorationFacts, Depth, EncodeBlock, FrameFacts, OutputFacts, PlaneSettings,
    ScanoutReason, SourceBuffer, SourceFacts, decide,
};
use crate::output::scanout_planes::NotTakenAt;

fn sdr10_output() -> OutputFacts {
    OutputFacts {
        encode: sdr(),
        depth: Depth::Bits10,
        cursor_plane_hdr_verified: false,
        settings: PlaneSettings {
            direct: true,
            overlay: true,
            rgb10: true,
            hdr10: false,
            cursor_plane: true,
            hdr_cursor_plane: false,
        },
        ..output()
    }
}

fn hdr10_output(hdr10: bool, hdr_cursor_plane: bool) -> OutputFacts {
    OutputFacts {
        encode: hdr(),
        depth: Depth::Bits10,
        cursor_plane_hdr_verified: true,
        settings: PlaneSettings {
            direct: true,
            overlay: true,
            rgb10: false,
            hdr10,
            cursor_plane: true,
            hdr_cursor_plane,
        },
        ..output()
    }
}

fn binary_theme() -> CursorFacts {
    CursorFacts::Theme {
        size: px(32, 32),
        binary_alpha: true,
    }
}

fn fractional_theme() -> CursorFacts {
    CursorFacts::Theme {
        size: px(32, 32),
        binary_alpha: false,
    }
}

fn client_cursor(binary_alpha: bool) -> CursorFacts {
    CursorFacts::Surface {
        tree: false,
        buffer: CursorBuffer::ShmArgb8888,
        color: ELIGIBLE,
        binary_alpha,
        buffer_size: px(32, 32),
        shown_size: px(32, 32),
    }
}

#[test]
fn stage1_rgb10_sdr_is_independently_reachable_and_opt_in() {
    let mut off = sdr10_output();
    off.settings.rgb10 = false;
    let mut f = frame();
    f.cursor = CursorFacts::Hidden;
    let wish = decide(&off, &f);
    assert_eq!(
        wish.scanout.primary,
        ScanoutReason::Encode(EncodeBlock::Depth10)
    );
    assert_eq!(
        wish.scanout.overlay,
        ScanoutReason::Encode(EncodeBlock::Depth10)
    );
    assert!(!wish.flags.primary && !wish.flags.overlay);

    let on = sdr10_output();
    let wish = decide(&on, &f);
    assert_eq!(wish.scanout.primary, ScanoutReason::Allowed);
    assert_eq!(wish.scanout.overlay, ScanoutReason::OverlayDisabled);
    assert!(wish.flags.primary && !wish.flags.overlay);
    assert_eq!(wish.scanout.primary_candidate, Some(Candidate::Try));
    assert_eq!(
        wish.scanout.overlay_candidates,
        [Candidate::Not(CandidateReason::PlaneBlocked)]
    );

    let mut with_hw_cursor = frame();
    with_hw_cursor.cursor = fractional_theme();
    let wish = decide(&on, &with_hw_cursor);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert!(wish.flags.primary && !wish.flags.overlay && wish.flags.cursor);

    let mut no_cursor_plane = sdr10_output();
    no_cursor_plane.settings.cursor_plane = false;
    let wish = decide(&no_cursor_plane, &with_hw_cursor);
    assert_eq!(wish.cursor.path, CursorPath::Composited);
    assert_eq!(wish.scanout.primary, ScanoutReason::SoftwareCursor);
    assert_eq!(wish.scanout.overlay, ScanoutReason::SoftwareCursor);
    assert!(!wish.flags.primary && !wish.flags.overlay);

    let mut cap = sdr10_output();
    cap.capture = Capture::NoCursor;
    assert_eq!(decide(&cap, &f).scanout.primary, ScanoutReason::Capture);

    let mut fx = f.clone();
    fx.framebuffer_effect = true;
    assert_eq!(
        decide(&on, &fx).scanout.primary,
        ScanoutReason::FramebufferEffect
    );

    let mut post = f.clone();
    post.post_pass = true;
    assert_eq!(decide(&on, &post).scanout.primary, ScanoutReason::PostPass);

    let mut non_id = f.clone();
    non_id.primary_candidate = Some(SourceFacts {
        visual_identity: false,
        ..window(ELIGIBLE)
    });
    assert!(!decide(&on, &non_id).flags.primary);

    let mut bad_fmt = f.clone();
    bad_fmt.primary_candidate = Some(window(NOT_RGB8));
    assert!(!decide(&on, &bad_fmt).flags.primary);
}

#[test]
fn stage2_hdr10_is_independently_reachable_and_enforces_alpha_and_cursor_safety() {
    let mut f = FrameFacts {
        framebuffer_effect: false,
        post_pass: false,
        cursor: CursorFacts::Hidden,
        cursor_corrected: false,
        cursor_decoration: None,
        primary_candidate: Some(window(ELIGIBLE)),
        overlay_candidates: vec![window(ELIGIBLE), window(ELIGIBLE)],
    };

    let off = hdr10_output(false, false);
    let wish = decide(&off, &f);
    assert_eq!(
        wish.scanout.primary,
        ScanoutReason::Encode(EncodeBlock::Hdr)
    );
    assert_eq!(
        wish.scanout.overlay,
        ScanoutReason::Encode(EncodeBlock::Hdr)
    );
    assert!(!wish.flags.primary && !wish.flags.overlay);

    let stage2_only = hdr10_output(true, false);
    let wish = decide(&stage2_only, &f);
    assert_eq!(wish.scanout.primary, ScanoutReason::Allowed);
    assert_eq!(wish.scanout.overlay, ScanoutReason::OverlayDisabled);
    assert!(wish.flags.primary && !wish.flags.overlay);
    assert_eq!(wish.scanout.primary_candidate, Some(Candidate::Try));
    assert_eq!(
        wish.scanout.overlay_candidates,
        [
            Candidate::Not(CandidateReason::PlaneBlocked),
            Candidate::Not(CandidateReason::PlaneBlocked),
        ]
    );

    let mut bits8 = stage2_only.clone();
    bits8.depth = Depth::Bits8;
    assert_eq!(
        decide(&bits8, &f).scanout.primary,
        ScanoutReason::Encode(EncodeBlock::Hdr)
    );

    f.cursor = binary_theme();
    let wish = decide(&stage2_only, &f);
    assert_eq!(wish.cursor.path, CursorPath::Composited);
    assert_eq!(wish.cursor.reason, CursorReason::HdrOutput);
    assert_eq!(wish.scanout.primary, ScanoutReason::SoftwareCursor);
    assert_eq!(wish.scanout.overlay, ScanoutReason::SoftwareCursor);
    assert!(!wish.flags.primary && !wish.flags.overlay);

    for mode in [Capture::NoCursor, Capture::Embedded] {
        let mut cap = hdr10_output(true, true);
        cap.capture = mode;
        let wish = decide(&cap, &f);
        assert_eq!(wish.scanout.primary, ScanoutReason::Capture, "{mode:?}");
        assert_eq!(wish.scanout.overlay, ScanoutReason::Capture, "{mode:?}");
        assert!(!wish.flags.primary && !wish.flags.overlay, "{mode:?}");
    }

    let mut f_hidden = f.clone();
    f_hidden.cursor = CursorFacts::Hidden;
    for bad in [
        SourceBuffer::NotDmabuf,
        SourceBuffer::Dmabuf(ScanoutEligibility::Ineligible(ScanoutBlock::Format)),
        SourceBuffer::Dmabuf(ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)),
        SourceBuffer::Dmabuf(ScanoutEligibility::Ineligible(ScanoutBlock::Representation)),
        SourceBuffer::Dmabuf(ScanoutEligibility::Ineligible(ScanoutBlock::Alpha)),
    ] {
        f_hidden.primary_candidate = Some(SourceFacts {
            buffer: bad,
            ..window(ELIGIBLE)
        });
        assert!(!decide(&stage2_only, &f_hidden).flags.primary, "{bad:?}");
    }
}

#[test]
fn stage3_hdr_cursor_is_independently_reachable_and_requires_verified_plane_and_binary_alpha() {
    let mut f = frame();
    f.cursor = binary_theme();

    let stage3_only = hdr10_output(false, true);
    let wish = decide(&stage3_only, &f);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert_eq!(wish.cursor.reason, CursorReason::Plane);
    assert!(wish.flags.cursor);
    assert!(!wish.flags.primary && !wish.flags.overlay);

    let mut fx = f.clone();
    fx.framebuffer_effect = true;
    assert!(!decide(&stage3_only, &fx).flags.cursor);
    let mut post = f.clone();
    post.post_pass = true;
    assert!(!decide(&stage3_only, &post).flags.cursor);
    let mut decorated = f.clone();
    decorated.cursor_decoration = Some(DecorationFacts::default());
    assert!(!decide(&stage3_only, &decorated).flags.cursor);

    let mut client_f = f.clone();
    client_f.cursor = client_cursor(true);
    let wish = decide(&stage3_only, &client_f);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert!(wish.flags.cursor);

    for cur in [fractional_theme(), client_cursor(false)] {
        let mut frac = f.clone();
        frac.cursor = cur;
        let wish = decide(&stage3_only, &frac);
        assert_eq!(wish.cursor.path, CursorPath::Composited);
        assert_eq!(
            wish.cursor.reason,
            CursorReason::Misfit(CursorMisfit::FractionalAlpha)
        );
        assert!(!wish.flags.cursor);
    }

    let mut unverified = stage3_only.clone();
    unverified.cursor_plane_hdr_verified = false;
    let wish = decide(&unverified, &f);
    assert_eq!(wish.cursor.path, CursorPath::Composited);
    assert_eq!(wish.cursor.reason, CursorReason::HdrPlaneUnverified);
    assert!(!wish.flags.cursor);

    let mut emb = stage3_only.clone();
    emb.capture = Capture::Embedded;
    assert_eq!(
        decide(&emb, &f).cursor.reason,
        CursorReason::EmbeddedCapture
    );
    let mut meta = stage3_only.clone();
    meta.capture = Capture::NoCursor;
    assert_eq!(decide(&meta, &f).cursor.path, CursorPath::Plane);

    let mut rot = stage3_only.clone();
    rot.transform = Transform::_90;
    assert_eq!(decide(&rot, &f).cursor.reason, CursorReason::Transform);

    let mut no_plane = stage3_only.clone();
    no_plane.cursor_plane = None;
    assert_eq!(decide(&no_plane, &f).cursor.reason, CursorReason::NoPlane);

    let mut resting = stage3_only.clone();
    resting.cursor_rest = Some(NotTakenAt::Test);
    assert_eq!(
        decide(&resting, &f).cursor.reason,
        CursorReason::Resting(NotTakenAt::Test)
    );

    let mut huge = f.clone();
    huge.cursor = CursorFacts::Theme {
        size: px(PLANE + 1, 32),
        binary_alpha: true,
    };
    assert_eq!(
        decide(&stage3_only, &huge).cursor.reason,
        CursorReason::Misfit(CursorMisfit::TooLarge)
    );

    let both = hdr10_output(true, true);
    let mut both_f = FrameFacts {
        framebuffer_effect: false,
        post_pass: false,
        cursor: binary_theme(),
        cursor_corrected: false,
        cursor_decoration: None,
        primary_candidate: Some(window(ELIGIBLE)),
        overlay_candidates: vec![window(ELIGIBLE)],
    };
    let wish = decide(&both, &both_f);
    assert!(wish.flags.primary && !wish.flags.overlay && wish.flags.cursor);

    both_f.cursor = fractional_theme();
    let wish = decide(&both, &both_f);
    assert!(!wish.flags.cursor);
    assert!(!wish.flags.primary && !wish.flags.overlay);
    assert_eq!(wish.scanout.primary, ScanoutReason::SoftwareCursor);
}
