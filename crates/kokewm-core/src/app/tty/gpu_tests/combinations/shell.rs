// SPDX-License-Identifier: GPL-3.0-or-later
//! m6-plan F1's rows of the TTY (6.1, 7.1's s11-edges; judgment-log 77.6's J-4399): the edges
//! no nested or headless kokewm has, taken with the shell's clients bound, on this machine's
//! heads on the fake KMS device and seat (DP-2 and DP-4 driven, HDMI-A-2 off). The clients are
//! those of e2e's `shell_bound`, in one client: a bar (wlr-foreign-toplevel at version 3 and
//! ext-workspace), a display tool (wlr-output-management at version 4) and an output-power watch
//! (a control of each output), with a window on DP-4.
//!
//! - A VT round trip leaves what they were told and the shell's census as they were.
//! - DPMS: the watch's control of DP-4 asks it off and on; it is told both modes, DP-4 is driven
//!   again, and the rest is told as before.
//! - An output's hot-plug: DP-4 goes, its window moves onto DP-2, its head is finished, its
//!   group removed and its control told `failed`, the bar's and the display tool's managers
//!   live on; once the clients let go of what went (as waybar and wdisplays do) and DP-4 comes
//!   back, the window goes home, a new head, group and control of DP-4 are told as before the
//!   unplug, and the shell's census is as it was.

use std::collections::{BTreeMap, BTreeSet};

use koke_geom::{GlobalLogical, Point, Rect};
use koke_gpu::testing::GpuSlot;
use koke_resource::census::CensusKey;

use super::super::Session;
use super::super::output_change::{DESK, DP4, on};
use crate::app::census_keys::{
    SHELL_OUTPUT_CONFIGURATIONS, SHELL_OUTPUT_HEADS, SHELL_OUTPUT_MODES, SHELL_OUTPUT_POWERS,
    SHELL_TOPLEVEL_HANDLES, SHELL_WORKSPACE_HANDLES,
};
use crate::app::policy::bridge::Effect;
use crate::testkit::client::{
    ClientOutputManager, ClientOutputPower, ClientTaskbar, ClientToplevel, ClientWorkspaces,
    OutputManagementEvent, OutputPowerEvent, POWER_OFF, POWER_ON, ShmContents, TaskbarEvent,
    TestClient,
};
use crate::wm::ops::WmOp;

/// The census kinds of the shell's clients (m6-plan 4.4a's ledger).
const SHELL_KINDS: [CensusKey; 6] = [
    SHELL_TOPLEVEL_HANDLES,
    SHELL_WORKSPACE_HANDLES,
    SHELL_OUTPUT_HEADS,
    SHELL_OUTPUT_MODES,
    SHELL_OUTPUT_CONFIGURATIONS,
    SHELL_OUTPUT_POWERS,
];

/// What the shell's clients were told, of what is live.
#[derive(Clone, Debug, PartialEq)]
struct Told {
    /// The toplevels not closed: their app ids, the outputs they are on and their states
    /// (sorted).
    toplevels: Vec<(String, Vec<String>, Vec<u32>)>,
    /// The outputs of the workspace groups not removed (each output is one group).
    groups: BTreeSet<String>,
    /// The heads not finished.
    heads: Vec<LiveHead>,
    /// The events of the watch's latest control of each output, by output.
    powers: BTreeMap<String, Vec<OutputPowerEvent>>,
}

/// A head the display tool was told of and not finished.
#[derive(Clone, Debug, PartialEq)]
struct LiveHead {
    name: String,
    enabled: bool,
    position: Option<(i32, i32)>,
    scale: Option<f64>,
}

/// The shell's clients, in one client of the session.
struct Shell {
    client: TestClient,
    bound: Bound,
}

/// What the shell's client bound and took.
struct Bound {
    taskbar: ClientTaskbar,
    workspaces: ClientWorkspaces,
    heads: ClientOutputManager,
    /// The watch's controls, in the order taken, with their outputs.
    controls: Vec<(String, ClientOutputPower)>,
    /// The wl_outputs the watch took a control of, by their place in the client's list.
    watched: usize,
    /// What the client let go of: controls, heads, modes and groups.
    let_go: LetGo,
}

/// What [`Shell::let_go_of_the_gone`] destroyed or released.
#[derive(Default)]
struct LetGo {
    controls: BTreeSet<usize>,
    heads: BTreeSet<usize>,
    modes: BTreeSet<usize>,
    groups: BTreeSet<usize>,
}

impl Shell {
    /// Binds the managers and takes a control of each output, once the heads are told.
    fn bind(s: &mut Session) -> Self {
        let mut client = s.connect();
        let taskbar = client
            .bind_taskbar(3)
            .expect("the foreign-toplevel manager");
        let workspaces = client.bind_workspaces().expect("the workspace manager");
        let heads = client.bind_output_manager(4).expect("the output manager");
        let mut shell = Self {
            client,
            bound: Bound {
                taskbar,
                workspaces,
                heads,
                controls: Vec::new(),
                watched: 0,
                let_go: LetGo::default(),
            },
        };
        shell.until(s, "the heads are told", |c, b| {
            c.output_serial(b.heads).is_some()
        });
        shell.watch_new_outputs();
        shell
    }

    /// Iterates the session with the client until `done` holds of it.
    fn until(
        &mut self,
        s: &mut Session,
        what: &str,
        mut done: impl FnMut(&TestClient, &Bound) -> bool,
    ) {
        let bound = &self.bound;
        s.until(&mut self.client, what, |_, c| done(c, bound));
    }

    /// Takes a control of each wl_output bound since the last look.
    fn watch_new_outputs(&mut self) {
        let names = self.client.output_names();
        for name in &names[self.bound.watched..] {
            let control = self.client.output_power(name).expect("a power control");
            self.bound.controls.push((name.clone(), control));
        }
        self.bound.watched = names.len();
    }

    /// A window, put on the output named `output` at `at`.
    fn map_on(
        &mut self,
        s: &mut Session,
        at: Point<f64, GlobalLogical>,
        output: &str,
    ) -> ClientToplevel {
        let toplevel = self.client.create_toplevel().expect("a toplevel");
        self.client
            .set_app_id(toplevel, "shell-edges")
            .expect("an app id");
        self.until(s, "the toplevel is configured", |c, _| {
            c.is_configured(toplevel)
        });
        self.client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
            .expect("the buffer commit");
        s.until(&mut self.client, "the window is mapped", |s, _| {
            !s.app.runtime.state().windows().world().windows.is_empty()
        });
        let state = s.app.runtime.state_mut();
        let window = state.windows().world().windows[0].clone();
        let placed = Rect::new(at, window.rect.size()).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(window.id, placed)));
        self.until(s, "the window is on its output", |c, _| {
            c.entered_output_names(toplevel) == [output]
        });
        toplevel
    }

    /// What the clients were told so far.
    fn told(&self) -> Told {
        told_by(&self.client, &self.bound)
    }

    /// Iterates until the clients were told `expected`.
    fn expect_told(&mut self, s: &mut Session, what: &str, expected: &Told) {
        self.until(s, what, |c, b| {
            b.still_live(c);
            told_by(c, b) == *expected
        });
    }

    /// Lets go of what went, once each, as waybar and wdisplays do: the controls told
    /// `failed`, the finished heads and modes, the removed groups.
    fn let_go_of_the_gone(&mut self) {
        let (c, b) = (&mut self.client, &mut self.bound);
        let failed: Vec<(usize, ClientOutputPower)> = b
            .controls
            .iter()
            .enumerate()
            .filter(|(i, (_, control))| {
                !b.let_go.controls.contains(i)
                    && c.output_power_events(*control)
                        .contains(&OutputPowerEvent::Failed)
            })
            .map(|(i, (_, control))| (i, *control))
            .collect();
        for (i, control) in failed {
            c.destroy_output_power(control);
            b.let_go.controls.insert(i);
        }
        for head in c.told_heads(b.heads) {
            let Some(handle) = head.head.filter(|_| head.finished) else {
                continue;
            };
            for mode in head.modes {
                if c.told_mode(mode).finished && b.let_go.modes.insert(mode.0) {
                    c.release_output_mode(mode);
                }
            }
            if b.let_go.heads.insert(handle.0) {
                c.release_output_head(handle);
            }
        }
        let removed: Vec<usize> = c
            .workspace_groups(b.workspaces)
            .iter()
            .enumerate()
            .filter(|(i, g)| g.removed && !b.let_go.groups.contains(i))
            .map(|(i, _)| i)
            .collect();
        for i in removed {
            c.destroy_workspace_group(b.workspaces, i);
            b.let_go.groups.insert(i);
        }
    }
}

impl Bound {
    /// Panics if a manager of `c` finished.
    fn still_live(&self, c: &TestClient) {
        assert!(
            !c.taskbar_events(self.taskbar)
                .contains(&TaskbarEvent::Finished),
            "the foreign-toplevel manager finished"
        );
        assert!(
            !c.workspaces_finished(self.workspaces),
            "the workspace manager finished"
        );
        assert!(
            !c.output_management_events().iter().any(
                |e| matches!(e, OutputManagementEvent::ManagerFinished(m) if *m == self.heads)
            ),
            "the output manager finished"
        );
    }
}

/// What `c`, the client that bound `shell`, was told.
fn told_by(c: &TestClient, shell: &Bound) -> Told {
    let toplevels = c
        .taskbar_toplevels(shell.taskbar)
        .into_iter()
        .filter(|t| !t.closed)
        .map(|t| {
            let mut state = t.state;
            state.sort_unstable();
            (t.app_id, t.outputs, state)
        })
        .collect();
    let groups = c
        .workspace_groups(shell.workspaces)
        .iter()
        .filter(|g| !g.removed)
        .flat_map(|g| g.outputs.iter().cloned())
        .collect();
    let heads = c
        .told_heads(shell.heads)
        .into_iter()
        .filter(|h| !h.finished)
        .map(|h| LiveHead {
            name: h.name,
            enabled: h.enabled,
            position: h.position,
            scale: h.scale,
        })
        .collect();
    let powers = shell
        .controls
        .iter()
        .enumerate()
        .filter(|(i, _)| !shell.let_go.controls.contains(i))
        .map(|(_, (output, control))| (output.clone(), c.output_power_events(*control)))
        .collect();
    Told {
        toplevels,
        groups,
        heads,
        powers,
    }
}

/// The counts of the shell's census kinds.
fn shell_counts(s: &Session) -> Vec<u64> {
    let census = s.census();
    SHELL_KINDS.iter().map(|&k| census.count(k)).collect()
}

/// The session of [`DESK`], with the shell's clients bound and a window on DP-4, settled.
fn desk_with_the_shell() -> (Session, tempfile::TempDir, Shell, ClientToplevel) {
    let (mut s, dir) = on(DESK);
    let mut shell = Shell::bind(&mut s);
    let window = shell.map_on(&mut s, Point::new(620.0, 20.0), "DP-4");
    shell.until(&mut s, "the bar is told of the window on DP-4", |c, b| {
        told_by(c, b)
            .toplevels
            .iter()
            .any(|(_, outputs, _)| outputs == &["DP-4"])
    });
    s.until_no_flip_pending("the frames are flipped");
    (s, dir, shell, window)
}

/// A VT round trip leaves what the shell's clients were told and their census as they were;
/// no manager finishes.
#[test]
fn the_shells_clients_stay_bound_across_a_vt_round_trip() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir, mut shell, _window) = desk_with_the_shell();
    let before = shell.told();
    assert_eq!(
        before.groups,
        BTreeSet::from(["DP-2".to_owned(), "DP-4".to_owned()])
    );
    assert_eq!(before.powers.len(), 2, "{before:?}");
    let counts = shell_counts(&s);

    // `Session::round_trip` is of one head: both heads' resume frames flip before the
    // census comparison is due, two seconds after the first.
    s.pause();
    for _ in 0..5 {
        s.iterate(Some(&mut shell.client));
    }
    s.activate();
    s.until(&mut shell.client, "the census comparison is due", |s, _| {
        s.app.session.deadline().is_some()
    });
    s.until(&mut shell.client, "the census is compared", |s, _| {
        s.app.session.deadline().is_none()
    });
    s.until_no_flip_pending("the resume's frames are flipped");
    shell.expect_told(&mut s, "after the VT round trip", &before);
    assert_eq!(shell_counts(&s), counts, "the shell's census");
    s.end();
}

/// DPMS on the TTY, with the shell's clients bound: the watch's control of DP-4 asks it off
/// and is told `mode(off)`, then on and is told `mode(on)`; DP-4 is driven again, and the rest
/// is told as before.
#[test]
fn the_shells_clients_stay_bound_across_dpms() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir, mut shell, _window) = desk_with_the_shell();
    let before = shell.told();
    let counts = shell_counts(&s);
    let (_, dp4) = *shell
        .bound
        .controls
        .iter()
        .find(|(output, _)| output == "DP-4")
        .expect("DP-4's control");

    shell.client.set_output_power_mode(dp4, POWER_OFF);
    shell.until(&mut s, "DP-4 is told off", |c, _| {
        c.output_power_events(dp4).last() == Some(&OutputPowerEvent::Mode(POWER_OFF))
    });
    shell.client.set_output_power_mode(dp4, POWER_ON);
    shell.until(&mut s, "DP-4 is told on", |c, _| {
        c.output_power_events(dp4).last() == Some(&OutputPowerEvent::Mode(POWER_ON))
    });
    assert!(s.driven().contains_key(&DP4), "DP-4 is driven");

    let mut expected = before.clone();
    expected
        .powers
        .get_mut("DP-4")
        .expect("DP-4's control")
        .extend([
            OutputPowerEvent::Mode(POWER_OFF),
            OutputPowerEvent::Mode(POWER_ON),
        ]);
    shell.expect_told(&mut s, "after DPMS", &expected);
    s.until_no_flip_pending("the frames are flipped");
    assert_eq!(shell_counts(&s), counts, "the shell's census");
    s.end();
}

/// An output's hot-plug with the shell's clients bound (s11-edges): DP-4 goes, its window moves
/// onto DP-2, its head is finished, its group removed and its control told `failed`, while the
/// managers live on; DP-4 comes back once they let go of what went, the window goes home, and
/// the new head, group and control of DP-4 are told as before; the shell's census is as it was.
#[test]
fn the_shells_clients_follow_an_outputs_hotplug() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir, mut shell, _window) = desk_with_the_shell();
    let before = shell.told();
    let counts = shell_counts(&s);
    let dp4_bound = shell
        .client
        .output_names()
        .iter()
        .filter(|n| *n == "DP-4")
        .count();

    s.app.kms.set_connected(DP4.0, false);
    s.udev.connectors_changed();
    shell.until(&mut s, "DP-4 goes", |_, _| true);
    s.until_app("DP-4 is not driven", |s| !s.driven().contains_key(&DP4));
    shell.until(&mut s, "the clients are told DP-4 went", |c, b| {
        b.still_live(c);
        let told = told_by(c, b);
        told.toplevels
            .iter()
            .all(|(_, outputs, _)| outputs == &["DP-2"])
            && told.groups == BTreeSet::from(["DP-2".to_owned()])
            && told.heads.iter().all(|h| h.name != "DP-4")
            && told.powers["DP-4"].last() == Some(&OutputPowerEvent::Failed)
    });
    let gone = shell.told();
    assert_eq!(gone.powers["DP-2"], before.powers["DP-2"], "DP-2's control");
    assert_eq!(
        gone.heads,
        before
            .heads
            .iter()
            .filter(|h| h.name != "DP-4")
            .cloned()
            .collect::<Vec<_>>(),
        "the other heads"
    );
    shell.let_go_of_the_gone();

    s.app.kms.set_connected(DP4.0, true);
    s.udev.connectors_changed();
    shell.until(&mut s, "DP-4 is bound again", |c, _| {
        c.output_names().iter().filter(|n| *n == "DP-4").count() > dp4_bound
    });
    s.until_app("DP-4 is driven", |s| s.driven().contains_key(&DP4));
    shell.watch_new_outputs();
    shell.expect_told(&mut s, "after DP-4 came back", &before);
    s.until_no_flip_pending("the frames are flipped");
    assert_eq!(shell_counts(&s), counts, "the shell's census");
    s.end();
}
