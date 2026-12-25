// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's rollbacks from M8 (m8-stage5-freeze 6.2's (v), (v') and (vi); m8-plan chapter
//! 7; J-8443): M8, an older build and M8 again on one state directory (and one cache
//! directory for the launchers). The older builds are M7 (`scripts/tier4-subject.sh`'s build of
//! the user's installed m7) and M6 (`scripts/tier3-subject.sh`'s of the user's m3), each with
//! its own kokewm and, for a policy's source, its own launcher.
//!
//! - `nested_m8_m7_m8_round_trip` ((v), the full tier's) and `nested_m8_m6_m8_round_trip`
//!   ((vi), the full tier's): the copies. M8 runs the text shadow sample
//!   (`policy/samples/ui-text-shadow`) as the user's source: its title glows, and kokewm writes
//!   a declared copy of the fifth stage (the SDK's default package, whose expo drops: J-8680)
//!   and a copy of the UI that keeps the title's text shadow (`UiStyle`'s field of the fifth
//!   stage in the copy of the third: m8-stage5-freeze 3). The older build starts on that state
//!   directory with no host: M7 refuses the declared copy whole (one WARN) and starts on the
//!   emergency path, M6 does not read it; both start from the copy of the UI unwarned (they
//!   skip the field they do not know), draw the sample's bar without the glow, repeat no WARN,
//!   exit 0 and leave both copies as they were. M8 again, with no host, starts on its own
//!   declared copy and on the copy of the UI, whose title glows again.
//! - `nested_m8_m7_m8_round_trip_with_the_users_policy` ((v'), the full tier's; the form of M7's
//!   `nested_m7_m6_m7_round_trip_with_the_users_policy`, J-7661): the policy M6's skel put in
//!   the user's configuration (`policies/m6-skel/`, an old API's source) is the host of each
//!   session, built by each build's own launcher on one state and one cache directory. M8
//!   writes a declared copy of the fifth stage; M7's launcher trusts M8's markers, compiles the
//!   source again and keeps M8's compiled one; M7 refuses the copy once, starts on the emergency
//!   path and writes a copy of the fourth stage after its host's batch; M8 starts on that copy,
//!   finds its own compiled source and writes the fifth stage's copy again. The same rollback
//!   to M6 is `nested_effects_source::nested_m7_m6_m7_round_trip_with_the_users_policy`, whose
//!   "M7" is the kokewm under test.
//! - `nested_m8_m7_m8_round_trip_with_an_sdk5_source` ((v')'s second half, the full tier's): a
//!   source that uses SDK 5's API (the text shadow sample) and proved itself on M8 does not
//!   compile against M7's SDK: M7's launcher says so once and runs its built-in default policy
//!   (the default package, no glow); back on M8 the launcher runs the source's compiled image
//!   at once as the last good one, and the title glows again. A source changed to SDK 5's API
//!   that has not proved itself leaves the last good one running on M7, as any save that does
//!   not compile does (the launcher's L1 `TheLauncherBuildsEachSaveAndSaysHowItFares`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kokewm_core::testkit::client::{ClientToplevel, DecorationMode};

use crate::artifacts::Artifacts;
use crate::image::RgbImage;
use crate::input_client::InputClient;
use crate::kokewm::Launch;
use crate::nested_effects_source::{
    ANIMATED, CUT, DECLARED_COPY, LAST_GOOD, M6_SKEL_POLICY, POLICY_WARNING, SOURCE_LOG, UI_COPY,
    UI_START, compiled, end, expect_trusted, host_trouble, m6_kokewm, m6_skel_policy, opening,
    repeated_warnings, source_runs, started_with, ui_copy_unused, without_host_on, written,
};
use crate::nested_policy::{CsPolicy, FALLBACK, HELLO, expect_ui_taken, shown};
use crate::nested_session::NestedSession;
use crate::nested_stages_tier4::{RESET, expect_sources, hellos_in};
use crate::nested_stages_tier5::{BAR_PIXELS, bar, everywhere, glow, m7_build, stage_open};
use crate::policy_source::{self, Build, Source, repository_file};
use crate::screen;
use crate::sway::STILL_ANIMATIONS;

/// The text shadow sample, from the repository's root.
const SAMPLE: &str = "policy/samples/ui-text-shadow/UiTextShadow.cs";
/// The test window's size, title (of the bundled test fonts) and app id.
const DECORATED: (i32, i32) = (400, 300);
const TITLE: &str = "kokeWM text shadows";
const APP_ID: &str = "kokewm-e2e-shadow";
/// Where the host's pointer goes, off the window: the sample mixes the glow toward gold while
/// the pointer is on the title.
const AWAY: (f64, f64) = (1700.0, 900.0);
/// How many pixels of the sample's glow a title shows at the least.
const GLOWING: usize = 100;
/// How many white pixels of the window's buffer show at the least (it has 120,000).
const CLIENT_PIXELS: usize = 60_000;
/// What M7 warns of a declared copy it does not use, and the reason of one of the fifth stage
/// (its `FormatError::Stage`).
const COPY_NOT_USED: &str = "kokeWM's copy of the policy's declarations is not used";
const OF_THE_FIFTH: &str = "stage 5";
/// What a launcher logs of a source that does not compile against its SDK.
const DOES_NOT_COMPILE: &str = "does not compile";
const SCREEN_TIMEOUT: Duration = Duration::from_secs(10);
/// Longer than the copies' second of batching.
const SETTLE: Duration = Duration::from_millis(1500);

/// The build a rollback from M8 goes to.
#[derive(Copy, Clone, Debug)]
enum Older {
    M7,
    M6,
}

impl Older {
    /// Its sessions' artifacts' suffix.
    fn name(self) -> &'static str {
        match self {
            Self::M7 => "m7",
            Self::M6 => "m6",
        }
    }

    /// Its kokewm.
    fn launch(self) -> Launch {
        match self {
            Self::M7 => crate::nested_stages_tier5::m7_kokewm(),
            Self::M6 => m6_kokewm(),
        }
    }

    /// How many times it warns of M8's declared copy of the fifth stage: M7 refuses it whole,
    /// M6 reads no declared copy.
    fn copy_warnings(self) -> usize {
        match self {
            Self::M7 => 1,
            Self::M6 => 0,
        }
    }

    /// Where it says its effects start without the copy: M7 on the emergency path; M6 has no
    /// declared effects and says nothing.
    fn start(self) -> Option<&'static str> {
        match self {
            Self::M7 => Some("emergency"),
            Self::M6 => None,
        }
    }
}

/// The text shadow sample as the user's source, on the state directory `state` and the cache
/// directory `cache`.
fn sample_source<'a>(
    files: &'a [(&'a str, &'a Path)],
    state: &'a Path,
    cache: &'a Path,
) -> Source<'a> {
    Source {
        files,
        state: Some(state),
        cache: Some(cache),
        animations: STILL_ANIMATIONS,
        args: &[],
    }
}

/// Maps a window of `client` in a server-side decoration, titled.
fn decorated(client: &mut InputClient) -> ClientToplevel {
    let window = client.map_with(DECORATED, |c, t| {
        c.decorate(t, Some(DecorationMode::Server))
            .expect("kokewm offers xdg-decoration");
        c.set_title(t, TITLE).expect("a title");
        c.set_app_id(t, APP_ID).expect("an app id");
    });
    client.until("the window shows", |c| shown(c, window));
    window
}

/// [`decorated`] in the session of a host, the host's pointer then moved away from the window
/// (a session with no host has no input devices, and the copy of the UI holds no mix).
fn decorated_by_the_host(p: &mut CsPolicy) -> ClientToplevel {
    let window = decorated(&mut p.c);
    p.s.sway
        .input()
        .pointer_at(AWAY.0, AWAY.1)
        .expect("a motion");
    window
}

/// The sample's bar, focused ([`bar`]) or not (#34383CE0 over black).
fn sample_bar(rgb: [u8; 3]) -> bool {
    let [r, g, b] = rgb;
    bar(rgb) || ((40..=52).contains(&r) && (44..=56).contains(&g) && (48..=60).contains(&b))
}

/// Waits until the host's screen of session `s` shows the window's buffer and, with
/// `the_sample`, the sample's bar, its title glowing or not as `glows` says, keeping the last
/// capture as `<name>.ppm` if it does not.
fn expect_title(s: &NestedSession, what: &str, name: &str, the_sample: bool, glows: bool) {
    let shows = |image: &RgbImage| {
        let all = everywhere(image);
        let lit = image.count_where(all, glow);
        image.count_where(all, |p| p == [255; 3]) >= CLIENT_PIXELS
            && (!the_sample || image.count_where(all, sample_bar) >= BAR_PIXELS)
            && if glows { lit >= GLOWING } else { lit == 0 }
    };
    if let Err(last) = screen::wait_until(&s.sway, SCREEN_TIMEOUT, shows) {
        s.artifacts.write(&format!("{name}.ppm"), last.to_ppm());
        panic!("{what}: see {}", s.artifacts.dir().display());
    }
}

/// The lines of session `s`'s log that `matches`.
fn count(s: &NestedSession, matches: impl Fn(&str) -> bool) -> usize {
    s.kokewm.log().lines().filter(|l| matches(l)).count()
}

/// The sample's session on M8 as the user starts it (its launcher, the state and cache
/// directories of `source`): the sample's title glows, the source proves itself, and kokewm
/// writes its declared copy (of the fifth stage) and its copy of the UI. Ends the session.
fn m8_runs_the_sample(artifacts: Artifacts, source: &Source<'_>, state: &Path) {
    let (mut p, _) = policy_source::start_logging(artifacts, source, SOURCE_LOG);
    assert_eq!(
        hellos_in(&p, 7),
        1,
        "the current launcher negotiates the seventh stage"
    );
    decorated_by_the_host(&mut p);
    expect_title(
        &p.s,
        "M8 draws the sample's title glowing",
        "m8-sample",
        true,
        true,
    );
    p.wait_for_host_line("the source's proof", 1, |l| l.contains(LAST_GOOD));
    assert!(written(&state.join(DECLARED_COPY)), "M8's declared copy");
    assert!(written(&state.join(UI_COPY)), "M8's copy of the UI");
    stage_open(
        state,
        5,
        "M8's copy of the default package, whose expo drops, is of the fifth stage",
    );
    assert_eq!(
        host_trouble(&p),
        0,
        "M8's launcher builds and runs the sample"
    );
    expect_ui_taken(&p);
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}

/// M8 → `older` → M8 of the copies (the module's first item).
fn copies_round_trip(name: &str, older: Older) {
    let launch = older.launch();
    let artifacts = Artifacts::new(name);
    let state = artifacts.path("state");
    let cache = artifacts.path("cache");
    let sample = repository_file(SAMPLE);
    let files = [("UiTextShadow.cs", sample.as_path())];
    m8_runs_the_sample(artifacts, &sample_source(&files, &state, &cache), &state);
    let declared = fs::read(state.join(DECLARED_COPY)).expect("M8's declared copy");
    let ui = fs::read(state.join(UI_COPY)).expect("M8's copy of the UI");

    let artifacts = Artifacts::new(&format!("{name}.{}", older.name()));
    let (mut s, mut c) = without_host_on(artifacts, &state, launch);
    assert_eq!(
        count(&s, |l| l.contains(COPY_NOT_USED)
            && l.contains(OF_THE_FIFTH)),
        older.copy_warnings(),
        "{older:?} and M8's declared copy of the fifth stage"
    );
    assert_eq!(
        started_with(&s).as_deref(),
        older.start(),
        "{older:?}'s start"
    );
    assert_eq!(
        count(&s, |l| l.contains(UI_START)),
        1,
        "{older:?} starts from M8's copy of the UI"
    );
    assert_eq!(ui_copy_unused(&s), Vec::<String>::new());
    decorated(&mut c);
    expect_title(
        &s,
        "the copy's bar without the glow",
        "older-copy",
        true,
        false,
    );
    std::thread::sleep(SETTLE);
    assert_eq!(repeated_warnings(&s), Vec::new(), "no WARN over and over");
    end(&mut s);
    drop(s);
    assert_eq!(
        fs::read(state.join(DECLARED_COPY)).expect("the declared copy"),
        declared,
        "{older:?} leaves M8's declared copy as it was"
    );
    assert_eq!(
        fs::read(state.join(UI_COPY)).expect("the copy of the UI"),
        ui,
        "{older:?} leaves M8's copy of the UI as it was"
    );

    let artifacts = Artifacts::new(&format!("{name}.m8"));
    let (mut s, mut c) = without_host_on(artifacts, &state, Launch::default());
    assert_eq!(
        started_with(&s).as_deref(),
        Some("declared"),
        "M8 starts on its own declared copy"
    );
    assert_eq!(count(&s, |l| l.contains(COPY_NOT_USED)), 0);
    assert_eq!(count(&s, |l| l.contains(UI_START)), 1);
    assert_eq!(ui_copy_unused(&s), Vec::<String>::new());
    decorated(&mut c);
    expect_title(&s, "the copy's title glows again", "m8-copy", true, true);
    end(&mut s);
}

#[test]
#[ignore = "full tier (M7's kokewm, built by scripts/tier4-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m8_m7_m8_round_trip() {
    copies_round_trip("nested_m8_m7_m8_round_trip", Older::M7);
}

#[test]
#[ignore = "full tier (M6's kokewm, built by scripts/tier3-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m8_m6_m8_round_trip() {
    copies_round_trip("nested_m8_m6_m8_round_trip", Older::M6);
}

/// Asserts that session `p` (of a build's own launcher) cut no host, started none again,
/// left nothing to FloatingPolicy, missed no request, warned of nothing its host sent and
/// repeated no WARN.
fn expect_a_quiet_host(p: &CsPolicy, whose: &str) {
    assert_eq!(p.count(|l| l.contains(HELLO)), 1, "{whose}: one host");
    assert_eq!(p.count(|l| l.contains(CUT)), 0, "{whose}: no host cut");
    assert_eq!(
        p.count(|l| l.contains(FALLBACK)),
        0,
        "{whose}: FloatingPolicy never decides"
    );
    assert_eq!(p.missed(), 0, "{whose}: every request answered in time");
    let warned: Vec<String> = (p.s.kokewm.log().lines())
        .filter(|l| l.contains(POLICY_WARNING))
        .map(str::to_owned)
        .collect();
    assert!(
        warned.is_empty(),
        "{whose} took all its host sent: {warned:#?}"
    );
    assert_eq!(
        repeated_warnings(&p.s),
        Vec::new(),
        "{whose}: no WARN over and over"
    );
}

#[test]
#[ignore = "full tier (M7's kokewm and launcher, built by scripts/tier4-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m8_m7_m8_round_trip_with_the_users_policy() {
    let m7 = m7_build();
    let name = "nested_m8_m7_m8_round_trip_with_the_users_policy";
    let artifacts = Artifacts::new(name);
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
        hellos_in(&p, 7),
        1,
        "the current launcher negotiates the seventh stage"
    );
    p.wait_for("the skel's batch after the launcher's own", 1, |l| {
        l.contains(RESET) && l.contains(" resets=2")
    });
    assert!(written(&state.join(DECLARED_COPY)), "M8's declared copy");
    let open = stage_open(
        &state,
        5,
        "M8's copy of the default package, whose expo drops, is of the fifth stage",
    );
    let opened = opening(&p.s, &mut p.c);
    assert!(
        opened.opened_by_the_default_package(open),
        "{open}: {opened:?}"
    );
    assert!(written(&state.join(UI_COPY)), "M8's copy of the UI");
    p.wait_for_host_line("the source's proof", 1, |l| l.contains(LAST_GOOD));
    assert_eq!(
        host_trouble(&p),
        0,
        "M8's launcher builds the skel's policy"
    );
    end(&mut p.s);
    drop(p);
    let of_m8 = compiled(&cache);
    assert_eq!(of_m8.len(), 1, "M8 compiled the source once: {of_m8:?}");

    let artifacts = Artifacts::new(&format!("{name}.m7"));
    let (mut p, _) = policy_source::start_on(artifacts, &setup, SOURCE_LOG, &m7, source_runs);
    assert_eq!(
        hellos_in(&p, 4),
        1,
        "M7 welcomes its launcher in the fourth stage"
    );
    expect_trusted(&p, "M8's");
    let both = compiled(&cache);
    assert!(
        both.len() == 2 && both.is_superset(&of_m8),
        "M7's launcher compiles the source again and keeps M8's: {both:?}"
    );
    assert_eq!(
        p.count(|l| l.contains(COPY_NOT_USED) && l.contains(OF_THE_FIFTH)),
        1,
        "M7 refuses M8's declared copy of the fifth stage once"
    );
    assert_eq!(
        started_with(&p.s).as_deref(),
        Some("emergency"),
        "M7 starts on the emergency path"
    );
    assert_eq!(
        p.count(|l| l.contains(UI_START)),
        1,
        "M7 starts from M8's copy of the UI"
    );
    assert_eq!(ui_copy_unused(&p.s), Vec::<String>::new());
    let open = stage_open(
        &state,
        4,
        "M7's copy after its host's batch is of the fourth stage",
    );
    let opened = opening(&p.s, &mut p.c);
    assert!(
        opened.opened_by_the_default_package(open),
        "M7's default package, {open}: {opened:?}"
    );
    assert_eq!(
        host_trouble(&p),
        0,
        "M7's launcher builds and runs the source"
    );
    expect_a_quiet_host(&p, "M7");
    end(&mut p.s);
    drop(p);

    let artifacts = Artifacts::new(&format!("{name}.m8"));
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
        "M8 starts on M7's copy of the fourth stage"
    );
    assert_eq!(p.count(|l| l.contains(COPY_NOT_USED)), 0);
    assert_eq!(hellos_in(&p, 7), 1);
    assert_eq!(
        compiled(&cache),
        both,
        "M8's launcher finds its own compiled source"
    );
    expect_trusted(&p, "its own and M7's");
    let open = stage_open(
        &state,
        5,
        "M8's copy after its host's batch is of the fifth stage",
    );
    let opened = opening(&p.s, &mut p.c);
    assert!(
        opened.opened_by_the_default_package(open),
        "the default package, {open}: {opened:?}"
    );
    assert_eq!(host_trouble(&p), 0, "M8's launcher runs the source again");
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}

#[test]
#[ignore = "full tier (M7's kokewm and launcher, built by scripts/tier4-subject.sh): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_m8_m7_m8_round_trip_with_an_sdk5_source() {
    let m7 = m7_build();
    let name = "nested_m8_m7_m8_round_trip_with_an_sdk5_source";
    let artifacts = Artifacts::new(name);
    let state = artifacts.path("state");
    let cache = artifacts.path("cache");
    let sample = repository_file(SAMPLE);
    let files = [("UiTextShadow.cs", sample.as_path())];
    let source = sample_source(&files, &state, &cache);
    m8_runs_the_sample(artifacts, &source, &state);
    let of_m8 = compiled(&cache);
    assert_eq!(of_m8.len(), 1, "M8 compiled the sample once: {of_m8:?}");

    let artifacts = Artifacts::new(&format!("{name}.m7"));
    let (mut p, _) = policy_source::start_on(artifacts, &source, SOURCE_LOG, &m7, |l| {
        l.contains(DOES_NOT_COMPILE)
    });
    assert_eq!(
        hellos_in(&p, 4),
        1,
        "M7 welcomes its launcher in the fourth stage"
    );
    assert_eq!(
        p.host_count(|l| l.contains(DOES_NOT_COMPILE)),
        1,
        "M7's launcher says once that the sample does not compile against its SDK"
    );
    assert_eq!(
        p.host_count(source_runs),
        0,
        "no generation of the sample runs on M7"
    );
    expect_sources(&p, "declared", "M7's built-in default policy");
    decorated_by_the_host(&mut p);
    expect_title(
        &p.s,
        "M7's built-in policy decorates the window without the glow",
        "m7-built-in",
        false,
        false,
    );
    assert_eq!(
        p.count(|l| l.contains(COPY_NOT_USED) && l.contains(OF_THE_FIFTH)),
        1,
        "M7 refuses M8's declared copy of the fifth stage once"
    );
    expect_a_quiet_host(&p, "M7");
    end(&mut p.s);
    drop(p);
    let after_m7 = compiled(&cache);
    assert!(
        after_m7.is_superset(&of_m8),
        "M7 leaves M8's compiled sample: {after_m7:?}"
    );

    let artifacts = Artifacts::new(&format!("{name}.m8"));
    let (mut p, _) = policy_source::start_on(
        artifacts,
        &source,
        SOURCE_LOG,
        &Build::this_tree(),
        source_runs,
    );
    assert_eq!(hellos_in(&p, 7), 1);
    expect_trusted(&p, "its own");
    assert_eq!(
        compiled(&cache),
        after_m7,
        "M8's launcher compiles nothing anew: it finds the sample's compiled image"
    );
    decorated_by_the_host(&mut p);
    expect_title(
        &p.s,
        "the sample's title glows again",
        "m8-again",
        true,
        true,
    );
    assert_eq!(host_trouble(&p), 0, "M8's launcher runs the sample again");
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    end(&mut p.s);
}
