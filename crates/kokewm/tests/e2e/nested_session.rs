// SPDX-License-Identifier: GPL-3.0-or-later
//! A kokewm under test nested in its own headless sway, run with the validation layer
//! fatal (exit code 2; only a timing measurement turns it off, see `Launch::validation`),
//! the census check at exit (exit code 3) and frame statistics; the setting of every
//! `nested_*` test.

use std::time::Duration;

use crate::ack_order::{self, AckReport};
use crate::artifacts::Artifacts;
use crate::commit_trace;
use crate::deadline::poll;
use crate::kokewm::{Kokewm, Launch};
use crate::stats_log::{self, FrameLine};
use crate::sway::{HeadlessSway, HostRenderer};
use crate::wire_log::{self, WindowEvent};

/// kokewm's initial window size (`--nested-size` default), logical.
pub(crate) const NESTED_SIZE: (i32, i32) = (1280, 800);
/// kokeWM's window in sway: the criteria of `swaymsg` commands.
pub(crate) const WINDOW: &str = "[app_id=kokewm-nested]";
/// How long kokewm may take to exit once asked to.
pub(crate) const EXIT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long kokewm may take to answer the host's configures.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);
/// The frame statistics' file in the artifacts.
pub(crate) const STATS: &str = "stats.log";

/// The host sway: its renderer and its one output's mode and scale.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Host {
    pub(crate) renderer: HostRenderer,
    pub(crate) size: (u32, u32),
    pub(crate) scale: f64,
}

impl Host {
    /// A 1920x1080 output (grim is exact at the scales 1, 1.25, 1.5 and 2 there).
    pub(crate) fn full_hd(renderer: HostRenderer, scale: f64) -> Self {
        Self {
            renderer,
            size: (1920, 1080),
            scale,
        }
    }
}

/// A buffer kokewm committed to the host window.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostBuffer {
    /// Its size in pixels.
    pub(crate) size: Option<(i32, i32)>,
    /// Its viewport destination: the window's logical size.
    pub(crate) dst: Option<(i32, i32)>,
}

/// A running nested session. Dropping it ends kokewm, then sway.
pub(crate) struct NestedSession {
    pub(crate) kokewm: Kokewm,
    pub(crate) sway: HeadlessSway,
    pub(crate) artifacts: Artifacts,
}

impl NestedSession {
    /// Starts sway as `host` and kokewm in it with `args` after `--backend nested
    /// --validation fatal --census-check --stats` (the validation as `launch` says, for
    /// [`Self::start_with`]). Logs and statistics go to `artifacts`.
    pub(crate) fn start(artifacts: Artifacts, host: Host, args: &[&str]) -> Self {
        Self::start_with(artifacts, host, args, Launch::default())
    }

    /// Like [`Self::start`], with kokewm started as `launch` says.
    pub(crate) fn start_with(
        artifacts: Artifacts,
        host: Host,
        args: &[&str],
        launch: Launch,
    ) -> Self {
        let sway = Self::start_host(&artifacts, host);
        Self::start_in(sway, artifacts, args, launch)
    }

    /// Starts sway as `host`, its logs kept in `artifacts`: the first half of
    /// [`Self::start_with`], for a test that prepares the host before kokewm starts (its
    /// input devices, say).
    pub(crate) fn start_host(artifacts: &Artifacts, host: Host) -> HeadlessSway {
        let (w, h) = host.size;
        let mut sway = HeadlessSway::start(host.renderer, w, h, host.scale);
        sway.keep_logs_in(artifacts.dir());
        sway
    }

    /// Starts kokewm in `sway` as [`Self::start_with`] does: the second half of it.
    pub(crate) fn start_in(
        sway: HeadlessSway,
        artifacts: Artifacts,
        args: &[&str],
        launch: Launch,
    ) -> Self {
        let stats = artifacts.path(STATS);
        let stats = stats.to_str().expect("a UTF-8 artifact path");
        let mut all = vec![
            "--backend",
            "nested",
            "--validation",
            launch.validation,
            "--census-check",
            "--stats",
            stats,
        ];
        all.extend_from_slice(args);
        let kokewm = Kokewm::start(&sway, &artifacts, &all, launch);
        Self {
            kokewm,
            sway,
            artifacts,
        }
    }

    /// Closes kokeWM's window from the host (`xdg_toplevel.close`) and expects exit code 0,
    /// with no failed exit check logged (see [`Self::expect_exit`]).
    pub(crate) fn close_from_host(&mut self) {
        self.sway.swaymsg(&[WINDOW, "kill"]);
        self.expect_exit(0, EXIT_TIMEOUT);
    }

    /// Waits up to `timeout` for kokewm to exit with `code`, and checks that its log reports
    /// no failed exit check (a validation message, a census check failure): its exit code
    /// reports them (2, 3) only where it would be 0.
    ///
    /// # Panics
    /// If kokewm exits otherwise or not in time, or logged a failed exit check.
    pub(crate) fn expect_exit(&mut self, code: i32, timeout: Duration) {
        self.kokewm.expect_exit(code, timeout);
        let failures = self.kokewm.exit_check_failures();
        assert!(
            failures.is_empty(),
            "kokewm exited with {code} but logged failed exit checks:\n{}",
            failures.join("\n")
        );
    }

    /// The host window's events so far.
    pub(crate) fn window_events(&self) -> Vec<WindowEvent> {
        wire_log::window_events(&wire_log::messages(&self.kokewm.log()))
    }

    /// How many buffers kokewm has committed to the host so far.
    pub(crate) fn buffer_commits(&self) -> usize {
        commit_trace::buffer_commits(&self.kokewm.log()).len()
    }

    /// Checks that every buffer kokewm committed to the host so far kept the implicit sync
    /// contract ([`commit_trace::implicit_sync_failures`]).
    ///
    /// # Panics
    /// On any failure of the check.
    pub(crate) fn assert_implicit_sync_kept(&self) {
        let failures = commit_trace::implicit_sync_failures(&self.kokewm.log());
        assert!(
            failures.is_empty(),
            "the implicit sync check failed: {}; see {}",
            failures.join("; "),
            self.artifacts.dir().display()
        );
    }

    /// The last buffer kokewm committed to the host.
    pub(crate) fn last_buffer(&self) -> Option<HostBuffer> {
        self.window_events()
            .into_iter()
            .rev()
            .find_map(|e| match e {
                WindowEvent::Commit {
                    buffer: true,
                    size,
                    dst,
                    ..
                } => Some(HostBuffer { size, dst }),
                _ => None,
            })
    }

    /// Waits until more than `configures` configures have come and kokewm has answered all
    /// of them, its surface having the last one's size; returns the ack report then.
    ///
    /// # Panics
    /// If that takes longer than 10 s.
    pub(crate) fn wait_until_settled(&self, configures: usize) -> AckReport {
        let mut last = AckReport::default();
        let settled = poll(SETTLE_TIMEOUT, POLL, || {
            last = self.ack_report();
            (last.configures > configures && last.settled()).then(|| last.clone())
        });
        settled.unwrap_or_else(|| {
            panic!(
                "kokewm did not answer the host's configures after the first {configures} \
                 within {SETTLE_TIMEOUT:?}: {last:?}"
            )
        })
    }

    /// The configure/ack check of the session so far.
    pub(crate) fn ack_report(&self) -> AckReport {
        ack_order::check(&self.window_events(), NESTED_SIZE)
    }

    /// Checks the configure/ack order of the whole session once kokewm has exited, every
    /// configure answered, and returns the report.
    ///
    /// # Panics
    /// On any failure of the check.
    pub(crate) fn assert_acks_in_order(&self) -> AckReport {
        let report = self.ack_report();
        let failures = report.exit_failures();
        assert!(
            failures.is_empty(),
            "the configure/ack order failed:\n{}\n{report:?}",
            failures.join("\n")
        );
        report
    }

    /// The frame lines written so far.
    pub(crate) fn stats(&self) -> Vec<FrameLine> {
        stats_log::read(&self.artifacts.path(STATS))
    }
}
