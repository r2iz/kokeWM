// SPDX-License-Identifier: GPL-3.0-or-later
//! Where an output's frames show the pointer's cursor, as kokeWM's log tells it (m6-s11 2's
//! s11-cursor): one INFO each time an output's queued frame shows it otherwise than the one
//! queued before (on its plane, composited and why, not taken by the plane and where, or not
//! at all; and whether it is a cursor of the policy's that replaces the plain one), so that
//! S11 reads which outputs show such a cursor, how, and when. The frames' own stats lines
//! (`cursor=`) tell the path per frame.

use crate::app::stats::CursorLine;

/// What one output's log was told last of its cursor.
#[derive(Debug, Default)]
pub(crate) struct CursorPathLog {
    told: Option<(CursorLine, bool)>,
}

impl CursorPathLog {
    /// A frame of the output named `output` was queued showing its cursor as `line`, the
    /// policy's picture if `replaced`: tells it if the frame queued before showed it
    /// otherwise (or none was queued since the output came).
    pub(crate) fn queued(&mut self, output: &str, line: CursorLine, replaced: bool) {
        if self.told == Some((line, replaced)) {
            return;
        }
        self.told = Some((line, replaced));
        tracing::info!(
            output = %output,
            cursor = %line,
            replaced,
            "the output's cursor path changed"
        );
    }
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::*;
    use crate::testkit::log_capture::capture;

    const TOLD: &str = "the output's cursor path changed";

    /// The first frame tells the path; a frame on the same path tells nothing; each change,
    /// with its reason, is told once: also the policy's picture on the plane the plain cursor
    /// was on.
    #[test]
    fn a_change_of_the_path_is_told_once() {
        let mut log = CursorPathLog::default();
        let ((), captured) = capture(|| {
            log.queued("DP-2", CursorLine::Plane, false);
            log.queued("DP-2", CursorLine::Plane, false);
            log.queued("DP-2", CursorLine::Plane, true);
            log.queued("DP-2", CursorLine::Plane, true);
            log.queued("DP-2", CursorLine::Composited("MisfitScaled"), true);
            log.queued("DP-2", CursorLine::Hidden, false);
        });
        let told: Vec<[Option<&str>; 3]> = captured
            .lines(TOLD)
            .iter()
            .inspect(|e| assert_eq!(e.level, Level::INFO))
            .map(|e| ["output", "cursor", "replaced"].map(|f| e.field(f)))
            .collect();
        assert_eq!(
            told,
            [
                [Some("DP-2"), Some("plane"), Some("false")],
                [Some("DP-2"), Some("plane"), Some("true")],
                [Some("DP-2"), Some("composited:MisfitScaled"), Some("true")],
                [Some("DP-2"), Some("hidden"), Some("false")],
            ]
        );
        // A replacement on the plane, as S11's report reads it.
        crate::testkit::pinned_log::assert_pinned(captured.lines(TOLD)[1], &[]);
    }
}
