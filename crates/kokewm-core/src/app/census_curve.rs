// SPDX-License-Identifier: GPL-3.0-or-later
//! The census curve of a long session (m2-plan 3.41, 7.7): a log line of the census every
//! [`INTERVAL`] from the session's start and one at its exit, the stand-in for an 8-hour
//! soak. A line holds counts only: each census kind by its name, and the process's resident
//! memory, open files and soft open-file limit (judgment-log 135); never a client's text, a
//! title or a key (3.40).
//!
//! `census at=interval n=4 uptime_s=3600 rss_kib=183400 fds=212 fd_limit=524288
//! kinds=clients:14,gpu.image.scene:6/50331648,surfaces:80`: a kind's count, then its bytes
//! when it has some; `kinds=none` with nothing live, `unknown` for what `/proc` did not tell.

use std::time::Duration;
use std::{fmt, fs};

use koke_resource::census::CensusSnapshot;
use koke_time::MonoTime;

use super::fd_pressure;

/// How often the census line is written.
pub(crate) const INTERVAL: Duration = Duration::from_secs(15 * 60);

/// When the session's census lines are due: on the grid of [`INTERVAL`] from its start.
#[derive(Debug)]
pub(crate) struct CensusCurve {
    started: MonoTime,
    next: MonoTime,
    /// The lines written so far.
    lines: u64,
}

/// Why a census line is written.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CurveAt {
    /// Another [`INTERVAL`] has passed.
    Interval,
    /// The session ends.
    Exit,
}

/// One census line to write.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CurvePoint {
    pub(crate) at: CurveAt,
    /// The line's number in the session, from 1.
    pub(crate) n: u64,
    /// Since the session's start (CLOCK_MONOTONIC: a suspend does not count).
    pub(crate) uptime: Duration,
}

impl CensusCurve {
    /// The curve of a session that started at `started`.
    pub(crate) fn new(started: MonoTime) -> Self {
        Self {
            started,
            next: after(started, INTERVAL),
            lines: 0,
        }
    }

    /// The curve of a session that started at `started` whose next line is due at `next`.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn due_at(started: MonoTime, next: MonoTime) -> Self {
        Self {
            started,
            next,
            lines: 0,
        }
    }

    /// The line due at `now`, if one is: one however late the look (a busy loop does not
    /// make up for the lines it missed), and the next is due on the grid after `now`.
    pub(crate) fn due(&mut self, now: MonoTime) -> Option<CurvePoint> {
        if now < self.next {
            return None;
        }
        while self.next <= now {
            self.next = after(self.next, INTERVAL);
        }
        Some(self.point(CurveAt::Interval, now))
    }

    /// The line at the session's exit, at `now`.
    pub(crate) fn at_exit(&mut self, now: MonoTime) -> CurvePoint {
        self.point(CurveAt::Exit, now)
    }

    fn point(&mut self, at: CurveAt, now: MonoTime) -> CurvePoint {
        self.lines += 1;
        CurvePoint {
            at,
            n: self.lines,
            uptime: now.saturating_duration_since(self.started),
        }
    }
}

/// `t + d`; a monotonic time and a session's intervals never overflow.
fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a session's times do not overflow")
}

impl CurvePoint {
    /// Logs this point's line: the census `census` and the process's `usage`.
    pub(crate) fn log(&self, census: &CensusSnapshot, usage: ProcessUsage) {
        let at = match self.at {
            CurveAt::Interval => "interval",
            CurveAt::Exit => "exit",
        };
        // `%`: the log writes the word without quotes, as the other fields' values.
        tracing::info!(
            at = %at,
            n = self.n,
            uptime_s = self.uptime.as_secs(),
            rss_kib = %OrUnknown(usage.rss_kib),
            fds = %OrUnknown(usage.fds),
            fd_limit = %OrUnknown(usage.fd_limit),
            kinds = %Kinds(census),
            "census"
        );
    }
}

/// The census's live kinds, in name order: `name:count`, or `name:count/bytes` for a kind
/// that holds bytes; `none` without one. Kind names are the code's own constants.
struct Kinds<'a>(&'a CensusSnapshot);

impl fmt::Display for Kinds<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut kinds = self.0.iter().peekable();
        if kinds.peek().is_none() {
            return f.write_str("none");
        }
        for (i, (key, tally)) in kinds.enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            write!(f, "{}:{}", key.name(), tally.count)?;
            if tally.bytes > 0 {
                write!(f, "/{}", tally.bytes)?;
            }
        }
        Ok(())
    }
}

/// What the process holds of the system, as `/proc/self` tells it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProcessUsage {
    /// Resident memory (`VmRSS`), in KiB.
    pub(crate) rss_kib: Option<u64>,
    /// Open file descriptors (`app::fd_pressure`'s count).
    pub(crate) fds: Option<u64>,
    /// The soft open-file limit.
    pub(crate) fd_limit: Option<u64>,
}

impl ProcessUsage {
    /// This process's, read now; `None` for what cannot be read.
    pub(crate) fn of_self() -> Self {
        let rss_kib = fs::read_to_string("/proc/self/status")
            .ok()
            .as_deref()
            .and_then(vm_rss_kib);
        Self {
            rss_kib,
            fds: fd_pressure::open_fds(),
            fd_limit: fd_pressure::soft_limit(),
        }
    }
}

/// `VmRSS` of the text of a `/proc/<pid>/status`, in KiB.
fn vm_rss_kib(status: &str) -> Option<u64> {
    let value = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    value.trim().strip_suffix("kB")?.trim().parse().ok()
}

/// A value of the line, or `unknown`.
struct OrUnknown(Option<u64>);

impl fmt::Display for OrUnknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(value) => write!(f, "{value}"),
            None => f.write_str("unknown"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_resource::census::{Census, CensusKey};
    use koke_time::MonoTime;

    use super::{CensusCurve, CurveAt, CurvePoint, INTERVAL, ProcessUsage, vm_rss_kib};
    use crate::testkit::log_capture::capture;

    const MINUTE: Duration = Duration::from_secs(60);

    fn at(start: MonoTime, after: Duration) -> MonoTime {
        start.checked_add(after).expect("no overflow")
    }

    fn point(at: CurveAt, n: u64, uptime: Duration) -> Option<CurvePoint> {
        Some(CurvePoint { at, n, uptime })
    }

    #[test]
    fn a_line_is_due_every_fifteen_minutes_from_the_start_and_once_each() {
        assert_eq!(INTERVAL, 15 * MINUTE);
        let start = MonoTime::from_since_origin(Duration::from_secs(1000));
        let mut curve = CensusCurve::new(start);
        assert_eq!(curve.due(start), None, "nothing at the start");
        assert_eq!(
            curve.due(at(start, 15 * MINUTE - Duration::from_millis(1))),
            None
        );
        assert_eq!(
            curve.due(at(start, 15 * MINUTE)),
            point(CurveAt::Interval, 1, 15 * MINUTE)
        );
        assert_eq!(curve.due(at(start, 15 * MINUTE)), None, "once");
        assert_eq!(curve.due(at(start, 29 * MINUTE)), None);
        let late = 30 * MINUTE + Duration::from_millis(400);
        assert_eq!(
            curve.due(at(start, late)),
            point(CurveAt::Interval, 2, late)
        );
        assert_eq!(curve.due(at(start, 44 * MINUTE)), None, "on the grid");
        assert_eq!(
            curve.due(at(start, 45 * MINUTE)),
            point(CurveAt::Interval, 3, 45 * MINUTE)
        );
    }

    /// A look long after a line was due (the loop was busy) writes one line, not one per
    /// interval missed, and the next is due on the grid after it.
    #[test]
    fn a_late_look_writes_one_line_and_keeps_the_grid() {
        let start = MonoTime::from_since_origin(Duration::from_secs(5));
        let mut curve = CensusCurve::new(start);
        assert_eq!(
            curve.due(at(start, 47 * MINUTE)),
            point(CurveAt::Interval, 1, 47 * MINUTE)
        );
        assert_eq!(curve.due(at(start, 47 * MINUTE)), None);
        assert_eq!(curve.due(at(start, 59 * MINUTE)), None);
        assert_eq!(
            curve.due(at(start, 60 * MINUTE)),
            point(CurveAt::Interval, 2, 60 * MINUTE)
        );
    }

    #[test]
    fn the_exit_line_follows_the_interval_lines() {
        let start = MonoTime::from_since_origin(Duration::from_secs(5));
        let mut curve = CensusCurve::new(start);
        assert_eq!(
            curve.at_exit(at(start, 3 * MINUTE)),
            CurvePoint {
                at: CurveAt::Exit,
                n: 1,
                uptime: 3 * MINUTE
            },
            "a session shorter than the interval has its exit line"
        );
        let mut curve = CensusCurve::new(start);
        assert!(curve.due(at(start, 15 * MINUTE)).is_some());
        assert!(curve.due(at(start, 30 * MINUTE)).is_some());
        assert_eq!(
            curve.at_exit(at(start, 31 * MINUTE)),
            CurvePoint {
                at: CurveAt::Exit,
                n: 3,
                uptime: 31 * MINUTE
            }
        );
    }

    /// The line: why, its number, the whole seconds since the start, the process's memory
    /// and files, and each live kind with its count (and bytes when it holds some), in
    /// name order; nothing but names of kinds and numbers.
    #[test]
    fn the_line_holds_the_counts_of_each_kind_and_the_process() {
        let census = Census::default();
        let _clients = [
            census.track(CensusKey::new("clients")),
            census.track(CensusKey::new("clients")),
        ];
        let _image = census.track_bytes(CensusKey::new("gpu.image.scene"), 4096);
        drop(census.track(CensusKey::new("app.popups")));
        let line = CurvePoint {
            at: CurveAt::Interval,
            n: 4,
            uptime: Duration::from_millis(3_600_900),
        };
        let usage = ProcessUsage {
            rss_kib: Some(183_400),
            fds: Some(212),
            fd_limit: Some(524_288),
        };
        let ((), log) = capture(|| line.log(&census.snapshot(), usage));
        let lines = log.lines("census");
        assert_eq!(lines.len(), 1, "{log:?}");
        let fields: Vec<(&str, &str)> = lines[0]
            .fields
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        assert_eq!(
            fields,
            [
                ("at", "interval"),
                ("n", "4"),
                ("uptime_s", "3600"),
                ("rss_kib", "183400"),
                ("fds", "212"),
                ("fd_limit", "524288"),
                ("kinds", "clients:2,gpu.image.scene:1/4096"),
            ]
        );
        assert_eq!(lines[0].level, tracing::Level::INFO);
    }

    #[test]
    fn the_exit_line_of_an_empty_census_and_an_unknown_process() {
        let line = CurvePoint {
            at: CurveAt::Exit,
            n: 1,
            uptime: Duration::from_secs(59),
        };
        let ((), log) =
            capture(|| line.log(&Census::default().snapshot(), ProcessUsage::default()));
        let lines = log.lines("census");
        assert_eq!(lines.len(), 1, "{log:?}");
        for (name, value) in [
            ("at", "exit"),
            ("uptime_s", "59"),
            ("rss_kib", "unknown"),
            ("fds", "unknown"),
            ("fd_limit", "unknown"),
            ("kinds", "none"),
        ] {
            assert_eq!(lines[0].field(name), Some(value), "{name}");
        }
    }

    #[test]
    fn this_process_has_resident_memory_and_open_files() {
        let usage = ProcessUsage::of_self();
        assert!(usage.rss_kib.is_some_and(|kib| kib > 0), "{usage:?}");
        assert!(usage.fds.is_some_and(|n| n > 0), "{usage:?}");
        let soft = rustix::process::getrlimit(rustix::process::Resource::Nofile).current;
        assert_eq!(usage.fd_limit, soft, "{usage:?}");
    }

    #[test]
    fn the_resident_memory_is_read_from_vm_rss() {
        let status = "Name:\tkokewm\nVmPeak:\t  999 kB\nVmRSS:\t   183400 kB\nThreads:\t4\n";
        assert_eq!(vm_rss_kib(status), Some(183_400));
        assert_eq!(vm_rss_kib("Name:\tkokewm\n"), None);
        assert_eq!(vm_rss_kib("VmRSS:\tlots kB\n"), None);
    }
}
