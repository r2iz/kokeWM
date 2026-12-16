// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows' opening and closing as kokeWM animates them by default (m4-plan E1; the e2e
//! `nested_effects_open_close`). This session's configuration leaves `[animations]` at
//! Wayfire's values (the other sessions animate nothing: `sway::still_animations!`), which
//! the default package runs (M7's E4): from the declared copy a session of the C# default
//! host left in the state directory (`nested_effects_source::default_package_copy`; with no
//! host and no copy kokeWM's transitions are at once, `nested_effects_source`): a window
//! that opens zooms in over 400 ms, which kokewm draws frame after frame without a commit of
//! its client (the stats' frame lines), and ends as it is on the screen, pixel for pixel; a
//! window that goes leaves the screen as it was. And the closes' zaps leave nothing behind:
//! 200 windows opened and closed bring kokewm's census back to where it was after the first
//! ten (`nested_effects_open_close_200`, m4-plan E2).
//!
//! A missed wait for the screen is diagnosed (`recomposite`, `host_composite`). Like the
//! pattern's exact comparison, the test tolerates a host composite anomaly (a gles2 host,
//! while another GPU context has work, sometimes loses one composite of kokeWM's last frame,
//! which nothing composites again: `docs/research/evidence/gles2-black-flake/`), but only one
//! in all its waits, as `nested_debug` does.

use std::fs;
use std::time::Duration;

use crate::anomaly_log::AnomalyLog;
use crate::artifacts::Artifacts;
use crate::capture_log::CaptureLog;
use crate::deadline::poll;
use crate::headless::census;
use crate::image::{Rect, RgbImage};
use crate::nested_effects_source::default_package_copy;
use crate::nested_session::{Host, NestedSession};
use crate::pattern_window::{self, BACKGROUND, PatternWindow, shows_exactly};
use crate::recomposite::{self, AnomalyBudget};
use crate::stats_log::Outcome;
use crate::sway::HostRenderer;

/// Longer than the start's fade (600 ms) and the opening's zoom (400 ms).
const SETTLE: Duration = Duration::from_millis(1000);
const SHOW_TIMEOUT: Duration = Duration::from_secs(10);
/// The frames a 400 ms zoom draws at 60 Hz are 24; a window shown at once takes one or two.
const MIN_ZOOM_FRAMES: usize = 12;
/// The artifact that logs every capture of the screen's waits.
const CAPTURES: &str = "captures.log";

#[test]
fn nested_effects_open_close() {
    let state = default_package_copy("nested_effects_open_close.copy");
    let artifacts = Artifacts::new("nested_effects_open_close");
    let config = artifacts.path("config");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    fs::write(config.join("config.toml"), "[ime]\nenabled = false\n")
        .expect("kokewm's configuration");
    let [config, state, cache] = [config, state, artifacts.path("cache")]
        .map(|dir| dir.to_str().expect("a UTF-8 path").to_owned());
    let mut s = NestedSession::start(
        artifacts,
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &[
            "--config-dir",
            &config,
            "--state-dir",
            &state,
            "--cache-dir",
            &cache,
        ],
    );
    std::thread::sleep(SETTLE);
    let before = s.stats().len();

    let window = PatternWindow::open(&s.kokewm, 1);
    std::thread::sleep(SETTLE);

    let lines = s.stats();
    let drawn = lines[before.min(lines.len())..]
        .iter()
        .filter(|line| line.outcome == Outcome::Submitted)
        .count();
    s.artifacts
        .write("zoom-frames.txt", format!("{drawn} frames after the map\n"));
    assert!(
        drawn >= MIN_ZOOM_FRAMES,
        "the opening drew {drawn} frames, fewer than {MIN_ZOOM_FRAMES}: see {}",
        s.artifacts.dir().display()
    );
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    let mut budget = AnomalyBudget::default();
    let expected = pattern_window::expected();
    wait_for(
        &s,
        &mut captures,
        &mut budget,
        "opened",
        "the window does not end as it is",
        |screen| shows_exactly(screen, &expected, (0, 0)),
    );

    drop(window);
    let whole = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };
    wait_for(
        &s,
        &mut captures,
        &mut budget,
        "closed",
        "the window's picture stays",
        |screen| screen.count_not(BACKGROUND, whole) == 0,
    );

    s.close_from_host();
}

/// Waits until the screen passes `shows`, logging every capture as `step`. A miss leaves its
/// last capture in `<step>.ppm` and is settled with the test's `budget`
/// ([`recomposite::settle`], logged in the e2e's anomaly log): a host that ignored kokeWM's
/// write fences would miss again.
///
/// # Panics
/// With `failure` and the diagnosis, if the miss is not tolerated.
fn wait_for(
    s: &NestedSession,
    captures: &mut CaptureLog,
    budget: &mut AnomalyBudget,
    step: &str,
    failure: &str,
    shows: impl Fn(&RgbImage) -> bool + Copy,
) {
    let Err(missed) = recomposite::wait_counting(s, SHOW_TIMEOUT, captures, step, shows) else {
        return;
    };
    s.artifacts
        .write(&format!("{step}.ppm"), missed.last.to_ppm());
    let failure = format!(
        "{failure} within {SHOW_TIMEOUT:?} (the last capture's drawn pixels span {:?})",
        missed.last.bounding_box(BACKGROUND)
    );
    let anomalies = AnomalyLog::shared();
    if let Err(report) =
        recomposite::settle(s, captures, budget, &failure, &missed, shows, &anomalies)
    {
        panic!("{report}; see {}", s.artifacts.dir().display());
    }
}

/// Windows opened before the census's baseline: the pools and caches warm up (m4-plan 2.1
/// の 5).
const WARM_UP: usize = 10;
const ROUNDS: usize = 200;
/// Longer than an idle pool image lives (2 s) and the maintenance's period (1 s) after the
/// last zap (250 ms) ends.
const RETURNED: Duration = Duration::from_millis(3_500);

/// m4-plan E2: 200 windows opened at once and closed with Wayfire's zap (250 ms linear, from
/// a snapshot of the window's last contents; the heavy effects' trial markers bypassed) leave
/// kokewm's census, once the zaps ended and their images went back, where it was after the
/// first ten, kind for kind; the session ends with the exit's census check passed.
#[test]
fn nested_effects_open_close_200() {
    let state = default_package_copy("nested_effects_open_close_200.copy");
    let artifacts = Artifacts::new("nested_effects_open_close_200");
    let config = artifacts.path("config");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        "[ime]\nenabled = false\n[animations]\nopen = \"none\"\nstartup = \"none\"\n",
    )
    .expect("kokewm's configuration");
    let [config, state, cache] = [config, state, artifacts.path("cache")]
        .map(|dir| dir.to_str().expect("a UTF-8 path").to_owned());
    let mut s = NestedSession::start(
        artifacts,
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &[
            "--config-dir",
            &config,
            "--state-dir",
            &state,
            "--cache-dir",
            &cache,
            "--debug-no-trial-markers",
        ],
    );
    let mut baseline = None;
    let before = s.stats().len();
    for round in 0..ROUNDS {
        if round == WARM_UP {
            std::thread::sleep(RETURNED);
            baseline = Some(census(&s.sway, &s.kokewm));
        }
        let window = PatternWindow::open(&s.kokewm, 1);
        drop(window);
    }
    // The last window's zap draws from a snapshot of it.
    let zapping = poll(Duration::from_millis(200), Duration::from_millis(5), || {
        (census(&s.sway, &s.kokewm).get("gpu.image.snapshot") > Some(&0)).then_some(())
    });
    assert!(
        zapping.is_some(),
        "no snapshot while the last window zaps: see {}",
        s.artifacts.dir().display()
    );
    std::thread::sleep(RETURNED);
    let after = census(&s.sway, &s.kokewm);
    let baseline = baseline.expect("a baseline");
    s.artifacts.write(
        "census.txt",
        format!("after {WARM_UP}: {baseline:#?}\nafter {ROUNDS}: {after:#?}\n"),
    );
    assert_eq!(
        after,
        baseline,
        "the census after {ROUNDS} windows: see {}",
        s.artifacts.dir().display()
    );
    let lines = s.stats();
    let drawn = lines[before.min(lines.len())..]
        .iter()
        .filter(|line| line.outcome == Outcome::Submitted)
        .count();
    s.artifacts.write(
        "frames.txt",
        format!("{drawn} frames over {ROUNDS} windows\n"),
    );
    assert!(
        drawn > ROUNDS,
        "the zaps drew {drawn} frames over {ROUNDS} windows: see {}",
        s.artifacts.dir().display()
    );
    assert!(
        !s.kokewm
            .log()
            .contains("cannot copy a window's or panel's last contents"),
        "every snapshot was copied: see {}",
        s.artifacts.dir().display()
    );
    s.close_from_host();
}
