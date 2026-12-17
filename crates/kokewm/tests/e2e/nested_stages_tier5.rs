// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract's stages 4 and 5 in a session (m8-stage5-freeze 6.2's (i)–(iv); m8-plan
//! chapter 7's stage 5 matrix; the L2 rows are `kokewm_core::app::policy::tests::tier5*`): the
//! kokewm under test (stages 2 to 6) with M7's host, M7's kokewm (`scripts/tier4-subject.sh`'s
//! build of the user's installed m7, stages 2 to 4) with the shipped host of the fifth stage,
//! hosts of stages 5, 4 and 5 in one session, and M6's host on a copy of the fifth stage's
//! default package. Which builds meet is said in `nested_stages`' module doc. An older build's
//! host is its C# default host (`Koke.Policy.Default`, which the build of its launcher builds
//! too), as this tree's `KOKEWM_E2E_POLICY_HOST` is: that build's default policy, SDK and
//! default package.
//!
//! - `nested_tier4_host_on_tier5_compositor` (the matrix's (i), the full tier's): M7's host
//!   (stages 2 to 4) on the kokewm under test, welcomed in the fourth stage, across the state
//!   directories a user starts on: an empty one, one that holds the copy of the UI alone, a
//!   healthy copy of the fourth stage's declarations (that host's), a healthy copy of the
//!   fifth (the shipped host's, whose default expo drops) and a broken copy. Each starts as
//!   kokewm reads its copy (the emergency path without one, the copy's tiers with one, of the
//!   fifth stage too); the host's batch declares its UI and the default package, whose zoom
//!   opens a window and whose expo opens, and kokewm refuses nothing. The copy kokewm writes of
//!   that host's declarations is of the fourth stage, so that M7 reads it after a rollback: a
//!   copy of the fifth is written again as the empty start's. That host's expo has no drop: a
//!   window pressed in it is picked at the press and sent nowhere.
//! - `nested_tier5_host_on_tier4_compositor` (its (ii), the full tier's): this tree's host on
//!   M7's kokewm, welcomed in the fourth stage. The host's tier gate leaves the fifth stage's
//!   parts out of what its policy built, once a kind (J-8419, J-8438), and sends the rest
//!   whole: the shipped host's default package (its expo without the drop: a press picks at
//!   once), the cursor sample's ring (round while a button is held) and the text shadow
//!   sample's bar (drawn, its title without a glow). M7 refuses nothing, never cuts the host
//!   and repeats no warning.
//! - `nested_tier_switch_5_4_5` (its (iii)): this tree's host held to stages 5, 4 and 5 in one
//!   session of the kokewm under test, each started after the one before was killed. The
//!   default package's expo, opened with the first host, stays open on its declaration through
//!   the switch to the fourth stage (J-8439): a window dragged in it into the third workspace
//!   goes there, and the host of the fourth stage shows it there with its keys and focuses it
//!   (the event it is told, without the mode, is the L2's: J-8484, J-8695).
//!   Opened again, the expo is the fourth stage's host's: a press picks at once and sends
//!   nothing. With the fifth stage's host again it drops and sends. Of what the hosts' policies
//!   built, their tier gates left out only the expo's drop, in the session of the fourth stage.
//! - `nested_m6_host_follows_a_send_in_the_copy_s_expo` (its (iv), the full tier's; J-8658):
//!   M6's host (the user's m3's: M6's SDK and its `GroupWorkspaces`, stages 2 and 3)
//!   on the kokewm under test with a copy of the fifth stage's default package: the copy's
//!   default expo, whose drop the default package declared (J-8413), sends a window dragged in
//!   it into the third workspace, and M6's host follows it: its keys show the window there and
//!   focus it. The event it is told (a window changed interactively, without a mode) is the
//!   L2's (`the_copy_s_expo_sends_for_a_host_of_the_second_third_or_fourth_stage`): the world
//!   reaches a host before each message (`WorldDelta`), so its keys find the window whatever
//!   the event said, and a mode is a field M6 does not know (J-8842).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kokewm_core::testkit::client::{ClientSurface, ClientToplevel, DecorationMode};
use kokewm_core::testkit::declared_copy::copy_stage;
use kokewm_core::testkit::input_codes::{KEY_ESC, KEY_LEFT, KEY_RIGHT};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::image::{Rect, RgbImage};
use crate::kokewm::{Launch, TIER4_BIN_VAR};
use crate::nested_cursor_live::{
    cursor_part_left_out, expect_round_while_held, expect_the_cursor_taken, live_sample,
};
use crate::nested_effects_source::{
    ANIMATED, CUT, DECLARED_COPY, POLICY_WARNING, UI_COPY, UI_START, default_open,
    default_package_copy, end, expect_expo_from, open_overviews, repeated_warnings, replace_host,
    started_with, super_e, ui_copy_unused, written,
};
use crate::nested_overview::{
    OVERVIEW_BACKGROUND, SENT_BY, WINDOW_MIDDLE, drag, expect_active, expect_dropped_corner,
    expect_open_from, expect_screen, in_tile, pixel_at, window_in_tile,
};
use crate::nested_policy::{
    CsPolicy, CsSetup, FALLBACK, HELLO, ON_TRIAL, UI_DRIVE_LOG, WINDOW, expect_ui_taken,
    launcher_dll, repository_data, shown,
};
use crate::nested_stages_tier4::{
    NOT_SENT, UI_CHANGED, UI_LOG, expect_nothing_dropped_by_the_host, expect_nothing_refused,
    expect_only_the_expo_drop_left_out, expect_sources, fresh_opening, hellos_in, wait_for_batch,
};
use crate::policy_source::{self, Build, Source, repository_file};
use crate::shell_ipc::Ipc;
use crate::sway::STILL_ANIMATIONS;

/// The variables that name M6's and M7's C# builds (`scripts/tier3-subject.sh`'s and
/// `scripts/tier4-subject.sh`'s: each commit's `policy/` and `data/`, its launcher built in
/// place), which check-gpu.sh passes.
const TIER3_CS_VAR: &str = "KOKEWM_E2E_TIER3_CS";
const TIER4_CS_VAR: &str = "KOKEWM_E2E_TIER4_CS";
/// The default host and the launcher in such a C# build.
const DEFAULT_HOST: &str = "policy/Koke.Policy.Default/bin/Debug/net10.0/Koke.Policy.Default.dll";
const LAUNCHER: &str = "policy/Koke.Policy.Launcher/bin/Debug/net10.0/Koke.Policy.Launcher.dll";
/// What the host's tier gate logs when it leaves the text shadows (and any other part of the
/// fifth stage) out of a decoration for a session of the fourth stage.
const UI_PARTS_NOT_SENT: &str = "version 4 of the contract has no UiDeclare's parts of version 5";
/// Where a window opened after the opening's window is: the cascade's second place.
const SECOND_PLACE: (f64, f64) = (32.0, 32.0);
const SCREEN_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);

/// The default host of the older build whose C# the variable `var` names (`script` builds it).
fn older_host(var: &str, script: &str) -> PathBuf {
    let cs = std::env::var_os(var).unwrap_or_else(|| {
        panic!("{var} is not set: run e2e through scripts/check-gpu.sh --tier full")
    });
    let host = PathBuf::from(cs).join(DEFAULT_HOST);
    assert!(
        host.is_file(),
        "{} is not built: run {script}",
        host.display()
    );
    host
}

/// M7's build of a policy's source (`scripts/tier4-subject.sh`'s): its kokewm, its launcher and
/// its data directory, as the user's installed m7 has them.
pub(crate) fn m7_build() -> Build {
    let launch = m7_kokewm();
    let cs = std::env::var_os(TIER4_CS_VAR).unwrap_or_else(|| {
        panic!("{TIER4_CS_VAR} is not set: run e2e through scripts/check-gpu.sh --tier full")
    });
    let cs = PathBuf::from(cs);
    let launcher = cs.join(LAUNCHER);
    assert!(
        launcher.is_file(),
        "{} is not built: run scripts/tier4-subject.sh",
        launcher.display()
    );
    Build {
        launch,
        launcher,
        data: cs.join("data"),
    }
}

/// M7's kokewm (`scripts/tier4-subject.sh`'s build, which check-gpu.sh names): its launch.
pub(crate) fn m7_kokewm() -> Launch {
    let bin = std::env::var_os(TIER4_BIN_VAR).unwrap_or_else(|| {
        panic!("{TIER4_BIN_VAR} is not set: run e2e through scripts/check-gpu.sh --tier full")
    });
    assert!(
        Path::new(&bin).is_file(),
        "{} is not built: run scripts/tier4-subject.sh",
        Path::new(&bin).display()
    );
    Launch {
        bin_var: TIER4_BIN_VAR,
        ..Launch::default()
    }
}

/// A session of the host `dll` on kokewm as `launch` says, logging the policy link's debug lines, with the state directory
/// `state` (and a cache directory beside it), config.toml's animations and the heavy effects
/// without trial markers (as the expo's drags run in `nested_overview`); the host offers the
/// stages up to the one the file `highest_version` holds.
fn session(
    artifacts: Artifacts,
    state: &Path,
    dll: PathBuf,
    highest_version: Option<&Path>,
    launch: Launch,
) -> CsPolicy {
    let cache = artifacts.path("cache");
    let [state, cache] = [state, cache.as_path()].map(|dir| dir.to_str().expect("a UTF-8 path"));
    let args = [
        "--state-dir",
        state,
        "--cache-dir",
        cache,
        "--debug-no-trial-markers",
    ];
    let setup = CsSetup {
        dll,
        animations: ANIMATED,
        highest_version,
        args: &args,
        launch: Launch {
            log: Some(UI_LOG),
            ..launch
        },
        ..CsSetup::default_host()
    };
    CsPolicy::start_set_up(artifacts, &setup, |_| {})
}

/// This tree's C# default host.
fn this_host() -> PathBuf {
    CsSetup::default_host().dll
}

/// Waits until the declared copy of `state` is of the fourth stage, and gives the id of the
/// default package's open effect it holds.
fn fourth_stage_open(state: &Path) -> u32 {
    stage_open(
        state,
        4,
        "the copy of a host of the fourth stage is of the fourth stage",
    )
}

/// Waits until the declared copy of `state` is of the contract's stage `want` (`claim` says so
/// of whose copy), and gives the id of the default package's open effect it holds.
pub(crate) fn stage_open(state: &Path, want: u32, claim: &str) -> u32 {
    let mut stage = None;
    let reached = poll(SCREEN_TIMEOUT, POLL, || {
        stage = copy_stage(state);
        (stage == Some(want)).then_some(())
    });
    assert!(reached.is_some(), "{claim}: {stage:?}");
    default_open(state)
}

/// M7's host on the kokewm under test with the state directory `state`: welcomed in the fourth
/// stage, kokewm started on `start` (`emergency` or `declared`, the copy's tiers), the host's
/// batch declares its UI (changing kokeWM's `ui_changes` times, when given) and the default
/// package, whose effects and modes run from then (its zoom opens a window, its expo opens);
/// the copy kokewm writes of it is of the fourth stage; kokewm refuses nothing, and the host's
/// tier gate (M7's) leaves nothing out.
fn expect_m7_host(p: &mut CsPolicy, state: &Path, start: &str, ui_changes: Option<usize>) {
    assert_eq!(hellos_in(p, 4), 1, "welcomed in the fourth stage");
    assert_eq!(started_with(&p.s).as_deref(), Some(start), "kokewm's start");
    wait_for_batch(p, 1);
    if let Some(n) = ui_changes {
        p.wait_for("the host's UI", n, |l| l.contains(UI_CHANGED));
    }
    expect_sources(p, "declared", "M7's host");
    let open = fourth_stage_open(state);
    let opened = fresh_opening(p);
    assert!(
        opened.opened_by_the_default_package(open),
        "M7's default package, {open}: {opened:?}"
    );
    expect_expo_from(&mut p.s, "declared");
    expect_nothing_refused(p);
    expect_nothing_dropped_by_the_host(p);
    if let Some(n) = ui_changes {
        assert_eq!(p.count(|l| l.contains(UI_CHANGED)), n, "the host's UI");
    }
}

/// The sends `kokectl effects status` counts in session `p`, and those stopped.
fn sends(p: &CsPolicy) -> (u64, u64) {
    let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
    (effects.overview_sends, effects.overview_sends_not_sent)
}

/// Waits until `kokectl effects status` counts `n` sends, none stopped.
fn expect_sends(p: &CsPolicy, n: u64) {
    let mut told = sends(p);
    let counted = poll(SCREEN_TIMEOUT, POLL, || {
        told = sends(p);
        (told.0 >= n).then_some(())
    });
    assert!(
        counted.is_some() && told == (n, 0),
        "kokectl counts {n} sends, none stopped: {told:?}"
    );
}

/// Opens the expo (Super+E) of session `p`, its modes from `from`, and waits until it is done
/// opening.
fn open_expo(p: &mut CsPolicy, from: &str) {
    super_e(&mut p.s);
    expect_open_from(p, from, 1, "the expo");
    expect_active(p, 1, "the expo at rest");
}

/// In an expo without a drop (a host's of the fourth stage), `window`, at `corner` of the
/// workspace in the expo's tile `cell`, pressed there and dragged into the third workspace's
/// tile, is picked at the press: the expo closes onto its workspace, and the window is where it
/// was.
fn expect_a_press_picks_at_once(
    p: &mut CsPolicy,
    window: ClientToplevel,
    cell: (u32, u32),
    corner: (f64, f64),
) {
    let at = (corner.0 + WINDOW_MIDDLE.0, corner.1 + WINDOW_MIDDLE.1);
    drag(
        p,
        in_tile(cell, at),
        in_tile((2, 0), (at.0 + SENT_BY.0, at.1 + SENT_BY.1)),
    );
    let closed = poll(SCREEN_TIMEOUT, POLL, || {
        open_overviews(&p.s).1.is_empty().then_some(())
    });
    assert!(
        closed.is_some(),
        "the press picked the window, closing the expo"
    );
    p.c.until("the window shows in its workspace", |c| shown(c, window));
    p.expect_corner(window, corner);
}

/// Drags the window at the top left of the workspace in the expo's tile `from` into the tile
/// `to`, by [`SENT_BY`]: the `n`-th send of the session, the expo still open, the window drawn
/// in its new tile.
fn send(p: &mut CsPolicy, from: (u32, u32), to: (u32, u32), n: u64) {
    let held = in_tile(from, WINDOW_MIDDLE);
    let dropped = in_tile(
        to,
        (WINDOW_MIDDLE.0 + SENT_BY.0, WINDOW_MIDDLE.1 + SENT_BY.1),
    );
    drag(p, held, dropped);
    expect_sends(p, n);
    expect_active(p, 1, "the expo stays open");
    expect_screen(p, "the window in its new tile", &format!("sent-{n}"), |s| {
        window_in_tile(pixel_at(s, dropped)) && pixel_at(s, held) == OVERVIEW_BACKGROUND
    });
}

/// Escape closes the expo of session `p`.
fn close_expo(p: &mut CsPolicy) {
    p.s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    let closed = poll(SCREEN_TIMEOUT, POLL, || {
        open_overviews(&p.s).1.is_empty().then_some(())
    });
    assert!(closed.is_some(), "Escape closes the expo");
}

/// Windows `a` and `b` mapped in session `p` on its first workspace and its second, the first
/// shown (through the host's keys).
fn two_workspaces(p: &mut CsPolicy) -> (ClientToplevel, ClientToplevel) {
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
    (a, b)
}

/// The host's keys show the workspace `right` steps to the right, which holds `window` alone,
/// and the host focuses it (its front window): the host's world has the window there.
fn expect_the_host_shows(
    p: &mut CsPolicy,
    right: usize,
    window: ClientToplevel,
    other: ClientToplevel,
) {
    for _ in 0..right {
        p.switch_workspace(KEY_RIGHT);
    }
    p.c.until(
        "the host shows the window's workspace and focuses it",
        |c| {
            shown(c, window)
                && !shown(c, other)
                && c.keyboard_focus() == Some(ClientSurface::Toplevel(window))
        },
    );
}

#[test]
#[ignore = "full tier (M7's C# build, built by scripts/tier4-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_tier4_host_on_tier5_compositor() {
    let m7 = older_host(TIER4_CS_VAR, "scripts/tier4-subject.sh");
    // An empty state directory: the first start.
    let artifacts = Artifacts::new("nested_tier4_host_on_tier5_compositor.empty");
    let state = artifacts.path("state");
    let mut p = session(artifacts, &state, m7.clone(), None, Launch::default());
    expect_m7_host(&mut p, &state, "emergency", Some(1));
    assert!(written(&state.join(UI_COPY)), "the copy of the host's UI");
    end(&mut p.s);
    drop(p);
    let fourth = fs::read(state.join(DECLARED_COPY)).expect("the declared copy");

    // The copy of the UI alone (the declared copy gone, as M6 leaves a state directory).
    fs::remove_dir_all(state.join(DECLARED_COPY).parent().expect("its directory"))
        .expect("the copy of the UI alone");
    let mut p = session(
        Artifacts::new("nested_tier4_host_on_tier5_compositor.ui-copy"),
        &state,
        m7.clone(),
        None,
        Launch::default(),
    );
    assert_eq!(
        p.count(|l| l.contains(UI_START) && l.contains(" stage=now")),
        1,
        "the decorations start from the copy of the UI"
    );
    assert_eq!(ui_copy_unused(&p.s), Vec::<String>::new());
    expect_m7_host(&mut p, &state, "emergency", Some(0));
    end(&mut p.s);
    drop(p);

    // A healthy copy of the fourth stage (the empty start's): its tiers at the start.
    let artifacts = Artifacts::new("nested_tier4_host_on_tier5_compositor.fourth");
    let healthy = artifacts.path("state");
    let file = healthy.join(DECLARED_COPY);
    fs::create_dir_all(file.parent().expect("its directory")).expect("the copy's directory");
    fs::write(&file, &fourth).expect("the copy of the fourth stage");
    let mut p = session(artifacts, &healthy, m7.clone(), None, Launch::default());
    expect_m7_host(&mut p, &healthy, "declared", None);
    end(&mut p.s);
    drop(p);
    assert_eq!(
        fs::read(&file).expect("the declared copy"),
        fourth,
        "the host's batch leaves the copy as it was"
    );

    // A healthy copy of the fifth stage, which the shipped host left (its expo drops): kokewm
    // starts on it, and writes M7's host's declarations as the fourth stage's copy.
    let fifth = default_package_copy("nested_tier4_host_on_tier5_compositor.fifth-copy");
    assert_eq!(copy_stage(&fifth), Some(5), "the shipped host's copy");
    let mut p = session(
        Artifacts::new("nested_tier4_host_on_tier5_compositor.fifth"),
        &fifth,
        m7.clone(),
        None,
        Launch::default(),
    );
    expect_m7_host(&mut p, &fifth, "declared", None);
    let a = p.c.map(WINDOW);
    p.expect_corner(a, SECOND_PLACE);
    open_expo(&mut p, "declared");
    expect_a_press_picks_at_once(&mut p, a, (0, 0), SECOND_PLACE);
    assert_eq!(
        sends(&p),
        (0, 0),
        "the expo of the fourth stage sends nothing"
    );
    end(&mut p.s);
    drop(p);
    assert_eq!(
        fs::read(fifth.join(DECLARED_COPY)).expect("the declared copy"),
        fourth,
        "the copy of the fifth stage is written again as the fourth stage's host leaves it"
    );

    // A broken copy (its digest does not match): the first start's.
    let artifacts = Artifacts::new("nested_tier4_host_on_tier5_compositor.broken");
    let broken = artifacts.path("state");
    let mut bytes = fourth;
    *bytes.last_mut().expect("a copy of some bytes") ^= 0xff;
    let file = broken.join(DECLARED_COPY);
    fs::create_dir_all(file.parent().expect("its directory")).expect("the copy's directory");
    fs::write(&file, bytes).expect("the broken copy");
    let mut p = session(artifacts, &broken, m7, None, Launch::default());
    expect_m7_host(&mut p, &broken, "emergency", Some(1));
    end(&mut p.s);
}

/// The text shadow sample's bar (#202428F0 over the black background), focused.
pub(crate) fn bar([r, g, b]: [u8; 3]) -> bool {
    (24..=37).contains(&r) && (28..=41).contains(&g) && (32..=45).contains(&b)
}

/// The text shadow sample's glow (`nested_text_shadow`'s blue).
pub(crate) fn glow([r, _, b]: [u8; 3]) -> bool {
    b > 50 && u16::from(b) >= u16::from(r) + 20
}

/// The whole of `image`.
pub(crate) fn everywhere(image: &RgbImage) -> Rect {
    Rect {
        x: 0,
        y: 0,
        w: image.width(),
        h: image.height(),
    }
}

/// How many pixels of the sample's bar the screen shows at the least (the bar is 406 × 30,
/// its title and buttons on it).
pub(crate) const BAR_PIXELS: usize = 4000;

#[test]
#[ignore = "full tier (M7's kokewm, built by scripts/tier4-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_tier5_host_on_tier4_compositor() {
    // The shipped host: its default package, the expo without its drop.
    let artifacts = Artifacts::new("nested_tier5_host_on_tier4_compositor");
    let state = artifacts.path("state");
    let mut p = session(artifacts, &state, this_host(), None, m7_kokewm());
    assert_eq!(
        hellos_in(&p, 4),
        1,
        "M7 welcomes the shipped host in the fourth stage"
    );
    wait_for_batch(&p, 1);
    p.wait_for("the host's UI declared", 1, |l| l.contains(UI_CHANGED));
    expect_sources(&p, "declared", "the shipped host on M7");
    let open = fourth_stage_open(&state);
    let opened = fresh_opening(&mut p);
    assert!(
        opened.opened_by_the_default_package(open),
        "the default package's zoom, {open}: {opened:?}"
    );
    let a = p.c.map(WINDOW);
    p.expect_corner(a, SECOND_PLACE);
    open_expo(&mut p, "declared");
    expect_a_press_picks_at_once(&mut p, a, (0, 0), SECOND_PLACE);
    expect_nothing_refused(&p);
    expect_only_the_expo_drop_left_out(&p, 1);
    let warned: Vec<String> = (p.s.kokewm.log().lines())
        .filter(|l| l.contains(POLICY_WARNING))
        .map(str::to_owned)
        .collect();
    assert!(warned.is_empty(), "M7 took all its host sent: {warned:#?}");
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

    // The cursor sample: its ring without the live part, round while a button is held.
    let (mut p, _) = live_sample(
        Artifacts::new("nested_tier5_host_on_tier4_compositor.cursor"),
        None,
        m7_kokewm(),
    );
    assert_eq!(hellos_in(&p, 4), 1, "welcomed in the fourth stage");
    expect_round_while_held(&mut p, 4);
    assert_eq!(
        p.host_count(|l| l.contains(&cursor_part_left_out(4))),
        1,
        "the tier gate left the live part out once"
    );
    expect_the_cursor_taken(&p);
    p.s.close_from_host();
    drop(p);

    // The text shadow sample: its bar drawn whole, its title without the glow.
    let sample = repository_file("policy/samples/ui-text-shadow/UiTextShadow.cs");
    let source = Source {
        files: &[("UiTextShadow.cs", &sample)],
        state: None,
        cache: None,
        animations: STILL_ANIMATIONS,
        args: &[],
    };
    let build = Build {
        launch: m7_kokewm(),
        launcher: launcher_dll(),
        data: repository_data(),
    };
    let (mut p, _) = policy_source::start_on(
        Artifacts::new("nested_tier5_host_on_tier4_compositor.text-shadow"),
        &source,
        UI_DRIVE_LOG,
        &build,
        |l| l.contains(ON_TRIAL),
    );
    assert_eq!(hellos_in(&p, 4), 1, "welcomed in the fourth stage");
    let window = p.c.map_with((400, 300), |c, t| {
        c.decorate(t, Some(DecorationMode::Server))
            .expect("kokewm offers xdg-decoration");
        c.set_title(t, "kokeWM text shadows").expect("a title");
        c.set_app_id(t, "kokewm-e2e-shadow").expect("an app id");
    });
    p.c.until("the window shows", |c| shown(c, window));
    p.s.sway
        .input()
        .pointer_at(1700.0, 900.0)
        .expect("a motion");
    expect_screen(&p, "the sample's bar without a glow", "bar", |s| {
        s.count_where(everywhere(s), bar) >= BAR_PIXELS && s.count_where(everywhere(s), glow) == 0
    });
    assert_eq!(
        p.host_count(|l| l.contains(UI_PARTS_NOT_SENT)),
        1,
        "the tier gate left the text shadows out once"
    );
    expect_ui_taken(&p);
    p.s.close_from_host();
}

#[test]
fn nested_tier_switch_5_4_5() {
    let artifacts = Artifacts::new("nested_tier_switch_5_4_5");
    let state = artifacts.path("state");
    let file = artifacts.path("highest-version");
    fs::write(&file, "5").expect("the host's highest stage");
    let mut p = session(
        artifacts,
        &state,
        this_host(),
        Some(&file),
        Launch::default(),
    );
    assert_eq!(hellos_in(&p, 5), 1, "welcomed in the fifth stage");
    wait_for_batch(&p, 1);
    let (a, b) = two_workspaces(&mut p);

    // The fifth stage's expo, open through the switch to the fourth stage.
    open_expo(&mut p, "declared");
    replace_host(&mut p, &file, "4", 2);
    assert_eq!(hellos_in(&p, 4), 1, "a host of the fourth stage");
    wait_for_batch(&p, 2);
    expect_open_from(&p, "declared", 1, "the expo through the switch");
    send(&mut p, (0, 0), (2, 0), 1);
    close_expo(&mut p);
    expect_the_host_shows(&mut p, 2, a, b);
    expect_dropped_corner(&mut p, a, SENT_BY);

    // Opened again, the fourth stage's expo: no drop.
    p.switch_workspace(KEY_LEFT);
    p.switch_workspace(KEY_LEFT);
    p.c.until("the first workspace, empty now", |c| {
        !shown(c, a) && !shown(c, b)
    });
    open_expo(&mut p, "declared");
    expect_a_press_picks_at_once(&mut p, b, (1, 0), (0.0, 0.0));
    assert_eq!(sends(&p), (1, 0), "the fourth stage's expo sends nothing");
    p.c.until("the press showed the second workspace", |c| {
        shown(c, b) && !shown(c, a)
    });

    // The fifth stage's host again: the expo drops and sends.
    replace_host(&mut p, &file, "5", 3);
    assert_eq!(hellos_in(&p, 5), 2, "a host of the fifth stage again");
    wait_for_batch(&p, 3);
    open_expo(&mut p, "declared");
    send(&mut p, (1, 0), (0, 0), 2);
    close_expo(&mut p);
    p.switch_workspace(KEY_LEFT);
    p.c.until("the first workspace shows the window sent there", |c| {
        shown(c, b) && !shown(c, a) && c.keyboard_focus() == Some(ClientSurface::Toplevel(b))
    });
    expect_dropped_corner(&mut p, b, SENT_BY);

    expect_nothing_refused(&p);
    expect_only_the_expo_drop_left_out(&p, 1);
    assert_eq!(p.missed(), 0, "the hosts answered every request in time");
    end(&mut p.s);
}

#[test]
#[ignore = "full tier (M6's C# build, built by scripts/tier3-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m6_host_follows_a_send_in_the_copy_s_expo() {
    let m6 = older_host(TIER3_CS_VAR, "scripts/tier3-subject.sh");
    let fifth = default_package_copy("nested_m6_host_follows_a_send_in_the_copy_s_expo.copy");
    assert_eq!(copy_stage(&fifth), Some(5), "the shipped host's copy");
    let mut p = session(
        Artifacts::new("nested_m6_host_follows_a_send_in_the_copy_s_expo"),
        &fifth,
        m6,
        None,
        Launch::default(),
    );
    assert_eq!(hellos_in(&p, 3), 1, "M6's host welcomed in the third stage");
    wait_for_batch(&p, 1);
    expect_sources(&p, "default", "M6's host on the copy");
    let (a, b) = two_workspaces(&mut p);

    open_expo(&mut p, "default");
    send(&mut p, (0, 0), (2, 0), 1);
    close_expo(&mut p);
    expect_the_host_shows(&mut p, 2, a, b);
    expect_dropped_corner(&mut p, a, SENT_BY);

    expect_nothing_refused(&p);
    assert_eq!(
        p.host_count(|l| l.contains(NOT_SENT)),
        0,
        "M6's host built nothing of a later stage"
    );
    assert_eq!(p.count(|l| l.contains(CUT)), 0, "no host cut");
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}
