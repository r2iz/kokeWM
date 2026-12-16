// SPDX-License-Identifier: GPL-3.0-or-later
//! The captures of a screen oracle, one line each, appended to an artifact as they are
//! taken: when (the UTC time of day, as kokewm.log's timestamps have it, and the
//! milliseconds since the log's first capture), in which step of the test, and what the
//! capture showed.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use crate::artifacts::Artifacts;
use crate::pattern_window::Shown;
use crate::timestamp::Timestamp;

/// The capture log of one oracle.
#[derive(Debug)]
pub(crate) struct CaptureLog {
    path: PathBuf,
    /// The time of the first capture.
    first: Option<Timestamp>,
}

impl CaptureLog {
    /// An empty log in the artifact `name`.
    ///
    /// # Panics
    /// If the artifact cannot be written.
    pub(crate) fn new(artifacts: &Artifacts, name: &str) -> Self {
        artifacts.write(name, "");
        Self {
            path: artifacts.path(name),
            first: None,
        }
    }

    /// Appends the capture just taken in `step`, which showed `shown`.
    ///
    /// # Panics
    /// If the artifact cannot be written.
    pub(crate) fn record(&mut self, step: &str, shown: Shown) {
        let now = Timestamp::now();
        let first = *self.first.get_or_insert(now);
        let text = entry(now, now.since(first), step, shown);
        OpenOptions::new()
            .append(true)
            .open(&self.path)
            .and_then(|mut file| writeln!(file, "{text}"))
            .unwrap_or_else(|e| panic!("cannot write {}: {e}", self.path.display()));
    }
}

/// The entry of a capture taken `now`, `since_first` after the log's first one:
/// `11:54:56.789012Z +1234ms show black`.
fn entry(now: Timestamp, since_first: Duration, step: &str, shown: Shown) -> String {
    format!(
        "{} +{}ms {step} {shown}",
        now.time_of_day(),
        since_first.as_millis()
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn an_entry_has_the_time_of_day_the_offset_the_step_and_the_verdict() {
        // 2024-09-30T11:54:56.789012Z
        let now = Timestamp::from_unix(Duration::from_micros(1_727_697_296_789_012));
        assert_eq!(
            entry(now, Duration::from_millis(1234), "show", Shown::Black),
            "11:54:56.789012Z +1234ms show black"
        );
        assert_eq!(
            entry(
                Timestamp::from_unix(Duration::from_micros(86_400_000_000 + 5)),
                Duration::ZERO,
                "recomposite",
                Shown::Exact
            ),
            "00:00:00.000005Z +0ms recomposite exact"
        );
    }
}
