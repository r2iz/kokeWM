// SPDX-License-Identifier: GPL-3.0-or-later
//! The files of one `scripts/tty-run.sh` run directory,
//! `target/tty-runs/<YYYYmmdd-HHMMSS>-<run>/`, that the report reads.

use std::fs;
use std::path::Path;

/// The files of a run directory; a file that is not there is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RunFiles {
    /// The directory's name.
    pub(crate) name: String,
    /// The run, as `tty-run.sh` names it: `smoke`, `pattern-ccs`.
    pub(crate) run: String,
    /// `not-started.txt`: why the run did not start.
    pub(crate) not_started: Option<String>,
    /// `exit-code`, trimmed.
    pub(crate) exit_code: Option<String>,
    /// The build ID the run was for: `BUILD` if the directory has one, else the `tree:` line
    /// of `start.txt` (the ID that `tty-run.sh` checked against `target/tty-subject/BUILD`).
    pub(crate) build: Option<String>,
    /// The `clock:` line of `start.txt`: CLOCK_REALTIME and CLOCK_MONOTONIC read together.
    pub(crate) clock: Option<String>,
    /// The `clock:` line of `end.txt`, read so at the run's end.
    pub(crate) end_clock: Option<String>,
    pub(crate) kokewm_log: Option<String>,
    pub(crate) stats: Option<String>,
    pub(crate) kernel_log: Option<String>,
    /// `state-before.txt` and `state-after.txt`: the active VT and the connectors (sysfs),
    /// after the run once they settled.
    pub(crate) state: [Option<String>; 2],
    /// `state-after-first.txt`: the first display state snapshot after the run, if it
    /// differed from the one before.
    pub(crate) state_after_first: Option<StateAfterFirst>,
    /// `session-before.txt` and `session-after.txt`: the user session's portal and gvfs.
    pub(crate) session: [Option<String>; 2],
    /// `cleanup.txt`: the processes left over after kokewm, ended by the subject's reaper
    /// (`--reap-leftovers`), a line per signal.
    pub(crate) cleanup: Option<String>,
    /// `hotplug.log`: the kernel's DRM uevents during the run (`udevadm monitor`).
    pub(crate) hotplug_log: Option<String>,
    /// `kokectl.log`: the kokectl commands of an M2 session's run (S6), with their answers.
    pub(crate) kokectl_log: Option<String>,
    /// `census-before.txt` and `census-after.txt`: kokeWM's census before and after s6-scale's
    /// churn (`kokectl debug census`).
    pub(crate) census: [Option<String>; 2],
    /// `lost-driver-exit`, trimmed: s7a-lost's loss driver's exit status, written when it
    /// ended by itself.
    pub(crate) lost_driver_exit: Option<String>,
    /// `hang-driver-exit`, trimmed: s7-hang's driver's exit status, written when it ended by
    /// itself.
    pub(crate) hang_driver_exit: Option<String>,
    /// `hang-tool-exit`, trimmed: the GPU hang tool's exit status, written by its driver.
    pub(crate) hang_tool_exit: Option<String>,
    /// `artifacts.txt`: what an S8 run ran (m4-plan 7.0), written before it started.
    pub(crate) run_artifacts: Option<String>,
    /// `load-ab.txt`: the verdict of the gate's 3-output load (its A/B), which s8-load and
    /// s8-real are held to.
    pub(crate) load_ab: Option<String>,
    /// `drm-debug.log`: what `scripts/drm-debug-guard.sh` logged of drm.debug for a run that
    /// asked for the kernel's KMS lines (m5b-plan 4.9).
    pub(crate) drm_debug_log: Option<String>,
    /// S9a's and S9's files (m5a-plan 7.1–7.5).
    pub(crate) s9: S9Files,
    /// S10's files beyond S9's (m5b-plan 7.1–7.3).
    pub(crate) s10: S10Files,
    /// S11's files beyond S9's (m6-plan 7.1, 7.2).
    pub(crate) s11: S11Files,
}

/// The files of S11's runs beyond S9's (m6-plan 7.1, 7.2; m6-s11 2, 3): the test client's
/// records and `kokectl events`' stream (`*.jsonl`), the watches' exit codes (`*.exit`) and
/// the helper's records of a step
/// (`outputs-before.txt`, `outputs-after.txt`, `effects.txt`, `ui.txt`,
/// `indicator-frames.txt`), by name, in the names' order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct S11Files {
    pub(crate) records: Vec<(String, String)>,
    /// The run's copy of its helper (`s11.sh`): which tree's helper recorded the run.
    pub(crate) helper: Option<String>,
}

/// The files of S10's runs beyond S9's (m5b-plan 7.1–7.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct S10Files {
    /// The logs of the mpv the run's helper started, by name (`mpv-<pattern>.log`,
    /// `yuv-<pattern>.log`): the decoder and the formats mpv took.
    pub(crate) mpv_logs: Vec<(String, String)>,
    /// The WSI client's output of each swapchain the helper ran, by name (`wsi-<kind>.log`):
    /// the pairs offered, the swapchain and the frames presented.
    pub(crate) wsi_logs: Vec<(String, String)>,
}

/// The files of S9a's and S9's runs beyond a session's (m5a-plan 7.1–7.5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct S9Files {
    /// The steps the run's helper marked, each with its time (`marks.log`).
    pub(crate) marks: Option<String>,
    /// s9-feedback's client's output (`feedback.log`).
    pub(crate) feedback: Option<String>,
    /// s9-hygiene's comparison of the desktop's fingerprint with the session's start
    /// (`fingerprint.txt`: `unchanged`, or what changed).
    pub(crate) fingerprint: Option<String>,
    /// s9a-info's dump (`drm_info.json`).
    pub(crate) drm_info: Option<String>,
    /// s9a-probe's summary (`k0/summary.txt`) and whether its record (`k0/k0.json`) is there.
    pub(crate) k0_summary: Option<String>,
    pub(crate) k0_json: bool,
}

/// A display state that was not yet back as before the run when `tty-run.sh` first
/// snapshotted it after the run (while logind and fbcon give the console back, a monitor
/// may pulse its hot plug); the script snapshots it again until it is, or gives up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StateAfterFirst {
    /// How it settled, the file's first line: `settled after 2.5 s`, or that it did not.
    pub(crate) settling: String,
    /// The first snapshot, the rest of the file.
    pub(crate) snapshot: String,
}

impl RunFiles {
    /// Reads the run directory `dir`; an error if it is no directory, or if its name is not
    /// `<YYYYmmdd-HHMMSS>-<run>`.
    pub(crate) fn read(dir: &Path) -> Result<Self, String> {
        if !dir.is_dir() {
            return Err(format!("{} is no directory", dir.display()));
        }
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{} has no name", dir.display()))?;
        let run = run_of(name).ok_or_else(|| {
            format!("{name} is not the name of a tty-run.sh run directory, <YYYYmmdd-HHMMSS>-<run>")
        })?;
        let file = |name: &str| fs::read_to_string(dir.join(name)).ok();
        let trimmed = |name: &str| file(name).map(|text| text.trim().to_owned());
        let line_of = |name: &str, prefix: &str| {
            file(name)?
                .lines()
                .find(|l| l.starts_with(prefix))
                .map(|l| l.trim().to_owned())
        };
        let tree = || {
            line_of("start.txt", "tree: ")?
                .strip_prefix("tree: ")
                .map(|id| id.trim().to_owned())
        };
        Ok(Self {
            name: name.to_owned(),
            run: run.to_owned(),
            not_started: file("not-started.txt"),
            exit_code: trimmed("exit-code"),
            build: trimmed("BUILD").or_else(tree),
            clock: line_of("start.txt", "clock: "),
            end_clock: line_of("end.txt", "clock: "),
            kokewm_log: file("kokewm.log"),
            stats: file("stats.log"),
            kernel_log: file("kernel.log"),
            state: [file("state-before.txt"), file("state-after.txt")],
            state_after_first: file("state-after-first.txt").map(|text| {
                let (settling, snapshot) = text.split_once('\n').unwrap_or((&text, ""));
                StateAfterFirst {
                    settling: settling.to_owned(),
                    snapshot: snapshot.to_owned(),
                }
            }),
            session: [file("session-before.txt"), file("session-after.txt")],
            cleanup: file("cleanup.txt"),
            hotplug_log: file("hotplug.log"),
            kokectl_log: file("kokectl.log"),
            census: [file("census-before.txt"), file("census-after.txt")],
            lost_driver_exit: trimmed("lost-driver-exit"),
            hang_driver_exit: trimmed("hang-driver-exit"),
            run_artifacts: file("artifacts.txt"),
            load_ab: file("load-ab.txt"),
            drm_debug_log: file("drm-debug.log"),
            hang_tool_exit: trimmed("hang-tool-exit"),
            s9: S9Files {
                marks: file("marks.log"),
                feedback: file("feedback.log"),
                fingerprint: file("fingerprint.txt"),
                drm_info: file("drm_info.json"),
                k0_summary: file("k0/summary.txt"),
                k0_json: dir.join("k0/k0.json").is_file(),
            },
            s10: S10Files {
                mpv_logs: helper_logs(dir, &["mpv-", "yuv-"]),
                wsi_logs: helper_logs(dir, &["wsi-"]),
            },
            s11: S11Files {
                records: s11_records(dir),
                helper: file("s11.sh"),
            },
        })
    }
}

/// The logs an S10 run's helper wrote in `dir` whose names start with one of `prefixes` and
/// end in `.log` (`mpv-*.log`, `yuv-*.log`, `wsi-*.log`), by name, in the names' order.
fn helper_logs(dir: &Path, prefixes: &[&str]) -> Vec<(String, String)> {
    let mut logs: Vec<(String, String)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let ours = prefixes.iter().any(|p| name.starts_with(p)) && name.ends_with(".log");
            ours.then(|| Some((name, fs::read_to_string(entry.path()).ok()?)))?
        })
        .collect();
    logs.sort();
    logs
}

/// The files of an S11 run in `dir` that its report reads (`S11Files`), by name, in the
/// names' order.
fn s11_records(dir: &Path) -> Vec<(String, String)> {
    const NAMED: [&str; 5] = [
        "outputs-before.txt",
        "outputs-after.txt",
        "effects.txt",
        "ui.txt",
        "indicator-frames.txt",
    ];
    let mut records: Vec<(String, String)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let ours = name.ends_with(".jsonl")
                || name.ends_with(".exit")
                || NAMED.contains(&name.as_str());
            ours.then(|| Some((name, fs::read_to_string(entry.path()).ok()?)))?
        })
        .collect();
    records.sort();
    records
}

/// The run of the directory name `name`, `<YYYYmmdd-HHMMSS>-<run>`.
fn run_of(name: &str) -> Option<&str> {
    let (stamp, run) = name.split_at_checked("YYYYmmdd-HHMMSS-".len())?;
    let stamp = stamp.as_bytes();
    let is_stamp = stamp[..8].iter().all(u8::is_ascii_digit)
        && stamp[8] == b'-'
        && stamp[9..15].iter().all(u8::is_ascii_digit)
        && stamp[15] == b'-';
    (is_stamp && !run.is_empty()).then_some(run)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{RunFiles, StateAfterFirst};
    use crate::artifacts::Artifacts;

    #[test]
    fn a_run_directory_is_read_by_its_file_names() {
        let artifacts = Artifacts::new("a_run_directory_is_read_by_its_file_names");
        let dir = artifacts.path("20261001-011500-pattern-ccs");
        fs::create_dir(&dir).unwrap();
        for (name, text) in [
            ("exit-code", "0\n"),
            (
                "start.txt",
                "start: 2026-10-01T10:15:00+09:00 epoch=1\nuptime: 2.00 3.00\nclock: \
                 realtime_ns=1791508500000000000 monotonic_ns=1000000000000\ntree: abc-def-012\n",
            ),
            ("kokewm.log", "log\n"),
            ("stats.log", "stats\n"),
            ("kernel.log", "kernel\n"),
            ("state-before.txt", "tty0 active: tty3\n"),
            ("state-after.txt", "tty0 active: tty2\n"),
            (
                "state-after-first.txt",
                "settled after 2.5 s\ntty0 active: tty3\ncard1-HDMI-A-2 status=disconnected\n",
            ),
            ("session-before.txt", "gvfsd processes: 0\n"),
            ("session-after.txt", "gvfsd processes: 1\n"),
            ("cleanup.txt", ""),
            ("hotplug.log", "HOTPLUG=1\n"),
            (
                "kokectl.log",
                "2026-10-05T01:16:00.000001Z exit=0 kokectl version\n",
            ),
            ("census-before.txt", "clients 3 0\n"),
            ("census-after.txt", "clients 4 0\n"),
            (
                "end.txt",
                "end: 2026-10-01T10:20:00+09:00\nclock: realtime_ns=1791508800000000000 \
                 monotonic_ns=1300000000000\n",
            ),
            ("lost-driver-exit", "0\n"),
            ("hang-driver-exit", "1\n"),
            ("hang-tool-exit", "124\n"),
            ("artifacts.txt", "build: abc-def-012\n"),
            (
                "load-ab.txt",
                "without: p99 None ns, 0.00 GPU misses per 10k (0 due)\n",
            ),
            ("drm-debug.log", "saved 0x0\n"),
        ] {
            fs::write(dir.join(name), text).unwrap();
        }
        let files = RunFiles::read(&dir).unwrap();
        assert_eq!(
            files,
            RunFiles {
                name: "20261001-011500-pattern-ccs".to_owned(),
                run: "pattern-ccs".to_owned(),
                not_started: None,
                exit_code: Some("0".to_owned()),
                build: Some("abc-def-012".to_owned()),
                clock: Some(
                    "clock: realtime_ns=1791508500000000000 monotonic_ns=1000000000000".to_owned()
                ),
                kokewm_log: Some("log\n".to_owned()),
                stats: Some("stats\n".to_owned()),
                kernel_log: Some("kernel\n".to_owned()),
                state: [
                    Some("tty0 active: tty3\n".to_owned()),
                    Some("tty0 active: tty2\n".to_owned())
                ],
                state_after_first: Some(StateAfterFirst {
                    settling: "settled after 2.5 s".to_owned(),
                    snapshot: "tty0 active: tty3\ncard1-HDMI-A-2 status=disconnected\n".to_owned(),
                }),
                session: [
                    Some("gvfsd processes: 0\n".to_owned()),
                    Some("gvfsd processes: 1\n".to_owned())
                ],
                cleanup: Some(String::new()),
                hotplug_log: Some("HOTPLUG=1\n".to_owned()),
                kokectl_log: Some(
                    "2026-10-05T01:16:00.000001Z exit=0 kokectl version\n".to_owned()
                ),
                census: [
                    Some("clients 3 0\n".to_owned()),
                    Some("clients 4 0\n".to_owned())
                ],
                end_clock: Some(
                    "clock: realtime_ns=1791508800000000000 monotonic_ns=1300000000000".to_owned()
                ),
                lost_driver_exit: Some("0".to_owned()),
                hang_driver_exit: Some("1".to_owned()),
                hang_tool_exit: Some("124".to_owned()),
                run_artifacts: Some("build: abc-def-012\n".to_owned()),
                load_ab: Some("without: p99 None ns, 0.00 GPU misses per 10k (0 due)\n".to_owned()),
                drm_debug_log: Some("saved 0x0\n".to_owned()),
                s9: Default::default(),
                s10: Default::default(),
                s11: Default::default(),
            }
        );

        fs::write(dir.join("BUILD"), "abc-def-999\n").unwrap();
        fs::write(dir.join("not-started.txt"), "not started: why\n").unwrap();
        fs::write(
            dir.join("state-after-first.txt"),
            "not settled after 15.0 s",
        )
        .unwrap();
        let files = RunFiles::read(&dir).unwrap();
        assert_eq!(files.build.as_deref(), Some("abc-def-999"), "BUILD first");
        assert_eq!(files.not_started.as_deref(), Some("not started: why\n"));
        assert_eq!(
            files.state_after_first,
            Some(StateAfterFirst {
                settling: "not settled after 15.0 s".to_owned(),
                snapshot: String::new(),
            }),
            "a header alone"
        );
    }

    /// An S10 run's helper logs: mpv's (`mpv-*.log`, `yuv-*.log`) and the WSI client's
    /// (`wsi-*.log`), each by name in the names' order.
    #[test]
    fn an_s10_runs_helper_logs_are_read_by_their_names() {
        let artifacts = Artifacts::new("an_s10_runs_helper_logs_are_read_by_their_names");
        let dir = artifacts.path("20261022-010000-s10-wsi");
        fs::create_dir(&dir).unwrap();
        for (name, text) in [
            ("wsi-scrgb.log", "presented frames=1800 last_waited=true\n"),
            ("wsi-hdr10.log", "missing\n"),
            ("mpv-pq-steps.log", "[vd] mpv\n"),
            ("wsi.txt", "not the client's\n"),
        ] {
            fs::write(dir.join(name), text).unwrap();
        }
        let files = RunFiles::read(&dir).unwrap();
        let named = |logs: &[(String, String)]| -> Vec<String> {
            logs.iter().map(|(name, _)| name.clone()).collect()
        };
        assert_eq!(named(&files.s10.mpv_logs), ["mpv-pq-steps.log"]);
        assert_eq!(
            named(&files.s10.wsi_logs),
            ["wsi-hdr10.log", "wsi-scrgb.log"]
        );
        assert_eq!(files.s10.wsi_logs[0].1, "missing\n");
    }

    /// A name `tty-run.sh` does not give, or a path that is no directory, is refused.
    #[test]
    fn a_path_that_is_no_run_directory_is_refused() {
        let artifacts = Artifacts::new("a_path_that_is_no_run_directory_is_refused");
        for name in [
            "smoke",
            "20261001-011500",
            "20261001-011500-",
            "2026100-0115000-smoke",
            "20261001_011500-smoke",
            "2026100x-011500-smoke",
        ] {
            let dir = artifacts.path(name);
            fs::create_dir(&dir).unwrap();
            assert!(RunFiles::read(&dir).is_err(), "{name}");
        }
        let empty = artifacts.path("20261001-011500-smoke");
        let error = RunFiles::read(&empty).expect_err("no such directory");
        assert!(error.contains("is no directory"), "{error}");
        fs::write(&empty, "a file\n").unwrap();
        assert!(RunFiles::read(&empty).is_err(), "a file");
        fs::remove_file(&empty).unwrap();
        fs::create_dir(&empty).unwrap();
        assert_eq!(
            RunFiles::read(&empty).unwrap(),
            RunFiles {
                name: "20261001-011500-smoke".to_owned(),
                run: "smoke".to_owned(),
                ..RunFiles::default()
            }
        );
    }
}
