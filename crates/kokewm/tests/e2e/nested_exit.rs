// SPDX-License-Identifier: GPL-3.0-or-later
//! How a nested session ends, with either host renderer: closed by the host (0), the host
//! gone (5), and SIGTERM while vkcube animates (0, with the census check passing). Each
//! also checks kokewm's log for failed exit checks, which exit code 5 would hide. And
//! `--exit-when-clients-exit` does not wait for the supervised services' clients.

use std::fs;
use std::time::Duration;

use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::nested_session::{EXIT_TIMEOUT, Host, NestedSession};
use crate::pattern_window::PatternWindow;
use crate::stats_log::Outcome;
use crate::sway::HostRenderer;
use crate::sway::STILL_ANIMATIONS;

/// Frames vkcube must have had presented before the SIGTERM (one second at 60 Hz).
const FRAMES_BEFORE_SIGTERM: usize = 60;
const VKCUBE_TIMEOUT: Duration = Duration::from_secs(20);

#[test]
fn nested_host_close_exits_0() {
    for renderer in HostRenderer::ALL {
        let artifacts = Artifacts::new(&format!("nested_host_close_exits_0/{renderer:?}"));
        let mut s = NestedSession::start(artifacts, Host::full_hd(renderer, 1.0), &[]);
        let _window = PatternWindow::open(&s.kokewm, 1);
        s.close_from_host();
        s.assert_acks_in_order();
    }
}

#[test]
fn nested_host_killed_exits_5() {
    for renderer in HostRenderer::ALL {
        let artifacts = Artifacts::new(&format!("nested_host_killed_exits_5/{renderer:?}"));
        let mut s = NestedSession::start(artifacts, Host::full_hd(renderer, 1.0), &[]);
        let _window = PatternWindow::open(&s.kokewm, 1);
        s.sway.kill_sway();
        s.expect_exit(5, EXIT_TIMEOUT);
    }
}

/// SIGTERM at an arbitrary moment while vkcube animates: kokewm holds a live dmabuf client
/// and usually a host frame waiting for its frame done. The signal must end the session
/// through the exit checks (not kill it on a driver thread), with exit code 0. Whether GPU
/// work is still in flight at that moment is left to chance here; the GPU tests of the
/// nested app (`app/nested/gpu_tests.rs`) exit with a frame in flight on purpose.
#[test]
fn nested_sigterm_mid_frame_exits_0() {
    for renderer in HostRenderer::ALL {
        sigterm_mid_frame(renderer);
    }
}

fn sigterm_mid_frame(renderer: HostRenderer) {
    let artifacts = Artifacts::new(&format!("nested_sigterm_mid_frame_exits_0/{renderer:?}"));
    let vkcube = format!(
        "exec vkcube --wsi wayland --c 600 >'{}' 2>&1",
        artifacts.path("vkcube.log").display()
    );
    let host = Host::full_hd(renderer, 1.0);
    let mut s = NestedSession::start(artifacts, host, &["--run", &vkcube]);
    let running = poll(VKCUBE_TIMEOUT, Duration::from_millis(50), || {
        let submitted = s
            .stats()
            .iter()
            .filter(|l| l.outcome == Outcome::Submitted)
            .count();
        (submitted >= FRAMES_BEFORE_SIGTERM).then_some(())
    });
    assert!(
        running.is_some(),
        "vkcube's frames did not reach {FRAMES_BEFORE_SIGTERM} presents within \
         {VKCUBE_TIMEOUT:?}"
    );
    s.kokewm.signal(Signal::SIGTERM);
    s.expect_exit(0, EXIT_TIMEOUT);
    s.assert_acks_in_order();
}

/// D7: `--exit-when-clients-exit` waits for the `--run` clients, not for kokeWM's helpers: a
/// `[[startup]]` entry whose shell started a Wayland client that stays (`wl-paste --watch`,
/// in the entry's process group) does not keep the session once the `--run` client ended.
#[test]
fn nested_exit_when_clients_exit_does_not_wait_for_the_services() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    assert!(
        std::env::split_paths(&path).any(|dir| dir.join("wl-paste").is_file()),
        "wl-paste (package wl-clipboard) is not installed"
    );
    let artifacts = Artifacts::new("nested_exit_when_clients_exit_does_not_wait_for_the_services");
    let started = artifacts.path("watching");
    let config = artifacts.path("config");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    let entry = format!(
        "wl-paste --watch cat >/dev/null & touch '{}'; wait",
        started.display()
    );
    fs::write(
        config.join("config.toml"),
        format!(
            "[ime]\nenabled = false\n\n[[startup]]\ncommand = [\"sh\", \"-c\", {entry:?}]\n\
             {STILL_ANIMATIONS}"
        ),
    )
    .expect("kokewm's configuration");
    let run = format!(
        "until [ -e '{}' ]; do sleep 0.1; done; sleep 1",
        started.display()
    );
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let mut s = NestedSession::start(
        artifacts,
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &[
            "--config-dir",
            &config,
            "--run",
            &run,
            "--exit-when-clients-exit",
        ],
    );

    s.expect_exit(0, EXIT_TIMEOUT);
    assert!(
        s.kokewm
            .log()
            .lines()
            .any(|l| l.contains("started client") && l.contains("service=Startup(0)")),
        "the startup entry was started"
    );
}
