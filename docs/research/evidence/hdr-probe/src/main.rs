// SPDX-License-Identifier: GPL-3.0-or-later
//! hdr-probe: the kokeWM M1a stage 4 scratch that answers two questions for the M1b HDR
//! design (plan section 4) on the connector kokewm drives:
//!
//! - Do Colorspace, HDR_OUTPUT_METADATA and max bpc pass an atomic TEST_ONLY without
//!   ALLOW_MODESET, or only with it?
//! - With --commit: does the real SDR → HDR → SDR switch blank the screen, and for how long?
//!
//! Every way out restores the initial colorimetry (see `restore`). --dry-run prints every
//! request from facts read without the seat, or from a recorded `drm_info -j` dump.

mod atomic;
mod cli;
mod device;
mod edid;
mod facts;
mod hdr_metadata;
mod kms;
mod log;
mod plan;
mod report;
mod restore;
mod safety;
mod sequence;
mod signals;
mod target;
mod test_image;
#[cfg(test)]
mod testing;

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::panic;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::atomic::CommitFlags;
use crate::cli::{Action, CliError, FactsSource, Options};
use crate::device::DeviceError;
use crate::device::drm_kms::DrmKms;
use crate::device::read::read_facts;
use crate::device::read_only::open_read_only;
use crate::device::seat::SeatCard;
use crate::facts::KmsFacts;
use crate::facts::recorded::parse_drm_info;
use crate::kms::{Clock, MonotonicClock};
use crate::log::Log;
use crate::plan::{probe_plan, sdr_default};
use crate::restore::Restored;
use crate::sequence::{Context, Limits, Report, run_probe, run_restore_sdr};
use crate::target::{choose_target, restore_connector};

/// How long the seat may take to become active (plan 4, step 1).
const SEAT_WAIT: Duration = Duration::from_secs(5);

/// How the probe ended; the process exit status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    /// Everything ran and the initial colorimetry is back.
    Done = 0,
    /// The probe ended early (a signal, the time limit, a refused baseline...), restored.
    EndedEarly = 1,
    Usage = 2,
    /// The restore failed, was refused (for want of master once the seat paused the session
    /// included) or did not read back: run scripts/tty-run.sh hdr-restore.
    NotRestored = 3,
    /// Nothing was committed: a check or the setup refused to start, or a stop came first.
    Refused = 4,
}

impl Status {
    /// The status of a finished probe.
    fn of_probe(report: &Report) -> Status {
        match (&report.restored, &report.stopped) {
            (None, _) => Status::Refused,
            (Some(restored), _) if !restored.verified() => Status::NotRestored,
            (Some(_), Some(_)) => Status::EndedEarly,
            (Some(_), None) if !matches!(report.baseline, Some(Ok(_))) => Status::EndedEarly,
            (Some(_), None) => Status::Done,
        }
    }

    /// The status of --restore-sdr.
    fn of_restore(restored: &Restored) -> Status {
        if restored.verified() {
            Status::Done
        } else {
            Status::NotRestored
        }
    }
}

fn main() -> ExitCode {
    let clock = MonotonicClock::start();
    let options = match cli::parse(env::args_os().skip(1)) {
        Ok(options) => options,
        Err(CliError::Help) => {
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(CliError::Usage(e)) => {
            eprintln!("hdr-probe: {e}\n\n{}", cli::USAGE);
            return ExitCode::from(Status::Usage as u8);
        }
    };
    let log = match Log::stdout_and(options.out.as_deref()) {
        Ok(log) => log,
        Err(e) => {
            eprintln!("hdr-probe: cannot open the --out file: {e}");
            return ExitCode::from(Status::Refused as u8);
        }
    };
    log_panics_to(options.out.clone());
    log.line(format_args!(
        "hdr-probe {} action={:?} dry_run={:?} device={} connector={}",
        env!("CARGO_PKG_VERSION"),
        options.action,
        options.dry_run,
        options.device.display(),
        options.connector.as_deref().unwrap_or("<first connected>"),
    ));
    let status = match &options.dry_run {
        Some(source) => dry_run(&options, source, &log),
        None => run(&options, &clock, &log),
    };
    log.line(format_args!(
        "exit status={} ({status:?}) elapsed_ms={}",
        status as u8,
        clock.now().as_millis()
    ));
    ExitCode::from(status as u8)
}

/// Appends a panic's message to the --out file too: stderr may be lost with the VT. The
/// restore itself runs from `SdrGuard`'s Drop while the panic unwinds.
fn log_panics_to(out: Option<PathBuf>) {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        previous(info);
        if let Some(Ok(mut file)) = out
            .as_ref()
            .map(|p| OpenOptions::new().create(true).append(true).open(p))
        {
            let _ = writeln!(file, "panic: {info} (the SDR restore runs while unwinding)");
        }
    }));
}

/// --dry-run: the facts, the target and every request, and nothing sent.
fn dry_run(options: &Options, source: &FactsSource, log: &Log) -> Status {
    let facts = match source {
        FactsSource::Recorded(path) => {
            log.line(format_args!(
                "facts from the recorded dump {}",
                path.display()
            ));
            let node = options.device.to_string_lossy();
            fs::read_to_string(path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))
                .and_then(|json| parse_drm_info(&json, &node).map_err(|e| e.to_string()))
        }
        FactsSource::Device => {
            log.line(format_args!(
                "facts from {} opened read-only, without the seat",
                options.device.display()
            ));
            open_read_only(&options.device)
                .and_then(|card| read_facts(&card).map_err(DeviceError::Query))
                .map_err(|e| e.to_string())
        }
    };
    let facts = match facts {
        Ok(facts) => facts,
        Err(e) => {
            log.line(format_args!("refused: {e}"));
            return Status::Refused;
        }
    };
    log.line(format_args!("driver={}", facts.driver));
    let described = match options.action {
        Action::Probe { commit } => choose_target(&facts, options.connector.as_deref())
            .map_err(|e| e.to_string())
            .and_then(|target| probe_plan(&facts, target).map_err(|e| e.to_string()))
            .map(|plan| {
                report::start(
                    log,
                    connector_of(&facts, plan.target.connector),
                    facts.crtc(plan.target.crtc),
                    Some(&plan),
                );
                report::planned(log, &plan, commit);
            }),
        Action::RestoreSdr => restore_connector(&facts, options.connector.as_deref())
            .map_err(|e| e.to_string())
            .and_then(|connector| {
                let request = sdr_default(connector).map_err(|e| e.to_string())?;
                report::start(log, connector, None, None);
                report::request(log, "restore-sdr", &request, CommitFlags::ALLOW_MODESET);
                Ok(())
            }),
    };
    match described {
        Ok(()) => {
            log.line("dry run: no seat, no master, no blob, no commit");
            Status::Done
        }
        Err(e) => {
            log.line(format_args!("refused: {e}"));
            Status::Refused
        }
    }
}

fn connector_of(facts: &KmsFacts, id: u32) -> &facts::Connector {
    facts
        .connectors
        .iter()
        .find(|c| c.id == id)
        .expect("the target's connector is among the facts")
}

/// A run on the device through the seat.
fn run(options: &Options, clock: &MonotonicClock, log: &Log) -> Status {
    if let Err(e) = safety::refuse_graphical_session(|name| env::var(name).ok()) {
        log.line(format_args!("refused: {e}"));
        return Status::Refused;
    }
    let stop = Arc::new(AtomicUsize::new(0));
    if let Err(e) = signals::watch(&stop) {
        log.line(format_args!("refused: cannot handle the stop signals: {e}"));
        return Status::Refused;
    }
    let card = match SeatCard::open(&options.device, SEAT_WAIT, clock) {
        Ok((card, waited)) => {
            log.line(format_args!("seat active waited_ms={}", waited.as_millis()));
            card
        }
        Err(e) => {
            log.line(format_args!("refused: {e}"));
            return Status::Refused;
        }
    };
    let facts = match read_facts(&card) {
        Ok(facts) => facts,
        Err(e) => {
            log.line(format_args!("refused: cannot read the KMS state: {e}"));
            return Status::Refused;
        }
    };
    log.line(format_args!("driver={}", facts.driver));
    let mut kms = DrmKms::new(card, log);
    let ctx = Context {
        clock,
        stop: &stop,
        log,
        limits: Limits::PROBE,
    };
    if stop.load(Ordering::SeqCst) != 0 {
        log.line("refused: a stop signal came before the first commit");
        return Status::Refused;
    }
    match options.action {
        Action::Probe { commit } => {
            let plan = match choose_target(&facts, options.connector.as_deref())
                .map_err(|e| e.to_string())
                .and_then(|target| probe_plan(&facts, target).map_err(|e| e.to_string()))
            {
                Ok(plan) => plan,
                Err(e) => {
                    log.line(format_args!("refused: {e}"));
                    return Status::Refused;
                }
            };
            report::start(
                log,
                connector_of(&facts, plan.target.connector),
                facts.crtc(plan.target.crtc),
                Some(&plan),
            );
            let report = run_probe(&mut kms, &plan, commit, &ctx);
            report::summary(log, &report);
            Status::of_probe(&report)
        }
        Action::RestoreSdr => {
            let (connector, request) = match restore_connector(&facts, options.connector.as_deref())
                .map_err(|e| e.to_string())
                .and_then(|c| sdr_default(c).map(|r| (c, r)).map_err(|e| e.to_string()))
            {
                Ok(found) => found,
                Err(e) => {
                    log.line(format_args!("refused: {e}"));
                    return Status::Refused;
                }
            };
            report::start(log, connector, None, None);
            report::request(log, "restore-sdr", &request, CommitFlags::ALLOW_MODESET);
            Status::of_restore(&run_restore_sdr(&mut kms, &request, &ctx))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::time::Duration;

    use super::*;
    use crate::atomic::Errno;
    use crate::kms::{CommitError, KmsError};
    use crate::sequence::Stopped;
    use crate::testing::SharedBuf;

    fn verified() -> Option<Restored> {
        Some(Restored::Verified { attempts: 1 })
    }

    #[test]
    fn a_complete_restored_probe_is_done() {
        let report = Report {
            baseline: Some(Ok(Duration::ZERO)),
            restored: verified(),
            ..Report::default()
        };
        assert_eq!(Status::of_probe(&report), Status::Done);
    }

    #[test]
    fn an_early_end_or_a_refused_baseline_that_restored_is_ended_early() {
        let stopped = Report {
            baseline: Some(Ok(Duration::ZERO)),
            stopped: Some(Stopped::Signal(15)),
            restored: verified(),
            ..Report::default()
        };
        assert_eq!(Status::of_probe(&stopped), Status::EndedEarly);
        let refused = Report {
            baseline: Some(Err(CommitError::Rejected(Errno::EINVAL))),
            restored: verified(),
            ..Report::default()
        };
        assert_eq!(Status::of_probe(&refused), Status::EndedEarly);
    }

    #[test]
    fn any_restore_short_of_verified_is_not_restored() {
        for restored in [
            Restored::SessionLost,
            Restored::Refused(CommitError::Rejected(Errno::EINVAL)),
            Restored::Mismatch(vec![("Colorspace".into(), 0, 9)]),
            Restored::Unreadable(KmsError {
                operation: "read",
                source: io::Error::other("x"),
            }),
        ] {
            assert_eq!(Status::of_restore(&restored), Status::NotRestored);
            let report = Report {
                baseline: Some(Ok(Duration::ZERO)),
                restored: Some(restored),
                ..Report::default()
            };
            assert_eq!(Status::of_probe(&report), Status::NotRestored);
        }
        assert_eq!(
            Status::of_restore(&Restored::Verified { attempts: 2 }),
            Status::Done
        );
    }

    /// The recorded dump, as --facts names it.
    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/drm_info.json");

    /// A --dry-run over the recorded dump: its status and its log.
    fn recorded_dry_run(args: &[&str]) -> (Status, String) {
        let mut all = vec!["--dry-run", "--facts", FIXTURE];
        all.extend_from_slice(args);
        let options = cli::parse(all.into_iter().map(std::ffi::OsString::from)).unwrap();
        let source = options.dry_run.clone().unwrap();
        assert_eq!(source, FactsSource::Recorded(FIXTURE.into()));
        let buf = SharedBuf::default();
        let status = dry_run(&options, &source, &Log::new(vec![Box::new(buf.clone())]));
        (status, buf.text())
    }

    #[test]
    fn a_recorded_dry_run_prints_the_target_and_every_request_of_the_commit_sequence() {
        let (status, text) = recorded_dry_run(&["--connector", "DP-2", "--commit"]);
        assert_eq!(status, Status::Done, "{text}");
        assert!(text.lines().any(|l| l == "target connector=DP-2 id=521 crtc=151 crtc_was_current=true plane=35 mode=3840x2160@60.000"), "{text}");
        assert!(text.lines().any(|l| l == "driver=i915"), "{text}");
        assert_eq!(
            text.lines().filter(|l| l.starts_with("request ")).count(),
            16,
            "{text}"
        );
        assert!(text.contains("request switch to HDR"), "{text}");
        assert!(
            text.ends_with("dry run: no seat, no master, no blob, no commit\n"),
            "{text}"
        );
    }

    #[test]
    fn a_recorded_dry_run_without_commit_leaves_out_the_switch() {
        let (status, text) = recorded_dry_run(&[]);
        assert_eq!(status, Status::Done, "{text}");
        assert!(text.contains("target connector=DP-2 "), "{text}");
        assert_eq!(
            text.lines().filter(|l| l.starts_with("request ")).count(),
            12,
            "{text}"
        );
        assert!(!text.contains("switch to HDR"), "{text}");
    }

    #[test]
    fn a_recorded_restore_sdr_dry_run_prints_its_one_request() {
        let (status, text) = recorded_dry_run(&["--restore-sdr", "--connector", "DP-2"]);
        assert_eq!(status, Status::Done, "{text}");
        let heads: Vec<&str> = text.lines().filter(|l| l.starts_with("request ")).collect();
        assert_eq!(
            heads,
            ["request restore-sdr flags=ALLOW_MODESET writes=2"],
            "{text}"
        );
        assert!(
            text.contains("  connector 521 Colorspace (528) = 0 # Default"),
            "{text}"
        );
        assert!(!text.contains("target "), "{text}");
    }

    #[test]
    fn a_recorded_dry_run_refuses_what_the_facts_do_not_allow() {
        for args in [
            &["--connector", "DP-9"][..],
            &["--connector", "DP-1"],
            &["--device", "/dev/dri/card0"],
        ] {
            let (status, text) = recorded_dry_run(args);
            assert_eq!(status, Status::Refused, "{args:?}: {text}");
            assert!(
                text.lines().any(|l| l.starts_with("refused: ")),
                "{args:?}: {text}"
            );
            assert!(!text.contains("request "), "{args:?}: {text}");
        }
    }

    #[test]
    fn a_stop_before_the_first_commit_committed_nothing() {
        let report = Report {
            stopped: Some(Stopped::Signal(2)),
            ..Report::default()
        };
        assert_eq!(Status::of_probe(&report), Status::Refused);
    }

    #[test]
    fn a_setup_failure_committed_nothing() {
        let report = Report {
            stopped: Some(Stopped::Setup(KmsError {
                operation: "create a dumb buffer",
                source: io::Error::other("x"),
            })),
            ..Report::default()
        };
        assert_eq!(Status::of_probe(&report), Status::Refused);
    }
}
