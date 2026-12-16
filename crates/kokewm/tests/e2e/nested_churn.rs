// SPDX-License-Identifier: GPL-3.0-or-later
//! Following the host, with either host renderer: output mode and scale churn and
//! state-only configures. Each change is answered in order (the configure/ack check), of
//! configures that pile up while kokewm is stopped only the newest is acked, the host
//! buffer stays 1:1 with the host's pixels, a frame drawn after each change reaches the
//! screen, the pacing keeps P1, and the session ends with exit code 0 under
//! `--validation fatal --census-check`.

use std::time::Duration;

use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::capture_log::CaptureLog;
use crate::image::{Rect, RgbImage};
use crate::nested_session::{Host, HostBuffer, NestedSession, WINDOW};
use crate::pacing_rules;
use crate::pattern_window::{BACKGROUND, BUFFER, PatternWindow};
use crate::recomposite;
use crate::stats_log::Outcome;
use crate::sway::{HostRenderer, OUTPUT};
use crate::wire_log::WindowEvent;

/// How long the screen may take to show a change kokewm has committed.
const SHOW_TIMEOUT: Duration = Duration::from_secs(5);
/// The artifact that logs every capture.
const CAPTURES: &str = "captures.log";
/// The output modes the resize churn cycles through.
const MODES: [(u32, u32); 6] = [
    (1280, 720),
    (1600, 900),
    (1024, 768),
    (1920, 1080),
    (800, 600),
    (1366, 768),
];
const RESIZES: usize = 30;
/// The last resizes happen while kokewm is stopped, so that their configures pile up.
const STACKED_RESIZES: usize = 3;
/// Longer than sway's transaction timeout (200 ms): a stopped client does not hold up the
/// next configure.
const TRANSACTION_TIMEOUT: Duration = Duration::from_millis(300);
/// The output scales the scale churn cycles through (grim is exact at each).
const SCALES: [f64; 4] = [1.5, 2.0, 1.25, 1.0];
const SCALE_CHANGES: usize = 20;

#[test]
fn nested_resize_churn() {
    for renderer in HostRenderer::ALL {
        resize_churn(renderer);
    }
}

#[test]
fn nested_scale_churn() {
    for renderer in HostRenderer::ALL {
        scale_churn(renderer);
    }
}

/// Focus leaving and coming back (a workspace switch) and fullscreen toggles change only
/// the state of kokeWM's window; each such configure is acked, by a commit without a buffer
/// when nothing needs drawing.
#[test]
fn nested_state_only_configure_is_acked() {
    for renderer in HostRenderer::ALL {
        state_only_configures(renderer);
    }
}

fn resize_churn(renderer: HostRenderer) {
    let artifacts = Artifacts::new(&format!("nested_resize_churn/{renderer:?}"));
    let host = Host::full_hd(renderer, 1.0);
    let mut s = NestedSession::start(artifacts, host, &[]);
    let mut window = PatternWindow::open(&s.kokewm, 1);
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    let mut configures = s.wait_until_settled(0).configures;
    let mut stopped_after = None;

    let modes = MODES.iter().cycle().take(RESIZES);
    for (i, &(w, h)) in modes.enumerate() {
        let stacked = i >= RESIZES - STACKED_RESIZES;
        if i == RESIZES - STACKED_RESIZES {
            stopped_after = s.ack_report().last_serial;
            s.kokewm.signal(Signal::SIGSTOP);
        }
        s.sway
            .swaymsg(&["output", OUTPUT, "mode", &format!("{w}x{h}@60Hz")]);
        if stacked {
            std::thread::sleep(TRANSACTION_TIMEOUT);
            continue;
        }
        let report = s.wait_until_settled(configures);
        configures = report.configures;
        assert_eq!(
            report.surface,
            Some((w as i32, h as i32)),
            "{renderer:?}: resize {i}"
        );
        assert_new_frame_shown(&s, &mut window, &mut captures, (w, h), i);
    }
    s.kokewm.signal(Signal::SIGCONT);
    let (w, h) = MODES[(RESIZES - 1) % MODES.len()];
    let report = s.wait_until_settled(configures);
    assert_eq!(report.surface, Some((w as i32, h as i32)));
    assert_new_frame_shown(&s, &mut window, &mut captures, (w, h), RESIZES - 1);
    let stopped_after = stopped_after.expect("configures came before the stop");
    let first_stacked = report
        .stacked
        .iter()
        .find(|&&(serial, _)| serial > stopped_after);
    assert!(
        first_stacked.is_some_and(|&(_, pending)| pending >= STACKED_RESIZES),
        "{renderer:?}: the {STACKED_RESIZES} configures sent while kokewm was stopped (after \
         serial {stopped_after}) piled up before its next ack: {report:?}"
    );
    assert!(
        report.stale_acks.is_empty(),
        "{renderer:?}: of the configures that piled up only the newest is acked, but {:?} \
         were acked with a newer one pending: {report:?}",
        report.stale_acks
    );

    s.close_from_host();
    let report = s.assert_acks_in_order();
    assert!(report.configures > RESIZES, "{report:?}");
    assert_p1(&s);
}

fn scale_churn(renderer: HostRenderer) {
    let artifacts = Artifacts::new(&format!("nested_scale_churn/{renderer:?}"));
    let host = Host::full_hd(renderer, 1.0);
    let mut s = NestedSession::start(artifacts, host, &[]);
    let _window = PatternWindow::open(&s.kokewm, 1);
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    let mut configures = s.wait_until_settled(0).configures;

    for (i, &scale) in SCALES.iter().cycle().take(SCALE_CHANGES).enumerate() {
        s.sway
            .swaymsg(&["output", OUTPUT, "scale", &scale.to_string()]);
        let report = s.wait_until_settled(configures);
        configures = report.configures;
        let logical = (
            (1920.0 / scale).round() as i32,
            (1080.0 / scale).round() as i32,
        );
        assert_eq!(
            report.surface,
            Some(logical),
            "{renderer:?}: scale change {i} to {scale}"
        );
        assert_full_frame_is_host_pixels(&s, logical, i);
        // The 64x48 window at kokeWM's output scale (it follows the host's).
        let window = Rect {
            x: 0,
            y: 0,
            w: (f64::from(BUFFER.0) * scale).round() as u32,
            h: (f64::from(BUFFER.1) * scale).round() as u32,
        };
        let shows = |screen: &RgbImage| screen.bounding_box(BACKGROUND) == Some(window);
        let step = format!("scale-change-{i}");
        let shown = recomposite::wait_counting(&s, SHOW_TIMEOUT, &mut captures, &step, shows);
        if let Err(missed) = shown {
            s.artifacts.write("screen.ppm", missed.last.to_ppm());
            let diagnosis = recomposite::describe(&s, &missed, &mut captures, shows);
            panic!(
                "{renderer:?}: scale change {i} to {scale}: the window does not span \
                 {window:?} alone: {:?}; {diagnosis}",
                missed.last.bounding_box(BACKGROUND)
            );
        }
    }

    s.close_from_host();
    let report = s.assert_acks_in_order();
    assert!(report.configures > SCALE_CHANGES, "{report:?}");
    assert_p1(&s);
}

fn state_only_configures(renderer: HostRenderer) {
    let test = format!("nested_state_only_configure_is_acked/{renderer:?}");
    let host = Host::full_hd(renderer, 1.0);
    let mut s = NestedSession::start(Artifacts::new(&test), host, &[]);
    let _window = PatternWindow::open(&s.kokewm, 1);
    let settled = s.wait_until_settled(0);
    let (size, mut configures) = (settled.surface, settled.configures);

    let commands: [&[&str]; 6] = [
        &["workspace", "2"],
        &["workspace", "1"],
        &["workspace", "2"],
        &["workspace", "1"],
        &[WINDOW, "fullscreen", "toggle"],
        &[WINDOW, "fullscreen", "toggle"],
    ];
    for command in commands {
        s.sway.swaymsg(command);
        let report = s.wait_until_settled(configures);
        assert_eq!(
            report.surface, size,
            "{renderer:?}: {command:?} changes only the state"
        );
        configures = report.configures;
    }

    s.close_from_host();
    let report = s.assert_acks_in_order();
    let bufferless_in_stats = s
        .stats()
        .iter()
        .filter(|l| l.outcome == Outcome::Bufferless && l.ack.is_some())
        .count();
    assert!(
        report.bufferless_acks >= 3 && bufferless_in_stats == report.bufferless_acks,
        "{renderer:?}: of the {} state-only configures, {} were acked without a buffer on the \
         wire and {} in the stats",
        commands.len(),
        report.bufferless_acks,
        bufferless_in_stats
    );
    assert_p1(&s);
}

/// After a resize to `size`: the client changes a corner, and the screen, of `size`, shows
/// the changed pattern at the origin, pixel for pixel, and nothing else. Only a frame drawn
/// after the resize has the change; the host buffer that shows it has `size` too.
fn assert_new_frame_shown(
    s: &NestedSession,
    pattern: &mut PatternWindow,
    captures: &mut CaptureLog,
    size: (u32, u32),
    step: usize,
) {
    pattern.damage_corner();
    let expected = pattern.picture();
    let window = Rect {
        x: 0,
        y: 0,
        w: BUFFER.0,
        h: BUFFER.1,
    };
    let shows = |screen: &RgbImage| {
        (screen.width(), screen.height()) == size
            && screen.diff_at(&expected, (0, 0)).is_exact()
            && screen.bounding_box(BACKGROUND) == Some(window)
    };
    let name = format!("resize-{step}");
    if let Err(missed) = recomposite::wait_counting(s, SHOW_TIMEOUT, captures, &name, shows) {
        let last = &missed.last;
        s.artifacts.write("screen.ppm", last.to_ppm());
        let diagnosis = recomposite::describe(s, &missed, captures, shows);
        panic!(
            "step {step}: a {}x{} screen, {}, drawn pixels span {:?}; expected a {size:?} \
             screen with the pattern, its corner changed, alone; {diagnosis}",
            last.width(),
            last.height(),
            last.diff_at(&expected, (0, 0)),
            last.bounding_box(BACKGROUND)
        );
    }
    let size = Some((size.0 as i32, size.1 as i32));
    assert_eq!(
        s.last_buffer(),
        Some(HostBuffer { size, dst: size }),
        "step {step}: the host buffer's pixels and its logical size"
    );
}

/// The buffer that answered the last configure has the host output's 1920x1080 pixels
/// (1:1 with them whatever the scale), shown at the output's `logical` size, and was drawn
/// in full.
fn assert_full_frame_is_host_pixels(s: &NestedSession, logical: (i32, i32), step: usize) {
    let events = s.window_events();
    let last_ack = events.iter().rev().find_map(|e| match e {
        WindowEvent::Commit {
            ack: Some(_),
            buffer: true,
            size,
            dst,
            damage,
        } => Some((*size, *dst, damage.clone())),
        _ => None,
    });
    assert_eq!(
        last_ack,
        Some((Some((1920, 1080)), Some(logical), vec![[0, 0, 1920, 1080]])),
        "step {step}: the acking buffer's pixels, logical size and damage"
    );
}

fn assert_p1(s: &NestedSession) {
    let violations = pacing_rules::p1_violations(&s.stats());
    assert!(violations.is_empty(), "P1:\n{}", violations.join("\n"));
}
