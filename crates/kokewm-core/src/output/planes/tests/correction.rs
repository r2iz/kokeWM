// SPDX-License-Identifier: GPL-3.0-or-later
//! The planes of an output whose scanout goes through a 3D LUT (ADR-048): a client's buffer on
//! a plane would show uncorrected, and the cursor plane takes pixels the LUT went over.

use std::sync::Arc;

use koke_color::Lut3;
use koke_geom::Transform;

use super::{client_cursor, frame, hdr, output};
use crate::output::planes::{
    Candidate, CandidateReason, Capture, CursorFacts, CursorPath, CursorReason, Depth, EncodeBlock,
    FrameFacts, OutputFacts, ScanoutReason, can_encode_cursor, decide,
};

/// A LUT that swaps red and blue.
pub(super) fn swap() -> Arc<Lut3> {
    Arc::new(Lut3::bake(2, |[r, g, b]| [b, g, r]).unwrap())
}

fn corrected() -> OutputFacts {
    OutputFacts {
        lut: Some(swap()),
        ..output()
    }
}

#[test]
fn a_corrected_output_composites_what_a_plane_would_show_uncorrected() {
    let mut o = corrected();
    for (depth, rgb10) in [(Depth::Bits8, false), (Depth::Bits10, true)] {
        o.depth = depth;
        o.settings.rgb10 = rgb10;
        let wish = decide(&o, &frame());
        let block = ScanoutReason::Encode(EncodeBlock::Corrected);
        assert_eq!(wish.scanout.primary, block, "{depth:?}");
        assert_eq!(wish.scanout.overlay, block, "{depth:?}");
        assert!(!wish.flags.primary && !wish.flags.overlay, "{depth:?}");
        let blocked = Candidate::Not(CandidateReason::PlaneBlocked);
        assert_eq!(wish.scanout.primary_candidate, Some(blocked));
        assert_eq!(wish.scanout.overlay_candidates, [blocked]);
    }
}

#[test]
fn a_cursor_goes_on_the_plane_of_a_corrected_output_once_its_pixels_are_corrected() {
    let o = corrected();
    for cursor in [frame().cursor, client_cursor((32, 32), (32, 32))] {
        let mut f = FrameFacts { cursor, ..frame() };
        assert!(can_encode_cursor(&o, &f));
        let wish = decide(&o, &f);
        assert_eq!(wish.cursor.path, CursorPath::Composited);
        assert_eq!(wish.cursor.reason, CursorReason::Corrected);
        assert!(!wish.flags.cursor);
        f.cursor_corrected = true;
        let wish = decide(&o, &f);
        assert_eq!(wish.cursor.reason, CursorReason::Plane);
        assert!(wish.flags.cursor);
    }
}

/// Pixels are not corrected for a plane that would not take them.
#[test]
fn a_cursor_no_plane_takes_is_not_corrected_for_it() {
    type Set = fn(&mut OutputFacts, &mut FrameFacts);
    let sets: [(&str, Set, CursorReason); 5] = [
        (
            "hidden",
            |_, f| f.cursor = CursorFacts::Hidden,
            CursorReason::Hidden,
        ),
        (
            "off",
            |o, _| o.settings.cursor_plane = false,
            CursorReason::Disabled,
        ),
        (
            "embedded",
            |o, _| o.capture = Capture::Embedded,
            CursorReason::EmbeddedCapture,
        ),
        (
            "turned",
            |o, _| o.transform = Transform::_90,
            CursorReason::Transform,
        ),
        ("none", |o, _| o.cursor_plane = None, CursorReason::NoPlane),
    ];
    for (name, set, reason) in sets {
        let (mut o, mut f) = (corrected(), frame());
        set(&mut o, &mut f);
        assert!(!can_encode_cursor(&o, &f), "{name}");
        assert_eq!(decide(&o, &f).cursor.reason, reason, "{name}");
    }
}

/// An output that shows no LUT, HDR among them, has no pixels to correct.
#[test]
fn an_output_without_a_lut_keeps_its_cursor_as_it_is() {
    assert!(!can_encode_cursor(&output(), &frame()));
    let mut o = output();
    (o.encode, o.depth) = (hdr(), Depth::Bits10);
    let wish = decide(&o, &frame());
    assert_eq!(wish.cursor.reason, CursorReason::HdrOutput);
    assert_eq!(
        decide(&output(), &frame()).cursor.reason,
        CursorReason::Plane
    );
}
