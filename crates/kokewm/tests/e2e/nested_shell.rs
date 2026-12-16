// SPDX-License-Identifier: GPL-3.0-or-later
//! F1's edges and glass combinations on a nested kokewm (m6-plan F1, 6.1's `nested_shell_edges`
//! and `nested_shell_device_lost`, 付録 C の C-21; judgment-log 77.7's J-4429): kokewm in sway
//! with `--debug-allow-gpu-lost`, wobbly at Wayfire's springs, its state directory, and the C#
//! launcher building `nested_shell/ShellEdges.cs` (every window opens at one place; a frame of
//! glass whose insets follow the window's state, and a title bar the policy rebuilds from the
//! title for app id `kokewm-ui-sample`). The shell's clients are bound (`shell_bound`), and
//! three windows play the scenes of `shell_glass`: a maximized one under the glass, the rebuilt
//! one, and one under the glass on top, which is dragged with wobbly before the edges. The
//! edges wait for the source's generation to pass the launcher's trial (else the hang's kill
//! fails the trial and the next host runs the skel's default policy).
//!
//! - `nested_shell_edges` takes the e2e edges (lock, DPMS, a loss, the host's hang and GiveUp,
//!   then a lock and a loss with kokeWM's own decorations); after each the bound clients are
//!   told what they were told before, their census is back and one GPU device is left
//!   (`shell_edges::EdgeRig`), and each scene's window is drawn as its edge leaves it.
//! - `nested_shell_device_lost` takes ten losses in a row with the same clients and windows:
//!   after each, the same, and the glass blurs again on the new device.
//!
//! Both end with kokeWM's window closed from the host, exit code 0 and clean exit checks.

use crate::artifacts::Artifacts;
use crate::nested_policy::{CsPolicy, expect_ui_taken};
use crate::nested_session::STATS;
use crate::policy_source::{self, Source, repository_file};
use crate::shell_bound::ShellBound;
use crate::shell_edges::{Edge, EdgeRig};
use crate::shell_glass::{AwaitedRebuild, GlassWindow, MaximizedWindow, Scenes};
use crate::shell_ipc::Ipc;
use crate::stats_log;
use crate::sway::STILL_ANIMATIONS;

/// The policy's source, from the repository's root.
const POLICY: &str = "crates/kokewm/tests/e2e/nested_shell/ShellEdges.cs";
/// The app ids of the maximized window and of the one dragged (both under the glass).
const MAXIMIZED_APP: &str = "shell-maximized";
const GLASS_APP: &str = "shell-glass";
/// `nested_shell_edges`' edges: the host's last, then a lock and a loss after its GiveUp.
const EDGES: [Edge; 7] = [
    Edge::Lock,
    Edge::Dpms,
    Edge::DeviceLoss,
    Edge::PolicyHang,
    Edge::GiveUp,
    Edge::Lock,
    Edge::DeviceLoss,
];
/// How many losses `nested_shell_device_lost` injects (m6-plan 4.9's ten of an L3).
const LOSSES: usize = 10;
/// What the launcher logs once the source's generation ran its trial (ten seconds, a request
/// answered): a host killed before then fails the trial, and the next one runs the skel's
/// default policy instead of the source.
const TRUSTED: &str = "is the last good one";

/// The session of [`POLICY`], and its IPC.
fn session(name: &str) -> (CsPolicy, Ipc) {
    let transitions = STILL_ANIMATIONS
        .split("[effects")
        .next()
        .expect("the transitions");
    let policy = repository_file(POLICY);
    let source = Source {
        files: &[("ShellEdges.cs", &policy)],
        state: None,
        cache: None,
        animations: transitions,
        args: &["--debug-allow-gpu-lost"],
    };
    let (p, _) = policy_source::start(Artifacts::new(name), &source);
    let ipc = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm);
    (p, ipc)
}

#[test]
fn nested_shell_edges() {
    let (mut p, ipc) = session("nested_shell_edges");
    {
        let kokewm = &p.s.kokewm;
        let mut bound = ShellBound::bind(kokewm, &ipc);
        let mut maximized = MaximizedWindow::glass(kokewm, &ipc, MAXIMIZED_APP);
        let mut rebuilt = AwaitedRebuild::map(kokewm, &ipc);
        let mut glass = GlassWindow::map(kokewm, &ipc, GLASS_APP);
        let stats = p.s.artifacts.path(STATS);
        glass.drag(&mut p.s.sway, || stats_log::read(&stats));
        bound.until("the three windows on the bar", |told| {
            told.toplevels.len() == 3
        });
        trusted(&p);
        let mut scenes = Scenes(vec![&mut maximized, &mut rebuilt, &mut glass]);
        EdgeRig::new(kokewm, &ipc).run(&EDGES, &mut bound, &mut scenes);
    }
    expect_ui_taken(&p);
    p.s.close_from_host();
}

#[test]
fn nested_shell_device_lost() {
    let (mut p, ipc) = session("nested_shell_device_lost");
    {
        let kokewm = &p.s.kokewm;
        let mut bound = ShellBound::bind(kokewm, &ipc);
        let mut maximized = MaximizedWindow::glass(kokewm, &ipc, MAXIMIZED_APP);
        let mut rebuilt = AwaitedRebuild::map(kokewm, &ipc);
        let mut glass = GlassWindow::map(kokewm, &ipc, GLASS_APP);
        bound.until("the three windows on the bar", |told| {
            told.toplevels.len() == 3
        });
        trusted(&p);
        let mut scenes = Scenes(vec![&mut maximized, &mut rebuilt, &mut glass]);
        EdgeRig::new(kokewm, &ipc).run(&[Edge::DeviceLoss; LOSSES], &mut bound, &mut scenes);
    }
    expect_ui_taken(&p);
    p.s.close_from_host();
}

/// Waits until the source's generation passed its trial (its placements answered the
/// windows), so that the edges' kills fail no trial.
fn trusted(p: &CsPolicy) {
    p.wait_for_host_line("the source's trial passed", 1, |l| l.contains(TRUSTED));
}
