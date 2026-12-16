// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame of the resume tests (m2-plan O7, 2.1 (3)): a hundred cycles of taking the
//! outputs from the session and giving them back (a VT round trip, a DPMS cycle, a suspend,
//! a hotplug), the census at the end compared with its baseline as the TTY compares it after
//! a VT round trip, and how long the resumes took, as one stats line.
//!
//! The test drives the session and brings it to rest; the frame times what the test calls a
//! resume and checks the census it is given. A test takes its baseline after a first cycle
//! (which may make what the next ones reuse), then for each of [`CYCLES`] takes the outputs
//! away and calls [`ResumeCycles::resume`] with what gives them back and waits until they
//! show again, and ends with [`ResumeCycles::finish`] on the census at rest.

use std::fmt;
use std::time::Duration;

use koke_resource::census::CensusSnapshot;
use koke_time::Clock;

use crate::app::changes_across_pause;

/// The cycles of each resume test (m2-plan 2.1 (3): a hundred on the fakes).
pub(crate) const CYCLES: usize = 100;

/// Cycles of one kind of resume, from the census of the session at rest before them.
pub(crate) struct ResumeCycles<C> {
    what: &'static str,
    clock: C,
    baseline: CensusSnapshot,
    resumes: Vec<Duration>,
}

impl<C: Clock> ResumeCycles<C> {
    /// Cycles of `what` (as the stats line names them: "VT round trips", "wakes"), timed on
    /// `clock`, from `baseline`, the census of the session at rest.
    pub(crate) fn new(what: &'static str, clock: C, baseline: CensusSnapshot) -> Self {
        Self {
            what,
            clock,
            baseline,
            resumes: Vec::new(),
        }
    }

    /// Times one resume: `resume` gives the outputs back and returns once they show again.
    pub(crate) fn resume<T>(&mut self, resume: impl FnOnce() -> T) -> T {
        let start = self.clock.now();
        let back = resume();
        self.resumes
            .push(self.clock.now().saturating_duration_since(start));
        back
    }

    /// Ends the cycles with `now`, the census of the session at rest again: prints the stats
    /// line (seen with `--no-capture`) and returns the stats. The census is compared as the
    /// TTY compares it after a VT round trip ([`changes_across_pause`]).
    ///
    /// # Panics
    /// If no resume was timed, or if the census changed from the baseline, naming each
    /// change.
    pub(crate) fn finish(self, now: &CensusSnapshot) -> ResumeStats {
        assert!(
            !self.resumes.is_empty(),
            "{}: no resume was timed",
            self.what
        );
        let stats = ResumeStats::of(self.what, self.resumes);
        println!("{stats}");
        let changes: Vec<String> = changes_across_pause(&self.baseline, now)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(
            changes.is_empty(),
            "the census after {} {} is not its baseline:\n{}",
            stats.n,
            stats.what,
            changes.join("\n")
        );
        stats
    }
}

/// How long the resumes of some cycles took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResumeStats {
    /// What the cycles were.
    pub(crate) what: &'static str,
    /// How many resumes were timed.
    pub(crate) n: usize,
    pub(crate) min: Duration,
    pub(crate) p50: Duration,
    pub(crate) p99: Duration,
    pub(crate) max: Duration,
}

impl ResumeStats {
    /// The stats of `resumes` (not empty), by nearest rank.
    fn of(what: &'static str, mut resumes: Vec<Duration>) -> Self {
        resumes.sort_unstable();
        let last = resumes.len() - 1;
        // The q-th percentile is at round(q / 100 * last).
        let at = |q: usize| resumes[(q * last + 50) / 100];
        Self {
            what,
            n: resumes.len(),
            min: resumes[0],
            p50: at(50),
            p99: at(99),
            max: resumes[last],
        }
    }
}

impl fmt::Display for ResumeStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        write!(
            f,
            "resumes of {} {}: min {:.3} ms, p50 {:.3} ms, p99 {:.3} ms, max {:.3} ms",
            self.n,
            self.what,
            ms(self.min),
            ms(self.p50),
            ms(self.p99),
            ms(self.max)
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_gpu::census_keys::IMAGE_FOREIGN_TARGET;
    use koke_resource::census::Census;
    use koke_time::{Clock as _, ManualClock, MonoTime};

    use super::{CYCLES, ResumeCycles, ResumeStats};
    use crate::app::census_keys::{CLIENT_BUFFERS_IN_FLIGHT, TOPLEVELS};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Each resume is timed from the call to its return, whatever the order; the stats line
    /// gives their number, the smallest, p50, p99 and the largest.
    #[test]
    fn the_stats_line_gives_the_spread_of_the_resumes() {
        let clock = ManualClock::new(MonoTime::from_since_origin(ms(5)));
        let census = Census::default();
        let _window = census.track(TOPLEVELS);
        let mut cycles = ResumeCycles::new("power cycles", &clock, census.snapshot());

        for n in (1..=CYCLES).rev() {
            clock.advance(ms(1_000));
            let back = cycles.resume(|| {
                clock.advance(ms(n as u64));
                clock.now()
            });
            assert_eq!(back, clock.now(), "the resume's own result");
        }
        let stats = cycles.finish(&census.snapshot());

        assert_eq!(
            stats,
            ResumeStats {
                what: "power cycles",
                n: CYCLES,
                min: ms(1),
                p50: ms(51),
                p99: ms(99),
                max: ms(100),
            }
        );
        assert_eq!(
            stats.to_string(),
            "resumes of 100 power cycles: min 1.000 ms, p50 51.000 ms, p99 99.000 ms, \
             max 100.000 ms"
        );
    }

    /// A census that changed from the baseline fails the cycles, naming the change.
    #[test]
    #[should_panic(expected = "toplevels: count 1 -> 2")]
    fn a_census_that_changed_from_the_baseline_fails_naming_the_change() {
        let clock = ManualClock::new(MonoTime::ORIGIN);
        let census = Census::default();
        let _window = census.track(TOPLEVELS);
        let mut cycles = ResumeCycles::new("wakes", &clock, census.snapshot());
        cycles.resume(|| clock.advance(ms(3)));
        let _leaked = census.track(TOPLEVELS);

        cycles.finish(&census.snapshot());
    }

    /// The census is compared as across a pause: fewer scanout targets (a resume's full
    /// redraw frees the one on screen) and the client buffers of the frames of the moment
    /// are no change.
    #[test]
    fn fewer_scanout_targets_and_the_frames_of_the_moment_are_no_change() {
        let clock = ManualClock::new(MonoTime::ORIGIN);
        let census = Census::default();
        let mut targets: Vec<_> = (0..3).map(|_| census.track(IMAGE_FOREIGN_TARGET)).collect();
        let mut cycles = ResumeCycles::new("VT round trips", &clock, census.snapshot());
        cycles.resume(|| clock.advance(ms(3)));
        targets.pop();
        let _in_flight = census.track(CLIENT_BUFFERS_IN_FLIGHT);

        let stats = cycles.finish(&census.snapshot());

        assert_eq!(stats.n, 1);
    }

    /// Cycles that timed no resume are a broken test, not a pass.
    #[test]
    #[should_panic(expected = "no resume was timed")]
    fn cycles_without_a_timed_resume_fail() {
        let census = Census::default();
        let cycles = ResumeCycles::new(
            "hotplugs",
            ManualClock::new(MonoTime::ORIGIN),
            census.snapshot(),
        );

        cycles.finish(&census.snapshot());
    }
}
