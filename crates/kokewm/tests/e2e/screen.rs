// SPDX-License-Identifier: GPL-3.0-or-later
//! The host's screen as grim captures it, and waiting for it to show something.

use std::time::Duration;

use crate::capture_log::CaptureLog;
use crate::deadline::poll;
use crate::image::RgbImage;
use crate::pattern_window::Shown;
use crate::sway::HeadlessSway;

const POLL: Duration = Duration::from_millis(100);

/// Captures the screen.
///
/// # Panics
/// If grim fails or writes no PPM.
pub(crate) fn capture(session: &HeadlessSway) -> RgbImage {
    RgbImage::from_ppm(&session.grim()).unwrap_or_else(|e| panic!("grim's capture: {e}"))
}

/// Captures the screen until `shows` accepts it, for up to `timeout`: the accepted capture,
/// or the last one.
pub(crate) fn wait_until(
    session: &HeadlessSway,
    timeout: Duration,
    mut shows: impl FnMut(&RgbImage) -> bool,
) -> Result<RgbImage, RgbImage> {
    let mut last = None;
    let accepted = poll(timeout, POLL, || {
        let screen = capture(session);
        if shows(&screen) {
            Some(screen)
        } else {
            last = Some(screen);
            None
        }
    });
    accepted.ok_or_else(|| last.expect("poll captures at least once"))
}

/// Like [`wait_until`], logging each capture in `captures` as `step`, as `shows` judged it
/// ([`Shown::judged`]).
pub(crate) fn wait_logged(
    session: &HeadlessSway,
    timeout: Duration,
    captures: &mut CaptureLog,
    step: &str,
    mut shows: impl FnMut(&RgbImage) -> bool,
) -> Result<RgbImage, RgbImage> {
    wait_until(session, timeout, |screen| {
        let accepted = shows(screen);
        captures.record(step, Shown::judged(screen, accepted));
        accepted
    })
}
