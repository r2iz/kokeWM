// SPDX-License-Identifier: GPL-3.0-or-later
//! The names S9's, S10's and S11's reports read and their helpers' commands use (m5a-s9 3.3;
//! J-1770, J-1771; m5b-s10 2.2; m6-s11 2.1), and whether kokeWM writes them: each name with
//! the writer that owes it. The reader chose the names before the writers wrote them (S1,
//! wave 2); this table is the cross-check that they meet. A name kokeWM does not write yet is
//! [`Written::Awaited`], with the item that writes it: a writer that writes it, under that
//! name or another, fails the check here until the table and, for another name, the reader
//! (`tty_report::s9`) and its tests change with it (m5a-s9's rule).
//!
//! Where each is looked for: a stats key in the line kokeWM's stats writer writes with every
//! field set (`kokewm_core::testkit::stats_sample`); a log message, with the fields the
//! reader reads of it, among the lines kokewm-core pins its writers to (its fixtures
//! `s9-log.txt` and `recovery-log.txt`, which its tests assert the writers write, as kokewm's
//! log format writes them: cp-m5a-3-review E4-3; `s10-log.txt`; and `s11-log.txt`, whose
//! messages are named by S11's reader's own constants), read as the report reads kokewm.log;
//! a kokectl command among the arms of kokectl's command line (`crates/kokectl/src/cli.rs`);
//! kokectl's text in the format string of what it prints (`crates/kokectl/src/print.rs`,
//! whose own test pins the printed lines); a census kind among kokewm-core's census keys.

use std::fs;
use std::path::{Path, PathBuf};

use super::kokewm_log;
use super::s9::{PLANE_KEYS, VRR_STEPS, plane_frames};
use super::s11::{self, ui};
use crate::stats_log;

/// The lines kokewm-core's tests pin its S9 writers to (the VRR steps, `config test`).
const S9_LOG: &str = "crates/kokewm-core/tests/fixtures/s9-log.txt";
/// The lines kokewm-core's tests pin its recovery to (`gpu recovered`).
const RECOVERY_LOG: &str = "crates/kokewm-core/tests/fixtures/recovery-log.txt";
/// The lines kokewm-core's tests pin its S10 writers to (`capture session ended`, `a screen
/// cast stopped`).
const S10_LOG: &str = "crates/kokewm-core/tests/fixtures/s10-log.txt";
/// The lines kokewm-core's tests pin its S11 writers to (`testkit::pinned_log`: the
/// taskbars' binds, the heads after a change, the text rasters up again, the cursor's path,
/// the picks' pictures and colors, the decorations' tallies and notices, the glass, the
/// stages of kokeWM's own UI).
const S11_LOG: &str = "crates/kokewm-core/tests/fixtures/s11-log.txt";

/// Where kokeWM writes a name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Writer {
    /// A `key=` of a TTY head's stats line (`app::stats`).
    StatsKey,
    /// The message of a kokewm log line (`<message> field=…`).
    LogMessage,
    /// A kokectl command (its words, as the helper `s9.sh` types them).
    KokectlCommand,
    /// Text kokectl prints of an answer.
    KokectlText,
    /// A census kind.
    CensusKind,
}

/// Whether kokeWM writes a name today.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Written {
    Yes,
    /// Not yet: the items (m5a-plan, m5b-plan 5 章) that owe it.
    #[expect(
        dead_code,
        reason = "every name has its writer now (J-3182); a reader's name before its writer is \
                  this"
    )]
    Awaited(&'static str),
}

/// A name the report reads or the helper uses.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Name {
    pub(crate) writer: Writer,
    /// The name as the reader reads it.
    pub(crate) name: &'static str,
    /// What is looked for where the writer writes it (see the module documentation).
    pub(crate) needle: &'static str,
    /// The fields of a log message the reader reads, which a line of it must have: `key`,
    /// or `key=value` for one the reader compares with a value, as it reads the field.
    pub(crate) fields: &'static [&'static str],
    /// Who reads it.
    pub(crate) read_by: &'static str,
    pub(crate) written: Written,
}

const fn stats(name: &'static str, read_by: &'static str, written: Written) -> Name {
    Name {
        writer: Writer::StatsKey,
        name,
        needle: name,
        fields: &[],
        read_by,
        written,
    }
}

/// A log message `name`, of whose lines the reader reads `fields`.
const fn log(name: &'static str, fields: &'static [&'static str], written: Written) -> Name {
    Name {
        writer: Writer::LogMessage,
        name,
        needle: name,
        fields,
        read_by: "tty_report::s9",
        written,
    }
}

/// A log message `name` S11's report reads (`tty_report::s11`, by the reader's own
/// constant), of whose lines it reads `fields`.
const fn s11_log(name: &'static str, fields: &'static [&'static str]) -> Name {
    Name {
        writer: Writer::LogMessage,
        name,
        needle: name,
        fields,
        read_by: "tty_report::s11",
        written: Written::Yes,
    }
}

const fn command(name: &'static str, needle: &'static str, written: Written) -> Name {
    Name {
        writer: Writer::KokectlCommand,
        name,
        needle,
        fields: &[],
        read_by: "tty-run.sh's s9.sh, tty_report::s9",
        written,
    }
}

/// Every name.
pub(crate) const NAMES: &[Name] = &[
    stats("output", "stats_log", Written::Yes),
    stats("t_render", "stats_log", Written::Yes),
    stats("t_commit", "stats_log", Written::Yes),
    stats("t_frame_done", "stats_log", Written::Yes),
    stats("modeset", "stats_log (s9's modesets)", Written::Yes),
    stats(
        "target",
        "stats_log (s9-sched's target->shown)",
        Written::Yes,
    ),
    stats("interval", "stats_log (s9-sched's refresh)", Written::Yes),
    stats("primary", "s9::plane_frames", Written::Yes),
    stats("overlays", "s9::plane_frames", Written::Yes),
    stats("cursor", "s9::plane_frames", Written::Yes),
    stats("vrr", "s9::plane_frames", Written::Yes),
    stats(
        "t_client_commit",
        "sched_ab (s9-sched, headless_scheduler_ab)",
        Written::Yes,
    ),
    stats("t_input", "sched_ab (s9-sched)", Written::Yes),
    log("vrr requested", &["output"], Written::Yes),
    log("vrr prepared", &["output"], Written::Yes),
    log("vrr queued", &["output"], Written::Yes),
    log("vrr applied", &["output", "value=off"], Written::Yes),
    log("vrr refused", &["output"], Written::Yes),
    log("vrr exit", &["output", "reason"], Written::Yes),
    log("vrr cooldown", &["output"], Written::Yes),
    log("config test", &["result"], Written::Yes),
    log("gpu recovered", &[], Written::Yes),
    command("output status", "\"output\", \"status\"", Written::Yes),
    command("output test", "\"output\", \"test\"", Written::Yes),
    command(
        "debug scheduler predictive on|off",
        "\"debug\", \"scheduler\", \"predictive\"",
        Written::Yes,
    ),
    command("output NAME hdr on|off", "[\"hdr\", state", Written::Yes),
    command(
        "output NAME power on|off",
        "[\"power\", state]",
        Written::Yes,
    ),
    command("debug gpu-lost", "[\"debug\", \"gpu-lost\"]", Written::Yes),
    command("debug frames", "[\"debug\", \"frames\"]", Written::Yes),
    command("debug census", "[\"debug\", \"census\"]", Written::Yes),
    Name {
        writer: Writer::KokectlText,
        name: "output status's vrr: line",
        needle: "\"  vrr: {}\"",
        fields: &[],
        read_by: "tty_report::s9 (s9-check)",
        written: Written::Yes,
    },
    // S10's (m5b-s10 2.2): the description DP-2 is told by, the capture sessions, the
    // surfaces' color and the capture's tone mapped frames (J-3182), the casts' misses (J-3190).
    Name {
        writer: Writer::KokectlCommand,
        name: "output NAME color",
        needle: "[\"color\"] => Ok(Request::OutputColor",
        fields: &[],
        read_by: "tty_report::s10 (s10-check)",
        written: Written::Yes,
    },
    Name {
        writer: Writer::KokectlText,
        name: "output color's reference white",
        needle: "reference white {} cd/m2",
        fields: &[],
        read_by: "tty_report::s10 (s10-check)",
        written: Written::Yes,
    },
    Name {
        writer: Writer::KokectlCommand,
        name: "debug capture",
        needle: "[\"debug\", \"capture\"]",
        fields: &[],
        read_by: "tty-run.sh's s10.sh (s10-capture)",
        written: Written::Yes,
    },
    Name {
        writer: Writer::KokectlCommand,
        name: "debug surfaces",
        needle: "[\"debug\", \"surfaces\"]",
        fields: &[],
        read_by: "tty_report::s10 (s10-mpv, s10-yuv: each surface's description, \
                  representation, format, modifier, composited or not)",
        written: Written::Yes,
    },
    Name {
        writer: Writer::KokectlText,
        name: "debug surfaces' line",
        needle: "{} {app_id} {}: format {} modifier {modifier}; {}; alpha {} coefficients {} \
                 range {}",
        fields: &[],
        read_by: "tty_report::s10 (SurfaceLine)",
        written: Written::Yes,
    },
    Name {
        writer: Writer::LogMessage,
        name: "capture session ended",
        needle: "capture session ended",
        fields: &["hdr_tonemapped_frames"],
        read_by: "tty_report::s10 (s10-capture: the clip and the tone mapping path)",
        written: Written::Yes,
    },
    Name {
        writer: Writer::LogMessage,
        name: "a screen cast stopped",
        needle: "a screen cast stopped",
        fields: &["frames", "missed", "tone_switches"],
        read_by: "tty_report::s10 (s10-portal: the portal's casts without a missed frame, and \
                  their path's switches)",
        written: Written::Yes,
    },
    // S11's (m6-s11 2.1; the audit before S11): each message by the reader's constant, with
    // the fields it reads (`key=value` where it compares a value).
    s11_log(s11::TASKBAR_BOUND, &["comm", "version"]),
    s11_log(
        s11::HEAD_AFTER_CHANGE,
        &[
            "connector",
            "mode",
            "scale",
            "vrr=on",
            "color",
            "wish",
            "wish_before",
        ],
    ),
    s11_log(s11::VRR_APPLIED, &["output", "value=off"]),
    s11_log(s11::TEXTS_UP_AGAIN, &["rasters"]),
    s11_log(
        s11::CURSOR_PATH,
        &["output", "cursor=plane", "replaced=true"],
    ),
    s11_log(
        s11::PICTURE_ANSWERED,
        &["id", "width", "height", "scale", "logical", "outputs"],
    ),
    s11_log(s11::PICK_STARTS, &["id", "kind=Screenshot"]),
    s11_log(s11::COLOR_PICKED, &["id", "output", "hdr=true", "color"]),
    s11_log(ui::TAKEN, &["title_windows", "revisions"]),
    s11_log(
        ui::DECLARATION_SETTLED,
        &[
            "declarations",
            "configures",
            "insets_changed",
            "windows",
            "settled",
            "timed_out",
        ],
    ),
    s11_log(ui::CONFIGURE_SETTLED, &["states", "window", "configures"]),
    s11_log(ui::SWITCHED, &[]),
    s11_log(ui::NOTICE, &["cause"]),
    s11_log(ui::ANSWER, &["taken=true"]),
    s11_log(ui::DROPPED, &["why=Stale"]),
    s11_log(ui::ANSWERS_HELD, &["taken", "not_taken"]),
    s11_log(ui::DROPS_HELD, &["stale"]),
    s11_log(ui::GLASS, &["client", "covered", "under", "window"]),
    s11_log(ui::STARTS, &["stage"]),
    s11_log(ui::OWN_APPLIES, &["cause=give_up", "stage"]),
    Name {
        writer: Writer::CensusKind,
        name: "app.scanout_holds",
        needle: "\"app.scanout_holds\"",
        fields: &[],
        read_by: "tty_report::s9 (the census kept)",
        written: Written::Yes,
    },
];

/// The workspace's root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Whether kokeWM writes `name` now: a log message on a pinned line of kokewm-core's,
/// with each field the reader reads.
fn found(name: &Name, stats_line: &str, pinned: &str) -> bool {
    let read = |path: &str| fs::read_to_string(workspace().join(path)).expect(path);
    match name.writer {
        Writer::StatsKey => stats_line.split_whitespace().any(|pair| {
            pair.split_once('=')
                .is_some_and(|(key, _)| key == name.needle)
        }),
        Writer::LogMessage => kokewm_log::events(pinned).iter().any(|e| {
            e.logged_in("kokewm_core")
                && e.says(name.needle)
                && name.fields.iter().all(|spec| match spec.split_once('=') {
                    Some((key, value)) => e.field(key) == Some(value),
                    None => e.field(spec).is_some(),
                })
        }),
        Writer::KokectlCommand => read("crates/kokectl/src/cli.rs").contains(name.needle),
        Writer::KokectlText => read("crates/kokectl/src/print.rs").contains(name.needle),
        Writer::CensusKind => {
            read("crates/kokewm-core/src/app/census_keys.rs").contains(name.needle)
        }
    }
}

/// CP-M6-R R4-9: the table holds every field s11-decor reads of a settled declaration, so a
/// writer that renames one (`timed_out`) fails the cross-check.
#[test]
fn the_settled_declarations_fields_are_all_in_the_table() {
    let pinned = fs::read_to_string(workspace().join(S11_LOG)).expect("kokewm-core's S11 lines");
    let name = NAMES
        .iter()
        .find(|n| n.name == ui::DECLARATION_SETTLED)
        .expect("the settled declaration's line");
    assert!(found(name, "", &pinned));
    for field in ["settled", "timed_out"] {
        let renamed = pinned.replace(&format!(" {field}="), " renamed=");
        assert!(!found(name, "", &renamed), "{field} is not cross-checked");
    }
}

/// The cross-check of the names S9's report reads and kokeWM writes (J-1770): each name the
/// table says kokeWM writes, it writes; each it awaits, kokeWM does not write yet (a writer
/// that starts writing it changes the table, and the reader if the name differs). The
/// reader's own lists (the plane columns, VRR's steps) are all in the table, and the stats
/// line kokeWM writes parses as the reports read it.
#[test]
fn the_names_s9_reads_are_the_names_kokewm_writes() {
    let stats_line = kokewm_core::testkit::stats_sample::tty_stats_line();
    let pinned = [S9_LOG, RECOVERY_LOG, S10_LOG, S11_LOG]
        .map(|path| {
            fs::read_to_string(workspace().join(path))
                .unwrap_or_else(|e| panic!("kokewm-core's pinned lines {path}: {e}"))
        })
        .concat();

    let mismatched: Vec<String> = NAMES
        .iter()
        .filter_map(|n| match (n.written, found(n, &stats_line, &pinned)) {
            (Written::Yes, false) => Some(format!(
                "{:?} {:?} (read by {}): the table says kokeWM writes it, and it does not",
                n.writer, n.name, n.read_by
            )),
            (Written::Awaited(by), true) => Some(format!(
                "{:?} {:?}: kokeWM writes it now (awaited from {by}): mark it written, and \
                 check that {} reads what is written",
                n.writer, n.name, n.read_by
            )),
            _ => None,
        })
        .collect();
    assert!(
        mismatched.is_empty(),
        "{mismatched:#?}\nthe stats line: {stats_line}"
    );

    for key in PLANE_KEYS {
        assert!(
            NAMES
                .iter()
                .any(|n| n.writer == Writer::StatsKey && n.name == key),
            "{key}"
        );
    }
    for step in VRR_STEPS {
        assert!(
            NAMES
                .iter()
                .any(|n| n.writer == Writer::LogMessage && n.name == step),
            "{step}"
        );
    }
    let lines = stats_log::parse_tty(&stats_line).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(lines.len(), 1, "{stats_line}");
    assert_eq!(lines[0].output.as_deref(), Some("DP-2"));
    let planes = plane_frames(&stats_line).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(planes.len(), 1, "{stats_line}");
}
