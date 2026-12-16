// SPDX-License-Identifier: GPL-3.0-or-later
//! M1b G4: kokeWM's `--debug-*` drawing flags in a nested session, with either host
//! renderer.
//!
//! - `--debug-invert` over the pattern window shows what the CPU makes of the screen
//!   beneath the rectangle, pixel for pixel: every pixel inverted, kokeWM's black clear
//!   colour white. When the window changes under the rectangle, the rectangle shows the new
//!   picture inverted once: kokeWM captured it again, and never inverted its own output.
//! - `--debug-gpu-delay 25` holds every frame back on the GPU: each one goes to the host
//!   unfinished, with its write fence pending, and the host, which waits for that fence,
//!   shows the pattern exactly. That the flag holds the frames back is not seen from here
//!   (a frame without the delay usually goes unfinished too): kokewm-core's
//!   `app::nested::gpu_tests::a_gpu_delay_holds_every_frame_back` shows it.
//!
//! A missed wait is diagnosed (`recomposite`, `host_composite`). Like the pattern's exact
//! comparison, a test tolerates a host composite anomaly (a gles2 host sometimes loses part
//! of one composite, even one of the two triangles it draws kokeWM's buffer with:
//! `docs/research/evidence/gles2-black-flake/`), but only one in all its waits: a host
//! that ignored the write fences would miss every step after a change.

use std::fs;
use std::time::Duration;

use crate::anomaly_log::AnomalyLog;
use crate::artifacts::Artifacts;
use crate::capture_log::CaptureLog;
use crate::commit_trace;
use crate::image::{Rect, RgbImage};
use crate::nested_session::{Host, NestedSession};
use crate::pattern_window::{BACKGROUND, PatternWindow, shows_exactly};
use crate::recomposite::{self, ANOMALY_MARKER, AnomalyBudget, Missed, SECOND_ANOMALY};
use crate::screen;
use crate::sway::HostRenderer;

/// How long each picture may take to appear.
const SHOW_TIMEOUT: Duration = Duration::from_secs(10);
/// The artifact that logs every capture.
const CAPTURES: &str = "captures.log";
/// The `--debug-invert` rectangle (output pixels at scale 1): over part of the corner
/// that `PatternWindow::damage_corner` rewrites, and past the window's right and bottom
/// edges onto kokeWM's clear colour.
const INVERT: Rect = Rect {
    x: 4,
    y: 4,
    w: 64,
    h: 48,
};
/// [`INVERT`] as the flag's value.
const INVERT_ARG: &str = "4,4,64,48";
/// `--debug-gpu-delay`, in milliseconds.
const GPU_DELAY_MS: &str = "25";

#[test]
fn nested_debug_invert_gles2() {
    invert("nested_debug_invert_gles2", HostRenderer::Gles2);
}

#[test]
fn nested_debug_invert_vulkan() {
    invert("nested_debug_invert_vulkan", HostRenderer::Vulkan);
}

#[test]
fn nested_debug_gpu_delay_gles2() {
    gpu_delay("nested_debug_gpu_delay_gles2", HostRenderer::Gles2);
}

#[test]
fn nested_debug_gpu_delay_vulkan() {
    gpu_delay("nested_debug_gpu_delay_vulkan", HostRenderer::Vulkan);
}

/// The diagnosis of a missed wait, on a session whose screen shows the window with every
/// frame held back on the GPU, so that each went to the host with its write fence pending:
/// a blank capture stands for the miss. The recomposite shows the window with no kokewm
/// commit since, a host composite anomaly: the test tolerates the first (marked, logged,
/// sway's own bit depth again), and fails at the second.
#[test]
fn nested_debug_diagnosis_vulkan() {
    let test = "nested_debug_diagnosis_vulkan";
    let host = Host::full_hd(HostRenderer::Vulkan, 1.0);
    let args = ["--debug-gpu-delay", GPU_DELAY_MS];
    let mut s = NestedSession::start(Artifacts::new(test), host, &args);
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    let window = PatternWindow::open(&s.kokewm, 1);
    let expected = window.picture();
    wait_for(
        &s,
        &mut captures,
        &mut AnomalyBudget::default(),
        "window",
        &expected,
    );

    let mut budget = AnomalyBudget::default();
    let anomalies = AnomalyLog::at(s.artifacts.path("anomalies.log"));
    let logged = || fs::read_to_string(anomalies.path()).unwrap_or_default();
    let blank = RgbImage::from_fn(1920, 1080, |_, _| BACKGROUND);
    let missed = Missed {
        last: blank.clone(),
        commits_before: s.buffer_commits(),
    };
    let first = settle(
        &s,
        &mut captures,
        &mut budget,
        "first",
        &expected,
        &missed,
        &anomalies,
    );
    assert_eq!(first, Ok(()), "the first anomaly is tolerated");
    let marker = fs::read_to_string(s.artifacts.path(ANOMALY_MARKER)).unwrap_or_default();
    assert!(
        marker.starts_with("first: the screen does not show")
            && marker.contains("; a host composite anomaly"),
        "the marker: {marker:?}"
    );
    assert!(
        logged().lines().count() == 1 && logged().contains(&format!(" {test}: first: ")),
        "the anomaly log: {:?}",
        logged()
    );
    let shows = |screen: &RgbImage| shows_exactly(screen, &expected, (0, 0));
    let restored = screen::wait_logged(&s.sway, SHOW_TIMEOUT, &mut captures, "restored", shows);
    assert!(restored.is_ok(), "the window at sway's own bit depth again");

    let missed = Missed {
        last: blank,
        commits_before: s.buffer_commits(),
    };
    let second = settle(
        &s,
        &mut captures,
        &mut budget,
        "second",
        &expected,
        &missed,
        &anomalies,
    );
    let report = second.expect_err("a second anomaly fails the test");
    assert!(
        report.starts_with("second: ")
            && report.contains("; a host composite anomaly")
            && report.ends_with(SECOND_ANOMALY),
        "{report}"
    );
    assert_eq!(logged().lines().count(), 1, "only the first is logged");
    recomposite::restore(&s);
    s.assert_implicit_sync_kept();
    s.close_from_host();
    s.assert_acks_in_order();
}

/// The inverted rectangle over kokeWM's clear colour alone, then over the pattern window,
/// then twice over a corner the window changes (inverted, then back).
fn invert(test: &str, renderer: HostRenderer) {
    let host = Host::full_hd(renderer, 1.0);
    let mut s = NestedSession::start(Artifacts::new(test), host, &["--debug-invert", INVERT_ARG]);
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    let mut budget = AnomalyBudget::default();
    let nothing = RgbImage::from_fn(0, 0, |_, _| BACKGROUND);
    let clear = inverted(&nothing, INVERT);
    wait_for(&s, &mut captures, &mut budget, "clear", &clear);

    let mut window = PatternWindow::open(&s.kokewm, 1);
    let mut expected = inverted(&window.picture(), INVERT);
    wait_for(&s, &mut captures, &mut budget, "window", &expected);
    for step in ["corner", "corner-again"] {
        window.damage_corner();
        let shown = std::mem::replace(&mut expected, inverted(&window.picture(), INVERT));
        assert_ne!(
            shown, expected,
            "{step}: the change is seen under the rectangle"
        );
        wait_for(&s, &mut captures, &mut budget, step, &expected);
    }
    s.assert_implicit_sync_kept();
    s.close_from_host();
    s.assert_acks_in_order();
}

/// The pattern window, then a changed corner, with every frame held back on the GPU: the
/// screen shows each exactly, and every frame went to the host unfinished with its write
/// fence pending.
fn gpu_delay(test: &str, renderer: HostRenderer) {
    let host = Host::full_hd(renderer, 1.0);
    let args = ["--debug-gpu-delay", GPU_DELAY_MS];
    let mut s = NestedSession::start(Artifacts::new(test), host, &args);
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    let mut budget = AnomalyBudget::default();
    let mut window = PatternWindow::open(&s.kokewm, 1);
    wait_for(&s, &mut captures, &mut budget, "window", &window.picture());
    window.damage_corner();
    wait_for(&s, &mut captures, &mut budget, "corner", &window.picture());

    let commits = commit_trace::buffer_commits(&s.kokewm.log());
    let not_waited_for: Vec<_> = commits
        .iter()
        .filter(|c| !c.is_some_and(|c| c.left_the_host_waiting()))
        .collect();
    assert!(
        commits.len() >= 2 && not_waited_for.is_empty(),
        "of {} buffer commits, these did not go to the host unfinished with their write \
         fence pending: {not_waited_for:?}; see {}",
        commits.len(),
        s.artifacts.dir().display()
    );
    s.close_from_host();
    s.assert_acks_in_order();
}

/// Waits until the screen shows `expected` at the origin, pixel for pixel, and nothing
/// else, logging every capture as `step`. A miss is settled ([`settle`]) within the test's
/// `budget`, logged in the e2e's anomaly log.
///
/// # Panics
/// If it does not within [`SHOW_TIMEOUT`] and the miss is not tolerated, with the report.
fn wait_for(
    s: &NestedSession,
    captures: &mut CaptureLog,
    budget: &mut AnomalyBudget,
    step: &str,
    expected: &RgbImage,
) {
    let shows = |screen: &RgbImage| shows_exactly(screen, expected, (0, 0));
    let Err(missed) = recomposite::wait_counting(s, SHOW_TIMEOUT, captures, step, shows) else {
        return;
    };
    let anomalies = AnomalyLog::shared();
    if let Err(report) = settle(s, captures, budget, step, expected, &missed, &anomalies) {
        panic!("{report}; see {}", s.artifacts.dir().display());
    }
}

/// Settles the `missed` wait of `step` for `expected`: the last capture and `expected` go to
/// the artifacts, and the miss is settled with the test's `budget`
/// ([`recomposite::settle`], logged in `anomalies`).
fn settle(
    s: &NestedSession,
    captures: &mut CaptureLog,
    budget: &mut AnomalyBudget,
    step: &str,
    expected: &RgbImage,
    missed: &Missed,
    anomalies: &AnomalyLog,
) -> Result<(), String> {
    let last = &missed.last;
    s.artifacts
        .write(&format!("screen-{step}.ppm"), last.to_ppm());
    s.artifacts
        .write(&format!("expected-{step}.ppm"), expected.to_ppm());
    let failure = format!(
        "{step}: the screen does not show the expected picture exactly within \
         {SHOW_TIMEOUT:?}: {}, drawn pixels span {:?}",
        last.diff_at(expected, (0, 0)),
        last.bounding_box(BACKGROUND)
    );
    let shows = |screen: &RgbImage| shows_exactly(screen, expected, (0, 0));
    recomposite::settle(s, captures, budget, &failure, missed, shows, anomalies)
}

/// The top-left of the screen as `--debug-invert` over `rect` shows it, with `picture`
/// drawn at the origin on kokeWM's clear colour: every pixel in `rect` inverted (the clear
/// colour white), grown to hold `rect`.
fn inverted(picture: &RgbImage, rect: Rect) -> RgbImage {
    let width = picture.width().max(rect.x + rect.w);
    let height = picture.height().max(rect.y + rect.h);
    RgbImage::from_fn(width, height, |x, y| {
        let beneath = if x < picture.width() && y < picture.height() {
            picture.pixel(x, y)
        } else {
            BACKGROUND
        };
        let in_rect =
            (rect.x..rect.x + rect.w).contains(&x) && (rect.y..rect.y + rect.h).contains(&y);
        if in_rect {
            beneath.map(|c| !c)
        } else {
            beneath
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rectangle_inverts_the_picture_and_the_clear_colour_beyond_it() {
        let picture = RgbImage::from_fn(4, 3, |x, y| [x as u8 * 10, y as u8 * 20, 200]);
        let rect = Rect {
            x: 2,
            y: 1,
            w: 4,
            h: 3,
        };
        let shown = inverted(&picture, rect);
        assert_eq!((shown.width(), shown.height()), (6, 4));
        for y in 0..4 {
            for x in 0..6 {
                let beneath = if x < 4 && y < 3 {
                    picture.pixel(x, y)
                } else {
                    BACKGROUND
                };
                let in_rect = (2..6).contains(&x) && (1..4).contains(&y);
                let want = if in_rect {
                    beneath.map(|c| !c)
                } else {
                    beneath
                };
                assert_eq!(shown.pixel(x, y), want, "({x}, {y})");
            }
        }
        assert_eq!(
            shown.pixel(1, 0),
            picture.pixel(1, 0),
            "outside the rectangle"
        );
        assert_eq!(shown.pixel(3, 2), [225, 215, 55], "the picture inverted");
        assert_eq!(shown.pixel(5, 3), [255; 3], "the clear colour inverted");
        assert_eq!(
            shown.pixel(5, 0),
            BACKGROUND,
            "neither picture nor rectangle"
        );
    }

    #[test]
    fn a_rectangle_inside_the_picture_keeps_its_size() {
        let picture = RgbImage::from_fn(5, 5, |x, y| [x as u8, y as u8, 9]);
        let rect = Rect {
            x: 1,
            y: 1,
            w: 2,
            h: 2,
        };
        let shown = inverted(&picture, rect);
        assert_eq!((shown.width(), shown.height()), (5, 5));
        assert_eq!(shown.pixel(1, 2), [254, 253, 246]);
        assert_eq!(shown.pixel(3, 3), picture.pixel(3, 3));
    }

    #[test]
    fn over_nothing_the_rectangle_is_white_on_the_clear_colour() {
        let nothing = RgbImage::from_fn(0, 0, |_, _| BACKGROUND);
        let shown = inverted(&nothing, INVERT);
        assert_eq!((shown.width(), shown.height()), (68, 52));
        assert_eq!(
            shown.bounding_box(BACKGROUND),
            Some(INVERT),
            "white exactly where the rectangle is"
        );
        assert_eq!(shown.count_not(BACKGROUND, INVERT), 64 * 48);
        assert_eq!(shown.pixel(4, 4), [255; 3]);
    }
}
