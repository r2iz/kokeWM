// SPDX-License-Identifier: GPL-3.0-or-later
//! The diagnosis of a screen oracle that failed on a nested session (m1a-plan, "段階 3 の
//! gles2 の黒い画面"): sway composites its whole output again in a way kokewm cannot see
//! (`render_bit_depth 10`: a new render format, so a new swapchain, all of it damaged), and
//! kokewm's buffer commits since the oracle's last capture, with the presenter line of the
//! last one, say what the failure means ([`Diagnosis`]). An oracle that tolerates the one
//! tolerated case passes it on to [`tolerate`]; one whose test tolerates it once in all its
//! waits, to [`settle`] with the test's [`AnomalyBudget`].

use std::time::Duration;

use crate::anomaly_log::AnomalyLog;
use crate::capture_log::CaptureLog;
use crate::commit_trace;
use crate::host_composite::{Diagnosis, Recomposite};
use crate::image::RgbImage;
use crate::nested_session::NestedSession;
use crate::screen;
use crate::sway::OUTPUT;

/// How long the recomposite may take to show the expected picture.
const TIMEOUT: Duration = Duration::from_secs(3);
/// sway's render bit depth (its default), and the one the recomposite switches to.
const BIT_DEPTH: &str = "8";
const RECOMPOSITE_BIT_DEPTH: &str = "10";
/// The artifact of the recomposite's last capture.
const RECOMPOSITED: &str = "screen-recomposited.ppm";
/// The artifact that marks a tolerated host composite anomaly.
pub(crate) const ANOMALY_MARKER: &str = "host-composite-anomaly.txt";

/// A screen oracle's wait that no capture passed.
#[derive(Debug)]
pub(crate) struct Missed {
    /// The last capture.
    pub(crate) last: RgbImage,
    /// kokewm's buffer commits before the last capture was taken.
    pub(crate) commits_before: usize,
}

/// A recomposite of a [`Missed`] wait.
#[derive(Debug)]
pub(crate) struct Diagnosed {
    pub(crate) recomposite: Recomposite,
    pub(crate) diagnosis: Diagnosis,
    /// The recomposite's accepted capture, or its last one.
    pub(crate) screen: RgbImage,
}

/// Captures the screen until `shows` accepts it, for up to `timeout`, logging each capture
/// in `captures` as `step`: the accepted capture, or the missed wait, whose commit count is
/// read before its last capture began.
pub(crate) fn wait_counting(
    s: &NestedSession,
    timeout: Duration,
    captures: &mut CaptureLog,
    step: &str,
    mut shows: impl FnMut(&RgbImage) -> bool,
) -> Result<RgbImage, Missed> {
    let mut before_next = s.buffer_commits();
    let mut before_last = before_next;
    screen::wait_logged(&s.sway, timeout, captures, step, |screen| {
        before_last = before_next;
        let accepted = shows(screen);
        if !accepted {
            before_next = s.buffer_commits();
        }
        accepted
    })
    .map_err(|last| Missed {
        last,
        commits_before: before_last,
    })
}

/// Diagnoses the `missed` wait of an oracle that `shows` accepts: sway recomposites, and the
/// screen is captured until `shows` accepts it, for up to 3 s (logged in `captures` as
/// `recomposite`; the last capture in `screen-recomposited.ppm`). sway keeps the new bit
/// depth until [`restore`]. An error if sway refuses the command.
pub(crate) fn diagnose(
    s: &NestedSession,
    missed: &Missed,
    captures: &mut CaptureLog,
    shows: impl FnMut(&RgbImage) -> bool,
) -> Result<Diagnosed, String> {
    s.sway
        .try_swaymsg(&["output", OUTPUT, "render_bit_depth", RECOMPOSITE_BIT_DEPTH])?;
    let shown = screen::wait_logged(&s.sway, TIMEOUT, captures, "recomposite", shows);
    let commits = commit_trace::buffer_commits(&s.kokewm.log());
    let (expected, screen) = match shown {
        Ok(screen) => (true, screen),
        Err(screen) => (false, screen),
    };
    s.artifacts.write(RECOMPOSITED, screen.to_ppm());
    let recomposite = Recomposite {
        expected,
        commits: commits.len().saturating_sub(missed.commits_before),
    };
    let last_commit = commits.last().copied().flatten();
    Ok(Diagnosed {
        recomposite,
        diagnosis: Diagnosis::of(recomposite, last_commit),
        screen,
    })
}

/// The diagnosis of `missed` for the failure message of an oracle that tolerates nothing:
/// what [`diagnose`] found, or why it could not.
pub(crate) fn describe(
    s: &NestedSession,
    missed: &Missed,
    captures: &mut CaptureLog,
    shows: impl FnMut(&RgbImage) -> bool,
) -> String {
    diagnose(s, missed, captures, shows).map_or_else(
        |e| format!("the recomposite failed: {e}"),
        |diagnosed| diagnosed.diagnosis.to_string(),
    )
}

/// Tolerates the failure of an oracle (`failure`) if it was `diagnosed` as a host composite
/// anomaly: a warning on stderr, `host-composite-anomaly.txt` in the artifacts, a line in
/// `anomalies`, and sway's own bit depth again; the recomposited screen. In every other
/// case, the report of the failure with its diagnosis.
pub(crate) fn tolerate(
    s: &NestedSession,
    failure: &str,
    diagnosed: Diagnosed,
    anomalies: &AnomalyLog,
) -> Result<RgbImage, String> {
    let report = format!("{failure}; {}", diagnosed.diagnosis);
    if !diagnosed.diagnosis.is_tolerated() {
        return Err(report);
    }
    eprintln!(
        "warning: tolerated a host composite anomaly: {report}; see {} and {}",
        s.artifacts.dir().display(),
        anomalies.path().display()
    );
    s.artifacts.write(ANOMALY_MARKER, format!("{report}\n"));
    anomalies.record(&s.artifacts, &report);
    restore(s);
    Ok(diagnosed.screen)
}

/// The one host composite anomaly a test tolerates in all its waits. The gles2 host's
/// anomalies came in about one in 12 runs of a gles2 test, each time at the first step
/// (2026-10-02), and one with a cause that stays (a host that ignored the write fences)
/// comes back in the next step.
#[derive(Debug, Default)]
pub(crate) struct AnomalyBudget {
    spent: bool,
}

impl AnomalyBudget {
    /// Takes the test's one anomaly: false if it was taken already.
    fn take(&mut self) -> bool {
        !std::mem::replace(&mut self.spent, true)
    }
}

/// Why a second host composite anomaly fails a test.
pub(crate) const SECOND_ANOMALY: &str = "the test tolerated a host composite anomaly already, \
     and tolerates one: a host that ignored the write fences would miss every step";

/// Settles the `missed` wait of an oracle that `shows` accepts, which failed as `failure`
/// says: a recomposite diagnoses the miss ([`diagnose`]), and a host composite anomaly is
/// tolerated ([`tolerate`], logged in `anomalies`) if the test's `budget` has it left.
/// Otherwise the report of the failure with its diagnosis.
pub(crate) fn settle(
    s: &NestedSession,
    captures: &mut CaptureLog,
    budget: &mut AnomalyBudget,
    failure: &str,
    missed: &Missed,
    shows: impl FnMut(&RgbImage) -> bool,
    anomalies: &AnomalyLog,
) -> Result<(), String> {
    let diagnosed = diagnose(s, missed, captures, shows)
        .map_err(|e| format!("{failure}; the recomposite failed: {e}"))?;
    if diagnosed.diagnosis.is_tolerated() && !budget.take() {
        return Err(format!(
            "{failure}; {}; {SECOND_ANOMALY}",
            diagnosed.diagnosis
        ));
    }
    tolerate(s, failure, diagnosed, anomalies).map(drop)
}

/// Gives sway its own bit depth again after [`diagnose`].
///
/// # Panics
/// If sway refuses.
pub(crate) fn restore(s: &NestedSession) {
    s.sway
        .swaymsg(&["output", OUTPUT, "render_bit_depth", BIT_DEPTH]);
}

#[cfg(test)]
mod tests {
    use super::AnomalyBudget;

    #[test]
    fn a_test_tolerates_one_anomaly() {
        let mut budget = AnomalyBudget::default();
        assert!(budget.take(), "the first");
        assert!(!budget.take(), "a second");
        assert!(!budget.take(), "a third");
    }
}
