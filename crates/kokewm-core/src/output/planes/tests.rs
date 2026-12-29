// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the plane policy (m5a-plan 6.2, m5a-tables 1, 2 and 5.1): every row of the tables,
//! that the first matching row wins, and the invariants over every combination of 5.1's
//! axes against the golden table `tests/golden/planes.txt` (`KOKE_REGEN=1` writes it).

use std::fmt::Write as _;

use koke_color::{DisplayLuminance, Nits, OutputColor};
use koke_color::{ScanoutBlock, ScanoutEligibility};
use koke_geom::{OutputPhysical, Size, Transform};
use smithay::backend::allocator::Fourcc;

use super::*;

mod color;
mod correction;
mod deep_scanout;

fn px(w: i32, h: i32) -> Size<i32, OutputPhysical> {
    Size::new(w, h).unwrap()
}

fn sdr() -> EncodeFacts {
    EncodeFacts::of(&OutputColor::Sdr.encode_plan())
}

fn hdr() -> EncodeFacts {
    let nits = |v| Nits::new(v).unwrap();
    EncodeFacts::of(
        &OutputColor::Hdr10 {
            reference_white: nits(203.0),
            display: DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(800.0),
                min: nits(0.1),
            },
        }
        .encode_plan(),
    )
}

/// The largest cursor of the outputs' planes in the tests.
const PLANE: i32 = 256;

/// An output on which every plane is allowed.
fn output() -> OutputFacts {
    OutputFacts {
        encode: sdr(),
        lut: None,
        depth: Depth::Bits8,
        transform: Transform::Normal,
        capture: Capture::None,
        indicator: false,
        locked: false,
        cursor_plane: Some(px(PLANE, PLANE)),
        cursor_plane_hdr_verified: false,
        cursor_rest: None,
        cursor_throttled: false,
        settings: PlaneSettings {
            direct: true,
            overlay: true,
            rgb10: false,
            hdr10: false,
            cursor_plane: true,
            hdr_cursor_plane: false,
        },
    }
}

/// A buffer that may bypass composition (8-bit RGB, untagged or of an identity decode).
const ELIGIBLE: ScanoutEligibility = ScanoutEligibility::Eligible;
/// A buffer of a format no plane shows as composition would (10-bit RGB, YUV, ...).
const NOT_RGB8: ScanoutEligibility = ScanoutEligibility::Ineligible(ScanoutBlock::Format);

fn window(eligibility: ScanoutEligibility) -> SourceFacts {
    SourceFacts {
        buffer: SourceBuffer::Dmabuf(eligibility),
        visual_identity: true,
        uses_layer: false,
        lock_surface: false,
    }
}

fn lock_surface() -> SourceFacts {
    SourceFacts {
        lock_surface: true,
        ..window(ELIGIBLE)
    }
}

/// A 24-pixel theme cursor at scale 1.5.
fn theme() -> CursorFacts {
    CursorFacts::Theme {
        size: px(36, 36),
        binary_alpha: true,
    }
}

fn client_cursor(buffer: (i32, i32), shown: (i32, i32)) -> CursorFacts {
    CursorFacts::Surface {
        tree: false,
        buffer: CursorBuffer::ShmArgb8888,
        color: ELIGIBLE,
        binary_alpha: true,
        buffer_size: px(buffer.0, buffer.1),
        shown_size: px(shown.0, shown.1),
    }
}

/// The picture of a cursor of the policy's that replaces the plain one, shown at `shown`.
fn policy(picture: (i32, i32), shown: (i32, i32)) -> CursorFacts {
    CursorFacts::Policy {
        picture_size: px(picture.0, picture.1),
        shown_size: px(shown.0, shown.1),
    }
}

/// A frame with a candidate for each plane, all of which may be tried.
fn frame() -> FrameFacts {
    FrameFacts {
        framebuffer_effect: false,
        post_pass: false,
        cursor: theme(),
        cursor_corrected: false,
        cursor_decoration: None,
        primary_candidate: Some(window(ELIGIBLE)),
        overlay_candidates: vec![window(ELIGIBLE)],
    }
}

type Set = fn(&mut OutputFacts, &mut FrameFacts);

// m5a-tables 1.2: the output's decision.

/// The conditions of 1.2's rows, by name.
const SCANOUT_ROWS: [(&str, Set); 12] = [
    ("direct off", |o, _| o.settings.direct = false),
    ("capture without the cursor", |o, _| {
        o.capture = Capture::NoCursor
    }),
    ("embedded capture", |o, _| o.capture = Capture::Embedded),
    ("capture indicator", |o, _| o.indicator = true),
    ("locked", |o, _| o.locked = true),
    ("HDR encode", |o, _| o.encode = hdr()),
    ("corrected", |o, _| o.lut = Some(correction::swap())),
    ("10-bit buffers", |o, _| o.depth = Depth::Bits10),
    ("framebuffer effect", |_, f| f.framebuffer_effect = true),
    ("post pass", |_, f| f.post_pass = true),
    ("overlay off", |o, _| o.settings.overlay = false),
    ("no candidate", |_, f| {
        f.primary_candidate = None;
        f.overlay_candidates.clear();
    }),
];

fn set(name: &str) -> Set {
    SCANOUT_ROWS
        .iter()
        .find(|(row, _)| *row == name)
        .unwrap_or_else(|| panic!("no row {name}"))
        .1
}

fn decide_with(sets: &[Set]) -> PlaneWish {
    let (mut o, mut f) = (output(), frame());
    for set in sets {
        set(&mut o, &mut f);
    }
    decide(&o, &f)
}

#[test]
fn each_row_of_the_output_scanout_table_alone() {
    use ScanoutReason::*;
    let hdr_block = Encode(EncodeBlock::Hdr);
    let depth_block = Encode(EncodeBlock::Depth10);
    let corrected = Encode(EncodeBlock::Corrected);
    // (row, primary flag, primary reason, overlay flag, overlay reason)
    let table = [
        ("direct off", false, Disabled, false, Disabled),
        ("capture without the cursor", false, Capture, false, Capture),
        ("embedded capture", false, Capture, false, Capture),
        ("capture indicator", false, Indicator, false, Indicator),
        // The frame's primary candidate is a window's surface, which the lock stops.
        ("locked", false, Locked, false, Locked),
        ("HDR encode", false, hdr_block, false, hdr_block),
        ("corrected", false, corrected, false, corrected),
        ("10-bit buffers", false, depth_block, false, depth_block),
        (
            "framebuffer effect",
            false,
            FramebufferEffect,
            false,
            FramebufferEffect,
        ),
        ("post pass", false, PostPass, false, PostPass),
        ("overlay off", true, Allowed, false, OverlayDisabled),
        ("no candidate", false, NoCandidate, true, NoCandidate),
    ];
    for (row, primary_flag, primary, overlay_flag, overlay) in table {
        let wish = decide_with(&[set(row)]);
        assert_eq!(wish.scanout.primary, primary, "{row}");
        assert_eq!(wish.scanout.overlay, overlay, "{row}");
        assert_eq!(wish.flags.primary, primary_flag, "{row}");
        assert_eq!(wish.flags.overlay, overlay_flag, "{row}");
    }
    let wish = decide(&output(), &frame());
    assert_eq!(
        (wish.scanout.primary, wish.scanout.overlay),
        (Allowed, Allowed)
    );
    assert!(wish.flags.primary && wish.flags.overlay);
    assert_eq!(wish.scanout.primary_candidate, Some(Candidate::Try));
    assert_eq!(wish.scanout.overlay_candidates, [Candidate::Try]);
}

/// The first matching row wins: with a row's condition and those of every row below it,
/// the row decides. The lock only narrows the primary plane to the lock surface, so the
/// rows that stop scanout outright come before it there (I3, I6).
#[test]
fn the_first_matching_row_of_the_output_scanout_table_wins() {
    use ScanoutReason::*;
    let primary_order = [
        ("direct off", Disabled),
        ("capture without the cursor", Capture),
        ("capture indicator", Indicator),
        ("HDR encode", Encode(EncodeBlock::Hdr)),
        ("corrected", Encode(EncodeBlock::Corrected)),
        ("10-bit buffers", Encode(EncodeBlock::Depth10)),
        ("framebuffer effect", FramebufferEffect),
        ("post pass", PostPass),
        ("locked", Locked),
        ("no candidate", NoCandidate),
    ];
    let overlay_order = [
        ("direct off", Disabled),
        ("capture without the cursor", Capture),
        ("capture indicator", Indicator),
        ("locked", Locked),
        ("HDR encode", Encode(EncodeBlock::Hdr)),
        ("corrected", Encode(EncodeBlock::Corrected)),
        ("10-bit buffers", Encode(EncodeBlock::Depth10)),
        ("framebuffer effect", FramebufferEffect),
        ("post pass", PostPass),
        ("overlay off", OverlayDisabled),
        ("no candidate", NoCandidate),
    ];
    for i in 0..primary_order.len() {
        let sets: Vec<Set> = primary_order[i..].iter().map(|(row, _)| set(row)).collect();
        let (row, reason) = primary_order[i];
        assert_eq!(decide_with(&sets).scanout.primary, reason, "{row}");
    }
    for i in 0..overlay_order.len() {
        let sets: Vec<Set> = overlay_order[i..].iter().map(|(row, _)| set(row)).collect();
        let (row, reason) = overlay_order[i];
        assert_eq!(decide_with(&sets).scanout.overlay, reason, "{row}");
    }
}

// m5a-tables 1.3: the candidates' verdicts.

#[test]
fn each_row_of_the_candidate_table() {
    use CandidateReason::*;
    let not_dmabuf = SourceFacts {
        buffer: SourceBuffer::NotDmabuf,
        ..window(ELIGIBLE)
    };
    let effect = SourceFacts {
        visual_identity: false,
        ..window(ELIGIBLE)
    };
    let layer = SourceFacts {
        uses_layer: true,
        ..window(ELIGIBLE)
    };
    let table = [
        ("not a dmabuf", not_dmabuf, Candidate::Not(NotDmabuf)),
        ("an effect", effect, Candidate::Not(Effect)),
        ("the window's layer", layer, Candidate::Not(Layer)),
        (
            "not 8-bit RGB",
            window(NOT_RGB8),
            Candidate::Not(Ineligible(ScanoutBlock::Format)),
        ),
        (
            "straight α",
            window(ScanoutEligibility::Ineligible(ScanoutBlock::Alpha)),
            Candidate::Not(Ineligible(ScanoutBlock::Alpha)),
        ),
        (
            "representation metadata",
            window(ScanoutEligibility::Ineligible(ScanoutBlock::Representation)),
            Candidate::Not(Ineligible(ScanoutBlock::Representation)),
        ),
        (
            "color-managed",
            window(ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)),
            Candidate::Not(Ineligible(ScanoutBlock::ColorManaged)),
        ),
        ("eligible", window(ELIGIBLE), Candidate::Try),
    ];
    for (name, source, verdict) in table {
        let mut f = frame();
        f.primary_candidate = Some(source);
        f.overlay_candidates = vec![source];
        let wish = decide(&output(), &f);
        assert_eq!(wish.scanout.primary_candidate, Some(verdict), "{name}");
        assert_eq!(wish.scanout.overlay_candidates, [verdict], "{name}");
    }
}

#[test]
fn the_first_matching_row_of_the_candidate_table_wins() {
    use CandidateReason::*;
    type SetSource = fn(&mut SourceFacts);
    let rows: [(CandidateReason, SetSource); 4] = [
        (NotDmabuf, |s| s.buffer = SourceBuffer::NotDmabuf),
        (Effect, |s| s.visual_identity = false),
        (Layer, |s| s.uses_layer = true),
        (Ineligible(ScanoutBlock::ColorManaged), |s| {
            s.buffer =
                SourceBuffer::Dmabuf(ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged))
        }),
    ];
    for i in 0..rows.len() {
        let mut source = window(ELIGIBLE);
        // From the last row up, so that the last row's buffer does not undo NotDmabuf.
        for (_, set) in rows[i..].iter().rev() {
            set(&mut source);
        }
        let mut o = output();
        // The output's own rows come after the candidate's.
        o.capture = Capture::NoCursor;
        o.locked = true;
        let f = FrameFacts {
            primary_candidate: Some(source),
            overlay_candidates: vec![source],
            ..frame()
        };
        let wish = decide(&o, &f);
        let reason = rows[i].0;
        assert_eq!(wish.scanout.primary_candidate, Some(Candidate::Not(reason)));
        assert_eq!(wish.scanout.overlay_candidates, [Candidate::Not(reason)]);
    }
}

/// Smithay tries the primary plane for the last element left whatever its kind (the kinds
/// narrow the overlay and the cursor planes only; CP-M5a-1 C2-1), so the primary flag rises
/// only with a tried primary candidate: not without one, with overlay candidates only, with
/// a candidate not tried, or while locked with a window's surface, although the output
/// allows the plane.
#[test]
fn the_primary_flag_rises_only_with_a_tried_primary_candidate() {
    use ScanoutReason::*;
    let not_dmabuf = SourceFacts {
        buffer: SourceBuffer::NotDmabuf,
        ..window(ELIGIBLE)
    };
    let effect = SourceFacts {
        visual_identity: false,
        ..window(ELIGIBLE)
    };
    let layer = SourceFacts {
        uses_layer: true,
        ..window(ELIGIBLE)
    };
    let no_candidate = FrameFacts {
        primary_candidate: None,
        overlay_candidates: Vec::new(),
        ..frame()
    };
    let overlay_only = FrameFacts {
        primary_candidate: None,
        ..frame()
    };
    let mut cases = vec![
        ("no candidate", output(), no_candidate, NoCandidate),
        (
            "overlay candidates only",
            output(),
            overlay_only,
            NoCandidate,
        ),
    ];
    for (name, source) in [
        ("not a dmabuf", not_dmabuf),
        ("an effect", effect),
        ("the window's layer", layer),
        ("YUV", window(NOT_RGB8)),
    ] {
        let f = FrameFacts {
            primary_candidate: Some(source),
            ..frame()
        };
        cases.push((name, output(), f, Allowed));
    }
    let locked = OutputFacts {
        locked: true,
        ..output()
    };
    cases.push((
        "a window's surface while locked",
        locked.clone(),
        frame(),
        Locked,
    ));

    for (name, o, f, reason) in cases {
        let wish = decide(&o, &f);
        assert_eq!(wish.scanout.primary, reason, "{name}");
        assert_ne!(
            wish.scanout.primary_candidate,
            Some(Candidate::Try),
            "{name}"
        );
        assert!(!wish.flags.primary, "{name}: {wish:?}");
    }
    let tried = decide(&output(), &frame());
    assert!(tried.flags.primary, "{tried:?}");
    let lock = FrameFacts {
        primary_candidate: Some(lock_surface()),
        ..frame()
    };
    let tried = decide(&locked, &lock);
    assert!(tried.flags.primary && !tried.flags.overlay, "{tried:?}");
}

/// While locked, a window's surface is no candidate and the lock surface is one for the
/// primary plane only (I2).
#[test]
fn only_the_lock_surface_is_tried_while_locked() {
    let mut o = output();
    o.locked = true;
    let wish = decide(
        &o,
        &FrameFacts {
            primary_candidate: Some(lock_surface()),
            overlay_candidates: vec![lock_surface(), window(ELIGIBLE)],
            ..frame()
        },
    );
    assert_eq!(wish.scanout.primary_candidate, Some(Candidate::Try));
    assert!(wish.flags.primary);
    assert_eq!(
        wish.scanout.overlay_candidates,
        [
            Candidate::Not(CandidateReason::PlaneBlocked),
            Candidate::Not(CandidateReason::Locked)
        ]
    );
    let wish = decide(&o, &frame());
    assert_eq!(
        wish.scanout.primary_candidate,
        Some(Candidate::Not(CandidateReason::Locked))
    );
    assert!(!wish.flags.primary);
    // The rows after the lock's (here HDR) stop the lock surface too.
    o.encode = hdr();
    let wish = decide(
        &o,
        &FrameFacts {
            primary_candidate: Some(lock_surface()),
            ..frame()
        },
    );
    assert_eq!(
        wish.scanout.primary_candidate,
        Some(Candidate::Not(CandidateReason::PlaneBlocked))
    );
    assert!(!wish.flags.primary);
}

#[test]
fn a_candidate_of_a_blocked_plane_is_not_tried() {
    use ScanoutReason::*;
    for (row, _) in SCANOUT_ROWS {
        let wish = decide_with(&[set(row)]);
        if !matches!(wish.scanout.primary, Locked | NoCandidate | Allowed) {
            assert_eq!(
                wish.scanout.primary_candidate,
                Some(Candidate::Not(CandidateReason::PlaneBlocked)),
                "{row}"
            );
        }
        // A window's surface while locked is stopped by its own row first.
        if !wish.flags.overlay && row != "locked" {
            assert_eq!(
                wish.scanout.overlay_candidates,
                [Candidate::Not(CandidateReason::PlaneBlocked)],
                "{row}"
            );
        }
    }
}

/// At most four overlay candidates are tried, the largest first; one Smithay may not try
/// takes no place among them.
#[test]
fn overlay_candidates_after_the_fourth_tried_one_are_not_tried() {
    let mut f = frame();
    f.overlay_candidates = vec![window(ELIGIBLE); 6];
    f.overlay_candidates[2] = window(NOT_RGB8);
    let wish = decide(&output(), &f);
    let not = Candidate::Not;
    assert_eq!(
        wish.scanout.overlay_candidates,
        [
            Candidate::Try,
            Candidate::Try,
            not(CandidateReason::Ineligible(ScanoutBlock::Format)),
            Candidate::Try,
            Candidate::Try,
            not(CandidateReason::OverlayLimit),
        ]
    );
    assert_eq!(MAX_OVERLAY_CANDIDATES, 4);
}

// m5a-tables 2.1 and 2.2: the cursor.

const CURSOR_ROWS: [(&str, Set); 7] = [
    ("hidden", |_, f| f.cursor = CursorFacts::Hidden),
    ("plane off", |o, _| o.settings.cursor_plane = false),
    ("embedded capture", |o, _| o.capture = Capture::Embedded),
    ("HDR encode", |o, _| o.encode = hdr()),
    ("rotated", |o, _| o.transform = Transform::_90),
    ("no plane", |o, _| o.cursor_plane = None),
    ("resting", |o, _| o.cursor_rest = Some(NotTakenAt::Unknown)),
];

fn cursor_set(name: &str) -> Set {
    CURSOR_ROWS
        .iter()
        .find(|(row, _)| *row == name)
        .unwrap_or_else(|| panic!("no row {name}"))
        .1
}

#[test]
fn each_row_of_the_cursor_table_alone() {
    use CursorPath::*;
    use CursorReason as R;
    let table = [
        ("hidden", Hidden, R::Hidden),
        ("plane off", Composited, R::Disabled),
        ("embedded capture", Composited, R::EmbeddedCapture),
        ("HDR encode", Composited, R::HdrOutput),
        ("rotated", Composited, R::Transform),
        ("no plane", Composited, R::NoPlane),
        ("resting", Composited, R::Resting(NotTakenAt::Unknown)),
    ];
    for (row, path, reason) in table {
        let wish = decide_with(&[cursor_set(row)]);
        assert_eq!(wish.cursor, CursorWish { path, reason }, "{row}");
        assert!(
            !wish.flags.cursor && !wish.flags.skip_cursor_only_updates,
            "{row}"
        );
    }
    let wish = decide(&output(), &frame());
    assert_eq!(
        wish.cursor,
        CursorWish {
            path: Plane,
            reason: R::Plane
        }
    );
    assert!(wish.flags.cursor && !wish.flags.skip_cursor_only_updates);
}

#[test]
fn the_first_matching_row_of_the_cursor_table_wins() {
    for i in 0..CURSOR_ROWS.len() {
        let mut o = output();
        let mut f = frame();
        // The fit (row 8) fails too.
        f.cursor = CursorFacts::Theme {
            size: px(PLANE + 1, 8),
            binary_alpha: true,
        };
        for (_, set) in &CURSOR_ROWS[i..] {
            set(&mut o, &mut f);
        }
        let (row, _) = CURSOR_ROWS[i];
        let alone = decide_with(&[cursor_set(row)]).cursor;
        assert_eq!(decide(&o, &f).cursor, alone, "{row}");
    }
}

#[test]
fn every_transform_but_normal_composites_the_cursor() {
    for transform in Transform::ALL {
        let mut o = output();
        o.transform = transform;
        let reason = decide(&o, &frame()).cursor.reason;
        if transform == Transform::Normal {
            assert_eq!(reason, CursorReason::Plane);
        } else {
            assert_eq!(reason, CursorReason::Transform, "{transform:?}");
        }
    }
}

#[test]
fn the_rest_keeps_its_point() {
    for at in [
        NotTakenAt::Claim,
        NotTakenAt::Allocate,
        NotTakenAt::Export,
        NotTakenAt::Copy,
        NotTakenAt::Test,
        NotTakenAt::Unknown,
    ] {
        let mut o = output();
        o.cursor_rest = Some(at);
        assert_eq!(
            decide(&o, &frame()).cursor.reason,
            CursorReason::Resting(at)
        );
    }
}

/// The cursor may stay on the plane through the scanout's stops but HDR (J-1336: a post pass
/// does not distort the tile's cursor either) and on 10-bit SDR (m5a-plan 3 の 2).
#[test]
fn the_cursor_plane_does_not_follow_the_scanout_rows() {
    for row in [
        "direct off",
        "capture without the cursor",
        "locked",
        "10-bit buffers",
        "framebuffer effect",
        "post pass",
        "overlay off",
        "no candidate",
    ] {
        assert_eq!(
            decide_with(&[set(row)]).cursor.reason,
            CursorReason::Plane,
            "{row}"
        );
    }
}

#[test]
fn a_throttled_output_skips_cursor_only_updates_of_the_plane_only() {
    let mut o = output();
    o.cursor_throttled = true;
    let flags = decide(&o, &frame()).flags;
    assert!(flags.cursor && flags.skip_cursor_only_updates);
    o.transform = Transform::_180;
    let flags = decide(&o, &frame()).flags;
    assert!(!flags.cursor && !flags.skip_cursor_only_updates);
}

#[test]
fn each_row_of_the_cursor_fit_table() {
    use CursorMisfit::*;
    let surface = |tree, buffer, size: i32| CursorFacts::Surface {
        tree,
        buffer,
        color: ELIGIBLE,
        binary_alpha: true,
        buffer_size: px(size, size),
        shown_size: px(size, size),
    };
    let colored = |block| CursorFacts::Surface {
        tree: false,
        buffer: CursorBuffer::ShmArgb8888,
        color: ScanoutEligibility::Ineligible(block),
        binary_alpha: true,
        buffer_size: px(32, 32),
        shown_size: px(32, 32),
    };
    let table = [
        (
            "a theme image of the plane's size",
            CursorFacts::Theme {
                size: px(PLANE, PLANE),
                binary_alpha: true,
            },
            None,
        ),
        (
            "a theme image too wide",
            CursorFacts::Theme {
                size: px(PLANE + 1, 8),
                binary_alpha: true,
            },
            Some(TooLarge),
        ),
        (
            "a theme image too high",
            CursorFacts::Theme {
                size: px(8, PLANE + 1),
                binary_alpha: true,
            },
            Some(TooLarge),
        ),
        (
            "subsurfaces",
            surface(true, CursorBuffer::ShmArgb8888, 32),
            Some(SurfaceTree),
        ),
        (
            "a dmabuf",
            surface(false, CursorBuffer::Dmabuf, 32),
            Some(Dmabuf),
        ),
        (
            "shm not ARGB8888",
            surface(false, CursorBuffer::ShmOther, 32),
            Some(Format),
        ),
        (
            "a color-managed surface (ADR-029 decision 27)",
            colored(ScanoutBlock::ColorManaged),
            Some(Ineligible(ScanoutBlock::ColorManaged)),
        ),
        (
            "straight α",
            colored(ScanoutBlock::Alpha),
            Some(Ineligible(ScanoutBlock::Alpha)),
        ),
        (
            "representation metadata",
            colored(ScanoutBlock::Representation),
            Some(Ineligible(ScanoutBlock::Representation)),
        ),
        (
            "a buffer scale",
            client_cursor((32, 32), (64, 64)),
            Some(Scaled),
        ),
        (
            "a viewport",
            client_cursor((32, 32), (32, 40)),
            Some(Scaled),
        ),
        (
            "a surface too large",
            surface(false, CursorBuffer::ShmArgb8888, PLANE + 1),
            Some(TooLarge),
        ),
        (
            "a surface of the plane's size",
            surface(false, CursorBuffer::ShmArgb8888, PLANE),
            None,
        ),
        (
            "a policy's picture of the plane's size",
            policy((PLANE, PLANE), (PLANE, PLANE)),
            None,
        ),
        (
            "a policy's picture too wide",
            policy((PLANE + 1, 8), (PLANE + 1, 8)),
            Some(TooLarge),
        ),
        (
            "a policy's picture too high",
            policy((8, PLANE + 1), (8, PLANE + 1)),
            Some(TooLarge),
        ),
        (
            "a policy's picture of another scale",
            policy((17, 17), (26, 26)),
            Some(Scaled),
        ),
        (
            "a policy's picture of another scale, too large",
            policy((PLANE, PLANE), (2 * PLANE, 2 * PLANE)),
            Some(Scaled),
        ),
    ];
    for (name, cursor, misfit) in table {
        let f = FrameFacts { cursor, ..frame() };
        let reason = decide(&output(), &f).cursor.reason;
        let want = misfit.map_or(CursorReason::Plane, CursorReason::Misfit);
        assert_eq!(reason, want, "{name}");
    }
}

#[test]
fn the_first_matching_row_of_the_cursor_fit_table_wins() {
    use CursorMisfit::*;
    let big = PLANE + 1;
    let managed = ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged);
    let table = [
        (
            true,
            CursorBuffer::Dmabuf,
            managed,
            (big, big),
            (2 * big, big),
            SurfaceTree,
        ),
        (
            false,
            CursorBuffer::Dmabuf,
            managed,
            (big, big),
            (2 * big, big),
            Dmabuf,
        ),
        (
            false,
            CursorBuffer::ShmOther,
            managed,
            (big, big),
            (2 * big, big),
            Format,
        ),
        (
            false,
            CursorBuffer::ShmArgb8888,
            managed,
            (big, big),
            (2 * big, big),
            Ineligible(ScanoutBlock::ColorManaged),
        ),
        (
            false,
            CursorBuffer::ShmArgb8888,
            ELIGIBLE,
            (big, big),
            (2 * big, big),
            Scaled,
        ),
        (
            false,
            CursorBuffer::ShmArgb8888,
            ELIGIBLE,
            (big, big),
            (big, big),
            TooLarge,
        ),
    ];
    for (tree, buffer, color, size, shown, misfit) in table {
        let f = FrameFacts {
            cursor: CursorFacts::Surface {
                tree,
                buffer,
                color,
                binary_alpha: true,
                buffer_size: px(size.0, size.1),
                shown_size: px(shown.0, shown.1),
            },
            ..frame()
        };
        assert_eq!(
            decide(&output(), &f).cursor.reason,
            CursorReason::Misfit(misfit)
        );
    }
}

// The source format classes.

#[test]
fn format_classes() {
    let table = [
        (Fourcc::Xrgb8888, FormatClass::Rgb8),
        (Fourcc::Argb8888, FormatClass::Rgb8),
        (Fourcc::Xbgr8888, FormatClass::Rgb8),
        (Fourcc::Abgr8888, FormatClass::Rgb8),
        (Fourcc::Xrgb2101010, FormatClass::Rgb10),
        (Fourcc::Argb2101010, FormatClass::Rgb10),
        (Fourcc::Xbgr2101010, FormatClass::Rgb10),
        (Fourcc::Abgr2101010, FormatClass::Rgb10),
        (Fourcc::Rgbx1010102, FormatClass::Rgb10),
        (Fourcc::Rgba1010102, FormatClass::Rgb10),
        (Fourcc::Bgrx1010102, FormatClass::Rgb10),
        (Fourcc::Bgra1010102, FormatClass::Rgb10),
        (Fourcc::Nv12, FormatClass::Yuv),
        (Fourcc::Nv21, FormatClass::Yuv),
        (Fourcc::Nv16, FormatClass::Yuv),
        (Fourcc::Nv61, FormatClass::Yuv),
        (Fourcc::Nv24, FormatClass::Yuv),
        (Fourcc::Nv42, FormatClass::Yuv),
        (Fourcc::P010, FormatClass::Yuv),
        (Fourcc::P012, FormatClass::Yuv),
        (Fourcc::P016, FormatClass::Yuv),
        (Fourcc::P210, FormatClass::Yuv),
        (Fourcc::Yuyv, FormatClass::Yuv),
        (Fourcc::Yvyu, FormatClass::Yuv),
        (Fourcc::Uyvy, FormatClass::Yuv),
        (Fourcc::Vyuy, FormatClass::Yuv),
        (Fourcc::Ayuv, FormatClass::Yuv),
        (Fourcc::Xyuv8888, FormatClass::Yuv),
        (Fourcc::Yuv420, FormatClass::Yuv),
        (Fourcc::Yvu420, FormatClass::Yuv),
        // 8-bit RGB in another order or with another alpha, and wider or narrower formats.
        (Fourcc::Rgbx8888, FormatClass::Other),
        (Fourcc::Bgra8888, FormatClass::Other),
        (Fourcc::Rgb888, FormatClass::Other),
        (Fourcc::Rgb565, FormatClass::Other),
        (Fourcc::Abgr16161616f, FormatClass::Other),
        (Fourcc::Xrgb16161616f, FormatClass::Other),
        (Fourcc::R8, FormatClass::Other),
    ];
    for (fourcc, class) in table {
        assert_eq!(FormatClass::of(fourcc as u32), class, "{fourcc:?}");
    }
    assert_eq!(FormatClass::of(0), FormatClass::Other);
}

// m5a-tables 5.1: every combination of the axes.

/// One axis of 5.1: its levels' names, and how each level sets the facts.
struct Axis {
    levels: &'static [(&'static str, Set)],
}

const AXES: [Axis; 10] = [
    // Capture.
    Axis {
        levels: &[
            ("none", |_, _| {}),
            ("no-cursor", |o, _| o.capture = Capture::NoCursor),
            ("embedded", |o, _| o.capture = Capture::Embedded),
        ],
    },
    // Candidate.
    Axis {
        levels: &[
            ("none", |_, f| {
                f.primary_candidate = None;
                f.overlay_candidates.clear();
            }),
            ("fullscreen", |_, f| f.overlay_candidates.clear()),
            ("video", |_, f| f.primary_candidate = None),
        ],
    },
    // The output's color.
    Axis {
        levels: &[
            ("sdr8", |_, _| {}),
            ("sdr10", |o, _| o.depth = Depth::Bits10),
            ("hdr", |o, _| {
                o.encode = hdr();
                o.depth = Depth::Bits10;
            }),
        ],
    },
    // VRR.
    Axis {
        levels: &[
            ("no-vrr", |_, _| {}),
            ("vrr-off", |_, _| {}),
            ("throttled", |o, _| o.cursor_throttled = true),
        ],
    },
    // The framebuffer effect.
    Axis {
        levels: &[
            ("no-fb-effect", |_, _| {}),
            ("invert", |_, f| f.framebuffer_effect = true),
        ],
    },
    // The cursor.
    Axis {
        levels: &[
            ("theme", |_, _| {}),
            ("client", |_, f| {
                f.cursor = client_cursor((32, 32), (32, 32))
            }),
            ("client-scaled", |_, f| {
                f.cursor = client_cursor((32, 32), (64, 64))
            }),
            ("hidden", |_, f| f.cursor = CursorFacts::Hidden),
        ],
    },
    // The transform.
    Axis {
        levels: &[
            ("normal", |_, _| {}),
            ("90", |o, _| o.transform = Transform::_90),
        ],
    },
    // The candidate window's effect.
    Axis {
        levels: &[
            ("identity", |_, _| {}),
            ("effect", |_, f| {
                for_each_candidate(f, |s| s.visual_identity = false)
            }),
        ],
    },
    // The lock.
    Axis {
        levels: &[("unlocked", |_, _| {}), ("locked", |o, _| o.locked = true)],
    },
    // The candidate's format; the second level is checked with both formats.
    Axis {
        levels: &[
            ("rgb8", |_, _| {}),
            ("yuv|rgb10", |_, f| {
                for_each_candidate(f, |s| s.buffer = SourceBuffer::Dmabuf(NOT_RGB8))
            }),
        ],
    },
];

/// `wish` with each candidate kept off for its format kept off for `block` instead.
fn with_block(wish: &PlaneWish, block: ScanoutBlock) -> PlaneWish {
    let swap = |verdict: Candidate| match verdict {
        Candidate::Not(CandidateReason::Ineligible(ScanoutBlock::Format)) => {
            Candidate::Not(CandidateReason::Ineligible(block))
        }
        other => other,
    };
    let mut wish = wish.clone();
    wish.scanout.primary_candidate = wish.scanout.primary_candidate.map(swap);
    wish.scanout.overlay_candidates = wish
        .scanout
        .overlay_candidates
        .iter()
        .map(|&v| swap(v))
        .collect();
    wish
}

fn for_each_candidate(f: &mut FrameFacts, mut set: impl FnMut(&mut SourceFacts)) {
    f.primary_candidate.iter_mut().for_each(&mut set);
    f.overlay_candidates.iter_mut().for_each(set);
}

/// Every combination of the axes' levels, the first axis slowest.
fn combinations() -> impl Iterator<Item = Vec<usize>> {
    let counts: Vec<usize> = AXES.iter().map(|a| a.levels.len()).collect();
    let total: usize = counts.iter().product();
    (0..total).map(move |mut n| {
        let mut levels = vec![0; counts.len()];
        for (axis, count) in counts.iter().enumerate().rev() {
            levels[axis] = n % count;
            n /= count;
        }
        levels
    })
}

fn facts(levels: &[usize]) -> (OutputFacts, FrameFacts) {
    let (mut o, mut f) = (output(), frame());
    for (axis, &level) in AXES.iter().zip(levels) {
        (axis.levels[level].1)(&mut o, &mut f);
    }
    (o, f)
}

/// 1.4's invariants.
fn assert_invariants(o: &OutputFacts, f: &FrameFacts, wish: &PlaneWish, at: &str) {
    let flags = wish.flags;
    let scanout = flags.primary || flags.overlay;
    let candidates = || {
        f.primary_candidate
            .iter()
            .zip(wish.scanout.primary_candidate.iter())
            .chain(
                f.overlay_candidates
                    .iter()
                    .zip(&wish.scanout.overlay_candidates),
            )
    };
    // I1.
    if o.capture != Capture::None {
        assert!(!scanout, "I1 at {at}");
    }
    // I2.
    if o.locked {
        assert!(!flags.overlay, "I2 at {at}");
        for (source, verdict) in candidates() {
            if !source.lock_surface {
                assert_ne!(*verdict, Candidate::Try, "I2 at {at}");
            }
        }
    }
    // I3.
    if !o.encode.code_values_pass_through || o.depth == Depth::Bits10 {
        assert!(!scanout, "I3 at {at}");
    }
    // I4.
    for (source, verdict) in candidates() {
        if source.buffer != SourceBuffer::Dmabuf(ScanoutEligibility::Eligible) {
            assert_ne!(*verdict, Candidate::Try, "I4 at {at}");
        }
    }
    // I5.
    if !o.encode.blends_in_code_space {
        assert_ne!(wish.cursor.path, CursorPath::Plane, "I5 at {at}");
    }
    // I6.
    if f.framebuffer_effect || f.post_pass {
        assert!(!scanout, "I6 at {at}");
    }
    // I7.
    if flags.skip_cursor_only_updates {
        assert_eq!(wish.cursor.path, CursorPath::Plane, "I7 at {at}");
        assert!(o.cursor_throttled, "I7 at {at}");
    }
    // I8: each decision's one reason agrees with its flag. The primary flag rises with a
    // tried primary candidate only: Smithay's choice of an element for the primary plane
    // reads no kind (CP-M5a-1 C2-1).
    use ScanoutReason as S;
    assert_eq!(
        flags.primary,
        wish.scanout.primary_candidate == Some(Candidate::Try),
        "I8 (primary) at {at}"
    );
    if flags.primary {
        assert!(
            matches!(wish.scanout.primary, S::Locked | S::Allowed),
            "I8 (primary) at {at}"
        );
    }
    assert_eq!(
        flags.overlay,
        matches!(wish.scanout.overlay, S::NoCandidate | S::Allowed),
        "I8 (overlay) at {at}"
    );
    assert_eq!(
        flags.cursor,
        wish.cursor.reason == CursorReason::Plane,
        "I8 (cursor) at {at}"
    );
    assert_eq!(
        flags.cursor,
        wish.cursor.path == CursorPath::Plane,
        "I8 at {at}"
    );
    assert_eq!(
        wish.cursor.path == CursorPath::Hidden,
        wish.cursor.reason == CursorReason::Hidden,
        "I8 at {at}"
    );
    // A candidate is tried only on an allowed plane (the primary's is above).
    if wish.scanout.overlay_candidates.contains(&Candidate::Try) {
        assert!(flags.overlay, "{at}");
    }
    assert_eq!(
        wish.scanout.primary_candidate.is_some(),
        f.primary_candidate.is_some(),
        "{at}"
    );
    assert_eq!(
        wish.scanout.overlay_candidates.len(),
        f.overlay_candidates.len(),
        "{at}"
    );
}

/// One line of the golden table: the levels, then the flags, the three reasons and the
/// candidates' verdicts.
fn golden_line(levels: &[usize], wish: &PlaneWish) -> String {
    let mut line = String::new();
    for (axis, &level) in AXES.iter().zip(levels) {
        write!(line, "{} ", axis.levels[level].0).unwrap();
    }
    let flag = |on: bool, name: &str| if on { name.to_owned() } else { "-".to_owned() };
    let f = wish.flags;
    let cursor = match (f.cursor, f.skip_cursor_only_updates) {
        (true, true) => "C+skip",
        (true, false) => "C",
        (false, _) => "-",
    };
    write!(
        line,
        "=> {} {} {cursor} | {:?} {:?} {:?} |",
        flag(f.primary, "P"),
        flag(f.overlay, "O"),
        wish.scanout.primary,
        wish.scanout.overlay,
        wish.cursor.reason,
    )
    .unwrap();
    let verdicts = wish
        .scanout
        .primary_candidate
        .iter()
        .chain(&wish.scanout.overlay_candidates);
    let mut any = false;
    for verdict in verdicts {
        any = true;
        match verdict {
            Candidate::Try => line.push_str(" Try"),
            Candidate::Not(reason) => write!(line, " {reason:?}").unwrap(),
        }
    }
    if !any {
        line.push_str(" -");
    }
    line
}

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/planes.txt");

const GOLDEN_HEAD: &str = "\
# The plane policy over every combination of m5a-tables 5.1's axes (m5a-plan 6.2), written
# by output::planes::tests::every_combination_keeps_the_invariants_and_matches_the_golden.
# Check a change's intent in its diff, then write it again with
#   KOKE_REGEN=1 cargo test -p kokewm-core every_combination
# A line: capture, candidate, output color, VRR, framebuffer effect, cursor, transform,
# the candidate window's effect, lock, the candidate's format => the primary flag (P), the
# overlay flag (O), the cursor flag (C, +skip with SKIP_CURSOR_ONLY_UPDATES) | the primary's,
# the overlay's and the cursor's reasons | the candidates' verdicts (- for none).
";

#[test]
fn every_combination_keeps_the_invariants_and_matches_the_golden() {
    let format_axis = AXES.len() - 1;
    let mut table = String::from(GOLDEN_HEAD);
    let mut count = 0;
    for levels in combinations() {
        let (o, f) = facts(&levels);
        let wish = decide(&o, &f);
        let line = golden_line(&levels, &wish);
        assert_invariants(&o, &f, &wish, &line);
        if levels[format_axis] == 1 {
            // The level (a format no plane shows: 10-bit RGB, YUV) stands for every reason a
            // buffer may not bypass composition (M5b's W5): each decides the same but for
            // the reason it gives.
            for block in [
                ScanoutBlock::Alpha,
                ScanoutBlock::Representation,
                ScanoutBlock::ColorManaged,
            ] {
                let mut other = f.clone();
                for_each_candidate(&mut other, |s| {
                    s.buffer = SourceBuffer::Dmabuf(ScanoutEligibility::Ineligible(block))
                });
                let wished = decide(&o, &other);
                assert_invariants(&o, &other, &wished, &line);
                assert_eq!(
                    wished,
                    with_block(&wish, block),
                    "{block:?} decides as a format no plane shows at {line}"
                );
            }
        }
        table.push_str(&line);
        table.push('\n');
        count += 1;
    }
    assert_eq!(count, 10368);
    if std::env::var_os("KOKE_REGEN").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(std::path::Path::new(GOLDEN).parent().unwrap()).unwrap();
        std::fs::write(GOLDEN, &table).unwrap();
        return;
    }
    let golden = std::fs::read_to_string(GOLDEN).unwrap_or_default();
    if golden != table {
        let differ: Vec<(&str, &str)> = golden
            .lines()
            .zip(table.lines())
            .filter(|(g, t)| g != t)
            .take(5)
            .collect();
        panic!(
            "the decisions differ from {GOLDEN} ({} lines there, {} now); the first \
             differing lines (golden, now): {differ:#?}. Check the intent, then write it \
             again with KOKE_REGEN=1",
            golden.lines().count(),
            table.lines().count()
        );
    }
}

// m6-plan 4.8 (the bonus): the rows of the policy's cursors in 1.2 and 2.1, and the
// invariants over every combination with one.

/// A cursor of the policy's drawn in the tile: one that decorates the plain cursor (which
/// stays what it is), or one that replaces it with a picture the plane cannot show.
const DECORATION_ROWS: [(&str, Set); 2] = [
    ("decorating", |_, f| {
        f.cursor_decoration = Some(DecorationFacts::default())
    }),
    ("replacing, stretched", |_, f| {
        f.cursor = policy((17, 17), (26, 26))
    }),
];

/// A cursor of the policy's that replaces the plain one with a picture the plane can show.
fn replacing(f: &mut FrameFacts) {
    f.cursor = policy((198, 198), (198, 198));
}

/// A cursor of the policy's that decorates the plain one, as one picture of `size` with it.
fn joining(f: &mut FrameFacts, (w, h): (i32, i32)) {
    f.cursor_decoration = Some(DecorationFacts {
        joined_size: Some(Size::new(w, h).expect("a size")),
    });
}

fn decoration_set(name: &str) -> Set {
    DECORATION_ROWS
        .iter()
        .find(|(row, _)| *row == name)
        .unwrap_or_else(|| panic!("no row {name}"))
        .1
}

/// 1.2's row of the policy's cursors alone: its tile composites the primary plane, so the
/// primary candidate is not tried; the overlay planes stay as they are.
#[test]
fn a_cursor_of_the_policys_composites_the_primary_plane_only() {
    for (row, set) in DECORATION_ROWS {
        let wish = decide_with(&[set]);
        assert_eq!(
            wish.scanout.primary,
            ScanoutReason::CursorDecoration,
            "{row}"
        );
        assert!(!wish.flags.primary, "{row}");
        assert_eq!(
            wish.scanout.primary_candidate,
            Some(Candidate::Not(CandidateReason::PlaneBlocked)),
            "{row}"
        );
        assert_eq!(wish.scanout.overlay, ScanoutReason::Allowed, "{row}");
        assert!(wish.flags.overlay, "{row}");
        assert_eq!(wish.scanout.overlay_candidates, [Candidate::Try], "{row}");
    }
}

/// Where the row is in 1.2: the rows that stop both planes come first (their reason holds);
/// it comes before the lock's narrowing to the lock surface and before the candidates.
#[test]
fn the_row_of_the_policys_cursors_follows_the_rows_that_stop_both_planes() {
    for (decoration, with) in DECORATION_ROWS {
        for row in [
            "direct off",
            "capture without the cursor",
            "embedded capture",
            "HDR encode",
            "10-bit buffers",
            "framebuffer effect",
            "post pass",
        ] {
            let alone = decide_with(&[set(row)]).scanout.primary;
            let both = decide_with(&[set(row), with]).scanout.primary;
            assert_eq!(both, alone, "{row} before {decoration}");
        }
        for row in ["locked", "overlay off", "no candidate"] {
            let wish = decide_with(&[set(row), with]);
            assert_eq!(
                wish.scanout.primary,
                ScanoutReason::CursorDecoration,
                "{decoration} before {row}"
            );
            assert!(!wish.flags.primary, "{decoration} before {row}");
        }
        let mut o = output();
        o.locked = true;
        let mut f = FrameFacts {
            primary_candidate: Some(lock_surface()),
            ..frame()
        };
        with(&mut o, &mut f);
        let wish = decide(&o, &f);
        assert_eq!(
            wish.scanout.primary_candidate,
            Some(Candidate::Not(CandidateReason::PlaneBlocked)),
            "the lock surface under {decoration}"
        );
        assert!(!wish.flags.primary, "the lock surface under {decoration}");
    }
}

/// A cursor that replaces the plain one is judged as a theme's image of its size is: by the
/// same rows of 2.1, on the plane where that is.
#[test]
fn a_replacing_cursor_is_judged_as_a_themes_image() {
    for (row, set) in CURSOR_ROWS {
        if row == "hidden" {
            continue;
        }
        let wish = decide_with(&[|_, f| replacing(f), set]);
        assert_eq!(wish.cursor, decide_with(&[set]).cursor, "{row}");
        assert!(
            !wish.flags.primary,
            "{row}: drawn in the tile, it composites the primary plane"
        );
    }
    let mut f = frame();
    replacing(&mut f);
    let mut o = output();
    assert_eq!(decide(&o, &f), decide(&o, &frame()), "on the plane");
    o.cursor_throttled = true;
    assert_eq!(decide(&o, &f), decide(&o, &frame()), "throttled");
    assert!(decide(&o, &f).flags.skip_cursor_only_updates);
}

/// A decoration that makes one picture with the plain cursor goes on the cursor plane with it
/// wherever the plain cursor does, and the primary plane is as under the plain cursor alone,
/// if the picture fits the plane; else it is drawn in the tile.
#[test]
fn a_decoration_is_joined_with_the_plain_cursor_on_the_plane() {
    for (row, set) in CURSOR_ROWS {
        let wish = decide_with(&[|_, f| joining(f, (150, 150)), set]);
        assert_eq!(wish.cursor, decide_with(&[set]).cursor, "{row}");
        assert!(!wish.joined, "{row}: composited");
        assert!(!wish.flags.primary, "{row}: drawn in the tile");
    }
    let (o, plain) = (output(), decide(&output(), &frame()));
    assert!(!plain.joined && plain.flags.primary);
    for (size, joined) in [
        ((150, 150), true),
        ((256, 256), true),
        ((257, 40), false),
        ((40, 257), false),
    ] {
        let mut f = frame();
        joining(&mut f, size);
        let wish = decide(&o, &f);
        assert_eq!(wish.joined, joined, "{size:?}");
        assert_eq!(
            wish.cursor, plain.cursor,
            "{size:?}: the plain cursor's path"
        );
        if joined {
            assert_eq!(
                wish,
                PlaneWish {
                    joined,
                    ..plain.clone()
                },
                "{size:?}"
            );
        } else {
            assert_eq!(wish.scanout.primary, ScanoutReason::CursorDecoration);
            assert!(!wish.flags.primary && wish.flags.cursor, "{size:?}");
        }
    }
}

/// The policy's picture has translucent edges, which do not blend as composition's in PQ code
/// values: it stays off an HDR output's cursor plane even where that takes encoded pixels.
#[test]
fn a_replacing_cursor_never_takes_an_hdr_outputs_plane() {
    let mut o = output();
    o.encode = hdr();
    o.depth = Depth::Bits10;
    o.settings.hdr10 = true;
    o.settings.hdr_cursor_plane = true;
    o.cursor_plane_hdr_verified = true;
    assert_eq!(
        decide(&o, &frame()).cursor.path,
        CursorPath::Plane,
        "a theme's opaque image"
    );
    let mut f = frame();
    replacing(&mut f);
    assert_eq!(
        decide(&o, &f).cursor,
        CursorWish {
            path: CursorPath::Composited,
            reason: CursorReason::HdrOutput,
        }
    );
    assert!(!can_encode_cursor(&o, &f));
    let mut f = frame();
    joining(&mut f, (64, 64));
    let wish = decide(&o, &f);
    assert_eq!(wish.cursor.path, CursorPath::Composited, "decorating");
    assert!(!wish.joined && !can_encode_cursor(&o, &f));
}

/// A cursor that decorates the plain one changes nothing of the plain cursor's decision: on
/// its plane where it was (m6-plan 4.8, 12 の 27: the decoration is under it either way).
#[test]
fn a_decorating_cursor_leaves_the_plain_cursors_decision() {
    let decorating = decoration_set("decorating");
    let mut rows: Vec<Set> = CURSOR_ROWS.iter().map(|(_, set)| *set).collect();
    rows.push(|_, _| {});
    for (i, row) in rows.into_iter().enumerate() {
        let plain = decide_with(&[row]);
        let decorated = decide_with(&[row, decorating]);
        assert_eq!(decorated.cursor, plain.cursor, "row {i}");
        assert_eq!(decorated.flags.cursor, plain.flags.cursor, "row {i}");
        assert_eq!(
            decorated.flags.skip_cursor_only_updates, plain.flags.skip_cursor_only_updates,
            "row {i}"
        );
    }
}

/// Every combination of 5.1's axes with a cursor of the policy's: 1.4's invariants hold. One
/// drawn in the tile keeps the primary plane composited (m6-plan 4.8) and changes nothing else
/// but, when it replaces the plain cursor, the cursor's decision; one on the cursor plane
/// changes nothing of what a theme's image there leaves. With no cursor of the policy's the
/// decisions are M5a's (the golden above is unchanged).
#[test]
fn every_combination_with_a_cursor_of_the_policys_keeps_the_invariants() {
    let mut count = 0;
    let (mut on_plane, mut in_tile) = (0, 0);
    for levels in combinations() {
        let (o, plain_facts) = facts(&levels);
        let plain = decide(&o, &plain_facts);
        let theme = FrameFacts {
            cursor: theme(),
            ..plain_facts.clone()
        };
        let theme = decide(&o, &theme);
        let (replaces, joins): (Set, Set) = (|_, f| replacing(f), |_, f| joining(f, (150, 150)));
        let on_planes = [("replacing", replaces), ("joining", joins)];
        for (decoration, with) in DECORATION_ROWS.into_iter().chain(on_planes) {
            let (mut o, mut f) = (o.clone(), plain_facts.clone());
            with(&mut o, &mut f);
            let wish = decide(&o, &f);
            let at = format!("{decoration}: {}", golden_line(&levels, &wish));
            assert_invariants(&o, &f, &wish, &at);
            count += 1;
            // I11: a decorating cursor leaves the plain cursor's decision; a replacing one is
            // decided as a theme's image, unless its picture does not fit.
            match decoration {
                "decorating" | "joining" => {
                    assert_eq!(wish.cursor, plain.cursor, "I11 at {at}");
                }
                "replacing" => assert_eq!(wish.cursor, theme.cursor, "I11 at {at}"),
                _ => assert_eq!(wish.cursor.path, CursorPath::Composited, "I11 at {at}"),
            }
            assert_eq!(
                wish.joined,
                decoration == "joining" && wish.cursor.path == CursorPath::Plane,
                "I11 at {at}"
            );
            if wish.cursor.path == CursorPath::Plane && decoration != "decorating" {
                let (joined, alone) = match decoration {
                    "joining" => (true, plain.clone()),
                    _ => (false, theme.clone()),
                };
                assert_eq!(wish, PlaneWish { joined, ..alone }, "I9 at {at}");
                on_plane += 1;
                continue;
            }
            in_tile += 1;
            // I9: no client buffer on the primary plane under the policy's cursor in the tile.
            assert!(!wish.flags.primary, "I9 at {at}");
            if matches!(
                plain.scanout.primary,
                ScanoutReason::Locked | ScanoutReason::NoCandidate | ScanoutReason::Allowed
            ) {
                assert_eq!(
                    wish.scanout.primary,
                    ScanoutReason::CursorDecoration,
                    "I9 at {at}"
                );
            } else {
                assert_eq!(wish.scanout.primary, plain.scanout.primary, "I9 at {at}");
            }
            // I10: the overlay planes as they were.
            assert_eq!(wish.scanout.overlay, plain.scanout.overlay, "I10 at {at}");
            assert_eq!(wish.flags.overlay, plain.flags.overlay, "I10 at {at}");
            assert_eq!(
                wish.scanout.overlay_candidates, plain.scanout.overlay_candidates,
                "I10 at {at}"
            );
        }
    }
    assert_eq!(count, 4 * 10368);
    // Of 5.1's axes: not embedded (2 of 3), not HDR (2 of 3), not turned (1 of 2); a
    // replacing one whatever the plain cursor is, a joined one where that is on the plane (2
    // of 4).
    assert_eq!((on_plane, in_tile), (2304 + 1152, 4 * 10368 - 2304 - 1152));
}
