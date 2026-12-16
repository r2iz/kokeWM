// SPDX-License-Identifier: GPL-3.0-or-later
//! The log lines of the frame clocks' diagnostics (koke-timing logs nothing itself).

use koke_timing::Diagnostic;

/// Logs each of a clock's `diagnostics`, at debug.
pub(super) fn write(diagnostics: &[Diagnostic]) {
    for diagnostic in diagnostics {
        match *diagnostic {
            Diagnostic::VisibilityChanged { visible } => {
                tracing::debug!(visible, "host window visibility changed");
            }
            Diagnostic::ThrottleWait { wait } => tracing::debug!(
                wait_ms = wait.as_millis(),
                "hidden: work waits for the throttle interval"
            ),
            Diagnostic::ThrottlePassed => {
                tracing::debug!("hidden: the throttle interval passed; drawing");
            }
            Diagnostic::Starved { waited } => tracing::debug!(
                waited_ms = waited.as_millis(),
                "no host frame done in time; counting one"
            ),
            Diagnostic::RetriedAsFrameDone { failures } => {
                tracing::debug!(failures, "retrying a failed present as a frame done");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_timing::Diagnostic;
    use tracing::Level;

    use super::write;
    use crate::testkit::log_capture::capture;

    /// The lines of the nested pacing that m1a-plan lists for the user's sessions.
    #[test]
    fn each_diagnostic_is_one_debug_line() {
        let cases = [
            (
                Diagnostic::VisibilityChanged { visible: false },
                "host window visibility changed",
                Some(("visible", "false")),
            ),
            (
                Diagnostic::ThrottleWait {
                    wait: Duration::from_millis(970),
                },
                "hidden: work waits for the throttle interval",
                Some(("wait_ms", "970")),
            ),
            (
                Diagnostic::ThrottlePassed,
                "hidden: the throttle interval passed; drawing",
                None,
            ),
            (
                Diagnostic::Starved {
                    waited: Duration::from_millis(1000),
                },
                "no host frame done in time; counting one",
                Some(("waited_ms", "1000")),
            ),
            (
                Diagnostic::RetriedAsFrameDone { failures: 3 },
                "retrying a failed present as a frame done",
                Some(("failures", "3")),
            ),
        ];
        for (diagnostic, message, field) in cases {
            let ((), log) = capture(|| write(&[diagnostic]));

            let [line] = log.lines(message)[..] else {
                panic!("{diagnostic:?} is logged once: {log:?}");
            };
            assert_eq!(line.level, Level::DEBUG, "{diagnostic:?}");
            let fields: Vec<(&str, &str)> =
                line.fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
            assert_eq!(fields, Vec::from_iter(field), "{diagnostic:?}");
        }
    }

    #[test]
    fn diagnostics_are_logged_in_order() {
        let ((), log) = capture(|| {
            write(&[
                Diagnostic::RetriedAsFrameDone { failures: 1 },
                Diagnostic::Starved {
                    waited: Duration::from_secs(1),
                },
            ])
        });
        let messages: Vec<&str> = log
            .at_or_above(Level::DEBUG)
            .iter()
            .map(|e| e.message.as_str())
            .collect();
        assert_eq!(
            messages,
            [
                "retrying a failed present as a frame done",
                "no host frame done in time; counting one"
            ]
        );
    }
}
