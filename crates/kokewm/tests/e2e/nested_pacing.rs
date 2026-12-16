// SPDX-License-Identifier: GPL-3.0-or-later
//! The pacing rules on the headless host (m1a-plan "ペーシング"), from kokewm's `--stats`,
//! with either host renderer: P1, P2' and P4 while vkcube draws continuously, P3 while
//! nothing changes, and the frame-done-to-commit delay behind P2 with its split where the
//! attempt starts (a measurement without the validation layer, run on request). The host's
//! output is set to 60 Hz, but its frames come from a 16 ms timer, so P2' takes the host
//! period from the frame dones (see `pacing_rules`).

use std::time::Duration;

use crate::artifacts::Artifacts;
use crate::kokewm::Launch;
use crate::nested_session::{Host, NestedSession};
use crate::pacing_rules::{self, P2Report};
use crate::pattern_window::PatternWindow;
use crate::stats_log::{FrameLine, Outcome};
use crate::sway::HostRenderer;

/// The period of the host output's 60 Hz mode, in nanoseconds. Its frames may come faster
/// (headless sway's 16 ms timer), but slower only when kokewm's commits miss them.
const MODE_PERIOD: u64 = 1_000_000_000 / 60;
/// Frames vkcube draws.
const VKCUBE_FRAMES: u32 = 600;
/// vkcube's start (its first frames, swapchain creation) and end are not steady state.
const WARM_UP: u64 = 1_000_000_000;
const WIND_DOWN: u64 = 500_000_000;
/// P2' holds for this share of the frame dones with work.
const P2_GATE: f64 = 0.99;
/// Frame dones with work that the steady state must have for P2' to mean something.
const P2_MIN_CONSIDERED: usize = 200;
/// P4: frames in flight at most.
const MAX_IN_FLIGHT: u32 = 2;
/// P3: the idle stretch (the plan asks for 3 s), and the loop wakeups per second allowed
/// in it.
const IDLE: Duration = Duration::from_millis(3500);
const MAX_IDLE_WAKEUPS_PER_SECOND: f64 = 10.0;
const RUN_TIMEOUT: Duration = Duration::from_secs(60);

#[test]
fn nested_pacing_p1_p2_prime_p4_with_vkcube() {
    for renderer in HostRenderer::ALL {
        let test = format!("nested_pacing_p1_p2_prime_p4_with_vkcube/{renderer:?}");
        let (s, lines) = vkcube_session(&test, renderer, Launch::default());
        s.assert_acks_in_order();
        let (from, to) = steady_state(&lines);

        let p1 = pacing_rules::p1_violations(&lines);
        let p2 = pacing_rules::p2_prime(&lines, from, to);
        let p4 = pacing_rules::p4_violations(&lines, from, to, MAX_IN_FLIGHT);
        let summary = summary(&lines, &p2, from, to);
        s.artifacts.write("pacing.txt", &summary);
        eprintln!("{renderer:?}: {summary}");

        assert!(p1.is_empty(), "{renderer:?}: P1:\n{}", p1.join("\n"));
        // A kokewm that missed every host frame would stretch the host period P2' measures.
        assert!(
            p2.host_period.is_some_and(|period| period <= MODE_PERIOD),
            "{renderer:?}: P2': the host's frames came slower than its 60 Hz mode:\n{summary}"
        );
        assert!(
            p2.considered >= P2_MIN_CONSIDERED,
            "{renderer:?}: P2': only {} frame dones found work",
            p2.considered
        );
        assert!(
            p2.kept() >= P2_GATE,
            "{renderer:?}: P2': {:.2}% kept, below {:.0}%:\n{summary}",
            p2.kept() * 100.0,
            P2_GATE * 100.0
        );
        assert!(p4.is_empty(), "{renderer:?}: P4:\n{}", p4.join("\n"));
    }
}

#[test]
fn nested_pacing_p3_idle() {
    for renderer in HostRenderer::ALL {
        p3_idle(renderer);
    }
}

/// Nothing changes for `IDLE` between two frames of a pattern window: no present attempt
/// in between (the gap between them is the whole idle stretch), and few loop wakeups.
fn p3_idle(renderer: HostRenderer) {
    let artifacts = Artifacts::new(&format!("nested_pacing_p3_idle/{renderer:?}"));
    let host = Host::full_hd(renderer, 1.0);
    let mut s = NestedSession::start(artifacts, host, &[]);
    let mut window = PatternWindow::open(&s.kokewm, 1);
    window.wait_for_frame();
    // The idle stretch being measured: nothing changes on the client or the host.
    std::thread::sleep(IDLE);
    window.damage_corner();
    window.wait_for_frame();
    s.close_from_host();

    let lines = s.stats();
    let idle = pacing_rules::longest_idle(&lines).expect("frame lines around the idle time");
    let report = format!(
        "{renderer:?}: P3: {:.3} s without a present attempt (seq {} to {}), {} wakeups, \
         {:.2}/s",
        idle.nanos as f64 / 1e9,
        idle.between.0,
        idle.between.1,
        idle.wakeups,
        idle.wakeup_rate()
    );
    s.artifacts.write("p3.txt", &report);
    eprintln!("{report}");
    // The attempt before the idle stretch came before the frame callback the test waited
    // for, the one after it after the corner changed.
    assert!(
        u128::from(idle.nanos) >= IDLE.as_nanos(),
        "{renderer:?}: P3: kokewm presented during the {IDLE:?} idle stretch: {idle:?}"
    );
    assert!(
        idle.wakeup_rate() < MAX_IDLE_WAKEUPS_PER_SECOND,
        "{renderer:?}: P3: {:.2} wakeups per second while idle: {idle:?}",
        idle.wakeup_rate()
    );
}

/// P2: the delay from a frame done with work to the commit that follows it, and its split
/// where the attempt starts (M1a acceptance 7 records them in docs; not a gate: the GPU is
/// shared with the desktop). Measured without the validation layer (m1a-plan 逸脱 1), the
/// host protocol log and the commit trace, which kokewm would spend time on in the thread
/// being measured; the census check at exit stays.
#[test]
#[ignore = "measurement for docs (M1a acceptance 7), not a gate; run with the user's \
            permission: `scripts/check-gpu.sh -p kokewm --run-ignored only \
            nested_pacing_p2_latency`"]
fn nested_pacing_p2_latency() {
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        validation: "off",
        ..Launch::default()
    };
    let subject = std::env::var("KOKEWM_E2E_BIN").unwrap_or_default();
    for renderer in HostRenderer::ALL {
        let test = format!("nested_pacing_p2_latency/{renderer:?}");
        let (s, lines) = vkcube_session(&test, renderer, launch);
        let (from, to) = steady_state(&lines);
        assert!(
            !pacing_rules::done_to_commit_delays(&lines, from, to).is_empty(),
            "{renderer:?}: no frame done found work"
        );
        let report = format!(
            "kokewm {subject} --validation {}\n{}",
            launch.validation,
            p2_report(renderer, &lines, from, to)
        );
        s.artifacts.write("p2.txt", &report);
        eprintln!("{report}");
    }
}

/// P2 over the frames at `from..=to`: the delays from frame done to commit, then their
/// parts before and after the attempt starts, each over its frames as min, p50, p99 and
/// max; what they depend on: the host's renderer and period, and the most frames in
/// flight; and the frame dones with work they leave out, by the attempt after them.
///
/// # Panics
/// If no frame done found work there.
fn p2_report(renderer: HostRenderer, lines: &[FrameLine], from: u64, to: u64) -> String {
    let period = pacing_rules::host_period(lines, from, to);
    let max_in_flight = lines
        .iter()
        .filter(|l| (from..=to).contains(&l.t_render))
        .filter_map(|l| l.in_flight)
        .max();
    let split = pacing_rules::p2_split(lines, from, to);
    let delays = pacing_rules::done_to_commit_delays(lines, from, to);
    let left_out = pacing_rules::p2_left_out(lines, from, to);
    let after = |outcome| left_out.iter().filter(|&&o| o == outcome).count();
    format!(
        "{renderer:?} host, host period {}, max in flight {}\nP2: {}\n  {}\n  {}\n\
         P2 measures {} of {} frame dones with work; after the others: {} exhausted, \
         {} skipped, {} bufferless, {} no attempt\n",
        period.map_or("(none)".to_owned(), |p| format!("{:.3} ms", p as f64 / 1e6)),
        max_in_flight.map_or("(none)".to_owned(), |n| n.to_string()),
        delay_report("frame done to commit", &delays),
        delay_report("frame done to render", &split.to_render),
        delay_report("render to commit", &split.to_commit),
        delays.len(),
        delays.len() + left_out.len(),
        after(Some(Outcome::Exhausted)),
        after(Some(Outcome::Skipped)),
        after(Some(Outcome::Bufferless)),
        after(None),
    )
}

/// Runs vkcube for `VKCUBE_FRAMES` frames with host `renderer`, in a session started as
/// `launch` says that ends with vkcube, and returns the frame lines.
fn vkcube_session(
    test: &str,
    renderer: HostRenderer,
    launch: Launch,
) -> (NestedSession, Vec<FrameLine>) {
    let artifacts = Artifacts::new(test);
    let vkcube = format!(
        "exec vkcube --wsi wayland --c {VKCUBE_FRAMES} >'{}' 2>&1",
        artifacts.path("vkcube.log").display()
    );
    let host = Host::full_hd(renderer, 1.0);
    let args = ["--run", vkcube.as_str(), "--exit-when-clients-exit"];
    let mut s = NestedSession::start_with(artifacts, host, &args, launch);
    s.expect_exit(0, RUN_TIMEOUT);
    let lines = s.stats();
    (s, lines)
}

/// The steady state of a vkcube run: from `WARM_UP` after the first submitted frame to
/// `WIND_DOWN` before the last one.
fn steady_state(lines: &[FrameLine]) -> (u64, u64) {
    let submitted: Vec<u64> = lines
        .iter()
        .filter(|l| l.outcome == Outcome::Submitted)
        .map(|l| l.t_render)
        .collect();
    let (Some(first), Some(last)) = (submitted.first(), submitted.last()) else {
        panic!("vkcube presented nothing");
    };
    let (from, to) = (first + WARM_UP, last.saturating_sub(WIND_DOWN));
    assert!(from < to, "vkcube ran too briefly: {first}..{last}");
    (from, to)
}

/// A delay of P2 (sorted nanoseconds), named `what`: over how many frames, and its
/// quantiles.
fn delay_report(what: &str, delays: &[u64]) -> String {
    format!("{what} over {} frames: {}", delays.len(), quantiles(delays))
}

/// The smallest, p50, p99 and largest of the sorted `nanos`, in milliseconds.
fn quantiles(nanos: &[u64]) -> String {
    let at = |q: f64| nanos[((nanos.len() - 1) as f64 * q).round() as usize] as f64 / 1e6;
    format!(
        "min {:.3} ms, p50 {:.3} ms, p99 {:.3} ms, max {:.3} ms",
        at(0.0),
        at(0.5),
        at(0.99),
        at(1.0)
    )
}

fn summary(lines: &[FrameLine], p2: &P2Report, from: u64, to: u64) -> String {
    let count = |outcome| lines.iter().filter(|l| l.outcome == outcome).count();
    let max_in_flight = lines.iter().filter_map(|l| l.in_flight).max();
    let delays = pacing_rules::done_to_commit_delays(lines, from, to);
    let intervals = pacing_rules::frame_done_intervals(lines, from, to);
    let mut text = format!(
        "{} lines: {} submitted, {} skipped, {} exhausted, {} bufferless; max in flight {:?}\n\
         P2': {} frame dones with work, {} not followed within the host period of {} \
         ({:.2}% kept)\n",
        lines.len(),
        count(Outcome::Submitted),
        count(Outcome::Skipped),
        count(Outcome::Exhausted),
        count(Outcome::Bufferless),
        max_in_flight,
        p2.considered,
        p2.violations.len(),
        p2.host_period
            .map_or("(none)".to_owned(), |p| format!("{:.3} ms", p as f64 / 1e6)),
        p2.kept() * 100.0
    );
    if !intervals.is_empty() {
        text.push_str(&format!(
            "frame done intervals over {}: {}\n",
            intervals.len(),
            quantiles(&intervals)
        ));
    }
    if !delays.is_empty() {
        text.push_str(&format!(
            "{}\n",
            delay_report("frame done to commit", &delays)
        ));
    }
    for violation in &p2.violations {
        text.push_str(&format!("  P2' violation: {violation}\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// Seq `seq` starts at `render` ms and commits 1 ms later with two frames in flight; its
    /// frame done, with work, comes at the next multiple of 16 ms.
    fn frame(seq: u64, render: u64) -> FrameLine {
        FrameLine {
            seq,
            t_render: render * MS,
            t_commit: Some((render + 1) * MS),
            t_frame_done: Some((render / 16 + 1) * 16 * MS),
            outcome: Outcome::Submitted,
            ack: None,
            work_at_done: Some(true),
            in_flight: Some(2),
            wakeups: 1,
        }
    }

    #[test]
    fn p2_report_gives_the_spread_of_each_part_with_the_host_and_the_frames_in_flight() {
        // Each attempt starts 2 ms after the previous frame done: 2 + 1 = 3 ms in all.
        let lines: Vec<FrameLine> = (0..5).map(|i| frame(i + 1, 16 * i + 2)).collect();

        let report = p2_report(HostRenderer::Vulkan, &lines, 0, 64 * MS);

        for expected in [
            "Vulkan",
            "host period 16.000 ms",
            "max in flight 2",
            "frame done to commit over 4 frames: min 3.000 ms, p50 3.000 ms, p99 3.000 ms, \
             max 3.000 ms",
            "frame done to render over 4 frames: min 2.000 ms",
            "render to commit over 4 frames: min 1.000 ms",
        ] {
            assert!(report.contains(expected), "{expected:?} in\n{report}");
        }
    }

    /// A frame done with work whose next attempt found the swapchain exhausted is not in
    /// P2's delays; the report says how many it left out, and why.
    #[test]
    fn p2_report_counts_the_frame_dones_with_work_it_leaves_out() {
        let mut lines: Vec<FrameLine> = (0..5).map(|i| frame(i + 1, 16 * i + 2)).collect();
        lines[2] = FrameLine {
            outcome: Outcome::Exhausted,
            t_commit: None,
            t_frame_done: None,
            work_at_done: None,
            in_flight: None,
            ..frame(3, 34)
        };

        let report = p2_report(HostRenderer::Vulkan, &lines, 0, 64 * MS);

        for expected in [
            "frame done to commit over 2 frames",
            "P2 measures 2 of 3 frame dones with work; after the others: 1 exhausted, \
             0 skipped, 0 bufferless, 0 no attempt",
        ] {
            assert!(report.contains(expected), "{expected:?} in\n{report}");
        }
    }
}
