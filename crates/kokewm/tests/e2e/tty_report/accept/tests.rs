// SPDX-License-Identifier: GPL-3.0-or-later
//! The acceptance's report on synthetic runs: each row with passing, failing and missing
//! inputs, the defaults its runs decide, and the summary of the three.

use super::{AcceptRow, Ran, decision, summary};
use crate::tty_report::kokewm_log::{self, utc_micros};
use crate::tty_report::run_dir::{RunFiles, S9Files, S11Files};
use crate::tty_report::tests::{BUILD, desk_heads, m2, m2_log};
use crate::tty_report::{DESK_144_HZ, Expectations, Report, RunEnd};

const SHA: &str = "aa8a1e5b9f0fd4b4e1b1c3c9f0f5d1e6c0d7a9b8e2f3a4b5c6d7e8f9a0b1c2d3";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const SMITHAY: &str = "8a270232f1bfc416c781273c98a3f52a812a0bba";
/// The M2 fixtures' log starts at 01:15:00 UTC on 2026-10-05: CLOCK_MONOTONIC 0 here.
const T0: &str = "2026-10-05T01:15:00.000000Z";
const MS: u64 = 1_000_000;
const S: u64 = 1_000_000_000;
const HEADS: [&str; 3] = ["HDMI-A-2", "DP-2", "DP-4"];
/// The watches the test client records in accept-check (S11's s11-check).
const WATCHES: [&str; 4] = [
    "watch-toplevels.jsonl",
    "watch-workspaces.jsonl",
    "watch-outputs.jsonl",
    "watch-power.jsonl",
];

/// `artifacts.txt` of an acceptance run of the build `build`: S9's lines, the staged policy
/// host's and the held packages' sha256, no waybar copy.
fn artifacts(build: &str) -> String {
    format!(
        "build: {build}\ncommit: {COMMIT}\nkokewm sha256: {SHA}\nconfig sha256: {SHA}\n\
         host build: {build}\nKokeSdkApi: 3\nkokectl sha256: {SHA}\nsmithay: {SMITHAY} \
         patch sha256 {SHA}\npolicy sha256: {SHA}\npackages sha256: {SHA}\n"
    )
}

/// The clock line `seconds` after T0, with CLOCK_MONOTONIC at `seconds`.
fn clock(seconds: u64) -> String {
    let realtime = i128::from(utc_micros(T0).unwrap()) * 1000 + i128::from(seconds * S);
    format!("clock: realtime_ns={realtime} monotonic_ns={}", seconds * S)
}

/// The UTC time `ns` after T0 (within the hour), as the helpers and kokewm write it.
fn at(ns: u64) -> String {
    let micros = ns / 1000;
    let seconds = micros / 1_000_000;
    format!(
        "2026-10-05T01:{:02}:{:02}.{:06}Z",
        15 + seconds / 60,
        seconds % 60,
        micros % 1_000_000
    )
}

/// A mark of the helper at `ns`.
fn mark(ns: u64, words: &str) -> String {
    format!("{} {words}\n", at(ns))
}

/// One frame of the synthetic stats: its head, its render's start (ns), its commit to its
/// flip (ns), how long before kokeWM's commit its client committed (if it tells), and its
/// plane columns.
#[derive(Clone)]
struct Frame {
    head: &'static str,
    t: u64,
    shown_after: u64,
    client_lead: Option<u64>,
    columns: String,
}

fn frame(head: &'static str, t: u64, columns: &str) -> Frame {
    Frame {
        head,
        t,
        shown_after: 2 * MS,
        client_lead: Some(0),
        columns: columns.to_owned(),
    }
}

/// The stats of `frames`, each head counting its own seq and vblanks from its first frame, a
/// modeset.
fn stats(frames: &[Frame]) -> String {
    let mut seqs: std::collections::BTreeMap<&str, u64> = Default::default();
    let mut text = String::new();
    for f in frames {
        let seq = seqs.entry(f.head).or_default();
        *seq += 1;
        let commit = f.t + MS;
        let client = f
            .client_lead
            .map(|lead| format!(" t_client_commit={}", commit - lead))
            .unwrap_or_default();
        text += &format!(
            "output={} seq={seq} t_render={} t_commit={commit} t_frame_done={} \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq={} in_fence=pending{} \
             gpu_done=1{client} {} wakeups=2\n",
            f.head,
            f.t,
            commit + f.shown_after,
            1000 + *seq,
            if *seq == 1 { " modeset=1" } else { "" },
            f.columns
        );
    }
    text
}

/// `n` frames of each head from `from` (ns) `step` ns apart, with `columns` (by head).
fn run_of(from: u64, n: u64, step: u64, columns: impl Fn(&str, u64) -> String) -> Vec<Frame> {
    let mut frames = Vec::new();
    for i in 0..n {
        for head in HEADS {
            let t = from + i * step;
            frames.push(frame(head, t, &columns(head, t)));
        }
    }
    frames
}

/// The kokectl.log of `commands`, each `(time ns, args)` answered with exit 0.
fn kokectl(commands: &[(u64, &str)]) -> String {
    commands
        .iter()
        .map(|(t, args)| format!("{} exit=0 kokectl {args}\n  | ok\n", at(*t)))
        .collect()
}

/// The files of the acceptance's run `run` on this machine's heads (DP-2 at 144 Hz), with
/// `frames`, the helper's `marks`, the run's `kokectl.log` and `middle` among kokewm's lines.
fn accept_run(
    run: &str,
    frames: &[Frame],
    marks: &str,
    kokectl: &str,
    middle: &[String],
) -> RunFiles {
    RunFiles {
        kokewm_log: Some(m2_log(&desk_heads(143_998), middle)),
        stats: Some(stats(frames)),
        run_artifacts: Some(artifacts(BUILD)),
        clock: Some(clock(0)),
        end_clock: Some(clock(300)),
        kokectl_log: Some(kokectl.to_owned()),
        s9: S9Files {
            marks: Some(marks.to_owned()),
            ..S9Files::default()
        },
        ..m2(run, 143_998, 0)
    }
}

/// A report holding only the checks the test asks for.
fn empty_report() -> Report {
    Report {
        name: "20261005-011500-accept".to_owned(),
        checks: Vec::new(),
    }
}

/// The line of `report` that starts (after its verdict) with `text`, with its verdict.
fn line(report: &Report, text: &str) -> (String, String) {
    let all = report.to_string();
    let found = all
        .lines()
        .find(|l| l.len() > 8 && l[8..].starts_with(text))
        .unwrap_or_else(|| panic!("no {text} in {all}"));
    (found[..6].trim().to_owned(), found[8..].to_owned())
}

/// The acceptance's row checks of `files`, as the report runs them for `row`.
fn row(row: AcceptRow, files: &RunFiles) -> Report {
    let log = files.kokewm_log.clone().unwrap_or_default();
    let events = kokewm_log::events(&log);
    let mut report = empty_report();
    report.check_accept_row(row, &events, files);
    report
}

/// The acceptance's runs as `tty-run.sh accept` names them: the three heads with DP-2 at 144
/// Hz, accept-check ending by itself as s11-check does, the A/B and the count by the exit
/// binding; each with its row and no S9 or S11 row of its own. The part's name is no run.
#[test]
fn the_acceptance_runs_expect_their_rows() {
    let e = |run: &str| Expectations::of(run).unwrap_or_else(|e| panic!("{e}"));
    for (run, row, end) in [
        ("accept-check", AcceptRow::Check, RunEnd::Exits),
        ("accept-sched", AcceptRow::Sched, RunEnd::Binding),
        ("accept-overlay", AcceptRow::Overlay, RunEnd::Binding),
    ] {
        let expect = e(run);
        assert_eq!(expect.accept, Some(row), "{run}");
        assert_eq!(expect.end, end, "{run}");
        assert_eq!(expect.heads, Some(DESK_144_HZ), "{run}");
        assert!(
            expect.s9.is_none() && expect.s10.is_none() && expect.s11.is_none(),
            "{run}"
        );
    }
    assert!(Expectations::of("accept").is_err());
}

/// The first line binds the run to its build, the staged host, the held packages and the stage
/// Welcome chose; it needs no waybar copy (no acceptance run starts waybar). A missing line
/// fails it.
#[test]
fn the_first_line_binds_the_build_the_packages_and_the_stage() {
    let welcomed = format!(
        "{}  INFO kokewm_core::app::policy: a policy host was welcomed version=3 connections=1 \
         resets=0",
        at(S)
    );
    let files = accept_run("accept-check", &[], "", "", std::slice::from_ref(&welcomed));
    let events_log = files.kokewm_log.clone().unwrap();
    let events = kokewm_log::events(&events_log);
    let mut report = empty_report();
    report.check_accept_artifacts(&files, &events);
    let (verdict, text) = line(&report, "artifacts (judgment-log 89): build ");
    assert_eq!(verdict, "ok", "{text}");
    assert!(
        text.contains(&format!("policy={SHA} packages={SHA}"))
            && text.ends_with("welcomed in stage 3"),
        "{text}"
    );
    for (what, broken) in [
        (
            "packages",
            artifacts(BUILD).replace("packages sha256: ", "packages: "),
        ),
        (
            "policy",
            artifacts(BUILD).replace(&format!("policy sha256: {SHA}"), "policy sha256: none"),
        ),
        (
            "host",
            artifacts(BUILD).replace(&format!("host build: {BUILD}"), "host build: other"),
        ),
    ] {
        let files = RunFiles {
            run_artifacts: Some(broken),
            ..files.clone()
        };
        let mut report = empty_report();
        report.check_accept_artifacts(&files, &events);
        assert_eq!(
            line(&report, "artifacts (judgment-log 89): ").0,
            "FAIL",
            "{what}"
        );
    }
    let files = RunFiles {
        run_artifacts: None,
        ..files
    };
    let mut report = empty_report();
    report.check_accept_artifacts(&files, &events);
    assert_eq!(
        line(&report, "artifacts (judgment-log 89): no artifacts.txt").0,
        "FAIL"
    );
}

/// accept-check is judged as S11 judges s11-check: Welcome's stage (the highest kokeWM speaks:
/// 5 since M8's step K; a host welcomed at a lower one fails it), the fonts loaded, kokectl's
/// version, debug ui, output status and census answered, and every watch of the test client
/// recorded by this build, none holding a test window's mark. It decides no default.
#[test]
fn accept_check_is_judged_as_s11_judges_s11_check() {
    let lines = [
        format!(
            "{}  INFO kokewm_core::app::policy: a policy host was welcomed version={} \
             connections=1 resets=0",
            at(S),
            koke_policy::session::PROTOCOL_VERSION
        ),
        format!(
            "{}  INFO kokewm_core::app::ui: fonts loaded faces=12",
            at(S)
        ),
    ];
    let asked = kokectl(&[
        (6 * S, "version"),
        (6 * S, "debug ui"),
        (7 * S, "output status"),
        (7 * S, "debug census"),
    ]);
    // Each watch as this tree's client records it (CP-M6-R R4-1, B2-1): its build, the
    // events of its bind, its end (kokeWM's exit: `term`) and the client's exit code.
    let bound = [
        "{\"t\":1000,\"event\":\"toplevel\",\"handle\":1}\n{\"t\":1000,\"event\":\"done\",\"handle\":1}\n",
        "{\"t\":1000,\"event\":\"group\",\"group\":1}\n{\"t\":1000,\"event\":\"done\"}\n",
        "{\"t\":1000,\"event\":\"head\",\"head\":1}\n{\"t\":1000,\"event\":\"done\",\"serial\":1}\n",
        "{\"t\":1000,\"output\":\"DP-4\",\"event\":\"mode\",\"mode\":\"on\"}\n",
    ];
    let watched = |except: &str, bound: [&str; 4], ends: [(&str, &str); 4]| S11Files {
        records: WATCHES
            .iter()
            .zip(bound.iter().zip(ends))
            .filter(|(w, _)| **w != except)
            .flat_map(|(w, (events, (how, exit)))| {
                let mut text = format!("{{\"build\":\"{BUILD}\"}}\n{events}");
                if !how.is_empty() {
                    text += &format!("{{\"t\":9000,\"event\":\"ended\",\"how\":\"{how}\"}}\n");
                }
                [
                    ((*w).to_owned(), text),
                    (w.replace(".jsonl", ".exit"), format!("{exit}\n")),
                ]
            })
            .collect(),
        ..S11Files::default()
    };
    const TERM: [(&str, &str); 4] = [("term", "0"); 4];
    let records = |except: &str| watched(except, bound, TERM);
    let files = RunFiles {
        s11: records(""),
        ..accept_run("accept-check", &[], "", &asked, &lines)
    };
    let report = row(AcceptRow::Check, &files);
    assert!(report.passed(), "{report}");
    let highest = format!(
        "Welcome chose stage {}",
        koke_policy::session::PROTOCOL_VERSION
    );
    assert!(line(&report, &highest).0 == "ok", "{report}");
    assert!(decision(&files).is_none());

    let without_watch = RunFiles {
        s11: records("watch-power.jsonl"),
        ..files.clone()
    };
    let report = row(AcceptRow::Check, &without_watch);
    assert_eq!(
        line(&report, "the test client's watch-power.jsonl").0,
        "FAIL",
        "{report}"
    );
    // CP-M6-R B2-1: the build line alone, a bind that failed (its error and exit 1), and the
    // power control's `failed` (the exception of the runs that pull DP-4's cable, J-5035)
    // fail accept-check.
    let failed_bind = [("term", "0"), ("error", "1"), ("term", "0"), ("term", "0")];
    let power_failed = [("term", "0"), ("term", "0"), ("term", "0"), ("failed", "2")];
    for (what, s11, failing) in [
        (
            "the build line alone",
            watched("", ["", "", "", ""], TERM),
            "watch-toplevels.jsonl bound",
        ),
        (
            "a failed bind",
            watched("", [bound[0], "", bound[2], bound[3]], failed_bind),
            "watch-workspaces.jsonl ended",
        ),
        (
            "the power's failed",
            watched("", bound, power_failed),
            "watch-power.jsonl ended",
        ),
    ] {
        let broken = RunFiles {
            s11,
            ..files.clone()
        };
        let report = row(AcceptRow::Check, &broken);
        assert!(!report.passed(), "{what}: {report}");
        assert_eq!(
            line(&report, &format!("the test client's {failing}")).0,
            "FAIL",
            "{what}: {report}"
        );
    }
    // A recording of the frozen acceptance tree (target/session-m6, d9b18c3d): its client and
    // helper write no `ended` record and no watch-*.exit. accept-check is still judged on the
    // watches' bind events, and the ends are noted as not checked (J-5294), not failed.
    let frozen = RunFiles {
        s11: S11Files {
            records: WATCHES
                .iter()
                .zip(bound)
                .map(|(w, events)| {
                    (
                        (*w).to_owned(),
                        format!("{{\"build\":\"{BUILD}\"}}\n{events}"),
                    )
                })
                .collect(),
            ..S11Files::default()
        },
        ..files.clone()
    };
    let report = row(AcceptRow::Check, &frozen);
    assert!(report.passed(), "{report}");
    assert!(
        report
            .to_string()
            .contains("the watches' ends not checked: a recording without the watches' ends"),
        "{report}"
    );
    // Which tree recorded it is told by the run's helper copy (J-5317): the frozen helper
    // keeps no exit codes, this tree's does, and then a recording without any end fails.
    for (helper, passes) in [
        (
            "\"$client\" workspace watch --for \"$limit\" >\"$dir/watch-workspaces.jsonl\" &\n",
            true,
        ),
        (
            "\"$client\" \"$@\" >\"$dir/watch-$name.jsonl\"\necho \"$?\" >\"$dir/watch-$name.exit\"\n",
            false,
        ),
    ] {
        let mut copied = frozen.clone();
        copied.s11.helper = Some(helper.to_owned());
        let report = row(AcceptRow::Check, &copied);
        assert_eq!(report.passed(), passes, "{helper}: {report}");
    }
    let unasked = RunFiles {
        kokectl_log: Some(kokectl(&[(6 * S, "debug ui")])),
        ..files.clone()
    };
    let report = row(AcceptRow::Check, &unasked);
    assert_eq!(
        line(&report, "kokectl version answered").0,
        "FAIL",
        "{report}"
    );
    let welcomed = format!("version={}", koke_policy::session::PROTOCOL_VERSION);
    let stage_2 = RunFiles {
        kokewm_log: Some(m2_log(
            &desk_heads(143_998),
            &[lines[0].replace(&welcomed, "version=3"), lines[1].clone()],
        )),
        ..files
    };
    let report = row(AcceptRow::Check, &stage_2);
    assert_eq!(line(&report, &highest).0, "FAIL", "{report}");
}

/// An accept-sched run of four sections a setting, each 2.6 s after its 2 s edge with a frame
/// a millisecond on each head (10,400 a setting), after a slow warm-up; each frame shown
/// `latency(head, on)` after kokeWM's commit, its client's commit that long before kokeWM's.
fn sched_run(latency: impl Fn(&str, bool) -> (u64, Option<u64>)) -> (Vec<Frame>, String) {
    let section = 4_600 * MS;
    let mut marks = mark(0, "sched warm-up");
    let mut frames = Vec::new();
    for head in HEADS {
        for i in 0..500 {
            frames.push(Frame {
                shown_after: 80 * MS,
                ..frame(head, S / 2 + i * MS, "")
            });
        }
    }
    for n in 0..8u64 {
        let on = n % 2 == 0;
        let from = 2 * S + n * section;
        marks += &mark(from, if on { "sched on" } else { "sched off" });
        let edge = (0..20).map(|i| (from + i * 100 * MS, true));
        let measured = (0..(section - 2 * S) / MS).map(|i| (from + 2 * S + i * MS, false));
        for (t, slow) in edge.chain(measured) {
            for head in HEADS {
                let (shown_after, client_lead) = if slow {
                    (90 * MS, Some(0))
                } else {
                    latency(head, on)
                };
                frames.push(Frame {
                    shown_after,
                    client_lead,
                    ..frame(head, t, "")
                });
            }
        }
    }
    marks += &mark(2 * S + 8 * section, "sched end");
    frames.sort_by_key(|f| f.t);
    (frames, marks)
}

/// accept-sched (m5a-plan 12 の 16 (a)): the A/B's verdicts (2.1 の 8) decide the predictive
/// render start's default instead of the run: every head meeting them supports it on, a 60 Hz
/// head only 3 ms faster supports it off, and both runs pass. Too few samples, or too few
/// sections, decide nothing, and that fails the run.
#[test]
fn accept_sched_decides_the_predictive_default() {
    let latency = |dp4_on: u64| {
        move |head: &str, on: bool| {
            let ms = match (head, on) {
                ("DP-2", true) => 3,
                ("DP-2", false) => 4,
                ("DP-4", true) => dp4_on,
                (_, true) => 3,
                (_, false) => 9,
            };
            (ms * MS, Some(0))
        }
    };
    let (frames, marks) = sched_run(latency(3));
    let files = accept_run("accept-sched", &frames, &marks, "", &[]);
    let report = row(AcceptRow::Sched, &files);
    assert!(report.passed(), "{report}");
    let (verdict, text) = line(&report, "the default it supports (m5a-plan 12 の 16 (a)): ");
    assert_eq!(verdict, "ok");
    assert!(text.contains("[scheduler] predictive = true"), "{text}");
    assert!(
        report
            .to_string()
            .contains("  note  scheduler DP-2 predictive=on  (4 x 3 s): commit->shown p50 3.00"),
        "{report}"
    );
    let decided = decision(&files).expect("a decision");
    assert_eq!(decided.on, Some(true));
    // The whole report holds the row and the decision (Report::of's dispatch).
    let whole = Report::of(&files).unwrap();
    assert!(whole.passed(), "{whole}");
    assert_eq!(
        line(&whole, "the default it supports (m5a-plan 12 の 16 (a)): ").0,
        "ok"
    );

    // DP-4 only 3 ms faster: the default goes off, and the run still passes.
    let (frames, marks) = sched_run(latency(6));
    let files = accept_run("accept-sched", &frames, &marks, "", &[]);
    let report = row(AcceptRow::Sched, &files);
    assert!(report.passed(), "{report}");
    let (_, text) = line(&report, "the default it supports (m5a-plan 12 の 16 (a)): ");
    assert!(
        text.contains("[scheduler] predictive = false") && text.contains("DP-4: commit->shown"),
        "{text}"
    );
    assert_eq!(decision(&files).unwrap().on, Some(false));

    // No client commits with the prediction on: too few samples, no default, the run fails.
    let (frames, marks) = sched_run(|_, on| {
        if on {
            (3 * MS, None)
        } else {
            (9 * MS, Some(0))
        }
    });
    let files = accept_run("accept-sched", &frames, &marks, "", &[]);
    let report = row(AcceptRow::Sched, &files);
    assert!(!report.passed(), "{report}");
    let (verdict, text) = line(&report, "the default it supports (m5a-plan 12 の 16 (a)): ");
    assert_eq!(verdict, "FAIL");
    assert!(
        text.contains("[scheduler] predictive = undecided") && text.contains("too few samples"),
        "{text}"
    );

    // The helper's marks cut after three sections, or missing: no default.
    let (frames, marks) = sched_run(latency(3));
    let cut: String = marks.lines().take(4).map(|l| format!("{l}\n")).collect();
    for (what, marks) in [("cut", cut), ("missing", String::new())] {
        let files = accept_run("accept-sched", &frames, &marks, "", &[]);
        let report = row(AcceptRow::Sched, &files);
        let (verdict, text) = line(&report, "the default it supports (m5a-plan 12 の 16 (a)): ");
        assert_eq!(verdict, "FAIL", "{what}: {report}");
        assert!(text.contains("the A/B's sections"), "{what}: {text}");
        assert_eq!(decision(&files).unwrap().on, None, "{what}");
    }
}

/// The overlay count's frames: DP-2 takes an overlay for its frames from `from` (ns), if any,
/// the other heads none; every frame wants one on DP-2.
fn overlay_frames(from: Option<u64>) -> Vec<Frame> {
    run_of(S, 40, 10 * MS, |head, t| {
        let overlays = match (head, from) {
            ("DP-2", Some(from)) if t >= from => "1/1",
            ("DP-2", _) => "0/1",
            _ => "0/0",
        };
        format!("primary=composited overlays={overlays} cursor=plane vrr=off/off/off/off")
    })
}

/// The helper's marks of a whole count.
fn overlay_marks() -> String {
    mark(0, "overlay warm-up") + &mark(S, "overlay start") + &mark(2 * S, "overlay end")
}

/// accept-overlay (m5a-plan 12 の 8 (a)): an overlay taken at least once supports the overlay
/// default on, candidates offered and none taken support it off (the run passes either way);
/// without the plane columns, without the count's end, without a candidate offered or without
/// kokeWM's frames asked, it fails and decides nothing.
#[test]
fn accept_overlay_decides_the_overlay_default() {
    let frames_asked = kokectl(&[(2 * S, "debug frames")]);
    let files = accept_run(
        "accept-overlay",
        &overlay_frames(Some(1200 * MS)),
        &overlay_marks(),
        &frames_asked,
        &[],
    );
    let report = row(AcceptRow::Overlay, &files);
    assert!(report.passed(), "{report}");
    let (verdict, text) = line(&report, "the default it supports (m5a-plan 12 の 8 (a)): ");
    assert_eq!(verdict, "ok");
    assert!(
        text.contains("[scanout] overlay = true")
            && text.contains("20 frames (HDMI-A-2 0, DP-2 20, DP-4 0)"),
        "{text}"
    );
    assert!(
        report.to_string().contains(
            "  note  planes DP-2: frames 40 | primary composited 40, scanout 0 | overlays taken \
             20 of 40 (frames 20)"
        ),
        "{report}"
    );
    assert_eq!(decision(&files).unwrap().on, Some(true));
    let whole = Report::of(&files).unwrap();
    assert!(whole.passed(), "{whole}");

    let none = RunFiles {
        stats: Some(stats(&overlay_frames(None))),
        ..files.clone()
    };
    let report = row(AcceptRow::Overlay, &none);
    assert!(report.passed(), "{report}");
    let (_, text) = line(&report, "the default it supports (m5a-plan 12 の 8 (a)): ");
    assert!(
        text.contains("[scanout] overlay = false") && text.contains("never taken"),
        "{text}"
    );
    assert_eq!(decision(&none).unwrap().on, Some(false));

    // No frame offered an overlay candidate (mpv never a playing window: fullscreen, minimized
    // or closed; a covered window is still offered): the path was not tried, so nothing is
    // decided and the run fails.
    let unwanted = RunFiles {
        stats: Some(stats(&run_of(S, 40, 10 * MS, |_, _| {
            "primary=composited overlays=0/0 cursor=plane vrr=off/off/off/off".to_owned()
        }))),
        ..files.clone()
    };
    let report = row(AcceptRow::Overlay, &unwanted);
    assert!(!report.passed(), "{report}");
    let (verdict, text) = line(&report, "the default it supports (m5a-plan 12 の 8 (a)): ");
    assert_eq!(verdict, "FAIL", "{report}");
    assert!(
        text.contains("[scanout] overlay = undecided") && text.contains("no overlay candidate"),
        "{text}"
    );
    assert_eq!(decision(&unwanted).unwrap().on, None);

    // Candidates only in the warm-up (mpv's window as it opened, before the user placed it),
    // none during the count (made fullscreen, minimized or closed by mistake): the count did
    // not try the path, so nothing is decided either.
    let mut warm_only = run_of(0, 40, 10 * MS, |head, _| {
        let overlays = if head == "DP-2" { "0/1" } else { "0/0" };
        format!("primary=composited overlays={overlays} cursor=plane vrr=off/off/off/off")
    });
    warm_only.extend(run_of(S, 40, 10 * MS, |_, _| {
        "primary=composited overlays=0/0 cursor=plane vrr=off/off/off/off".to_owned()
    }));
    let warm = RunFiles {
        stats: Some(stats(&warm_only)),
        ..files.clone()
    };
    let report = row(AcceptRow::Overlay, &warm);
    assert!(!report.passed(), "{report}");
    let (_, text) = line(&report, "the default it supports (m5a-plan 12 の 8 (a)): ");
    assert!(
        text.contains("[scanout] overlay = undecided")
            && text.contains("no overlay candidate during the count"),
        "{text}"
    );
    assert_eq!(decision(&warm).unwrap().on, None);
    // Without overlay start the count cannot be placed: nothing is decided.
    let unplaced = RunFiles {
        s9: S9Files {
            marks: Some(mark(0, "overlay warm-up") + &mark(2 * S, "overlay end")),
            ..S9Files::default()
        },
        stats: Some(stats(&overlay_frames(None))),
        ..files.clone()
    };
    assert_eq!(decision(&unplaced).unwrap().on, None);
    // CP-M6-R B2-3: an overlay taken does not decide on without a count that can be placed:
    // no overlay start, an end whose time is broken, a start after the end.
    for (what, marks) in [
        (
            "no overlay start",
            mark(0, "overlay warm-up") + &mark(2 * S, "overlay end"),
        ),
        (
            "a broken end",
            mark(0, "overlay warm-up") + &mark(S, "overlay start") + "bad-time overlay end\n",
        ),
        (
            "a start after the end",
            mark(0, "overlay warm-up") + &mark(2 * S, "overlay start") + &mark(S, "overlay end"),
        ),
    ] {
        let taken = RunFiles {
            s9: S9Files {
                marks: Some(marks),
                ..S9Files::default()
            },
            stats: Some(stats(&overlay_frames(Some(1200 * MS)))),
            ..files.clone()
        };
        let report = row(AcceptRow::Overlay, &taken);
        assert!(!report.passed(), "{what}: {report}");
        let (verdict, text) = line(&report, "the default it supports (m5a-plan 12 の 8 (a)): ");
        assert_eq!(verdict, "FAIL", "{what}: {text}");
        assert_eq!(decision(&taken).unwrap().on, None, "{what}");
    }

    for (what, broken, failing) in [
        (
            "no columns",
            RunFiles {
                stats: Some(stats(&run_of(S, 40, 10 * MS, |_, _| String::new()))),
                ..files.clone()
            },
            "the default it supports",
        ),
        (
            "cut short",
            RunFiles {
                s9: S9Files {
                    marks: Some(mark(0, "overlay warm-up") + &mark(S, "overlay start")),
                    ..S9Files::default()
                },
                ..files.clone()
            },
            "the default it supports",
        ),
        (
            "no frames asked",
            RunFiles {
                kokectl_log: Some(String::new()),
                ..files.clone()
            },
            "kokectl debug frames answered",
        ),
    ] {
        let report = row(AcceptRow::Overlay, &broken);
        assert!(!report.passed(), "{what}: {report}");
        assert_eq!(line(&report, failing).0, "FAIL", "{what}: {report}");
    }
}

fn ran(run: &str, build: &str, passed: bool, on: Option<bool>) -> Ran {
    let files = RunFiles {
        run: run.to_owned(),
        ..RunFiles::default()
    };
    let mut decided = decision(&files);
    if let Some(d) = &mut decided {
        d.on = on;
    }
    Ran {
        run: run.to_owned(),
        build: Some(build.to_owned()),
        passed,
        decision: decided,
    }
}

/// The summary (judgment-log 89): the three rows on the last build, each PASS, FAIL or not run
/// (a row that passed on another build does not count), the default each decided, and a last
/// line `ACCEPT: PASS|FAIL on build <ID>` with the two defaults; a row that did not pass
/// decides nothing.
#[test]
fn the_summary_ends_with_the_verdict_and_the_two_defaults() {
    let old = "000000000000-000000000000-000000000000";
    let runs = [
        ran("accept-check", old, true, None),
        ran("accept-check", BUILD, true, None),
        ran("accept-sched", BUILD, true, Some(true)),
        ran("accept-overlay", BUILD, true, Some(false)),
    ];
    let (text, passed) = summary(&runs);
    assert!(passed, "{text}");
    assert!(
        text.starts_with(&format!(
            "The M6 acceptance's runs on build {BUILD} (judgment-log 89):\n"
        )),
        "{text}"
    );
    assert!(
        text.contains("  accept-sched    PASS  [scheduler] predictive = true"),
        "{text}"
    );
    assert!(
        text.ends_with(&format!(
            "ACCEPT: PASS on build {BUILD}; defaults: [scheduler] predictive = true, [scanout] \
             overlay = false\n"
        )),
        "{text}"
    );
    assert_eq!(
        text.lines().filter(|l| l.starts_with("ACCEPT: ")).count(),
        1
    );

    // The overlay count failed on the last build: the acceptance fails, its default undecided.
    let failed = [
        ran("accept-check", BUILD, true, None),
        ran("accept-sched", BUILD, true, Some(false)),
        ran("accept-overlay", BUILD, false, Some(true)),
    ];
    let (text, passed) = summary(&failed);
    assert!(!passed, "{text}");
    assert!(
        text.ends_with(&format!(
            "ACCEPT: FAIL on build {BUILD} (not passed: accept-overlay); defaults: [scheduler] \
             predictive = false, [scanout] overlay = undecided\n"
        )),
        "{text}"
    );

    // A row run only on an older build does not count; one never run is not run.
    let missing = [
        ran("accept-sched", old, true, Some(true)),
        ran("accept-check", BUILD, true, None),
        ran("accept-overlay", BUILD, true, Some(true)),
    ];
    let (text, passed) = summary(&missing);
    assert!(!passed, "{text}");
    assert!(
        text.contains(&format!(
            "  accept-sched    not run on this build (passed on {old}: does not count)"
        )),
        "{text}"
    );
    assert!(
        text.ends_with(&format!(
            "ACCEPT: FAIL on build {BUILD} (not passed: accept-sched); defaults: [scheduler] \
             predictive = undecided, [scanout] overlay = true\n"
        )),
        "{text}"
    );
    let (text, _) = summary(&missing[1..2]);
    assert!(text.contains("  accept-overlay  not run\n"), "{text}");

    // CP-M6-R B2-2: the last run's build unknown: the acceptance fails, and the overlay's
    // older pass on build A neither counts nor decides; nor after accept-check ran again on A.
    let unknown = Ran {
        build: None,
        ..ran("accept-overlay", BUILD, false, Some(true))
    };
    let mut after = vec![
        ran("accept-check", BUILD, true, None),
        ran("accept-sched", BUILD, true, Some(true)),
        ran("accept-overlay", BUILD, true, Some(true)),
        unknown,
    ];
    let (text, passed) = summary(&after);
    assert!(!passed, "{text}");
    let last = text.lines().last().unwrap_or("");
    assert!(
        last.starts_with("ACCEPT: FAIL") && last.ends_with("[scanout] overlay = undecided"),
        "{text}"
    );
    after.push(ran("accept-check", BUILD, true, None));
    let (text, passed) = summary(&after);
    assert!(!passed, "{text}");
    assert!(!text.contains("  accept-overlay  PASS"), "{text}");
    assert!(
        text.ends_with(&format!(
            "ACCEPT: FAIL on build {BUILD} (not passed: accept-overlay); defaults: [scheduler] \
             predictive = true, [scanout] overlay = undecided\n"
        )),
        "{text}"
    );

    let (text, passed) = summary(&[]);
    assert!(!passed);
    assert_eq!(
        text,
        "ACCEPT: FAIL on build unknown (no run of a known build); defaults: [scheduler] \
         predictive = undecided, [scanout] overlay = undecided\n"
    );
}
