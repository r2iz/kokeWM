// SPDX-License-Identifier: GPL-3.0-or-later
//! Where kokeWM's window effects come from across its starts, as a nested session shows it
//! (m7-plan 4.8, 12 の 6, 12 の 15–16; ADR-032 decision 13; J-5683; E4): the C# default host
//! speaks the contract's fourth stage and declares the default package, whose effects run
//! config.toml's `[animations]` (Wayfire's zoom on an open here) once kokeWM's built-ins are
//! retired; kokeWM keeps them in its declared copy (`<state>/declared/last-good.bin`) for its
//! next start; with no source at all (no copy, no declared set) the transitions are at once.
//!
//! What a window's opening shows: the frames kokewm drew after its map (a zoom of 400 ms at
//! 60 Hz draws about 24, a change at once one or two) and the declared effects whose frames
//! the CPU watch counted more of than before the map (`kokectl effects status`'s windows of
//! the `cpu` pass): the default package's open effect ran on the declared path, the one the
//! copy's default tier holds standing for the zoom (its id read from the copy), not the
//! built-in zoom nor another declared effect (CX5-6).
//!
//! - `nested_last_good_restart`: a session of the default host writes the copy; the next
//!   kokewm on the same state directory, with no host, starts from it and zooms an opening
//!   window with the default package.
//! - `nested_m6_copy_first_start`: a state directory of M6's (a host of the third stage left
//!   its copy of the UI, and no declared copy): M7's first start is on the emergency path
//!   until the host of the fourth stage declares (Super+E opens nothing then, warned of once),
//!   then the default package runs, its expo opens and closes, and the copy is written beside
//!   M6's.
//! - `nested_m7_m6_m7_round_trip` (the full tier's: M6's kokewm, `scripts/tier3-subject.sh`'s
//!   build of the user's m3): the user's rollback. M7 writes its copies, M6 starts on that
//!   state directory and works (its built-in zoom, its own copy of the UI read and kept, no
//!   crash, nothing refused over and over), and M7 starts again on its declared copy.
//! - `nested_m6_m7_first_move` (the full tier's: M6's kokewm, `scripts/tier3-subject.sh`'s
//!   build of the user's m3): the user's first move, on a state directory the real M6 wrote.
//!   M6 with a host of the third stage ends by SIGTERM, leaving its copy of the UI and its
//!   close effect's trial marker; M7 with no host starts on the emergency path, reads M6's
//!   marker (quarantined for M6's build alone) and its copy of the UI; M7 with the C# default
//!   host starts on the emergency path again and runs declared after the host's first batch.
//! - `nested_m7_m6_m7_round_trip_with_the_users_policy` (the full tier's: M6's kokewm and
//!   launcher, `scripts/tier3-subject.sh`'s build of the user's m3): the same rollback with
//!   the policy M6's skel put in the user's configuration as the host, built by each build's
//!   own launcher on one state and one cache directory: M6's launcher compiles it again
//!   (M7's compiled source is not M6's), keeps M7's, and runs it; M7 then finds its own.
//! - `nested_m6_m7_first_move_with_the_users_policy` (the full tier's, as the one above): the
//!   user's first move with that policy as the host: M6 and its launcher prove it on a fresh
//!   state directory, then M7 starts on the emergency path, its launcher trusts M6's proof and
//!   compiles the source again, the default package runs declared, and M6's marker is the one
//!   thing warned of.
//! - `nested_m6_skel_policy_on_sdk4`: the policy M6's skel put in the user's configuration
//!   (pinned in `policies/m6-skel/`), built against the SDK of the fourth stage, is the user's
//!   real move: the SDK declares the default package for it, its effects run declared and
//!   Super+E opens the default package's expo.
//! - `nested_emergency_first_start`: no host and a fresh state directory: the emergency path,
//!   an opening at once, and Alt+Tab in the policy's order at once (m7-plan 4.8: no overview
//!   mode opens on the emergency path; J-6312).
//! - `nested_tier4_host_without_default_package`: a policy of the fourth stage that opts out
//!   (`WithoutDefaultPackage()`) is warned of once at most; the launcher's own policy, which
//!   runs while it builds the source, declared the default package first, so the copy holds a
//!   default tier whose effects run the policy's openings (ADR-032 decision 13; J-6260). The
//!   test waits for the copy's write of that tier, never for the WARN: whether the policy's
//!   batch comes before the write ends (a WARN) or after (none) is the build's timing (J-6310).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_policy::contract::Effect;
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use kokewm_core::testkit::client::ClientSurface;
use kokewm_core::testkit::declared_copy::default_effect_standing_for;
use kokewm_core::testkit::input_codes::{KEY_E, KEY_ESC, KEY_LEFTALT, KEY_LEFTMETA, KEY_TAB};

use crate::input_client::InputClient;
use crate::kokewm::{Launch, TIER3_BIN_VAR};
use crate::nested_input::wait_for_host_events;
use crate::nested_overview::{MARGIN, OVERVIEW_BACKGROUND};
use crate::nested_policy::{CsPolicy, CsSetup, FALLBACK, HELLO, ON_TRIAL, WINDOW};
use crate::nested_session::{EXIT_TIMEOUT, Host, NestedSession};
use crate::policy_source::{self, Build, Source};
use crate::screen;
use crate::shell_ipc::Ipc;
use crate::stats_log::Outcome;
use crate::sway::HostRenderer;

/// config.toml's animations: Wayfire's defaults, without the start's fade and the panels'.
pub(crate) const ANIMATED: &str = "\n[animations]\nstartup = \"none\"\nlayer_fade = \"none\"\n";
/// What kokewm says of the source of its effects as it starts.
const SOURCE: &str = "kokeWM's effects come from a source of its declarations";
/// kokewm's WARN of a fourth stage batch without the default package (12 の 16's (a)).
const NO_DEFAULT: &str = "the policy declares no default package and kokeWM's copy holds no \
                          default tier";
/// What kokewm says (debug) once its copy's write of a default tier ended: the default tier
/// is the copy's from then on.
const DEFAULT_TIER_HELD: &str =
    "kokeWM's copy holds a new default tier of the policy's declarations";
/// What kokewm says as a host's batch resets the declarations (the source's policy's batch
/// is the second of the session: the launcher's own policy's is the first).
const RESET: &str = "the policy host reset its declarations";
/// The decorations' and the declared copy's debug lines with the policy's (the opt-out's
/// session waits for the copy's write).
pub(crate) const SOURCE_LOG: &str = "info,kokewm_core::app::policy=debug,kokewm_core::app::ui=debug,\
                          kokewm_core::app::declared_copy=debug";
/// The declared copy and M6's copy of the UI in a state directory.
pub(crate) const DECLARED_COPY: &str = "declared/last-good.bin";
/// What kokewm says of the copy of the UI it starts on.
pub(crate) const UI_START: &str = "kokeWM starts on a stage of its copy of the policy's UI";
pub(crate) const UI_COPY: &str = "ui/last-good.bin";
/// Longer than the opening's zoom (400 ms).
const SETTLE: Duration = Duration::from_millis(1000);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);
/// A zoom of 400 ms draws about 24 frames at 60 Hz; a window shown at once one or two.
pub(crate) const MIN_ZOOM_FRAMES: usize = 12;
const MAX_AT_ONCE_FRAMES: usize = 6;
/// kokewm's WARN of an overview's config action that no declared mode answers (no copy of the
/// default package's modes yet): once a session for each action.
pub(crate) const NO_MODE: &str = "no overview mode opens for this config action";
/// How long the expo may take to open or close on the host's screen.
const SCREEN_TIMEOUT: Duration = Duration::from_secs(10);
/// What kokewm warns of a copy of the UI it does not use (M6 and M7 alike).
const UI_UNUSED: [&str; 3] = [
    "kokeWM cannot read its copy of the policy's UI",
    "kokeWM's copy of the policy's UI is not used",
    "kokeWM does not use stages of its copy of the policy's UI",
];
/// What M6 and M7 warn of a copy of the UI they cannot write.
const UI_UNWRITTEN: [&str; 2] = [
    "kokeWM writes no copy",
    "kokeWM cannot write its copy of the policy's UI",
];
/// What a kokewm logs when it refuses or cannot take something its policy sent.
pub(crate) const POLICY_WARNING: &str = " WARN kokewm_core::app::policy";
/// What kokewm logs as it cuts a policy host.
pub(crate) const CUT: &str = "cutting the policy host";
/// The most times one WARN of a session may repeat before it is a loop.
const WARN_REPEATS: usize = 2;

/// What kokewm drew after a window's map or a key: how it went.
#[derive(Debug)]
pub(crate) struct Drawn {
    /// The frames kokewm drew within [`SETTLE`] of it.
    frames: usize,
    /// The declared effects the CPU watch counted frames of (`effect <id> r<revision>`).
    declared: Vec<String>,
    /// The ids of the declared effects the CPU watch counted more frames of than before it.
    ran: Vec<u32>,
}

impl Drawn {
    /// Whether the default package's open effect `open` (the copy's default tier's effect
    /// standing for the zoom) ran on the declared path, over a zoom's frames.
    pub(crate) fn opened_by_the_default_package(&self, open: u32) -> bool {
        self.frames >= MIN_ZOOM_FRAMES && self.ran.contains(&open)
    }

    pub(crate) fn at_once(&self) -> bool {
        self.frames <= MAX_AT_ONCE_FRAMES && self.declared.is_empty()
    }
}

/// Where session `s` was before a window's map or a key: its stats' length, and the frames
/// the CPU watch counted of each declared effect's id.
struct Before {
    stats: usize,
    cpu: BTreeMap<u32, u64>,
}

/// Maps a window of `client` in session `s` once the session is quiet, and tells how it
/// opened.
pub(crate) fn opening(s: &NestedSession, client: &mut InputClient) -> Drawn {
    let before = quiet(s);
    client.map(WINDOW);
    drawn_since(s, before, "opened.txt")
}

/// The declared effects of the CPU watch's windows in session `s` (`kokectl effects status`):
/// each as it names it, with its frames.
fn cpu_windows(s: &NestedSession) -> Vec<(String, u64)> {
    let ipc = Ipc::of(s.sway.runtime_dir(), &s.kokewm);
    ipc.effects()
        .windows
        .into_iter()
        .filter(|w| w.pass == "cpu")
        .map(|w| (w.declaration, w.submissions))
        .collect()
}

/// The frames of each declared effect's id among `windows` (`effect <id> r<revision>`).
fn frames_by_id(windows: &[(String, u64)]) -> BTreeMap<u32, u64> {
    let mut frames = BTreeMap::new();
    for (declaration, submissions) in windows {
        let mut words = declaration.split_whitespace();
        if words.next() != Some("effect") {
            continue;
        }
        if let Some(id) = words.next().and_then(|id| id.parse::<u32>().ok()) {
            *frames.entry(id).or_insert(0) += submissions;
        }
    }
    frames
}

/// Waits [`SETTLE`] for session `s` to be quiet; where it is then.
fn quiet(s: &NestedSession) -> Before {
    std::thread::sleep(SETTLE);
    Before {
        stats: s.stats().len(),
        cpu: frames_by_id(&cpu_windows(s)),
    }
}

/// What session `s` drew within [`SETTLE`] after `before`: the frames, the declared effects
/// the CPU watch counted, and those it counted more of; kept in the artifact `name`.
fn drawn_since(s: &NestedSession, before: Before, name: &str) -> Drawn {
    std::thread::sleep(SETTLE);
    let lines = s.stats();
    let frames = lines[before.stats.min(lines.len())..]
        .iter()
        .filter(|line| line.outcome == Outcome::Submitted)
        .count();
    let windows = cpu_windows(s);
    let ran = frames_by_id(&windows)
        .into_iter()
        .filter(|(id, frames)| *frames > before.cpu.get(id).copied().unwrap_or(0))
        .map(|(id, _)| id)
        .collect();
    let declared = windows
        .into_iter()
        .map(|(declaration, _)| declaration)
        .collect();
    let drawn = Drawn {
        frames,
        declared,
        ran,
    };
    s.artifacts.write(name, format!("{drawn:?}\n"));
    drawn
}

/// The id of the default package's open effect: the copy's default tier's effect standing for
/// the zoom, in the state directory `state`.
pub(crate) fn default_open(state: &Path) -> u32 {
    default_effect_standing_for(state, Effect::Zoom)
        .expect("the copy's default tier holds the default package's zoom")
}

/// The source of effects kokewm's log says it started with.
pub(crate) fn started_with(s: &NestedSession) -> Option<String> {
    s.kokewm
        .log()
        .lines()
        .find(|l| l.contains(SOURCE))
        .and_then(|l| {
            l.split_once(" effects=")?
                .1
                .split_whitespace()
                .next()
                .map(|value| value.trim_matches('"').to_owned())
        })
}

/// Waits until `path` is a file.
pub(crate) fn written(path: &Path) -> bool {
    poll(WRITE_TIMEOUT, POLL, || path.is_file().then_some(())).is_some()
}

/// Ends session `s` as the user's SIGTERM does (its copy's writes finish).
pub(crate) fn end(s: &mut NestedSession) {
    s.kokewm.signal(Signal::SIGTERM);
    s.expect_exit(0, EXIT_TIMEOUT);
}

/// `artifacts`' state and cache directories as kokewm's arguments.
fn places(artifacts: &Artifacts, state: &Path) -> [String; 4] {
    let cache = artifacts.path("cache");
    [
        "--state-dir".into(),
        state.to_str().expect("a UTF-8 path").into(),
        "--cache-dir".into(),
        cache.to_str().expect("a UTF-8 path").into(),
    ]
}

/// A session of the C# default host with the state directory `state` (and `highest_version`
/// capping the stage it offers).
pub(crate) fn default_host(
    artifacts: Artifacts,
    state: &Path,
    highest_version: Option<&Path>,
) -> CsPolicy {
    default_host_on(artifacts, state, highest_version, Launch::default())
}

/// As [`default_host`], with kokewm started as `launch` says (which build).
pub(crate) fn default_host_on(
    artifacts: Artifacts,
    state: &Path,
    highest_version: Option<&Path>,
    launch: Launch,
) -> CsPolicy {
    let places = places(&artifacts, state);
    let args: Vec<&str> = places.iter().map(String::as_str).collect();
    let setup = CsSetup {
        animations: ANIMATED,
        highest_version,
        args: &args,
        launch,
        ..CsSetup::default_host()
    };
    CsPolicy::start_set_up(artifacts, &setup, |_| {})
}

/// Replaces the host of session `p` by the `n`-th one, which offers the stages up to
/// `version` (written in the host's highest-version `file` first): the host is killed, and
/// FloatingPolicy decides until the next one said hello and declared its bindings.
pub(crate) fn replace_host(p: &mut CsPolicy, file: &Path, version: &str, n: usize) {
    fs::write(file, version).expect("the next host's highest version");
    p.kill_host(n - 2);
    p.wait_for("FloatingPolicy's turn", n - 1, |l| l.contains(FALLBACK));
    p.wait_for_host(n);
}

/// The ids of the declared overview modes `kokectl effects status` tells open in session `s`,
/// and where its modes come from.
pub(crate) fn open_overviews(s: &NestedSession) -> (String, Vec<u32>) {
    let effects = Ipc::of(s.sway.runtime_dir(), &s.kokewm).effects();
    let open = (effects.overviews.iter())
        .filter(|m| m.open.is_some())
        .map(|m| m.id)
        .collect();
    (effects.overview_source, open)
}

/// Whether `screen` shows the overview's background at the expo's margin.
fn expo_drawn(screen: &crate::image::RgbImage) -> bool {
    screen.pixel(MARGIN.0, MARGIN.1) == OVERVIEW_BACKGROUND
}

/// Presses Super+E (the `expo` config action) in session `s`.
pub(crate) fn super_e(s: &mut NestedSession) {
    s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_E])
        .expect("Super+E");
}

/// Before any declaration of overview modes (M7's first start on M6's state directory): Super+E
/// opens nothing (no mode is told open, the expo is not drawn) and kokewm warns of the `expo`
/// action once; a second press warns no more.
pub(crate) fn expect_no_expo_yet(p: &mut CsPolicy) {
    super_e(&mut p.s);
    p.wait_for("the WARN of the expo no mode answers", 1, |l| {
        l.contains(NO_MODE) && l.contains("expo")
    });
    std::thread::sleep(SETTLE);
    let (from, open) = open_overviews(&p.s);
    assert!(
        open.is_empty(),
        "no overview mode opens before the declaration (modes from {from}): {open:?}"
    );
    let screen = screen::capture(&p.s.sway);
    if expo_drawn(&screen) {
        p.s.artifacts.write("no-expo-yet.ppm", screen.to_ppm());
        panic!("the expo is drawn before the declaration");
    }
    super_e(&mut p.s);
    std::thread::sleep(SETTLE);
    assert_eq!(p.count(|l| l.contains(NO_MODE)), 1, "warned once a session");
}

/// Super+E opens the default package's expo (its declared mode 1, told open and drawn on the
/// host's screen), and Escape closes it.
fn expect_expo_opens_and_closes(s: &mut NestedSession) {
    expect_expo_from(s, "declared");
}

/// As [`expect_expo_opens_and_closes`], the modes coming `from` where `kokectl effects status`
/// says (`declared`, or `default`: the copy's default tier).
pub(crate) fn expect_expo_from(s: &mut NestedSession, from: &str) {
    super_e(s);
    let open = poll(SCREEN_TIMEOUT, POLL, || {
        let (told, open) = open_overviews(s);
        (told == from && open == [1]).then_some(())
    });
    assert!(
        open.is_some(),
        "the default package's expo is not told open: {:?}",
        open_overviews(s)
    );
    let effects = Ipc::of(s.sway.runtime_dir(), &s.kokewm).effects();
    assert!(
        effects
            .overviews
            .iter()
            .any(|m| m.id == 1 && m.default_package),
        "mode 1 is the default package's: {:?}",
        effects.overviews
    );
    let drawn = screen::wait_until(&s.sway, SCREEN_TIMEOUT, expo_drawn);
    if let Err(last) = &drawn {
        s.artifacts.write("expo.ppm", last.to_ppm());
    }
    assert!(
        drawn.is_ok(),
        "the expo is drawn: see {}",
        s.artifacts.dir().display()
    );
    s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    let closed = poll(SCREEN_TIMEOUT, POLL, || {
        open_overviews(s).1.is_empty().then_some(())
    });
    assert!(closed.is_some(), "Escape closes the expo");
    let gone = screen::wait_until(&s.sway, SCREEN_TIMEOUT, |screen| !expo_drawn(screen));
    if let Err(last) = &gone {
        s.artifacts.write("expo-closed.ppm", last.to_ppm());
    }
    assert!(
        gone.is_ok(),
        "the expo is gone: see {}",
        s.artifacts.dir().display()
    );
}

/// A state directory holding the declared copy a session of the C# default host wrote (its
/// default package), in the artifacts of `name`: a later session runs config.toml's effects
/// through the copy's default package with no host (`nested_effects`).
pub(crate) fn default_package_copy(name: &str) -> std::path::PathBuf {
    let artifacts = Artifacts::new(name);
    let state = artifacts.path("state");
    let mut p = default_host(artifacts, &state, None);
    assert!(written(&state.join(DECLARED_COPY)), "the declared copy");
    end(&mut p.s);
    state
}

/// A session with no policy host, of the state directory `state`.
fn without_host(artifacts: Artifacts, state: &Path) -> (NestedSession, InputClient) {
    without_host_on(artifacts, state, Launch::default())
}

/// As [`without_host`], with kokewm started as `launch` says (which build).
pub(crate) fn without_host_on(
    artifacts: Artifacts,
    state: &Path,
    launch: Launch,
) -> (NestedSession, InputClient) {
    let config = artifacts.path("config");
    fs::create_dir_all(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        format!("[ime]\nenabled = false\n\n[xwayland]\nenabled = false\n{ANIMATED}"),
    )
    .expect("kokewm's configuration");
    let places = places(&artifacts, state);
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let mut args = vec!["--config-dir", config.as_str()];
    args.extend(places.iter().map(String::as_str));
    let s = NestedSession::start_with(
        artifacts,
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &args,
        launch,
    );
    let c = InputClient::connect(&s.kokewm);
    (s, c)
}

#[test]
fn nested_last_good_restart() {
    let artifacts = Artifacts::new("nested_last_good_restart");
    let state = artifacts.path("state");
    let mut p = default_host(artifacts, &state, None);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=5")),
        1,
        "the default host speaks the fourth stage"
    );
    let opened = opening(&p.s, &mut p.c);
    assert!(written(&state.join(DECLARED_COPY)), "the declared copy");
    let open = default_open(&state);
    assert!(
        opened.opened_by_the_default_package(open),
        "{open}: {opened:?}"
    );
    end(&mut p.s);
    drop(p);

    let (s, mut c) = without_host(Artifacts::new("nested_last_good_restart.next"), &state);
    assert_eq!(
        started_with(&s).as_deref(),
        Some("declared"),
        "the copy's tiers"
    );
    let opened = opening(&s, &mut c);
    assert!(
        opened.opened_by_the_default_package(open),
        "the copy's default package with no host, {open}: {opened:?}"
    );
}

#[test]
fn nested_m6_copy_first_start() {
    let artifacts = Artifacts::new("nested_m6_copy_first_start");
    let state = artifacts.path("state");
    let stage3 = artifacts.path("highest-version");
    fs::write(&stage3, "3").expect("the host's highest stage");
    let mut p = default_host(artifacts, &state, Some(&stage3));
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=3")),
        1,
        "a host of the third stage, as M6's"
    );
    assert!(written(&state.join(UI_COPY)), "M6's copy of the UI");
    end(&mut p.s);
    drop(p);
    // M6 writes no declared copy (M7's of a third stage host would hold no default tier).
    let declared = state.join(DECLARED_COPY);
    if declared.exists() {
        fs::remove_dir_all(declared.parent().expect("its directory")).expect("M6's state alone");
    }

    // The first host offers the third stage alone, so that the session is held before any
    // declaration of the fourth (the second or so a host of the fourth takes to declare at a
    // first start): then the fourth stage's host replaces it.
    let mut p = default_host(
        Artifacts::new("nested_m6_copy_first_start.next"),
        &state,
        Some(&stage3),
    );
    assert_eq!(
        started_with(&p.s).as_deref(),
        Some("emergency"),
        "M6's state directory holds no declared copy"
    );
    assert!(
        p.s.kokewm
            .log()
            .lines()
            .any(|l| l.contains(UI_START) && l.contains(" stage=now")),
        "the decorations start from M6's copy of the UI"
    );
    expect_no_expo_yet(&mut p);
    replace_host(&mut p, &stage3, "4", 2);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=4")),
        1
    );
    let opened = opening(&p.s, &mut p.c);
    assert!(written(&state.join(DECLARED_COPY)), "the declared copy");
    let open = default_open(&state);
    assert!(
        opened.opened_by_the_default_package(open),
        "{open}: {opened:?}"
    );
    expect_expo_opens_and_closes(&mut p.s);
    assert_eq!(
        p.count(|l| l.contains(NO_MODE)),
        1,
        "no WARN once the modes are declared"
    );
    assert!(state.join(UI_COPY).is_file(), "M6's copy stays beside it");
    end(&mut p.s);
}

/// A file's identity: its inode and modification time (a copy written anew is a new file,
/// renamed over the old one).
fn identity(path: &Path) -> (u64, i64, i64) {
    let meta = fs::metadata(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    (meta.ino(), meta.mtime(), meta.mtime_nsec())
}

/// The frames session `s` drew within [`SETTLE`] of a window's map once it was quiet, read
/// from its frame lines alone (an M6 kokewm's IPC is not asked).
pub(crate) fn frames_of_an_opening(s: &NestedSession, client: &mut InputClient) -> usize {
    std::thread::sleep(SETTLE);
    let before = s.stats().len();
    client.map(WINDOW);
    std::thread::sleep(SETTLE);
    let lines = s.stats();
    lines[before.min(lines.len())..]
        .iter()
        .filter(|line| line.outcome == Outcome::Submitted)
        .count()
}

/// The lines of session `s`'s log that warn its copy of the UI is not used.
pub(crate) fn ui_copy_unused(s: &NestedSession) -> Vec<String> {
    s.kokewm
        .log()
        .lines()
        .filter(|l| UI_UNUSED.iter().any(|unused| l.contains(unused)))
        .map(str::to_owned)
        .collect()
}

/// The WARNs of session `s`'s log that came more than [`WARN_REPEATS`] times (the message
/// and its fields, without the time), with their counts: what a loop of refusals leaves.
pub(crate) fn repeated_warnings(s: &NestedSession) -> Vec<(String, usize)> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for line in s.kokewm.log().lines() {
        if let Some((_, warning)) = line.split_once(" WARN ") {
            *seen.entry(warning.to_owned()).or_insert(0) += 1;
        }
    }
    seen.into_iter()
        .filter(|(_, n)| *n > WARN_REPEATS)
        .collect()
}

/// M6's kokewm (`scripts/tier3-subject.sh`'s build, which check-gpu.sh names): its launch.
pub(crate) fn m6_kokewm() -> Launch {
    let bin = std::env::var_os(TIER3_BIN_VAR).unwrap_or_else(|| {
        panic!("{TIER3_BIN_VAR} is not set: run e2e through scripts/check-gpu.sh --tier full")
    });
    assert!(
        Path::new(&bin).is_file(),
        "{} is not built: run scripts/tier3-subject.sh",
        Path::new(&bin).display()
    );
    Launch {
        bin_var: TIER3_BIN_VAR,
        ..Launch::default()
    }
}

/// The user's rollback from M7 to M6 and back (m7-plan chapter 6's F; the scout plan's 1.3):
/// 1. M7 with the C# default host on a fresh state directory zooms an opening with the default
///    package and writes its declared copy and M6's copy of the UI (stage 3 messages alone).
/// 2. M6's kokewm (the user's m3) starts on that state directory with a host of the third
///    stage, as M6's own host is (the C# default host held to it): it starts from the copy of
///    the UI M7 wrote and warns of none of it, zooms an opening with its built-in effect, finds
///    its host's UI in that copy (its writer writes only what differs: the file stays as M7
///    wrote it, and no WARN says the copy is not written), cuts no host and refuses nothing of
///    its host's, repeats no WARN (no loop), exits 0 with its exit checks passed, and leaves
///    M7's declared copy as it was.
/// 3. M7 again, with no host: it starts on its declared copy (stage 4: the default package's
///    zoom runs an opening) and on the copy of the UI M6 wrote, unwarned.
///
/// Each SIGTERM end closes the open windows, which puts the close effect (zap) on trial for
/// the first time with that build, never drawn: M7's orderly end removes that marker (the
/// user's question B5 as its recommendation settles it: J-7562 widened by J-7657), while M6's
/// (the user's m3, never changed) leaves it, so that the next start quarantines M6's build's
/// zap. No assertion here depends on it.
#[test]
#[ignore = "full tier (M6's kokewm, built by scripts/tier3-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m7_m6_m7_round_trip() {
    let m6 = m6_kokewm();
    let artifacts = Artifacts::new("nested_m7_m6_m7_round_trip");
    let state = artifacts.path("state");
    let mut p = default_host(artifacts, &state, None);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=5")),
        1
    );
    let opened = opening(&p.s, &mut p.c);
    assert!(written(&state.join(DECLARED_COPY)), "M7's declared copy");
    let open = default_open(&state);
    assert!(
        opened.opened_by_the_default_package(open),
        "{open}: {opened:?}"
    );
    assert!(written(&state.join(UI_COPY)), "M7's copy of the UI for M6");
    end(&mut p.s);
    drop(p);
    let declared = fs::read(state.join(DECLARED_COPY)).expect("M7's declared copy");
    let ui_of_m7 = identity(&state.join(UI_COPY));

    let artifacts = Artifacts::new("nested_m7_m6_m7_round_trip.m6");
    let stage3 = artifacts.path("highest-version");
    fs::write(&stage3, "3").expect("the host's highest stage");
    let mut p = default_host_on(artifacts, &state, Some(&stage3), m6);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=3")),
        1,
        "M6 welcomes a host of the third stage"
    );
    assert!(
        p.count(|l| l.contains(UI_START) && l.contains(" stage=now")) == 1,
        "M6 starts from the copy of the UI M7 wrote"
    );
    assert_eq!(ui_copy_unused(&p.s), Vec::<String>::new());
    let frames = frames_of_an_opening(&p.s, &mut p.c);
    assert!(
        frames >= MIN_ZOOM_FRAMES,
        "M6's built-in zoom draws the opening: {frames} frames"
    );
    // The host's batch came before the opening and the copy's second of batching has passed:
    // M6's writer writes only what differs from the file, and its host's UI of the third stage
    // is the one M7 kept for it.
    std::thread::sleep(SETTLE);
    assert_eq!(
        identity(&state.join(UI_COPY)),
        ui_of_m7,
        "M6 finds its host's UI in the copy M7 wrote: nothing new to write"
    );
    let unwritten: Vec<String> = (p.s.kokewm.log().lines())
        .filter(|l| UI_UNWRITTEN.iter().any(|unwritten| l.contains(unwritten)))
        .map(str::to_owned)
        .collect();
    assert!(unwritten.is_empty(), "M6's writer works: {unwritten:#?}");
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
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    let warned: Vec<String> =
        p.s.kokewm
            .log()
            .lines()
            .filter(|l| l.contains(POLICY_WARNING))
            .map(str::to_owned)
            .collect();
    assert!(warned.is_empty(), "M6 took all its host sent: {warned:#?}");
    assert_eq!(repeated_warnings(&p.s), Vec::new(), "no WARN over and over");
    end(&mut p.s);
    drop(p);
    assert_eq!(
        fs::read(state.join(DECLARED_COPY)).expect("the declared copy"),
        declared,
        "M6 leaves M7's declared copy as it was"
    );

    let (mut s, mut c) = without_host(Artifacts::new("nested_m7_m6_m7_round_trip.m7"), &state);
    assert_eq!(
        started_with(&s).as_deref(),
        Some("declared"),
        "M7 starts on its declared copy"
    );
    assert!(
        s.kokewm.log().lines().any(|l| l.contains(UI_START)),
        "and on the copy of the UI M6 wrote"
    );
    assert_eq!(ui_copy_unused(&s), Vec::<String>::new());
    let opened = opening(&s, &mut c);
    assert!(
        opened.opened_by_the_default_package(open),
        "the declared copy's default package with no host, {open}: {opened:?}"
    );
    end(&mut s);
}

/// What kokewm logs (WARN) of a trial marker an earlier session left.
const TRIAL_LEFT: &str = "a trial did not end (the session ended during it)";
/// What kokewm logs (info) of the build its trial markers are of.
const TRIAL_BUILD: &str = "the heavy effects' trial markers are kept";
/// The trial directory's records, which are no markers.
const TRIAL_RECORDS: [&str; 2] = ["proven", "quarantined"];

/// The value of the field `field` (`field="value"`) of `line`.
fn field<'a>(line: &'a str, field: &str) -> Option<&'a str> {
    let (_, rest) = line.split_once(&format!(" {field}=\""))?;
    rest.split_once('"').map(|(value, _)| value)
}

/// The build the trial markers of session `s` are of, as its log says.
fn trial_build(s: &NestedSession) -> String {
    let log = s.kokewm.log();
    let line = (log.lines())
        .find(|l| l.contains(TRIAL_BUILD))
        .unwrap_or_else(|| panic!("no line {TRIAL_BUILD:?}"));
    field(line, "build")
        .unwrap_or_else(|| panic!("no build in {line:?}"))
        .to_owned()
}

/// The trial markers in the state directory `state` (its records left out).
fn trial_markers(state: &Path) -> BTreeSet<String> {
    let Ok(entries) = fs::read_dir(state.join("trial")) else {
        return BTreeSet::new();
    };
    entries
        .map(|e| {
            e.expect("an entry of trial/")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| !TRIAL_RECORDS.contains(&name.as_str()))
        .collect()
}

/// What kokewm warns of in every nested session of the e2e: no PipeWire to cast to.
const NO_PIPEWIRE: &str = "no PipeWire is named";

/// The WARNs and ERRORs of session `s`'s log but those `expected` holds a part of.
fn unexpected_warnings(s: &NestedSession, expected: &[&str]) -> Vec<String> {
    (s.kokewm.log().lines())
        .filter(|l| {
            (l.contains(" WARN ") || l.contains(" ERROR "))
                && !expected.iter().any(|e| l.contains(e))
        })
        .map(str::to_owned)
        .collect()
}

/// The `(effect, build)` of each WARN of session `s` of a trial an earlier session left.
fn trials_left(s: &NestedSession) -> Vec<(String, String)> {
    (s.kokewm.log().lines())
        .filter(|l| l.contains(" WARN ") && l.contains(TRIAL_LEFT))
        .map(|l| {
            let of = |name| field(l, name).unwrap_or_default().to_owned();
            (of("effect"), of("build"))
        })
        .collect()
}

/// The user's first move (AU-T-8), on a state directory the real M6 wrote:
/// 1. M6's kokewm (the user's m3) with a host of the third stage (the C# default host held to
///    it), on a fresh state directory: its built-in zoom draws an opening, it writes its copy
///    of the UI and no declared copy, and its SIGTERM end closes the window, which leaves its
///    close effect's trial marker (the user's m3 keeps it; J-7562, J-7881).
/// 2. M7 with no host: the emergency path (no declared copy), an opening at once, the
///    decorations from M6's copy of the UI unwarned; it reads M6's marker (one WARN, of M6's
///    build: the quarantine holds for M6's build alone) and removes it, and warns of nothing
///    else (but the e2e's missing PipeWire) nor logs an ERROR.
/// 3. M7 with the C# default host: the emergency path again (a session without a host
///    declares nothing to copy) until the host's first batch, then the declared set; the
///    default package zooms an opening and the declared copy is written; it warns of nothing
///    and logs no ERROR (no trial is left over from the session before, whose orderly end
///    removed its unused marker; nothing of the host's is refused) until its end.
#[test]
#[ignore = "full tier (M6's kokewm, built by scripts/tier3-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m6_m7_first_move() {
    let m6 = m6_kokewm();
    let artifacts = Artifacts::new("nested_m6_m7_first_move");
    let state = artifacts.path("state");
    let stage3 = artifacts.path("highest-version");
    fs::write(&stage3, "3").expect("the host's highest stage");
    let mut p = default_host_on(artifacts, &state, Some(&stage3), m6);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=3")),
        1,
        "M6 welcomes a host of the third stage"
    );
    let frames = frames_of_an_opening(&p.s, &mut p.c);
    assert!(
        frames >= MIN_ZOOM_FRAMES,
        "M6's built-in zoom draws the opening: {frames} frames"
    );
    assert!(written(&state.join(UI_COPY)), "M6's copy of the UI");
    let m6_build = trial_build(&p.s);
    end(&mut p.s);
    drop(p);
    assert!(
        !state.join(DECLARED_COPY).exists(),
        "M6 writes no declared copy"
    );
    let left = trial_markers(&state);
    assert!(
        left.contains("zap"),
        "M6's SIGTERM end leaves its close effect's marker: {left:?}"
    );

    let (mut s, mut c) = without_host(Artifacts::new("nested_m6_m7_first_move.m7"), &state);
    assert_eq!(
        started_with(&s).as_deref(),
        Some("emergency"),
        "M6's state directory holds no declared copy"
    );
    assert!(
        (s.kokewm.log().lines()).any(|l| l.contains(UI_START) && l.contains(" stage=now")),
        "the decorations start from M6's copy of the UI"
    );
    assert_eq!(ui_copy_unused(&s), Vec::<String>::new());
    let m7_build = trial_build(&s);
    assert_ne!(m7_build, m6_build, "M7's markers are of its own build");
    let read: Vec<(String, String)> = left
        .iter()
        .map(|effect| (effect.clone(), m6_build.clone()))
        .collect();
    assert_eq!(trials_left(&s), read, "M7 reads each of M6's markers once");
    assert_eq!(trial_markers(&state), BTreeSet::new(), "and removes them");
    let quarantined =
        fs::read_to_string(state.join("trial/quarantined")).expect("the quarantine's record");
    assert!(
        quarantined.lines().any(|l| l == format!("zap {m6_build}")),
        "the zap is quarantined for M6's build: {quarantined:?}"
    );
    assert!(
        !quarantined.contains(&m7_build),
        "and not for M7's: {quarantined:?}"
    );
    let opened = opening(&s, &mut c);
    assert!(opened.at_once(), "the emergency path's opening: {opened:?}");
    assert_eq!(
        unexpected_warnings(&s, &[NO_PIPEWIRE, TRIAL_LEFT]),
        Vec::<String>::new(),
        "M7 warns of M6's markers alone"
    );
    end(&mut s);
    drop((s, c));
    assert_eq!(
        trial_markers(&state),
        BTreeSet::new(),
        "M7's orderly end removes its unused marker"
    );

    let mut p = default_host(Artifacts::new("nested_m6_m7_first_move.host"), &state, None);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=5")),
        1
    );
    assert_eq!(
        started_with(&p.s).as_deref(),
        Some("emergency"),
        "a session without a host wrote no declared copy"
    );
    let declared = poll(WRITE_TIMEOUT, POLL, || {
        let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
        (effects.source == "declared").then_some(())
    });
    assert!(declared.is_some(), "declared after the host's first batch");
    let opened = opening(&p.s, &mut p.c);
    assert!(written(&state.join(DECLARED_COPY)), "the declared copy");
    let open = default_open(&state);
    assert!(
        opened.opened_by_the_default_package(open),
        "{open}: {opened:?}"
    );
    assert_eq!(
        unexpected_warnings(&p.s, &[NO_PIPEWIRE]),
        Vec::<String>::new(),
        "no trial left over, nothing of the host's refused"
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}

#[test]
fn nested_emergency_first_start() {
    let artifacts = Artifacts::new("nested_emergency_first_start");
    let state = artifacts.path("state");
    let (mut s, mut c) = without_host(artifacts, &state);
    assert_eq!(started_with(&s).as_deref(), Some("emergency"));
    let before = quiet(&s);
    let first = c.map(WINDOW);
    let opened = drawn_since(&s, before, "opened.txt");
    assert!(opened.at_once(), "the emergency path's opening: {opened:?}");

    // m7-plan 4.8 and 7: Alt+Tab is the policy's (FloatingPolicy's cycle, front to back), at
    // once: no overview mode (the switcher) opens on the emergency path (J-6312). Alt stays
    // held until the first window has the keyboard: the policy's cycle activates it as Tab
    // goes down, whereas the switcher would choose it only once Alt is let go (J-6362).
    let second = c.map(WINDOW);
    c.until("the second window has the keyboard", |client| {
        client.keyboard_focus() == Some(ClientSurface::Toplevel(second))
    });
    s.sway.add_input_devices();
    wait_for_host_events(&s, &[("wl_keyboard", "enter", 1)]);
    let before = quiet(&s);
    s.sway.input().key(KEY_LEFTALT, true).expect("Alt down");
    s.sway.input().key_combo(&[KEY_TAB]).expect("Tab");
    c.until(
        "Alt+Tab gives the first window the keyboard while Alt is held",
        |client| client.keyboard_focus() == Some(ClientSurface::Toplevel(first)),
    );
    s.sway.input().key(KEY_LEFTALT, false).expect("Alt up");
    let switched = drawn_since(&s, before, "alt-tab.txt");
    assert!(
        switched.at_once(),
        "the emergency path's Alt+Tab: {switched:?}"
    );
    assert!(!state.join(DECLARED_COPY).exists(), "nothing to copy");
    end(&mut s);
}

/// A policy of the fourth stage that opts out of the default package: the default decoration,
/// no effect.
const WITHOUT_DEFAULT_PACKAGE: &str = r#"// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;

namespace Koke.Policy.E2e;

public static class WithoutDefaults
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        var policy = new PolicyBuilder(context).Place(Placement.Cascade()).WithoutDefaultPackage();
        if (context.ProtocolVersion >= 3)
            policy.Decorate(new DefaultDecoration());
        return policy.Build();
    }
}
"#;

#[test]
fn nested_tier4_host_without_default_package() {
    let artifacts = Artifacts::new("nested_tier4_host_without_default_package");
    let source = artifacts.path("WithoutDefaults.cs");
    fs::write(&source, WITHOUT_DEFAULT_PACKAGE).expect("the policy's source");
    let setup = Source {
        files: &[("WithoutDefaults.cs", &source)],
        state: None,
        cache: None,
        animations: ANIMATED,
        args: &[],
    };
    let (mut p, state) = policy_source::start_logging(artifacts, &setup, SOURCE_LOG);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=5")),
        1
    );
    assert_eq!(started_with(&p.s).as_deref(), Some("emergency"));
    p.wait_for("the policy's batch after the launcher's own", 1, |l| {
        l.contains(RESET) && l.contains(" resets=2")
    });
    // The write of the launcher's own policy's default package (J-6310). Should the source's
    // batch come within the copy's second of batching, the write keeps the default tier that
    // second saw (J-6365 (a), the user's question B1 as its recommendation settles it).
    p.wait_for(
        "the copy's write of the launcher's own policy's default package",
        1,
        |l| l.contains(DEFAULT_TIER_HELD),
    );
    assert!(state.join(DECLARED_COPY).is_file(), "the declared copy");
    let open = default_open(&state);
    let opened = opening(&p.s, &mut p.c);
    assert!(
        opened.opened_by_the_default_package(open),
        "the copy's default tier, {open}: {opened:?}"
    );
    assert!(
        p.count(|l| l.contains(NO_DEFAULT)) <= 1,
        "warned once at most (none when the copy's write ended before the policy's batch)"
    );
    end(&mut p.s);
}

/// The files of the policy M6's skel put in the user's configuration directory (`policy/` of
/// the user's m3's `data/skel`), pinned in `policies/m6-skel/`.
pub(crate) const M6_SKEL_POLICY: [&str; 2] = ["Default.cs", "Policy.csproj"];

/// The pinned file `name` of M6's skel's policy.
pub(crate) fn m6_skel_policy(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/e2e/policies/m6-skel/policy")
        .join(name)
}

/// The user's real move (m7-plan chapter 6's F; the scout plan's 1.4): the policy M6's skel
/// copied into the user's configuration, unchanged, is built by M7's launcher against the
/// SDK of the fourth stage and runs as the host. Its batch (the second, after the launcher's
/// own) declares the default package, which the SDK adds for a policy that does not opt out:
/// the effects and the overview modes come from the declared set (`effects status`: four
/// modes of the default package), kokewm warns of no missing default package, an opening runs
/// the default package's zoom on the declared path, and Super+E opens the default package's
/// expo, which Escape closes.
#[test]
fn nested_m6_skel_policy_on_sdk4() {
    let artifacts = Artifacts::new("nested_m6_skel_policy_on_sdk4");
    let paths = M6_SKEL_POLICY.map(m6_skel_policy);
    let files: Vec<(&str, &Path)> = M6_SKEL_POLICY
        .iter()
        .copied()
        .zip(paths.iter().map(PathBuf::as_path))
        .collect();
    let setup = Source {
        files: &files,
        state: None,
        cache: None,
        animations: ANIMATED,
        args: &[],
    };
    let (mut p, state) = policy_source::start_logging(artifacts, &setup, SOURCE_LOG);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=5")),
        1
    );
    p.wait_for("the skel's batch after the launcher's own", 1, |l| {
        l.contains(RESET) && l.contains(" resets=2")
    });
    let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
    assert_eq!(
        effects.source, "declared",
        "the effects are the skel's batch's"
    );
    assert_eq!(effects.overview_source, "declared");
    let defaults = effects
        .overviews
        .iter()
        .filter(|m| m.default_package)
        .count();
    assert_eq!(
        defaults, 4,
        "the default package's modes: {:?}",
        effects.overviews
    );
    assert!(written(&state.join(DECLARED_COPY)), "the declared copy");
    let open = default_open(&state);
    let opened = opening(&p.s, &mut p.c);
    assert!(
        opened.opened_by_the_default_package(open),
        "the default package's zoom, {open}: {opened:?}"
    );
    expect_expo_opens_and_closes(&mut p.s);
    assert_eq!(
        p.count(|l| l.contains(NO_DEFAULT)),
        0,
        "the default package is declared"
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}

/// The variable that names M6's C# build (`scripts/tier3-subject.sh`'s: the user's m3's
/// `policy/` and `data/`, its launcher built in place), which check-gpu.sh passes.
const TIER3_CS_VAR: &str = "KOKEWM_E2E_TIER3_CS";
/// M6's launcher in its C# build.
const M6_LAUNCHER: &str = "policy/Koke.Policy.Launcher/bin/Debug/net10.0/Koke.Policy.Launcher.dll";
/// What a launcher (M6's and M7's alike) logs when it cannot build, load or keep running the
/// policy's source, or runs its built-in policy in its stead.
const HOST_TROUBLE: [&str; 9] = [
    "failed",
    "cannot",
    "does not compile",
    "does not load",
    "threw",
    "put aside",
    "runs alone",
    "takes over",
    "no targeting pack",
];

/// M6's build of a policy's source: its kokewm, its launcher and its data directory, as the
/// user's m3 installed them.
fn m6_build() -> Build {
    let launch = m6_kokewm();
    let cs = std::env::var_os(TIER3_CS_VAR).unwrap_or_else(|| {
        panic!("{TIER3_CS_VAR} is not set: run e2e through scripts/check-gpu.sh --tier full")
    });
    let cs = PathBuf::from(cs);
    let launcher = cs.join(M6_LAUNCHER);
    assert!(
        launcher.is_file(),
        "{} is not built: run scripts/tier3-subject.sh",
        launcher.display()
    );
    Build {
        launch,
        launcher,
        data: cs.join("data"),
    }
}

/// What a launcher logs as the source on trial proves itself (its markers say so from then).
pub(crate) const LAST_GOOD: &str = "is the last good one";

/// Whether a launcher's line says a generation of the source runs (on trial or not).
pub(crate) fn source_runs(line: &str) -> bool {
    line.contains("generation") && (line.ends_with(" runs") || line.ends_with(ON_TRIAL))
}

/// Asserts that the launcher of session `p` runs the source as the last good one (`whose`
/// markers said so), never on trial.
pub(crate) fn expect_trusted(p: &CsPolicy, whose: &str) {
    assert_eq!(
        (
            p.host_count(|l| l.contains("generation") && l.ends_with(" runs")),
            p.host_count(|l| l.ends_with(ON_TRIAL))
        ),
        (1, 0),
        "the launcher runs the source as the last good one of {whose} markers"
    );
}

/// The keys of the compiled sources in the launchers' cache below `cache` (kokewm's cache
/// directory): one entry for each source and each build that compiled it.
pub(crate) fn compiled(cache: &Path) -> BTreeSet<String> {
    let Ok(entries) = fs::read_dir(cache.join("policy")) else {
        return BTreeSet::new();
    };
    entries
        .map(|entry| entry.expect("an entry of the cache"))
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect()
}

/// The lines of the host's output in session `p` that tell of trouble with the source.
pub(crate) fn host_trouble(p: &CsPolicy) -> usize {
    p.host_count(|l| HOST_TROUBLE.iter().any(|trouble| l.contains(trouble)))
}

/// The user's rollback with their own policy (J-7661): the policy M6's skel copied into the
/// user's configuration, unchanged, is the host of every session, each built by its own
/// kokeWM's launcher, on one state and one cache directory.
/// 1. M7 and its launcher build it against the SDK of the fourth stage: the default package
///    zooms an opening, the source proves itself on trial (the launcher's markers hold it as
///    the last good one, as after a day's use), and the declared copy, the copy of the UI and
///    its compiled source are written.
/// 2. M6's kokewm and launcher (the user's m3) on those directories: the launcher compiles
///    the source again against M6's SDK (M7's compiled source is under a key of M7's build)
///    and keeps M7's, reads M7's markers and runs the source as the last good one (not on
///    trial) as a host of the third stage, M6 starts from the copy of the UI unwarned, its
///    built-in zoom draws an opening, the launcher tells of no trouble, no host is cut or
///    started again, nothing of the host's is refused, no WARN repeats, it exits 0, and M7's
///    declared copy is left as it was.
/// 3. M7 again with its launcher: it starts on its declared copy, finds its own compiled
///    source (nothing compiled anew) and runs it as the last good one, and the default
///    package zooms an opening.
///
/// As in `nested_m7_m6_m7_round_trip`, M6's SIGTERM end leaves its zap's trial marker, so
/// that the last start quarantines M6's build's zap; no assertion depends on it.
#[test]
#[ignore = "full tier (M6's kokewm and launcher, built by scripts/tier3-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m7_m6_m7_round_trip_with_the_users_policy() {
    let m6 = m6_build();
    let artifacts = Artifacts::new("nested_m7_m6_m7_round_trip_with_the_users_policy");
    let state = artifacts.path("state");
    let cache = artifacts.path("cache");
    let paths = M6_SKEL_POLICY.map(m6_skel_policy);
    let files: Vec<(&str, &Path)> = M6_SKEL_POLICY
        .iter()
        .copied()
        .zip(paths.iter().map(PathBuf::as_path))
        .collect();
    let setup = Source {
        files: &files,
        state: Some(&state),
        cache: Some(&cache),
        animations: ANIMATED,
        args: &[],
    };

    let (mut p, _) = policy_source::start_logging(artifacts, &setup, SOURCE_LOG);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=5")),
        1
    );
    p.wait_for("the skel's batch after the launcher's own", 1, |l| {
        l.contains(RESET) && l.contains(" resets=2")
    });
    assert!(written(&state.join(DECLARED_COPY)), "M7's declared copy");
    let open = default_open(&state);
    let opened = opening(&p.s, &mut p.c);
    assert!(
        opened.opened_by_the_default_package(open),
        "{open}: {opened:?}"
    );
    assert!(written(&state.join(UI_COPY)), "M7's copy of the UI for M6");
    p.wait_for_host_line("the source's proof", 1, |l| l.contains(LAST_GOOD));
    assert_eq!(
        host_trouble(&p),
        0,
        "M7's launcher builds the skel's policy"
    );
    end(&mut p.s);
    drop(p);
    let declared = fs::read(state.join(DECLARED_COPY)).expect("M7's declared copy");
    let of_m7 = compiled(&cache);
    assert_eq!(of_m7.len(), 1, "M7 compiled the source once: {of_m7:?}");

    let artifacts = Artifacts::new("nested_m7_m6_m7_round_trip_with_the_users_policy.m6");
    let (mut p, _) = policy_source::start_on(artifacts, &setup, SOURCE_LOG, &m6, source_runs);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=3")),
        1,
        "M6 welcomes its launcher, a host of the third stage"
    );
    expect_trusted(&p, "M7's");
    let both = compiled(&cache);
    assert!(
        both.len() == 2 && both.is_superset(&of_m7),
        "M6's launcher compiles the source again and keeps M7's: {both:?}"
    );
    assert_eq!(
        p.count(|l| l.contains(UI_START)),
        1,
        "M6 starts from the copy of the UI M7 wrote"
    );
    assert_eq!(ui_copy_unused(&p.s), Vec::<String>::new());
    let frames = frames_of_an_opening(&p.s, &mut p.c);
    assert!(
        frames >= MIN_ZOOM_FRAMES,
        "M6's built-in zoom draws the opening: {frames} frames"
    );
    std::thread::sleep(SETTLE);
    let unwritten: Vec<String> = (p.s.kokewm.log().lines())
        .filter(|l| UI_UNWRITTEN.iter().any(|unwritten| l.contains(unwritten)))
        .map(str::to_owned)
        .collect();
    assert!(unwritten.is_empty(), "M6's writer works: {unwritten:#?}");
    assert_eq!(
        host_trouble(&p),
        0,
        "M6's launcher builds and runs the source"
    );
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
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    let warned: Vec<String> =
        p.s.kokewm
            .log()
            .lines()
            .filter(|l| l.contains(POLICY_WARNING))
            .map(str::to_owned)
            .collect();
    assert!(warned.is_empty(), "M6 took all its host sent: {warned:#?}");
    assert_eq!(repeated_warnings(&p.s), Vec::new(), "no WARN over and over");
    end(&mut p.s);
    drop(p);
    assert_eq!(
        fs::read(state.join(DECLARED_COPY)).expect("the declared copy"),
        declared,
        "M6 leaves M7's declared copy as it was"
    );

    let artifacts = Artifacts::new("nested_m7_m6_m7_round_trip_with_the_users_policy.m7");
    let (mut p, _) = policy_source::start_on(
        artifacts,
        &setup,
        SOURCE_LOG,
        &Build::this_tree(),
        source_runs,
    );
    assert_eq!(
        started_with(&p.s).as_deref(),
        Some("declared"),
        "M7 starts on its declared copy"
    );
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=5")),
        1
    );
    assert_eq!(
        compiled(&cache),
        both,
        "M7's launcher finds its own compiled source"
    );
    expect_trusted(&p, "its own and M6's");
    let opened = opening(&p.s, &mut p.c);
    assert!(
        opened.opened_by_the_default_package(open),
        "the default package, {open}: {opened:?}"
    );
    assert_eq!(host_trouble(&p), 0, "M7's launcher runs the source again");
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}

/// The user's first move with their own policy (the S12 move; AU-T-8 and J-7661 together):
/// the policy M6's skel copied into the user's configuration, unchanged, is the host of both
/// sessions, each built by its own kokeWM's launcher, on one fresh state and cache directory.
/// 1. M6's kokewm and launcher (the user's m3): the launcher compiles the source against M6's
///    SDK and runs it on trial as a host of the third stage, M6's built-in zoom draws an
///    opening, and the source proves itself (the launcher's markers hold it as the last good
///    one, as after the user's days on m3); the SIGTERM end leaves M6's zap trial marker.
/// 2. M7 and its launcher on what M6 left: kokewm starts on the emergency path (M6 wrote no
///    declared copy), the launcher runs the source as the last good one of M6's markers (not
///    on trial) and compiles it again under M7's key beside M6's, the SDK of the fourth stage
///    declares the default package (declared after the skel's batch, the declared copy
///    written), its zoom runs an opening, M6's marker is read once (one WARN, of M6's build),
///    and nothing else is warned of or logged as an ERROR (but the e2e's missing PipeWire),
///    refused, or told of as trouble by the launcher.
#[test]
#[ignore = "full tier (M6's kokewm and launcher, built by scripts/tier3-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m6_m7_first_move_with_the_users_policy() {
    let m6 = m6_build();
    let artifacts = Artifacts::new("nested_m6_m7_first_move_with_the_users_policy");
    let state = artifacts.path("state");
    let cache = artifacts.path("cache");
    let paths = M6_SKEL_POLICY.map(m6_skel_policy);
    let files: Vec<(&str, &Path)> = M6_SKEL_POLICY
        .iter()
        .copied()
        .zip(paths.iter().map(PathBuf::as_path))
        .collect();
    let setup = Source {
        files: &files,
        state: Some(&state),
        cache: Some(&cache),
        animations: ANIMATED,
        args: &[],
    };

    let (mut p, _) = policy_source::start_on(artifacts, &setup, SOURCE_LOG, &m6, source_runs);
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=3")),
        1,
        "M6 welcomes its launcher, a host of the third stage"
    );
    let frames = frames_of_an_opening(&p.s, &mut p.c);
    assert!(
        frames >= MIN_ZOOM_FRAMES,
        "M6's built-in zoom draws the opening: {frames} frames"
    );
    p.wait_for_host_line("the source's proof on M6", 1, |l| l.contains(LAST_GOOD));
    assert_eq!(
        host_trouble(&p),
        0,
        "M6's launcher builds the skel's policy"
    );
    let m6_build = trial_build(&p.s);
    end(&mut p.s);
    drop(p);
    let of_m6 = compiled(&cache);
    assert_eq!(of_m6.len(), 1, "M6 compiled the source once: {of_m6:?}");
    assert!(
        !state.join(DECLARED_COPY).exists(),
        "M6 writes no declared copy"
    );
    let left = trial_markers(&state);
    assert!(
        left.contains("zap"),
        "M6's SIGTERM end leaves its close effect's marker: {left:?}"
    );

    let artifacts = Artifacts::new("nested_m6_m7_first_move_with_the_users_policy.m7");
    let (mut p, _) = policy_source::start_on(
        artifacts,
        &setup,
        SOURCE_LOG,
        &Build::this_tree(),
        source_runs,
    );
    assert_eq!(
        started_with(&p.s).as_deref(),
        Some("emergency"),
        "M6's state directory holds no declared copy"
    );
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=5")),
        1
    );
    expect_trusted(&p, "M6's");
    let both = compiled(&cache);
    assert!(
        both.len() == 2 && both.is_superset(&of_m6),
        "M7's launcher compiles the source again and keeps M6's: {both:?}"
    );
    let declared = poll(WRITE_TIMEOUT, POLL, || {
        let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
        (effects.source == "declared").then_some(())
    });
    assert!(declared.is_some(), "declared after the skel's batch");
    let opened = opening(&p.s, &mut p.c);
    assert!(written(&state.join(DECLARED_COPY)), "M7's declared copy");
    let open = default_open(&state);
    assert!(
        opened.opened_by_the_default_package(open),
        "the default package, {open}: {opened:?}"
    );
    let read: Vec<(String, String)> = left
        .iter()
        .map(|effect| (effect.clone(), m6_build.clone()))
        .collect();
    assert_eq!(
        trials_left(&p.s),
        read,
        "M7 reads each of M6's markers once"
    );
    assert_eq!(
        unexpected_warnings(&p.s, &[NO_PIPEWIRE, TRIAL_LEFT]),
        Vec::<String>::new(),
        "M7 warns of M6's markers alone"
    );
    assert_eq!(
        p.count(|l| l.contains(POLICY_WARNING)),
        0,
        "nothing of the host's refused"
    );
    assert_eq!(
        host_trouble(&p),
        0,
        "M7's launcher builds and runs the source"
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}
