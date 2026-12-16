// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract's compatibility between its stages in a session (ADR-022's addenda of M4's
//! stage 2 and M6's stage 3, their matrix; m6-plan 2.1's 8, K5; m6-stage3-freeze 6): kokewm
//! speaks stages 2 to 5 (k = 2; M7 added the fourth, m7-stage4-freeze 2, and M8 the fifth,
//! m8-stage5-freeze 2), and the C# default host, limited by `KOKE_POLICY_HIGHEST_VERSION` (which
//! `nested_policy`'s setup reads from a file at each start of the host), speaks the second stage
//! alone, as M5b's host does, or the second and third, as M6's host does (unlimited, it spoke 2
//! to 4 from M7's E4 and speaks 2 to 5 since M8).
//!
//! - `nested_stage1_host_is_refused` (the smoke's): a host of the first stage alone (M3's, here
//!   a script that says its hello) is cut at its hello; FloatingPolicy places the windows, and
//!   kokewm goes on.
//! - `nested_tier2_host_on_tier3_compositor` (the matrix's (i)): a host of the second stage is
//!   welcomed in it, places the windows and switches its workspaces as M5b's did, and neither
//!   side sends anything of the third (no UI is declared, kokewm refuses nothing of a later
//!   stage).
//! - `nested_tier_switch_3_2_3` (its (iii)): hosts of stages 3, 2 and 3 in one session; the
//!   UI tree goes back to kokeWM's own at the second stage's Welcome and is declared again by
//!   the third stage's host, and the windows the workspaces hid stay hidden through each
//!   replacement, each host's keys finding them.
//! - `nested_tier_manual_failover_return` (PR-23's row): the user hands the policy over to
//!   FloatingPolicy and back with the emergency combination; meanwhile FloatingPolicy places
//!   the windows; handed back, the host's keys are kokeWM's again, without a new hello or a
//!   new UI declaration (the UI's handover itself is the L2's).
//! - `nested_tier3_host_on_tier2_compositor` (its (ii), the full tier's): the shipped C# default
//!   host (stages 2 and 3 in M6; 2 to 4 in M7; 2 to 5 since M8) with M5b's kokewm (stages 1 and
//!   2: the build of `scripts/tier2-subject.sh`, which check-gpu.sh names in
//!   `KOKEWM_E2E_TIER2_BIN`): welcomed in the second stage, the host places the windows and
//!   switches its workspaces, and that kokewm took all it sent. The conformance test plays the
//!   vectors to the same host with a kokeWM of its own that welcomes it in the second stage
//!   (koke-policy's `the_csharp_default_policy_keeps_the_contract_through_its_host`).
//!
//! M7's fourth stage (m7-stage4-freeze 6.2) is `nested_stages_tier4`'s, and M8's fifth
//! (m8-stage5-freeze 6.2) `nested_stages_tier5`'s, its rollbacks `nested_rollback_tier5`'s. Which builds meet (the names keep M6's
//! matrix, whose kokeWM of the third stage is the subject, M8's today; a host "of stage N" is
//! the C# default host held to N, the shipped one speaks 2 to 5; M7's and M6's hosts are those
//! builds' C# default hosts):
//!
//! | kokewm | host | test |
//! |---|---|---|
//! | M8 (the subject) | a script of stage 1 | `nested_stage1_host_is_refused` |
//! | M8 | stage 2 | `nested_tier2_host_on_tier3_compositor` |
//! | M8 | stages 3, 2, 3 | `nested_tier_switch_3_2_3` |
//! | M8 | stage 3, handed over and back | `nested_tier_manual_failover_return` |
//! | M5b (`scripts/tier2-subject.sh`) | the shipped one (welcomed in 2) | `nested_tier3_host_on_tier2_compositor` |
//! | M8 | stage 3, on the state directories a user starts on | `nested_stages_tier4::nested_tier3_host_on_tier4_compositor` |
//! | M6 (`scripts/tier3-subject.sh`, the user's m3) | the shipped one (welcomed in 3) | `nested_stages_tier4::nested_tier4_host_on_tier3_compositor` |
//! | M8 | stages 4, 3, 4 | `nested_stages_tier4::nested_tier_switch_4_3_4` |
//! | M8, M6, M8 on one state directory (the name keeps M7's) | the shipped one; stage 3 for M6 | `nested_effects_source::nested_m7_m6_m7_round_trip` |
//! | M8 | M7's (`scripts/tier4-subject.sh`, welcomed in 4), on the state directories a user starts on | `nested_stages_tier5::nested_tier4_host_on_tier5_compositor` |
//! | M7 (`scripts/tier4-subject.sh`, the user's installed m7) | the shipped one (welcomed in 4) | `nested_stages_tier5::nested_tier5_host_on_tier4_compositor` |
//! | M8 | stages 5, 4, 5 | `nested_stages_tier5::nested_tier_switch_5_4_5` |
//! | M8, on a copy of the fifth stage | M6's (`scripts/tier3-subject.sh`, welcomed in 3) | `nested_stages_tier5::nested_m6_host_follows_a_send_in_the_copy_s_expo` |
//! | M8 | the cursor sample's launcher held to stages 5, 4, 3, 2 | `nested_cursor_live::nested_cursor_live_hosts_5_4_3_2` |
//! | M8, M6, M8 on one state directory (the name keeps M7's) | the user's source of the old API, each build's launcher | `nested_effects_source::nested_m7_m6_m7_round_trip_with_the_users_policy` |
//! | M8, M7, M8 on one state directory | the text shadow sample's launcher on M8, none on M7 and after | `nested_rollback_tier5::nested_m8_m7_m8_round_trip` |
//! | M8, M6, M8 on one state directory | the text shadow sample's launcher on M8, none on M6 and after | `nested_rollback_tier5::nested_m8_m6_m8_round_trip` |
//! | M8, M7, M8 on one state directory | the user's source of the old API, each build's launcher | `nested_rollback_tier5::nested_m8_m7_m8_round_trip_with_the_users_policy` |
//! | M8, M7, M8 on one state directory | a source of SDK 5's API (the text shadow sample), each build's launcher | `nested_rollback_tier5::nested_m8_m7_m8_round_trip_with_an_sdk5_source` |

use std::fs;
use std::path::Path;
use std::time::Duration;

use kokewm_core::testkit::client::{ClientSurface, ClientToplevel};
use kokewm_core::testkit::input_codes::{
    KEY_LEFT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_P, KEY_RIGHT,
};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::input_client::InputClient;
use crate::kokewm::Launch;
use crate::nested_input::session_with_input_launched;
use crate::nested_policy::{CsPolicy, CsSetup, FALLBACK, HELLO, WINDOW, shown};
use crate::sway::STILL_ANIMATIONS;

/// What kokewm logs once of each kind of command of a later stage a session refused.
const REFUSED_LATER: &str = "refusing a command of a later version";
/// kokewm's log filter of the tests that follow the UI's declarations: the info lines, and the
/// policy link's debug lines, which say when a batch of the policy changed its UI.
const UI_LOG: &str = "info,kokewm_core::app::policy=debug";
/// What kokewm logs (debug) when a batch of the policy changed the UI it declares.
const UI_CHANGED: &str = "the policy's UI changed";
/// What kokewm logs when a host of the second stage is welcomed while the UI was the policy's.
const OWN_UI: &str = "a policy host of the second stage: kokeWM's own UI applies";
/// What kokewm logs (debug) of a policy command it refuses whole.
const COMMAND_REFUSED: &str = "refusing a policy command";
/// What kokewm logs when the emergency combination hands the policy over, and back.
const HANDED_OVER: &str = "handing the policy over to FloatingPolicy handed_over=true";
const HANDED_BACK: &str = "handing the policy over to FloatingPolicy handed_over=false";
/// How long kokewm may take to cut a host of the first stage.
const CUT_TIMEOUT: Duration = Duration::from_secs(30);

/// The hellos of hosts welcomed in `version` so far.
fn hellos_in(p: &CsPolicy, version: u32) -> usize {
    let field = format!(" version={version}");
    p.count(|l| l.contains(HELLO) && l.contains(&field))
}

/// A session whose host offers the versions up to the one `file` holds (written first), with
/// kokewm's log filter `log` (its default when `None`).
fn start(artifacts: Artifacts, file: &Path, version: &str, log: Option<&'static str>) -> CsPolicy {
    fs::write(file, version).expect("the host's highest version");
    let setup = CsSetup {
        highest_version: Some(file),
        launch: Launch {
            log,
            ..Launch::default()
        },
        ..CsSetup::default_host()
    };
    CsPolicy::start_set_up(artifacts, &setup, |_| {})
}

/// Two windows on the first workspace and one on the second, which shows; the first two hidden.
fn three_windows(p: &mut CsPolicy) -> (ClientToplevel, ClientToplevel, ClientToplevel) {
    let a = p.c.map(WINDOW);
    let b = p.c.map(WINDOW);
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second group shows neither window", |c| {
        !shown(c, a) && !shown(c, b)
    });
    let c = p.c.map(WINDOW);
    p.expect_corner(c, (0.0, 0.0));
    (a, b, c)
}

/// The first workspace and back: the host's keys find the windows hidden in each.
fn switch_there_and_back(
    p: &mut CsPolicy,
    (a, b, c): (ClientToplevel, ClientToplevel, ClientToplevel),
) {
    p.switch_workspace(KEY_LEFT);
    p.c.until("the host's keys find the hidden windows", |client| {
        shown(client, a) && shown(client, b) && !shown(client, c)
    });
    p.switch_workspace(KEY_RIGHT);
    p.c.until("and the other workspace's", |client| {
        !shown(client, a) && !shown(client, b) && shown(client, c)
    });
}

/// Neither kokewm refused a command of the policy's, nor of a later stage.
fn expect_nothing_refused(p: &CsPolicy) {
    let refused: Vec<String> =
        p.s.kokewm
            .log()
            .lines()
            .filter(|l| l.contains(COMMAND_REFUSED) || l.contains(REFUSED_LATER))
            .map(str::to_owned)
            .collect();
    assert!(refused.is_empty(), "kokewm refused commands: {refused:#?}");
}

/// The hello of a host of the first stage alone (versions 1 to 1) as one frame, in `printf`'s
/// octal escapes: a varint length 10, then `FromPolicy.hello` (1, 8 bytes) of
/// `Hello { protocol_version: 1, host_name: "m3", min_version: 1 }`.
const STAGE1_HELLO: &str = r"\012\012\010\010\001\022\002m3\030\001";

/// `s` as a TOML basic string.
fn toml_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// m6-stage3-freeze 6.3 (k = 2): a host of the first stage alone (a script saying M3's hello
/// on the socket kokewm passes, then reading until kokewm closes it) is cut at its hello, as
/// one whose versions do not meet kokewm's [2, 5], and welcomed in nothing; FloatingPolicy
/// places the windows meanwhile, and kokewm goes on (its Supervisor starts the host again).
#[test]
fn nested_stage1_host_is_refused() {
    let artifacts = Artifacts::new("nested_stage1_host_is_refused");
    let config = artifacts.path("config");
    fs::create_dir_all(&config).expect("kokewm's configuration directory");
    let script = format!(
        "printf '{STAGE1_HELLO}' >&\"$KOKE_POLICY_FD\"; exec cat <&\"$KOKE_POLICY_FD\" >/dev/null"
    );
    fs::write(
        config.join("config.toml"),
        format!(
            "[ime]\nenabled = false\n\n[xwayland]\nenabled = false\n\n[policy]\nhost = [\"sh\", \"-c\", {}]\n{STILL_ANIMATIONS}",
            toml_string(&script)
        ),
    )
    .expect("kokewm's configuration");
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let mut s = session_with_input_launched(
        artifacts,
        &["--config-dir", &config],
        Launch::default(),
        |_| {},
    );
    let refused = "a policy speaks protocol versions 1, kokeWM 2 to 5";
    let cut = poll(CUT_TIMEOUT, Duration::from_millis(20), || {
        s.kokewm
            .log()
            .lines()
            .any(|l| l.contains(refused))
            .then_some(())
    });
    assert!(
        cut.is_some(),
        "kokewm cut the host of the first stage: {refused}"
    );
    let mut c = InputClient::connect(&s.kokewm);
    let a = c.map(WINDOW);
    let b = c.map(WINDOW);
    c.until("FloatingPolicy places the windows", |client| {
        shown(client, a)
            && shown(client, b)
            && client.keyboard_focus() == Some(ClientSurface::Toplevel(b))
    });
    let log = s.kokewm.log();
    assert_eq!(
        log.lines().filter(|l| l.contains(HELLO)).count(),
        0,
        "no host was welcomed"
    );
    s.close_from_host();
}

/// The matrix's (i): a host of the second stage alone (as M5b's host: its SDK of stage 2),
/// with kokewm of stages 2 and 3. It is welcomed in the second stage, places the windows and
/// switches its workspaces, and neither side sends what the third stage has: the host declares
/// no UI (kokewm's UI never changes) and kokewm refuses nothing.
#[test]
fn nested_tier2_host_on_tier3_compositor() {
    let artifacts = Artifacts::new("nested_tier2_host_on_tier3_compositor");
    let file = artifacts.path("highest-version");
    let mut p = start(artifacts, &file, "2", Some(UI_LOG));
    assert_eq!(hellos_in(&p, 2), 1, "welcomed in the second stage");

    let a = p.c.map(WINDOW);
    let b = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    p.expect_under(b, (100.0, 100.0), (68.0, 68.0));
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second workspace shows neither window", |c| {
        !shown(c, a) && !shown(c, b) && c.keyboard_focus().is_none()
    });
    let c = p.c.map(WINDOW);
    p.expect_corner(c, (0.0, 0.0));
    p.switch_workspace(KEY_LEFT);
    p.c.until(
        "the first workspace is back, its front window focused",
        |client| {
            shown(client, a)
                && shown(client, b)
                && !shown(client, c)
                && client.keyboard_focus() == Some(ClientSurface::Toplevel(b))
        },
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    assert_eq!(p.count(|l| l.contains(UI_CHANGED)), 0, "no UI declared");
    expect_nothing_refused(&p);
    p.s.close_from_host();
}

/// The matrix's (iii): hosts of stages 3, 2 and 3 again in one session, each started by the
/// Supervisor after the one before was killed (by the pid kokewm logged). The third stage's
/// host declares its decoration (the default package's); the second stage's Welcome puts
/// kokeWM's own UI back, and the third stage's host declares it again. No hidden window shows
/// between the hosts (CP-M4-4 R5-6), and each host's keys find the windows of each workspace.
/// The decoration cursor is the plain one throughout: the default policy declares none.
#[test]
fn nested_tier_switch_3_2_3() {
    let artifacts = Artifacts::new("nested_tier_switch_3_2_3");
    let file = artifacts.path("highest-version");
    let mut p = start(artifacts, &file, "3", Some(UI_LOG));
    assert_eq!(hellos_in(&p, 3), 1, "welcomed in the third stage");
    p.wait_for("the default package's decoration declared", 1, |l| {
        l.contains(UI_CHANGED)
    });
    let windows = three_windows(&mut p);
    let (a, b, c) = windows;

    let replace = |p: &mut CsPolicy, version: &str, n: usize| {
        let mut entered = 0;
        p.c.until("the outputs' events so far", |client| {
            entered = client.output_events();
            true
        });
        fs::write(&file, version).expect("the next host's highest version");
        p.kill_host(n - 2);
        p.wait_for("FloatingPolicy's turn", n - 1, |l| l.contains(FALLBACK));
        p.wait_for_host(n);
        p.c.until("no surface entered or left an output meanwhile", |client| {
            client.output_events() == entered
        });
    };

    replace(&mut p, "2", 2);
    assert_eq!(hellos_in(&p, 2), 1, "a host of the second stage");
    p.wait_for("kokeWM's own UI at the second stage's Welcome", 1, |l| {
        l.contains(OWN_UI)
    });
    assert_eq!(p.count(|l| l.contains(UI_CHANGED)), 1, "no UI of stage 2");
    p.c.until("the windows hidden stay hidden", |client| {
        !shown(client, a) && !shown(client, b) && shown(client, c)
    });
    switch_there_and_back(&mut p, windows);

    replace(&mut p, "3", 3);
    assert_eq!(hellos_in(&p, 3), 2, "a host of the third stage again");
    p.wait_for("the decoration declared again", 2, |l| {
        l.contains(UI_CHANGED)
    });
    p.c.until("the windows hidden stay hidden", |client| {
        !shown(client, a) && !shown(client, b) && shown(client, c)
    });
    switch_there_and_back(&mut p, windows);
    expect_nothing_refused(&p);
    p.s.close_from_host();
}

/// PR-23's row (m6-stage3-freeze 6.2): the emergency combination (Mod+Ctrl+Shift+P) hands the
/// policy of a host of the third stage over to FloatingPolicy, and back. Meanwhile
/// FloatingPolicy places a new window; handed back on the same connection (no new hello), the
/// host's workspace keys are bound again, no batch of the host's declares its UI anew, and the
/// window hidden on another workspace stayed hidden throughout. What this does not show: that
/// kokeWM's own UI applies meanwhile and the host's kept UI is applied again on the hand-back
/// (kokewm logs neither); the L2 `app::policy::tests::tier3::
/// a_handover_keeps_the_host_s_ui_and_give_up_drops_it` shows both.
#[test]
fn nested_tier_manual_failover_return() {
    let artifacts = Artifacts::new("nested_tier_manual_failover_return");
    let file = artifacts.path("highest-version");
    let mut p = start(artifacts, &file, "3", Some(UI_LOG));
    assert_eq!(hellos_in(&p, 3), 1, "welcomed in the third stage");
    p.wait_for("the default package's decoration declared", 1, |l| {
        l.contains(UI_CHANGED)
    });
    let windows = three_windows(&mut p);
    let (a, b, c) = windows;
    let toggle = [KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_P];

    p.s.sway
        .input()
        .key_combo(&toggle)
        .expect("the emergency combination");
    p.wait_for("the policy handed over", 1, |l| l.contains(HANDED_OVER));
    let d = p.c.map(WINDOW);
    p.c.until("FloatingPolicy places the new window", |client| {
        shown(client, d) && !shown(client, a) && !shown(client, b) && shown(client, c)
    });
    let declared = p.count(|l| l.contains(UI_CHANGED));

    p.s.sway
        .input()
        .key_combo(&toggle)
        .expect("the emergency combination again");
    p.wait_for("the policy handed back", 1, |l| l.contains(HANDED_BACK));
    p.c.until("the windows hidden stay hidden", |client| {
        !shown(client, a) && !shown(client, b) && shown(client, c)
    });
    p.switch_workspace(KEY_LEFT);
    p.c.until("the host's keys again", |client| {
        shown(client, a) && shown(client, b) && !shown(client, c)
    });
    assert_eq!(p.count(|l| l.contains(HELLO)), 1, "the same connection");
    assert_eq!(
        p.count(|l| l.contains(UI_CHANGED)),
        declared,
        "the host's UI kept meanwhile and given back, not declared anew"
    );
    expect_nothing_refused(&p);
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}

/// The variable that names the compositor of the contract's second stage: M5b's kokewm, which
/// `scripts/tier2-subject.sh` builds and check-gpu.sh names.
const TIER2_BIN_VAR: &str = "KOKEWM_E2E_TIER2_BIN";
/// What a kokewm logs when it refuses or cannot take something its policy sent (its policy's
/// warnings: a binding, a command, a placement, a message, the cut).
const POLICY_WARNING: &str = " WARN kokewm_core::app::policy";

/// The matrix's (ii): the shipped C# default host (stages 2 and 3 in M6, 2 to 4 in M7, 2 to 5
/// since M8) with
/// M5b's kokewm (stages 1 and 2). The host is welcomed in the second stage, places the windows and switches its
/// workspaces, declares no UI (the default policy decorates from the third stage), and that
/// kokewm took all it sent: its policy warned of nothing and every request
/// was answered in time.
#[test]
#[ignore = "full tier (M5b's kokewm, built by scripts/tier2-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_tier3_host_on_tier2_compositor() {
    let bin = std::env::var_os(TIER2_BIN_VAR).unwrap_or_else(|| {
        panic!("{TIER2_BIN_VAR} is not set: run e2e through scripts/check-gpu.sh --tier full")
    });
    assert!(
        Path::new(&bin).is_file(),
        "{} is not built: run scripts/tier2-subject.sh",
        Path::new(&bin).display()
    );
    let setup = CsSetup {
        launch: Launch {
            bin_var: TIER2_BIN_VAR,
            ..Launch::default()
        },
        ..CsSetup::default_host()
    };
    let mut p = CsPolicy::start_set_up(
        Artifacts::new("nested_tier3_host_on_tier2_compositor"),
        &setup,
        |_| {},
    );
    assert_eq!(hellos_in(&p, 2), 1, "welcomed in the second stage");

    let a = p.c.map(WINDOW);
    let b = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    p.expect_under(b, (100.0, 100.0), (68.0, 68.0));
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second workspace shows neither window", |c| {
        !shown(c, a) && !shown(c, b) && c.keyboard_focus().is_none()
    });
    let c = p.c.map(WINDOW);
    p.expect_corner(c, (0.0, 0.0));
    p.switch_workspace(KEY_LEFT);
    p.c.until(
        "the first workspace is back, its front window focused",
        |client| {
            shown(client, a)
                && shown(client, b)
                && !shown(client, c)
                && client.keyboard_focus() == Some(ClientSurface::Toplevel(b))
        },
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    let warned: Vec<String> =
        p.s.kokewm
            .log()
            .lines()
            .filter(|l| l.contains(POLICY_WARNING))
            .map(str::to_owned)
            .collect();
    assert!(
        warned.is_empty(),
        "M5b's kokewm took all the host sent: {warned:#?}"
    );
    p.s.close_from_host();
}
