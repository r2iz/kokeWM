// SPDX-License-Identifier: GPL-3.0-or-later
//! The grim oracle (m1a-plan "grim を正解にした比較"): kokewm's window shows the test
//! client's pattern pixel for pixel whenever the client's buffer scale is kokeWM's output
//! scale, with either host renderer, at any host scale grim is exact at, and with every
//! `--modifiers` stage. Each exact case also proves that its comparison rejects a shifted,
//! a slightly changed and a blank picture, and that every frame kokewm committed kept the
//! implicit sync contract.
//!
//! A failed exact comparison is diagnosed (`recomposite`, `host_composite`); the only case
//! that passes is a host that composited kokeWM's frame wrongly once, which is reported on
//! stderr, marked in the artifacts and logged across runs (`anomaly_log`; m1a-plan, "段階 3
//! の gles2 の黒い画面").

use std::fs;
use std::time::Duration;

use crate::anomaly_log::AnomalyLog;
use crate::artifacts::Artifacts;
use crate::capture_log::CaptureLog;
use crate::deadline::poll;
use crate::host_composite::{Diagnosis, Recomposite};
use crate::image::{Rect, RgbImage};
use crate::nested_session::{Host, HostBuffer, NestedSession};
use crate::pattern_window::{self, BACKGROUND, BUFFER, PatternWindow, Shown, shows_exactly};
use crate::recomposite::{self, ANOMALY_MARKER, Missed};
use crate::screen;
use crate::sway::HostRenderer;
use crate::wire_log;

/// How long the pattern may take to appear.
const SHOW_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a diagnosis step may take to show the pattern.
const DIAGNOSIS_TIMEOUT: Duration = Duration::from_secs(3);
/// The artifact that logs every capture of the pattern oracle.
const CAPTURES: &str = "captures.log";
/// The `--modifiers` stages and the modifier each one's host buffers get (DRM uAPI values:
/// LINEAR, I915 4_TILED, 4_TILED_DG2_RC_CCS, 4_TILED_DG2_RC_CCS_CC).
const MODIFIER_STAGES: [(&str, u64); 4] = [
    ("linear", 0),
    ("tiled", 0x0100_0000_0000_0009),
    ("ccs", 0x0100_0000_0000_000a),
    ("all", 0x0100_0000_0000_000c),
];

#[test]
fn nested_pattern_exact_gles2_s100_follow() {
    exact(
        "nested_pattern_exact_gles2_s100_follow",
        HostRenderer::Gles2,
        1.0,
        "follow",
        1,
    );
}

#[test]
fn nested_pattern_exact_vulkan_s100_follow() {
    exact(
        "nested_pattern_exact_vulkan_s100_follow",
        HostRenderer::Vulkan,
        1.0,
        "follow",
        1,
    );
}

#[test]
fn nested_pattern_exact_gles2_s200_follow() {
    exact(
        "nested_pattern_exact_gles2_s200_follow",
        HostRenderer::Gles2,
        2.0,
        "follow",
        2,
    );
}

#[test]
fn nested_pattern_exact_vulkan_s200_follow() {
    exact(
        "nested_pattern_exact_vulkan_s200_follow",
        HostRenderer::Vulkan,
        2.0,
        "follow",
        2,
    );
}

#[test]
fn nested_pattern_exact_gles2_s125_fixed1() {
    exact(
        "nested_pattern_exact_gles2_s125_fixed1",
        HostRenderer::Gles2,
        1.25,
        "1",
        1,
    );
}

#[test]
fn nested_pattern_exact_vulkan_s125_fixed1() {
    exact(
        "nested_pattern_exact_vulkan_s125_fixed1",
        HostRenderer::Vulkan,
        1.25,
        "1",
        1,
    );
}

#[test]
fn nested_pattern_exact_gles2_s150_fixed1() {
    exact(
        "nested_pattern_exact_gles2_s150_fixed1",
        HostRenderer::Gles2,
        1.5,
        "1",
        1,
    );
}

#[test]
fn nested_pattern_exact_vulkan_s150_fixed1() {
    exact(
        "nested_pattern_exact_vulkan_s150_fixed1",
        HostRenderer::Vulkan,
        1.5,
        "1",
        1,
    );
}

/// At host scale 1.5 kokeWM's output has scale 1.5, clients see ceil(1.5) = 2 and draw at
/// 2, and kokeWM shrinks them: the 64x48 buffer (32x24 logical) covers 48x36 pixels, every
/// one of them drawn. kokeWM's host buffer has the host's 1920x1080 pixels (1:1).
#[test]
fn nested_pattern_approx_gles2_s150_follow() {
    let test = "nested_pattern_approx_gles2_s150_follow";
    let host = Host::full_hd(HostRenderer::Gles2, 1.5);
    let mut s = NestedSession::start(Artifacts::new(test), host, &["--nested-scale", "follow"]);
    let (_window, client_scale) = PatternWindow::open_at_output_scale(&s.kokewm);
    assert_eq!(client_scale, 2, "the output scale clients see");
    let rect = Rect {
        x: 0,
        y: 0,
        w: 48,
        h: 36,
    };
    let shows = |screen: &RgbImage| {
        screen.bounding_box(BACKGROUND) == Some(rect)
            && screen.count_not(BACKGROUND, rect) == (rect.w * rect.h) as usize
    };
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    if let Err(missed) = recomposite::wait_counting(&s, SHOW_TIMEOUT, &mut captures, "show", shows)
    {
        let last = &missed.last;
        s.artifacts.write("screen.ppm", last.to_ppm());
        let diagnosis = recomposite::describe(&s, &missed, &mut captures, shows);
        panic!(
            "the shrunk pattern does not fill {rect:?} alone within {SHOW_TIMEOUT:?}: the \
             drawn pixels span {:?}, {} of them in the rect; {diagnosis}; see {}",
            last.bounding_box(BACKGROUND),
            last.count_not(BACKGROUND, rect),
            s.artifacts.dir().display()
        );
    }
    assert_eq!(
        s.last_buffer(),
        Some(HostBuffer {
            size: Some((1920, 1080)),
            dst: Some((1280, 720)),
        }),
        "the host buffer's pixels and its logical size"
    );
    s.close_from_host();
    s.assert_acks_in_order();
}

#[test]
fn nested_modifier_matrix_gles2() {
    modifier_matrix("nested_modifier_matrix_gles2", HostRenderer::Gles2);
}

#[test]
fn nested_modifier_matrix_vulkan() {
    modifier_matrix("nested_modifier_matrix_vulkan", HostRenderer::Vulkan);
}

/// The diagnosis of a failed exact comparison, on a session whose screen shows the pattern:
/// a blank capture stands for the failure. With either host, the recomposite shows the
/// pattern with no kokewm commit since that capture; unless the GPU had finished the last
/// frame before its commit, that is the tolerated anomaly, which is reported, marked and
/// logged, and ends with sway's own bit depth. A kokewm commit after the failing capture
/// makes the diagnosis inconclusive.
#[test]
fn nested_pattern_diagnosis_gles2() {
    diagnosis_probe("nested_pattern_diagnosis_gles2", HostRenderer::Gles2);
}

#[test]
fn nested_pattern_diagnosis_vulkan() {
    diagnosis_probe("nested_pattern_diagnosis_vulkan", HostRenderer::Vulkan);
}

/// The pattern is exact with host `renderer` at `host_scale`, kokeWM's `--nested-scale`
/// and a client drawing at `buffer_scale`; the session ends cleanly.
fn exact(
    test: &str,
    renderer: HostRenderer,
    host_scale: f64,
    nested_scale: &str,
    buffer_scale: i32,
) {
    let host = Host::full_hd(renderer, host_scale);
    let args = ["--nested-scale", nested_scale];
    let mut s = NestedSession::start(Artifacts::new(test), host, &args);
    let mut window = PatternWindow::open(&s.kokewm, buffer_scale);
    assert_shows_pattern(&s, &mut window);
    s.close_from_host();
    s.assert_acks_in_order();
}

/// Every `--modifiers` stage shows the pattern exactly, and its host buffers have the
/// stage's newest modifier (GBM picks the best one offered).
fn modifier_matrix(test: &str, renderer: HostRenderer) {
    let _parent = Artifacts::new(test);
    for (stage, modifier) in MODIFIER_STAGES {
        let artifacts = Artifacts::new(&format!("{test}/{stage}"));
        let host = Host::full_hd(renderer, 1.0);
        let mut s = NestedSession::start(artifacts, host, &["--modifiers", stage]);
        let mut window = PatternWindow::open(&s.kokewm, 1);
        assert_shows_pattern(&s, &mut window);
        s.close_from_host();
        s.assert_acks_in_order();
        let used = wire_log::presented_modifiers(&wire_log::messages(&s.kokewm.log()));
        assert!(
            !used.is_empty() && used.iter().all(|&m| m == modifier),
            "--modifiers {stage}: the host buffers have the modifiers {used:#x?}, not \
             {modifier:#x}; see {}",
            s.artifacts.dir().display()
        );
    }
}

/// Waits until the screen shows the pattern at the origin, pixel for pixel, and nothing
/// else, logging every capture (`captures.log`); then checks that the comparison would have
/// rejected a wrong picture, and that kokewm kept the implicit sync contract. If the pattern
/// does not show, only a host composite anomaly passes ([`diagnose_missing_pattern`]).
fn assert_shows_pattern(s: &NestedSession, window: &mut PatternWindow) {
    let expected = pattern_window::expected();
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    let shows = |screen: &RgbImage| shows_exactly(screen, &expected, (0, 0));
    let screen = recomposite::wait_counting(s, SHOW_TIMEOUT, &mut captures, "show", shows)
        .unwrap_or_else(|missed| {
            diagnose_missing_pattern(s, window, &expected, &missed, &mut captures)
        });
    assert_comparison_can_fail(&screen, &expected);
    s.assert_implicit_sync_kept();
}

/// After the pattern did not show (`missed`): diagnoses the failure with a recomposite
/// kokewm cannot see and kokewm's commit trace ([`recomposite::diagnose`]), and tolerates
/// only a host composite anomaly ([`recomposite::tolerate`]): the recomposited screen.
///
/// # Panics
/// With the diagnosis, in every other case. If even the recomposite does not show the
/// pattern, the client first commits it again, to tell whether kokewm draws it at all.
fn diagnose_missing_pattern(
    s: &NestedSession,
    window: &mut PatternWindow,
    expected: &RgbImage,
    missed: &Missed,
    captures: &mut CaptureLog,
) -> RgbImage {
    let last = &missed.last;
    s.artifacts.write("screen.ppm", last.to_ppm());
    s.artifacts.write("expected.ppm", expected.to_ppm());
    let failure = format!(
        "the screen does not show the pattern exactly within {SHOW_TIMEOUT:?}: the last \
         capture is {} ({}; drawn pixels span {:?})",
        Shown::of(last, expected),
        last.diff_at(expected, (0, 0)),
        last.bounding_box(BACKGROUND)
    );
    let shows = |screen: &RgbImage| shows_exactly(screen, expected, (0, 0));
    let diagnosed = recomposite::diagnose(s, missed, captures, shows).unwrap_or_else(|e| {
        panic!(
            "{failure}; the recomposite failed: {e}; see {}",
            s.artifacts.dir().display()
        )
    });
    let recomposite = diagnosed.recomposite;
    let mut report = match recomposite::tolerate(s, &failure, diagnosed, &AnomalyLog::shared()) {
        Ok(screen) => return screen,
        Err(report) => report,
    };
    if !recomposite.expected {
        window.commit_again();
        let drawn_anew =
            screen::wait_logged(&s.sway, DIAGNOSIS_TIMEOUT, captures, "drawn-anew", shows);
        let (Ok(drawn_anew) | Err(drawn_anew)) = drawn_anew;
        s.artifacts
            .write("screen-drawn-anew.ppm", drawn_anew.to_ppm());
        report.push_str(&format!(
            "; after the client committed the pattern again: {}",
            Shown::of(&drawn_anew, expected)
        ));
    }
    panic!("{report}; see {}", s.artifacts.dir().display());
}

/// The comparison that accepted `screen` rejects the pattern one pixel off, the pattern
/// with one channel of one pixel one level off, and a blank screen.
fn assert_comparison_can_fail(screen: &RgbImage, expected: &RgbImage) {
    for at in [(1, 0), (0, 1)] {
        assert!(
            !shows_exactly(screen, expected, at),
            "the pattern also matches at {at:?}"
        );
    }
    let changed = RgbImage::from_fn(BUFFER.0, BUFFER.1, |x, y| {
        let mut pixel = expected.pixel(x, y);
        if (x, y) == (17, 9) {
            pixel[1] ^= 1;
        }
        pixel
    });
    let diff = screen.diff_at(&changed, (0, 0));
    assert_eq!(
        (diff.max, diff.differing),
        (1, 1),
        "a one-level change of one pixel is found"
    );
    let blank = RgbImage::from_fn(screen.width(), screen.height(), |_, _| BACKGROUND);
    assert!(
        !shows_exactly(&blank, expected, (0, 0)),
        "a blank screen passes"
    );
}

fn diagnosis_probe(test: &str, renderer: HostRenderer) {
    let host = Host::full_hd(renderer, 1.0);
    let mut s = NestedSession::start(Artifacts::new(test), host, &[]);
    let mut window = PatternWindow::open(&s.kokewm, 1);
    assert_shows_pattern(&s, &mut window);
    let expected = pattern_window::expected();
    let shows = |screen: &RgbImage| shows_exactly(screen, &expected, (0, 0));
    let mut captures = CaptureLog::new(&s.artifacts, "probe-captures.log");
    let blank = RgbImage::from_fn(1920, 1080, |_, _| BACKGROUND);
    let failing = |s: &NestedSession| Missed {
        last: blank.clone(),
        commits_before: s.buffer_commits(),
    };

    let missed = failing(&s);
    let diagnosed = recomposite::diagnose(&s, &missed, &mut captures, shows)
        .unwrap_or_else(|e| panic!("the recomposite: {e}"));
    assert_eq!(
        diagnosed.recomposite,
        Recomposite {
            expected: true,
            commits: 0
        },
        "{}",
        diagnosed.diagnosis
    );
    let diagnosis = diagnosed.diagnosis.clone();
    let anomalies = AnomalyLog::at(s.artifacts.path("anomalies.log"));
    match recomposite::tolerate(&s, "a blank capture", diagnosed, &anomalies) {
        Ok(screen) => {
            assert!(diagnosis.is_tolerated(), "{diagnosis}");
            assert!(shows(&screen), "the recomposited screen is returned");
            let marker = fs::read_to_string(s.artifacts.path(ANOMALY_MARKER));
            assert!(
                marker.is_ok_and(|m| m.starts_with("a blank capture; a host composite anomaly")),
                "the marker"
            );
            let logged = fs::read_to_string(anomalies.path()).unwrap_or_default();
            assert!(
                logged.lines().count() == 1
                    && logged.contains(&format!(" {test}: a blank capture; a host composite")),
                "the anomaly log: {logged:?}"
            );
            let restored =
                screen::wait_logged(&s.sway, DIAGNOSIS_TIMEOUT, &mut captures, "restored", shows);
            assert!(
                restored.is_ok(),
                "the pattern at sway's own bit depth again"
            );
        }
        Err(report) => {
            // The only other outcome of a healthy session: the GPU finished the frame
            // before the commit, so no write fence was left pending.
            assert!(
                matches!(diagnosis, Diagnosis::NoPendingWriteFence(t) if t.point_reached),
                "{report}"
            );
            assert!(!s.artifacts.path(ANOMALY_MARKER).exists());
            recomposite::restore(&s);
        }
    }

    let missed = failing(&s);
    window.commit_again();
    let committed = poll(SHOW_TIMEOUT, Duration::from_millis(20), || {
        (s.buffer_commits() > missed.commits_before).then_some(())
    });
    assert!(committed.is_some(), "kokewm commits the pattern drawn anew");
    let diagnosed = recomposite::diagnose(&s, &missed, &mut captures, shows)
        .unwrap_or_else(|e| panic!("the recomposite: {e}"));
    assert!(
        matches!(diagnosed.diagnosis, Diagnosis::Inconclusive { commits } if commits >= 1),
        "{}",
        diagnosed.diagnosis
    );
    recomposite::restore(&s);
    s.assert_implicit_sync_kept();
    s.close_from_host();
    s.assert_acks_in_order();
}
