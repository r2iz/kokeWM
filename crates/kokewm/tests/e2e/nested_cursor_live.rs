// SPDX-License-Identifier: GPL-3.0-or-later
//! The live cursor on a nested kokewm (m8-plan 3.2's e2e row; m8-stage5-freeze 1.4; W-C's C3):
//! the C# sample `policy/samples/ui-cursor` as a user's `[policy] source`, on a host of every
//! stage the launcher speaks (the contract's fifth with kokewm M8), declares its ring behind the
//! plain cursor live for the left and right buttons. Over the background:
//!
//! - at rest the ring is round about the pointer (its border 13 px left of and above the
//!   hotspot, as `nested_cursor_decoration` finds it at the third stage);
//! - while the left button is held the ring is squashed (its press: 0.85 along its heading,
//!   0.7 across, whatever its turn), so no border is 13 px away and one is nearer;
//! - released, it is round again; the right button squashes it too.
//!
//! kokewm draws it on the composed path (the nested backend has no cursor plane: the cursor is
//! in the frame it gives the host, which sway's screen shows); its combinations with the
//! cursor plane are kokewm-core's L2 rows (`app::cursor::live_tile_tests`).
//!
//! `nested_cursor_live_hosts_5_4_3_2` is the row of the stages' matrix for the live cursor
//! (m8-plan 3.2's e2e row, hosts of stages 2 to 5 on kokewm M8; J-8634): the same sample on
//! hosts the launcher offers stages 5, 4 and 3 in one session, and 2 in another. Below the
//! fifth stage the host's tier gate leaves the live part out (J-8419), and kokewm draws the ring
//! as a cursor of the third stage, at rest whatever the buttons; the second stage has no cursor
//! of the policy's.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kokewm_core::testkit::input_codes::{BTN_LEFT, BTN_RIGHT};

use crate::artifacts::Artifacts;
use crate::image::RgbImage;
use crate::kokewm::Launch;
use crate::nested_cursor_decoration::{
    BACKGROUND_AT, CURSOR_LOG, NOT_TAKEN, RING_IN, SAMPLE, blue, expect_screen, pointer_to,
    ring_at, source_runs, wait_until_trusted,
};
use crate::nested_effects_source::replace_host;
use crate::nested_policy::{
    CsPolicy, CsSetup, HELLO, ON_TRIAL, SwitcherKeys, WINDOW, launcher_dll, repository_data,
};
use crate::nested_stages_tier4::hellos_in;
use crate::policy_source::repository_file;
use crate::screen;
use crate::sway::STILL_ANIMATIONS;

/// How near the pointer the squashed ring's border is along the row to its left: its border's
/// middle 13 × 0.7 to 13 × 0.85 logical px away (the sample's), widened by a pixel each way.
const SQUASHED: std::ops::RangeInclusive<u32> = 8..=12;
/// Longer than the sample's press takes to squash the ring (a snappy spring).
const HELD: Duration = Duration::from_secs(1);

/// A session of the sample as a user's `[policy] source`, which this tree's launcher builds and
/// runs, on kokewm as `launch` says (logging [`CURSOR_LOG`]); the launcher offers the stages up
/// to the one the file `highest_version` holds (every one it speaks without it). Waits for the
/// sample's trial; gives the session and its state directory.
pub(crate) fn live_sample(
    artifacts: Artifacts,
    highest_version: Option<&Path>,
    launch: Launch,
) -> (CsPolicy, PathBuf) {
    let policy = artifacts.path("config/policy");
    fs::create_dir_all(&policy).expect("the configuration's policy directory");
    fs::copy(repository_file(SAMPLE), policy.join("UiCursor.cs")).expect("the sample's copy");
    let state = artifacts.path("state");
    let [state_arg, cache] = [state.clone(), artifacts.path("cache")]
        .map(|dir| dir.to_str().expect("a UTF-8 path").to_owned());
    let data = repository_data();
    let data = data.to_str().expect("a UTF-8 path");
    let args = [
        "--state-dir",
        &state_arg,
        "--cache-dir",
        &cache,
        "--data-dir",
        data,
    ];
    let setup = CsSetup {
        dll: launcher_dll(),
        policy: "source = \"policy\"\n",
        animations: STILL_ANIMATIONS,
        highest_version,
        args: &args,
        launch: Launch {
            log: Some(CURSOR_LOG),
            ..launch
        },
        switcher_keys: SwitcherKeys::Policy,
    };
    let p = CsPolicy::start_set_up(artifacts, &setup, |_| {});
    p.wait_for_host_line("the sample's trial", 1, |l| l.contains(ON_TRIAL));
    (p, state)
}

#[test]
fn nested_cursor_live() {
    let (mut p, _) = live_sample(
        Artifacts::new("nested_cursor_live"),
        None,
        Launch::default(),
    );
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=7")),
        1,
        "the launcher speaks the seventh stage"
    );

    pointer_to(&mut p, BACKGROUND_AT);
    expect_screen(&p, "the ring at rest", "rest", |s| {
        ring_at(s, BACKGROUND_AT)
    });
    for (button, name) in [(BTN_LEFT, "left"), (BTN_RIGHT, "right")] {
        p.s.sway.input().button(button, true).expect("the press");
        expect_screen(
            &p,
            &format!("the ring squashed while the {name} button is held"),
            &format!("pressed-{name}"),
            |s| squashed_at(s, BACKGROUND_AT),
        );
        p.s.sway.input().button(button, false).expect("the release");
        expect_screen(
            &p,
            &format!("the ring round again after the {name} button"),
            &format!("released-{name}"),
            |s| ring_at(s, BACKGROUND_AT),
        );
    }

    expect_the_cursor_taken(&p);
    p.s.close_from_host();
}

/// kokewm took every cursor of the sample's: it left none out and refused nothing of it.
pub(crate) fn expect_the_cursor_taken(p: &CsPolicy) {
    let log = p.s.kokewm.log();
    let not_taken: Vec<&str> = log
        .lines()
        .filter(|l| NOT_TAKEN.iter().any(|w| l.contains(w)))
        .collect();
    assert!(
        not_taken.is_empty(),
        "kokewm took the live cursor: {not_taken:#?}"
    );
}

/// What the host's tier gate logs, once a session, when it leaves the live part (and any other
/// part of the fifth stage) out of a cursor for a session of `version`.
pub(crate) fn cursor_part_left_out(version: u32) -> String {
    format!("version {version} of the contract has no DeclareCursor's parts of version 5")
}

/// With the host's left button held over the background, the ring stays round about
/// [`BACKGROUND_AT`] past the time a live ring takes to squash (`stage` names the session's
/// stage), and is round still once the button is let go.
pub(crate) fn expect_round_while_held(p: &mut CsPolicy, stage: u32) {
    pointer_to(p, BACKGROUND_AT);
    expect_screen(
        p,
        &format!("the ring at rest at stage {stage}"),
        &format!("rest-{stage}"),
        |s| ring_at(s, BACKGROUND_AT),
    );
    p.s.sway.input().button(BTN_LEFT, true).expect("the press");
    std::thread::sleep(HELD);
    let held = screen::capture(&p.s.sway);
    if !ring_at(&held, BACKGROUND_AT) || squashed_at(&held, BACKGROUND_AT) {
        p.s.artifacts
            .write(&format!("held-{stage}.ppm"), held.to_ppm());
        panic!(
            "the ring is round while the button is held at stage {stage}: see {}",
            p.s.artifacts.dir().display()
        );
    }
    p.s.sway
        .input()
        .button(BTN_LEFT, false)
        .expect("the release");
    expect_screen(
        p,
        &format!("the ring round after the button at stage {stage}"),
        &format!("released-{stage}"),
        |s| ring_at(s, BACKGROUND_AT),
    );
}

/// m8-plan 3.2's e2e row of the stages' matrix (hosts of stages 2 to 5 on kokewm M8; J-8634):
/// the sample on hosts the launcher offers stages 5, 4 and 3, each started after the one before
/// was killed (the launcher trusts the sample first, so that each start after runs it as the
/// last good one), and in a session of its own on a host of the second stage (a third kill
/// would put the source aside: the launcher's `CrashesToQuarantine`):
/// - 5: the ring squashed while the left button is held, round again when it is let go;
/// - 4 and 3: the host's tier gate leaves the live part out, once in each session (J-8419),
///   and the ring stays round while the button is held, as a cursor of the third stage;
/// - 2: no cursor of the policy's (the second stage has none): no ring.
///
/// kokewm leaves nothing of the sample's out and refuses nothing of it at any stage.
#[test]
fn nested_cursor_live_hosts_5_4_3_2() {
    let artifacts = Artifacts::new("nested_cursor_live_hosts_5_4_3_2");
    let highest = artifacts.path("highest-version");
    fs::write(&highest, "5").expect("the host's highest version");
    let host_log = artifacts.path("policy-host.log");
    let (mut p, state) = live_sample(artifacts, Some(&highest), Launch::default());
    let runs = source_runs(&host_log);
    assert_eq!(hellos_in(&p, 5), 1, "welcomed in the fifth stage");
    pointer_to(&mut p, BACKGROUND_AT);
    expect_screen(&p, "the ring at rest at stage 5", "rest-5", |s| {
        ring_at(s, BACKGROUND_AT)
    });
    p.s.sway.input().button(BTN_LEFT, true).expect("the press");
    expect_screen(&p, "the ring squashed at stage 5", "pressed-5", |s| {
        squashed_at(s, BACKGROUND_AT)
    });
    p.s.sway
        .input()
        .button(BTN_LEFT, false)
        .expect("the release");
    expect_screen(&p, "the ring round again at stage 5", "released-5", |s| {
        ring_at(s, BACKGROUND_AT)
    });
    // The launcher trusts a source once it has run 10 seconds and answered a request: a window's
    // place, far from the pointer.
    let _window = p.c.map(WINDOW);
    wait_until_trusted(&p, &state, &runs);

    for (stage, n) in [(4, 2), (3, 3)] {
        replace_host(&mut p, &highest, &stage.to_string(), n);
        p.wait_for_host_line(&format!("the sample at stage {stage}"), n, |l| {
            l.contains(&runs)
        });
        assert_eq!(hellos_in(&p, stage), 1, "welcomed in stage {stage}");
        expect_round_while_held(&mut p, stage);
        assert_eq!(
            p.host_count(|l| l.contains(&cursor_part_left_out(stage))),
            1,
            "the tier gate left the live part out once at stage {stage}"
        );
    }

    expect_the_cursor_taken(&p);
    p.s.close_from_host();
    drop(p);

    // A session of its own: the launcher puts a source aside at its third bad end (a kill).
    let artifacts = Artifacts::new("nested_cursor_live_hosts_5_4_3_2.stage-2");
    let highest = artifacts.path("highest-version");
    fs::write(&highest, "2").expect("the host's highest version");
    let (mut p, _) = live_sample(artifacts, Some(&highest), Launch::default());
    assert_eq!(hellos_in(&p, 2), 1, "welcomed in the second stage");
    pointer_to(&mut p, BACKGROUND_AT);
    expect_screen(&p, "no ring at stage 2", "plain-2", |s| {
        !ring_at(s, BACKGROUND_AT)
    });
    expect_the_cursor_taken(&p);
    p.s.close_from_host();
}

/// Whether `screen` shows the sample's ring squashed about `at` over the background: no border
/// where the round ring's is (left of the pointer and above it), and its border nearer along the
/// row to the left (where the plain cursor does not reach).
pub(crate) fn squashed_at(screen: &RgbImage, at: (u32, u32)) -> bool {
    !blue(screen.pixel(at.0 - RING_IN, at.1))
        && !blue(screen.pixel(at.0, at.1 - RING_IN))
        && SQUASHED
            .into_iter()
            .any(|d| blue(screen.pixel(at.0 - d, at.1)))
}
