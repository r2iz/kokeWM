// SPDX-License-Identifier: GPL-3.0-or-later
//! The host composite anomalies the e2e tolerated (`host_composite`), across runs: one line
//! each in `target/e2e-artifacts/host-composite-anomalies.log`, which no test start empties
//! (unlike a test's own artifacts), so that `scripts/check-gpu.sh` can report them and
//! their frequency stays visible.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::artifacts::{self, Artifacts};
use crate::timestamp::Timestamp;

/// The file name of the e2e's anomaly log in the artifacts' base directory.
const SHARED: &str = "host-composite-anomalies.log";

/// A log of tolerated anomalies.
#[derive(Debug)]
pub(crate) struct AnomalyLog {
    path: PathBuf,
}

impl AnomalyLog {
    /// The e2e's log, `target/e2e-artifacts/host-composite-anomalies.log`.
    pub(crate) fn shared() -> Self {
        Self::at(artifacts::base_dir().join(SHARED))
    }

    /// A log at `path`: a test of the tolerated path keeps its own.
    pub(crate) fn at(path: PathBuf) -> Self {
        Self { path }
    }

    /// Where the log is.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Appends the anomaly tolerated in the test of `artifacts`, as `report` says, stamped
    /// with the time now.
    ///
    /// # Panics
    /// If the log cannot be written.
    pub(crate) fn record(&self, artifacts: &Artifacts, report: &str) {
        let text = entry(Timestamp::now(), artifacts.test(), report);
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut file| file.write_all(format!("{text}\n").as_bytes()))
            .unwrap_or_else(|e| panic!("cannot write {}: {e}", self.path.display()));
    }
}

/// The line of an anomaly tolerated `at` in `test`, as `report` says (on one line).
fn entry(at: Timestamp, test: &str, report: &str) -> String {
    let report = report.lines().collect::<Vec<_>>().join(" ");
    format!("{at} {test}: {report}")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;

    #[test]
    fn an_entry_has_the_stamp_the_test_and_the_report() {
        let at = Timestamp::from_unix(Duration::from_micros(1_727_697_296_789_012));
        assert_eq!(
            entry(
                at,
                "nested_modifier_matrix_gles2/ccs",
                "the screen is black; the host"
            ),
            "2024-09-30T11:54:56.789012Z nested_modifier_matrix_gles2/ccs: the screen is \
             black; the host"
        );
    }

    #[test]
    fn each_anomaly_is_appended_as_one_line() {
        let artifacts = Artifacts::new("each_anomaly_is_appended_as_one_line");
        let path = artifacts.path("anomalies.log");
        let log = AnomalyLog::at(path.clone());
        log.record(&artifacts, "first\nreport");
        log.record(&artifacts, "second");
        let text = fs::read_to_string(&path).expect("the log");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(
            lines[0].ends_with(" each_anomaly_is_appended_as_one_line: first report"),
            "{text}"
        );
        assert!(lines[1].ends_with(": second"), "{text}");
        assert!(
            AnomalyLog::shared()
                .path()
                .ends_with("target/e2e-artifacts/host-composite-anomalies.log")
        );
    }
}
