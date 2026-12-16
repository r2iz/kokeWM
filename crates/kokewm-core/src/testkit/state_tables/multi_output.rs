// SPDX-License-Identifier: GPL-3.0-or-later
//! Several outputs (m5a-tables 5.3 (4)) as presenters show them today: one client buffer on
//! two outputs. The holds' and the GPU's sides of it (released after both) are H1's L2.

use super::rig::{ALL_FLAGS, Rig, scanned};
use crate::output::{ElementOutcome, PlaneFlags, PrimaryOutcome};

/// One client buffer on two outputs (H02): the output where it covers the screen scans it
/// out, the other composites it, each in a frame of its own; only the first output's frame on
/// screen holds it on a plane.
#[test]
fn one_buffer_scanned_out_on_one_output_and_composited_on_another() {
    let mut scanning = Rig::named("DP-2");
    let mut compositing = Rig::named("DP-4");
    let window = scanning.scene.fullscreen.clone();
    let on_scanning = [window.clone(), scanning.scene.background.clone()];
    let on_compositing = [window.clone(), compositing.scene.background.clone()];

    let scanned_planes = scanning.show(&on_scanning, ALL_FLAGS);
    let (frame, composited) = compositing.queue(&on_compositing, PlaneFlags::COMPOSITE);
    compositing.flip();

    assert_eq!(
        scanned_planes.primary,
        PrimaryOutcome::Scanout(scanned(&window))
    );
    assert_eq!(composited.primary, PrimaryOutcome::Composited);
    assert_eq!(
        composited.elements.get(&window.id),
        Some(&ElementOutcome::Rendering(None))
    );
    assert!(frame.gpu_work.is_some(), "the GPU reads it for the other");
    assert_eq!(scanning.chain().on_screen_scanned_out(), [scanned(&window)]);
    assert_eq!(compositing.chain().on_screen_scanned_out(), []);
}
