// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract's stages 3 and 4 in a session (m7-stage4-freeze 6.2's (i)–(iii); m7-plan
//! chapter 6's F, stage 2; the L2 is `kokewm_core::app::policy::tests::tier4_matrix`): the
//! kokewm under test (stages 2 to 4 in M7, 2 to 5 in M8) with a host of the third stage (the C#
//! default host held to it by `KOKE_POLICY_HIGHEST_VERSION`, as an M6 SDK's host speaks), and
//! M6's kokewm (`scripts/tier3-subject.sh`'s build of the user's m3, stages 2 and 3) with the
//! shipped host of the fourth. Which builds meet is said in `nested_stages`' module doc.
//!
//! - `nested_tier3_host_on_tier4_compositor` (the matrix's (i)): a host of the third stage on
//!   the kokewm under test across the state directories a user starts on: an empty one and one
//!   that holds M6's copy of the UI alone (the user's move from m3) stay on the emergency path
//!   (J-5684: an opening at once, Super+E opens nothing and is warned of once), the second's
//!   decorations starting from M6's copy; a healthy copy of the fourth stage's declarations
//!   gives its default tier (the default package's zoom opens a window, its expo opens), the
//!   copy kept as that host left it (a host before the fourth stage changes nothing of it:
//!   J-7744); a broken copy is the empty one's. The host's UI is declared in each and kokewm
//!   refuses nothing. On the empty state directory the host's batch writes no declared copy
//!   (J-7744).
//! - `nested_tier4_host_on_tier3_compositor` (its (ii), the full tier's): the shipped host
//!   (stages 2 to 5 since M8) on M6's kokewm negotiates down to the third stage, sends nothing
//!   of the fourth (M6 refuses and warns of nothing its policy sent, and the policy builds
//!   nothing of it: the host's tier gate drops nothing, as with every host of the third stage
//!   here), places and switches, declares its UI, which M6 copies, and is never cut nor started
//!   again: no loop of refusals.
//! - `nested_tier_switch_4_3_4` (its (iii)): hosts of stages 4, 3 and 4 in one session of the
//!   kokewm under test, each started after the one before was killed. The effects' and the
//!   overview modes' source follows each host (declared, the copy's default tier, declared),
//!   the default package's zoom opens a window and its expo opens in each, each host's batch
//!   declares the same decoration (kokeWM's UI changes once, at the first), and the declared
//!   copy follows: it is kept as the first host wrote it through the third stage's host, whose
//!   batch changes nothing of it (J-7744), and the last host's batch leaves it as the first
//!   one's did. Of what the hosts' policies built, their tier gates leave out only the default
//!   expo's `drop` (the fifth stage's part of its `DeclareOverview`), once in each session of
//!   the fourth stage (J-8676; m8-stage5-freeze 6.2's (ii)); the third stage's host builds
//!   nothing of a later stage.

use std::fs;
use std::path::Path;
use std::time::Duration;

use koke_policy::contract::Effect;
use kokewm_core::testkit::declared_copy::default_effect_standing_for;
use kokewm_core::testkit::input_codes::{KEY_LEFT, KEY_RIGHT};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::kokewm::Launch;
use crate::nested_effects_source::{
    CUT, DECLARED_COPY, Drawn, MIN_ZOOM_FRAMES, POLICY_WARNING, UI_COPY, UI_START, default_host_on,
    default_open, default_package_copy, end, expect_expo_from, expect_no_expo_yet,
    frames_of_an_opening, m6_kokewm, opening, repeated_warnings, replace_host, started_with,
    ui_copy_unused, written,
};
use crate::nested_policy::{CsPolicy, FALLBACK, HELLO, WINDOW, shown};
use crate::shell_ipc::Ipc;

/// kokewm's log filter: the info lines, and the policy link's debug lines, which say when a
/// batch of the policy changed its UI and when kokewm refused a command of its.
pub(crate) const UI_LOG: &str = "info,kokewm_core::app::policy=debug";
/// What kokewm logs (debug) when a batch of the policy changed the UI it declares.
pub(crate) const UI_CHANGED: &str = "the policy's UI changed";
/// What kokewm logs (debug) of a policy command it refuses whole, and once of each kind of
/// command of a later stage than the session's.
pub(crate) const COMMAND_REFUSED: &str = "refusing a policy command";
pub(crate) const REFUSED_LATER: &str = "refusing a command of a later version";
/// What kokewm (since M7) warns once of a host before the fourth stage with no default tier in
/// its copy (J-5684: the emergency path).
const BEFORE_THE_FOURTH: &str =
    "a policy host before the fourth stage and no default tier in kokeWM's copy";
/// What kokewm logs (info) of each host's first batch, which resets the declarations, with
/// the connections so far (`connections=N`).
pub(crate) const RESET: &str = "the policy host reset its declarations";
/// What the host's tier gate (`TierGate`) logs, once a kind, of a command of a later stage than
/// the session's that the policy built and the gate drops.
pub(crate) const NOT_SENT: &str = "the policy's is not sent";
/// What the host's tier gate logs when it leaves the default expo's `drop` (the fifth stage's
/// part of its `DeclareOverview`) out of a session of the fourth stage (J-8676).
pub(crate) const EXPO_DROP_NOT_SENT: &str =
    "version 4 of the contract has no DeclareOverview's parts of version 5";
/// How long kokewm may take to move its effects to a host's source.
const SOURCE_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);

/// A session of the C# default host on the kokewm under test (debug lines of the policy link)
/// with the state directory `state`; the host offers the stages up to the one `file` holds.
pub(crate) fn hosted(artifacts: Artifacts, state: &Path, file: &Path, version: &str) -> CsPolicy {
    fs::write(file, version).expect("the host's highest stage");
    let launch = Launch {
        log: Some(UI_LOG),
        ..Launch::default()
    };
    default_host_on(artifacts, state, Some(file), launch)
}

/// The hellos of hosts welcomed in `version` so far.
pub(crate) fn hellos_in(p: &CsPolicy, version: u32) -> usize {
    let field = format!(" version={version}");
    p.count(|l| l.contains(HELLO) && l.contains(&field))
}

/// Where `kokectl effects status` says the effects and the overview modes come from.
fn sources(p: &CsPolicy) -> (String, String) {
    let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
    (effects.source, effects.overview_source)
}

/// Waits until the effects and the overview modes both come from `from`.
pub(crate) fn expect_sources(p: &CsPolicy, from: &str, what: &str) {
    let mut told = sources(p);
    let reached = poll(SOURCE_TIMEOUT, POLL, || {
        told = sources(p);
        (told.0 == from && told.1 == from).then_some(())
    });
    assert!(
        reached.is_some(),
        "{what}: the effects and modes come from {from}, not {told:?}"
    );
}

/// The lines of kokewm's log that `matches`.
pub(crate) fn lines(p: &CsPolicy, matches: impl Fn(&str) -> bool) -> Vec<String> {
    (p.s.kokewm.log().lines())
        .filter(|l| matches(l))
        .map(str::to_owned)
        .collect()
}

/// Neither kokewm refused a command of the policy's, nor one of a later stage.
pub(crate) fn expect_nothing_refused(p: &CsPolicy) {
    let refused = lines(p, |l| {
        l.contains(COMMAND_REFUSED) || l.contains(REFUSED_LATER)
    });
    assert!(refused.is_empty(), "kokewm refused commands: {refused:#?}");
}

/// The policy of the host held to the third stage built nothing of the fourth (the SDK held the
/// default package back), so its tier gate dropped nothing: what reached kokewm is what the
/// policy meant.
pub(crate) fn expect_nothing_dropped_by_the_host(p: &CsPolicy) {
    assert_eq!(
        p.host_count(|l| l.contains(NOT_SENT)),
        0,
        "the host's policy built commands of a later stage than the session's"
    );
}

/// Of what the hosts' policies built, their tier gates left out only the default expo's `drop`,
/// once in each of the `fourth` sessions of the fourth stage (J-8676): nothing else of a later
/// stage than a session's, and nothing in a session of the third.
pub(crate) fn expect_only_the_expo_drop_left_out(p: &CsPolicy, fourth: usize) {
    assert_eq!(
        (
            p.host_count(|l| l.contains(NOT_SENT)),
            p.host_count(|l| l.contains(EXPO_DROP_NOT_SENT))
        ),
        (fourth, fourth),
        "the hosts' tier gates left out (anything, the expo's drop)"
    );
}

/// Waits for the batch of the `n`-th host of the session (its reset).
pub(crate) fn wait_for_batch(p: &CsPolicy, n: usize) {
    let connection = format!(" connections={n} ");
    p.wait_for("the host's first batch", 1, |l| {
        l.contains(RESET) && l.contains(&connection)
    });
}

/// Where the pointer goes to and fro to make kokewm draw (it draws its cursor nested): off
/// every window.
const ASIDE: [(f64, f64); 2] = [(1900.0, 1060.0), (1901.0, 1060.0)];

/// Maps a window of session `p` and tells how it opened (`nested_effects_source`'s
/// [`opening`]), once the CPU watch holds no window of an earlier opening: such a window, left
/// as it was when nothing drew after it, would count the frames of the earlier opening as
/// this one's. The pointer moves aside meanwhile, so that kokewm draws and the watch leaves
/// the frames older than its two seconds.
pub(crate) fn fresh_opening(p: &mut CsPolicy) -> Drawn {
    let mut step = 0;
    let mut held = Vec::new();
    let cleared = poll(SOURCE_TIMEOUT, Duration::from_millis(100), || {
        let (x, y) = ASIDE[step % 2];
        step += 1;
        p.s.sway.input().pointer_at(x, y).expect("a motion");
        held = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm)
            .effects()
            .windows
            .into_iter()
            .filter(|w| w.pass == "cpu" && w.declaration.starts_with("effect "))
            .map(|w| w.declaration)
            .collect();
        held.is_empty().then_some(())
    });
    assert!(
        cleared.is_some(),
        "the watch keeps the earlier openings' windows: {held:?}"
    );
    opening(&p.s, &mut p.c)
}

/// A host of the third stage on the kokewm under test with a state directory that leaves it on
/// the emergency path: an opening at once, Super+E opens nothing (warned once), the effects
/// and the modes from no source before and after the host's batch, the host's UI declared, and
/// kokewm's WARN of a host before the fourth stage without a default tier, once. The host's
/// batch changes kokeWM's UI `ui_changes` times (none when the decorations started from a copy
/// of that UI).
fn expect_emergency_with_a_stage3_host(p: &mut CsPolicy, ui_changes: usize) {
    assert_eq!(hellos_in(p, 3), 1, "welcomed in the third stage");
    assert_eq!(started_with(&p.s).as_deref(), Some("emergency"));
    wait_for_batch(p, 1);
    p.wait_for("the host's UI", ui_changes, |l| l.contains(UI_CHANGED));
    expect_sources(p, "emergency", "a host of the third stage alone");
    let opened = fresh_opening(p);
    assert!(opened.at_once(), "the emergency path's opening: {opened:?}");
    expect_no_expo_yet(p);
    expect_nothing_refused(p);
    expect_nothing_dropped_by_the_host(p);
    let warned = lines(p, |l| l.contains(BEFORE_THE_FOURTH));
    assert_eq!(warned.len(), 1, "J-5684's WARN, once: {warned:#?}");
    assert_eq!(
        p.count(|l| l.contains(UI_CHANGED)),
        ui_changes,
        "the host's UI"
    );
}

#[test]
fn nested_tier3_host_on_tier4_compositor() {
    // An empty state directory: the first start.
    let artifacts = Artifacts::new("nested_tier3_host_on_tier4_compositor.empty");
    let state = artifacts.path("state");
    let stage3 = artifacts.path("highest-version");
    let mut p = hosted(artifacts, &state, &stage3, "3");
    expect_emergency_with_a_stage3_host(&mut p, 1);
    assert!(written(&state.join(UI_COPY)), "the copy of the host's UI");
    end(&mut p.s);
    drop(p);
    // J-7744: the host's batch (its reset and no declaration of the fourth stage) writes no
    // declared copy.
    assert!(
        !state.join(DECLARED_COPY).exists(),
        "J-7744: a host before the fourth stage writes no declared copy"
    );
    assert_eq!(
        default_effect_standing_for(&state, Effect::Zoom),
        None,
        "no default tier"
    );
    // M6's copy of the UI alone, as the user's m3 leaves the state directory: M6 writes no
    // declared copy.
    fs::remove_dir_all(state.join(DECLARED_COPY).parent().expect("its directory"))
        .expect("M6's state alone");
    let mut p = hosted(
        Artifacts::new("nested_tier3_host_on_tier4_compositor.m6-copy"),
        &state,
        &stage3,
        "3",
    );
    assert!(
        p.count(|l| l.contains(UI_START) && l.contains(" stage=now")) == 1,
        "the decorations start from M6's copy of the UI"
    );
    assert_eq!(ui_copy_unused(&p.s), Vec::<String>::new());
    expect_emergency_with_a_stage3_host(&mut p, 0);
    end(&mut p.s);
    drop(p);

    // A healthy copy a host of the fourth stage left (the default package): its default tier.
    let healthy = default_package_copy("nested_tier3_host_on_tier4_compositor.copy");
    let copied = fs::read(healthy.join(DECLARED_COPY)).expect("the declared copy");
    let open = default_open(&healthy);
    let artifacts = Artifacts::new("nested_tier3_host_on_tier4_compositor.healthy");
    let stage3 = artifacts.path("highest-version");
    let mut p = hosted(artifacts, &healthy, &stage3, "3");
    assert_eq!(hellos_in(&p, 3), 1, "welcomed in the third stage");
    assert_eq!(
        started_with(&p.s).as_deref(),
        Some("declared"),
        "the copy's tiers at the start"
    );
    wait_for_batch(&p, 1);
    expect_sources(&p, "default", "a host of the third stage on the copy");
    let opened = fresh_opening(&mut p);
    assert!(
        opened.opened_by_the_default_package(open),
        "the copy's default tier, {open}: {opened:?}"
    );
    expect_expo_from(&mut p.s, "default");
    expect_nothing_refused(&p);
    expect_nothing_dropped_by_the_host(&p);
    assert_eq!(
        lines(&p, |l| l.contains(BEFORE_THE_FOURTH)),
        Vec::<String>::new(),
        "the copy holds a default tier"
    );
    end(&mut p.s);
    drop(p);
    assert_eq!(
        default_open(&healthy),
        open,
        "the copy keeps the default package's default tier"
    );
    assert_eq!(
        fs::read(healthy.join(DECLARED_COPY)).expect("the declared copy"),
        copied,
        "J-7744: the host before the fourth stage left the copy as it was"
    );

    // A broken copy (its digest does not match): the first start's.
    let artifacts = Artifacts::new("nested_tier3_host_on_tier4_compositor.broken");
    let broken = artifacts.path("state");
    let mut bytes = copied;
    *bytes.last_mut().expect("a copy of some bytes") ^= 0xff;
    let file = broken.join(DECLARED_COPY);
    fs::create_dir_all(file.parent().expect("its directory")).expect("the copy's directory");
    fs::write(&file, bytes).expect("the broken copy");
    let stage3 = artifacts.path("highest-version");
    let mut p = hosted(artifacts, &broken, &stage3, "3");
    expect_emergency_with_a_stage3_host(&mut p, 1);
    end(&mut p.s);
}

#[test]
#[ignore = "full tier (M6's kokewm, built by scripts/tier3-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_tier4_host_on_tier3_compositor() {
    let m6 = Launch {
        log: Some(UI_LOG),
        ..m6_kokewm()
    };
    let artifacts = Artifacts::new("nested_tier4_host_on_tier3_compositor");
    let state = artifacts.path("state");
    let mut p = default_host_on(artifacts, &state, None, m6);
    assert_eq!(
        hellos_in(&p, 3),
        1,
        "M6 welcomes the shipped host in the third stage"
    );
    p.wait_for("the host's UI declared", 1, |l| l.contains(UI_CHANGED));

    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second workspace hides the window", |c| !shown(c, a));
    let b = p.c.map(WINDOW);
    p.expect_corner(b, (0.0, 0.0));
    p.switch_workspace(KEY_LEFT);
    p.c.until("the first workspace is back", |c| {
        shown(c, a) && !shown(c, b)
    });
    let frames = frames_of_an_opening(&p.s, &mut p.c);
    assert!(
        frames >= MIN_ZOOM_FRAMES,
        "M6's built-in zoom draws the opening: {frames} frames"
    );
    assert!(written(&state.join(UI_COPY)), "M6 copies the host's UI");

    expect_nothing_refused(&p);
    expect_nothing_dropped_by_the_host(&p);
    let warned = lines(&p, |l| l.contains(POLICY_WARNING));
    assert!(warned.is_empty(), "M6 took all its host sent: {warned:#?}");
    assert_eq!(
        p.count(|l| l.contains(HELLO)),
        1,
        "one host, never started again"
    );
    assert_eq!(p.count(|l| l.contains(CUT)), 0, "no host cut");
    assert_eq!(
        p.count(|l| l.contains(FALLBACK)),
        0,
        "FloatingPolicy never decides"
    );
    assert_eq!(repeated_warnings(&p.s), Vec::new(), "no WARN over and over");
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
    drop(p);
    assert!(
        !state.join(DECLARED_COPY).exists(),
        "M6 writes no declared copy"
    );
}

#[test]
fn nested_tier_switch_4_3_4() {
    let artifacts = Artifacts::new("nested_tier_switch_4_3_4");
    let state = artifacts.path("state");
    let file = artifacts.path("highest-version");
    let mut p = hosted(artifacts, &state, &file, "4");
    assert_eq!(hellos_in(&p, 4), 1, "welcomed in the fourth stage");
    p.wait_for("the first host's UI", 1, |l| l.contains(UI_CHANGED));
    expect_sources(&p, "declared", "the first host of the fourth stage");
    let opened = fresh_opening(&mut p);
    assert!(written(&state.join(DECLARED_COPY)), "the declared copy");
    let open = default_open(&state);
    assert!(
        opened.opened_by_the_default_package(open),
        "the first host's default package, {open}: {opened:?}"
    );
    expect_expo_from(&mut p.s, "declared");
    assert!(written(&state.join(UI_COPY)), "the copy of the UI for M6");
    let copied = fs::read(state.join(DECLARED_COPY)).expect("the declared copy");

    replace_host(&mut p, &file, "3", 2);
    assert_eq!(hellos_in(&p, 3), 1, "a host of the third stage");
    wait_for_batch(&p, 2);
    expect_sources(&p, "default", "the host of the third stage");
    let opened = fresh_opening(&mut p);
    assert!(
        opened.opened_by_the_default_package(open),
        "the copy's default tier, {open}: {opened:?}"
    );
    expect_expo_from(&mut p.s, "default");
    assert_eq!(
        default_open(&state),
        open,
        "the copy keeps the default package's default tier"
    );
    // Past the copy's second of batching after the batch: no write came (J-7744).
    let changed = poll(Duration::from_secs(3), POLL, || {
        (fs::read(state.join(DECLARED_COPY)).expect("the declared copy") != copied).then_some(())
    });
    assert!(
        changed.is_none(),
        "J-7744: the third stage's host's batch leaves the copy as the first host wrote it"
    );

    replace_host(&mut p, &file, "4", 3);
    assert_eq!(hellos_in(&p, 4), 2, "a host of the fourth stage again");
    wait_for_batch(&p, 3);
    expect_sources(&p, "declared", "the host of the fourth stage again");
    let opened = fresh_opening(&mut p);
    assert!(
        opened.opened_by_the_default_package(open),
        "the last host's default package, {open}: {opened:?}"
    );
    expect_expo_from(&mut p.s, "declared");
    let again = poll(SOURCE_TIMEOUT, POLL, || {
        (fs::read(state.join(DECLARED_COPY)).expect("the declared copy") == copied).then_some(())
    });
    assert!(
        again.is_some(),
        "the last host's batch leaves the copy as the first one's was"
    );
    expect_nothing_refused(&p);
    expect_only_the_expo_drop_left_out(&p, 2);
    assert_eq!(
        p.count(|l| l.contains(UI_CHANGED)),
        1,
        "each host declares the same decoration: kokeWM's UI never changes back to its own"
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}
