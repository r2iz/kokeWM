// SPDX-License-Identifier: GPL-3.0-or-later
//! Where an output's frames show the pointer's cursor, as kokeWM's log tells it (m6-s11 2's
//! s11-cursor): one INFO each time an output's queued frame shows it otherwise than the one
//! queued before (on its plane, composited and why, not taken by the plane and where, or not
//! at all), so that S11 reads which outputs composite a cursor of the policy's that replaces
//! the plain one, and when. The frames' own stats lines (`cursor=`) tell the same per frame.

use crate::app::stats::CursorLine;

/// What one output's log was told last of its cursor.
#[derive(Debug, Default)]
pub(crate) struct CursorPathLog {
    told: Option<CursorLine>,
}

impl CursorPathLog {
    /// A frame of the output named `output` was queued showing its cursor as `line`: tells it
    /// if the frame queued before showed it otherwise (or none was queued since the output
    /// came).
    pub(crate) fn queued(&mut self, output: &str, line: CursorLine) {
        if self.told == Some(line) {
            return;
        }
        self.told = Some(line);
        tracing::info!(output = %output, cursor = %line, "the output's cursor path changed");
    }
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::*;
    use crate::testkit::log_capture::capture;

    const TOLD: &str = "the output's cursor path changed";

    /// The first frame tells the path; a frame on the same path tells nothing; each change,
    /// with its reason, is told once.
    #[test]
    fn a_change_of_the_path_is_told_once() {
        let mut log = CursorPathLog::default();
        let ((), captured) = capture(|| {
            log.queued("DP-2", CursorLine::Plane);
            log.queued("DP-2", CursorLine::Plane);
            log.queued("DP-2", CursorLine::Composited("Decorated"));
            log.queued("DP-2", CursorLine::Composited("Decorated"));
            log.queued("DP-2", CursorLine::Composited("HdrOutput"));
            log.queued("DP-2", CursorLine::Hidden);
        });
        let told: Vec<(Level, Option<&str>, Option<&str>)> = captured
            .lines(TOLD)
            .iter()
            .map(|e| (e.level, e.field("output"), e.field("cursor")))
            .collect();
        assert_eq!(
            told,
            [
                (Level::INFO, Some("DP-2"), Some("plane")),
                (Level::INFO, Some("DP-2"), Some("composited:Decorated")),
                (Level::INFO, Some("DP-2"), Some("composited:HdrOutput")),
                (Level::INFO, Some("DP-2"), Some("hidden")),
            ]
        );
        // A replacement's composited path, as S11's report reads it.
        crate::testkit::pinned_log::assert_pinned(captured.lines(TOLD)[1], &[]);
    }
}
