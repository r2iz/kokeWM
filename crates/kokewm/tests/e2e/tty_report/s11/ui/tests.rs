// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: s11-decor's, s11-glass's and s11-policy's numbers from the decorations' lines, each
//! with the lines that pass it, those that fail it, and a log without its writer's lines.

use super::super::super::Report;
use super::super::super::clock::RunClock;
use super::super::super::kokewm_log::{self, LogEvent};
use super::super::super::run_dir::{RunFiles, S9Files};
use super::{
    ANSWER, ANSWERS_HELD, CONFIGURE_SETTLED, DECLARATION_SETTLED, DROPPED, DROPS_HELD, GLASS,
    NOTICE, OWN_APPLIES, STARTS, SWITCHED, TAKEN,
};

/// The run's clock: 2026-10-22T01:00:00Z is CLOCK_MONOTONIC's 1 s.
const START: &str = "clock: realtime_ns=1792630800000000000 monotonic_ns=1000000000";
const END: &str = "clock: realtime_ns=1792630900000000000 monotonic_ns=101000000000";

/// kokewm's line of `target` at `s` seconds after 01:00:00 saying `message` with `fields`.
fn at(s: u32, target: &str, message: &str, fields: &str) -> String {
    format!(
        "2026-10-22T01:{:02}:{:02}.000000Z  INFO kokewm_core::{target}: {message} {fields}\n",
        s / 60,
        s % 60
    )
}

/// The helper's marks, each `(s, words)`.
fn marks(marks: &[(u32, &str)]) -> String {
    marks
        .iter()
        .map(|(s, words)| {
            format!(
                "2026-10-22T01:{:02}:{:02}.000000Z {words}\n",
                s / 60,
                s % 60
            )
        })
        .collect()
}

fn files(log: &str, marks: String) -> RunFiles {
    RunFiles {
        name: "20261022-010000-s11".to_owned(),
        clock: Some(START.to_owned()),
        end_clock: Some(END.to_owned()),
        kokewm_log: Some(log.to_owned()),
        s9: S9Files {
            marks: Some(marks),
            ..S9Files::default()
        },
        ..RunFiles::default()
    }
}

fn clock() -> RunClock {
    RunClock::of(Some(START), Some(END)).expect("the clock")
}

/// The report of `check` on `files`.
fn report(
    files: &RunFiles,
    check: fn(&mut Report, &[LogEvent<'_>], &RunFiles, RunClock),
) -> Report {
    let log = files.kokewm_log.clone().unwrap_or_default();
    let events = kokewm_log::events(&log);
    let mut report = Report {
        name: files.name.clone(),
        checks: Vec::new(),
    };
    check(&mut report, &events, files, clock());
    report
}

/// The line of `report` that starts (after its verdict) with `start`: whether it passed, and
/// its text.
fn line(report: &Report, start: &str) -> (bool, String) {
    let all = report.to_string();
    let found = all
        .lines()
        .find(|l| l.len() > 8 && l[8..].starts_with(start))
        .unwrap_or_else(|| panic!("no {start} in {all}"));
    (found[..6].trim() == "ok", found[8..].to_owned())
}

// --- s11-decor ---

fn settled(s: u32, declarations: u32, changed: u32, configures: u32, revisions: u32) -> String {
    at(
        s,
        "app::ui::drive",
        DECLARATION_SETTLED,
        &format!(
            "declarations={declarations} windows=2 insets_changed={changed} \
             configures={configures} settled={revisions} timed_out=0"
        ),
    )
}

const INSETS: &str = "the insets' declaration (after policy decoration) configures";
const REVISIONS: &str = "the revisions settled";

fn decor(log: &str) -> Report {
    report(
        &files(log, marks(&[(20, "policy decoration")])),
        Report::check_s11_decor_settles,
    )
}

#[test]
fn s11_decor_needs_the_insets_declaration_to_configure_its_windows_alone() {
    // The host's start before the mark (nothing changed), the sample's insets, the give-up's.
    let good = settled(5, 1, 0, 0, 0) + &settled(25, 1, 2, 2, 2) + &settled(40, 1, 2, 2, 2);
    let report = decor(&good);
    let (passed, text) = line(&report, INSETS);
    assert!(
        passed && text.contains("configures 2 = windows 2 of 2"),
        "{report}"
    );
    assert!(line(&report, REVISIONS).0, "{report}");
    // Two declarations settled together are not held to it.
    let report = decor(&(good.clone() + &settled(50, 2, 2, 4, 4)));
    assert!(line(&report, INSETS).0, "{report}");

    // A configure too many, a window configured that kept its insets.
    let report = decor(&(settled(25, 1, 2, 3, 3)));
    let (passed, text) = line(&report, INSETS);
    assert!(
        !passed && text.contains("configures 3 for 2 windows"),
        "{report}"
    );
    // A revision that never settled.
    let report = decor(&settled(25, 1, 2, 2, 1));
    let (passed, text) = line(&report, REVISIONS);
    assert!(!passed && text.contains("1 of 2"), "{report}");
    // The sample changed no insets after its mark.
    let report = decor(&settled(5, 1, 2, 2, 2));
    let (passed, text) = line(&report, INSETS);
    assert!(
        !passed && text.contains("no settled declaration changed"),
        "{report}"
    );
    // A log without the writer's line (an older build's).
    let report = decor("");
    let (passed, text) = line(&report, INSETS);
    assert!(!passed && text.contains("app::ui's writer"), "{report}");
}

/// CP-M6-R R4-9: the numbers the checks read are asked of the line, not taken as 0: a
/// settled declaration without `timed_out` (or `settled`) fails, naming the line and the field.
#[test]
fn s11_decor_fails_a_settled_line_without_a_field_it_reads() {
    for (cut, field) in [(" timed_out=0", "timed_out"), (" settled=2", "settled")] {
        let log = settled(25, 1, 2, 2, 2).replace(cut, "");
        let report = decor(&log);
        let (passed, text) = line(&report, REVISIONS);
        assert!(
            !passed && text.contains(DECLARATION_SETTLED) && text.contains(field),
            "{field}: {report}"
        );
    }
}

// --- s11-glass ---

/// The lines of a good s11-glass run: the atoms switched, a window's map and then its
/// maximize settled each with one configure, no slot reads the title (no notice), an opaque and a translucent window's
/// glass, and the default stage after the give-up.
fn glass_log() -> Vec<String> {
    vec![
        at(
            3,
            "app::ui::drive",
            TAKEN,
            "slots=2 revisions=1@1,2@1 title_windows=0",
        ),
        at(
            4,
            "app::ui::drive",
            CONFIGURE_SETTLED,
            "window=3.1 states=1 configures=1 timed_out=false",
        ),
        at(10, "app::ui::drive", SWITCHED, "window=3.1 from=0 to=2"),
        at(
            12,
            "app::ui::drive",
            CONFIGURE_SETTLED,
            "window=3.1 states=1 configures=1 timed_out=false",
        ),
        at(
            14,
            "app::effects",
            GLASS,
            "window=3.1 output=1 glass=20000 client=80000 covered=80000 under=0",
        ),
        at(
            14,
            "app::effects",
            GLASS,
            "window=4.1 output=1 glass=100000 client=80000 covered=0 under=80000",
        ),
        at(
            70,
            "app::ui::last_good",
            OWN_APPLIES,
            "stage=default cause=give_up",
        ),
    ]
}

fn glass_marks() -> String {
    marks(&[
        (20, "title"),
        (25, "title"),
        (50, "hang start"),
        (55, "hang end"),
        (60, "giveup start"),
        (75, "giveup end"),
    ])
}

fn glass(lines: &[String]) -> Report {
    report(
        &files(&lines.concat(), glass_marks()),
        Report::check_s11_glass_numbers,
    )
}

const ROUND_TRIP: &str = "no round trip in an atomic change";
const STATES: &str = "the maximizes' and snaps' configures";
const NOTICES: &str = "the rebuild notices are the title changes";
const OPAQUE: &str = "an opaque window's blurred area is its frame alone";
const STAGE: &str = "the default stage after the GiveUp";

#[test]
fn s11_glass_passes_with_its_writers_lines() {
    let report = glass(&glass_log());
    for start in [ROUND_TRIP, STATES, NOTICES, OPAQUE, STAGE] {
        assert!(line(&report, start).0, "{start}: {report}");
    }
    assert!(report.passed(), "{report}");
}

#[test]
fn s11_glass_fails_a_round_trip_an_extra_configure_glass_under_an_opaque_window_and_another_stage()
{
    let mut log = glass_log();
    log.push(at(
        11,
        "app::ui::drive",
        NOTICE,
        "slot=1 window=3.1 rebuild_id=1 cause=atoms",
    ));
    let (passed, text) = line(&glass(&log), ROUND_TRIP);
    assert!(
        !passed && text.ends_with("notices of the atoms 1"),
        "{text}"
    );

    let mut log = glass_log();
    log[3] = at(
        12,
        "app::ui::drive",
        CONFIGURE_SETTLED,
        "window=3.1 states=1 configures=2 timed_out=false",
    );
    let (passed, text) = line(&glass(&log), STATES);
    assert!(
        !passed && text.contains("2 configures for 1 state changes"),
        "{text}"
    );

    let mut log = glass_log();
    log[4] = at(
        14,
        "app::effects",
        GLASS,
        "window=3.1 output=1 glass=100000 client=80000 covered=80000 under=80000",
    );
    let (passed, text) = line(&glass(&log), OPAQUE);
    assert!(!passed && text.contains("window 3.1 80000 px"), "{text}");

    let mut log = glass_log();
    log[6] = at(
        70,
        "app::ui::last_good",
        OWN_APPLIES,
        "stage=emergency cause=give_up",
    );
    let (passed, text) = line(&glass(&log), STAGE);
    assert!(!passed && text.ends_with("stage=emergency"), "{text}");
}

/// A window's map tells its first configure as one of its states (`app::ui::drive`'s L2
/// `a_map_s_first_configure_is_logged_as_a_tally_of_its_states`): a run whose only state
/// tallies are the maps' saw no maximize or snap, and fails.
#[test]
fn s11_glass_does_not_take_a_map_s_configure_for_a_state_change() {
    let mut log = glass_log();
    log.remove(3);
    log.push(at(
        5,
        "app::ui::drive",
        CONFIGURE_SETTLED,
        "window=4.1 states=1 configures=1 timed_out=false",
    ));
    let (passed, text) = line(&glass(&log), STATES);
    assert!(
        !passed && text.contains("0 revisions of 0 state changes after the windows' maps"),
        "{text}"
    );
}

/// A slot that reads the title: each title change is told once and answered; one missed,
/// or a stale answer, fails.
#[test]
fn s11_glass_needs_a_notice_for_each_title_change_of_a_slot_that_reads_it() {
    let notice = |s: u32, id: u32| {
        at(
            s,
            "app::ui::drive",
            NOTICE,
            &format!("slot=1 window=4.1 rebuild_id={id} cause=title"),
        )
    };
    let answer = |s: u32, id: u32, taken: bool| {
        at(
            s,
            "app::ui::drive",
            ANSWER,
            &format!("slot=1 window=4.1 rebuild_id={id} taken={taken}"),
        )
    };
    let mut log = glass_log();
    log[0] = at(
        3,
        "app::ui::drive",
        TAKEN,
        "slots=1 revisions=1@1 title_windows=1",
    );
    log.extend([
        notice(20, 2),
        answer(21, 2, true),
        notice(25, 3),
        answer(26, 3, true),
    ]);
    assert!(line(&glass(&log), NOTICES).0, "{}", glass(&log));

    let missed = log[..log.len() - 2].to_vec();
    let (passed, text) = line(&glass(&missed), NOTICES);
    assert!(
        !passed && text.starts_with(&format!("{NOTICES}: 1 of the title for 2")),
        "{text}"
    );

    let mut stale = log.clone();
    stale.push(answer(27, 1, false));
    let (passed, text) = line(&glass(&stale), NOTICES);
    assert!(!passed && text.ends_with("stale answers 1"), "{text}");
    let mut dropped = log;
    dropped.push(at(
        28,
        "app::policy::declarations",
        DROPPED,
        "slot=1 window=4 why=Stale",
    ));
    let (passed, text) = line(&glass(&dropped), NOTICES);
    assert!(!passed && text.ends_with("stale answers 1"), "{text}");

    // No slot reads the title: a notice of it fails.
    let mut log = glass_log();
    log.push(notice(20, 1));
    log.push(answer(21, 1, true));
    assert!(!line(&glass(&log), NOTICES).0);
}

/// J-5088 (1): a window's answers or stale patches kokeWM held back (a host's flood: the
/// writers' per-window budget) leave the counts not whole: any such summary in the run fails
/// the notices' number, naming what was held back; held-back drops of other kinds (not
/// counted) do not.
#[test]
fn s11_glass_fails_when_answers_or_stale_patches_were_held_back() {
    let answers_held = |taken: u32, not_taken: u32| {
        at(
            80,
            "app::ui::drive",
            ANSWERS_HELD,
            &format!("window=4.1 taken={taken} not_taken={not_taken}"),
        )
    };
    let drops_held = |stale: u32, unknown: u32| {
        at(
            81,
            "app::policy::declarations",
            DROPS_HELD,
            &format!("window=none stale={stale} unknown_window={unknown} no_longer_applies=0"),
        )
    };
    let mut log = glass_log();
    log.push(answers_held(3, 21));
    let (passed, text) = line(&glass(&log), NOTICES);
    assert!(
        !passed && text.ends_with("held back: 24 answers, 0 stale patches"),
        "{text}"
    );
    let mut log = glass_log();
    log.push(drops_held(5, 0));
    let (passed, text) = line(&glass(&log), NOTICES);
    assert!(
        !passed && text.ends_with("held back: 0 answers, 5 stale patches"),
        "{text}"
    );
    let mut log = glass_log();
    log.push(drops_held(0, 30));
    let (passed, text) = line(&glass(&log), NOTICES);
    assert!(passed && text.ends_with("stale answers 0"), "{text}");
}

/// A log without the decorations' writers (an older build's) fails every number, naming the
/// lines it lacks.
#[test]
fn s11_glass_fails_without_its_writers_lines() {
    let report = glass(&[]);
    for start in [ROUND_TRIP, STATES, NOTICES, OPAQUE, STAGE] {
        assert!(!line(&report, start).0, "{start}: {report}");
    }
    assert!(line(&report, NOTICES).1.contains(TAKEN), "{report}");
    assert!(line(&report, STAGE).1.contains(OWN_APPLIES), "{report}");
}

// --- s11-policy ---

fn policy(lines: &[String]) -> Report {
    report(
        &files(
            &lines.concat(),
            marks(&[(30, "hang start"), (35, "hang end")]),
        ),
        Report::check_s11_policy_numbers,
    )
}

fn welcomed(s: u32) -> String {
    at(
        s,
        "app::policy",
        "a policy host was welcomed",
        "version=3 connections=1 resets=0",
    )
}

fn policy_log() -> Vec<String> {
    vec![
        at(1, "app::ui::last_good", STARTS, "stage=now default=true"),
        welcomed(2),
        at(
            10,
            "app::ui::drive",
            TAKEN,
            "slots=1 revisions=1@2 title_windows=0",
        ),
        welcomed(38),
        at(
            40,
            "app::ui::drive",
            TAKEN,
            "slots=1 revisions=1@1 title_windows=0",
        ),
    ]
}

const AWAY: &str = "the UI tree's revision unchanged while the host was away";
const COPY: &str = "the copy's now stage before the host at kokeWM's start";

#[test]
fn s11_policy_needs_the_tree_kept_while_the_host_is_away_and_the_copy_at_the_start() {
    let report = policy(&policy_log());
    assert!(line(&report, AWAY).0 && line(&report, COPY).0, "{report}");

    let mut log = policy_log();
    log.push(at(
        33,
        "app::ui::drive",
        TAKEN,
        "slots=0 revisions=none title_windows=0",
    ));
    let (passed, text) = line(&policy(&log), AWAY);
    assert!(!passed && text.ends_with("taken none"), "{text}");

    let mut log = policy_log();
    log[0] = at(
        1,
        "app::ui::last_good",
        STARTS,
        "stage=default default=true",
    );
    let (passed, text) = line(&policy(&log), COPY);
    assert!(!passed && text.contains("stage=default"), "{text}");

    let mut log = policy_log();
    log.swap(0, 1);
    log[1] = at(3, "app::ui::last_good", STARTS, "stage=now default=true");
    let (passed, text) = line(&policy(&log), COPY);
    assert!(
        !passed && text.contains("after the host's welcome"),
        "{text}"
    );

    let report = policy(&[]);
    let (passed, text) = line(&report, AWAY);
    assert!(
        !passed && text.contains(&format!("no line \"{TAKEN}\" (app::ui's writer)")),
        "{report}"
    );
    let (passed, text) = line(&report, COPY);
    assert!(
        !passed && text.contains("app::ui::last_good's writer"),
        "{report}"
    );
}
