// SPDX-License-Identifier: GPL-3.0-or-later
//! The shell's clients F1 keeps bound across the edges (m6-plan F1, 7.1's s11-edges, 4.4a):
//! a bar of waybar's shape (wlr-foreign-toplevel at version 3 and ext-workspace in one
//! client, which destroys the handles it is told are closed or removed, as waybar does), a
//! display tool of wdisplays' shape (wlr-output-management at version 4), an output-power
//! watch (a control of each output) and `kokectl events` (a subscriber of every kind), and
//! what they were told ([`Told`]), which an edge that leaves the session as it was must leave
//! as it was.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use koke_ipc::Received;
use kokewm_core::testkit::client::{
    ClientOutputManager, ClientOutputPower, ClientTaskbar, ClientWorkspaces, OutputManagementEvent,
    OutputPowerEvent, TaskbarEvent, TaskbarToplevel, TestClient, ToldGroup, ToldHead,
    ToldWorkspace, WORKSPACE_ACTIVE, WorkspaceEvent,
};

use crate::deadline::poll;
use crate::kokewm::Kokewm;
use crate::shell_ipc::{Ipc, Subscriber};

/// The census kinds of the shell's clients and the subscribers (m6-plan 4.4a's ledger, 4.7):
/// what an edge or an abnormal shape must bring back to where it was.
pub(crate) const SHELL_KINDS: [&str; 7] = [
    "shell.toplevel_handles",
    "shell.workspace_handles",
    "shell.output_heads",
    "shell.output_modes",
    "shell.output_configurations",
    "shell.output_powers",
    "ipc.subscribers",
];

/// How long kokewm may take to tell the bound clients what an edge changed back.
pub(crate) const TOLD_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);

/// A toplevel as a bar was told of it, as of its latest `done`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToldToplevel {
    pub(crate) app_id: String,
    /// The outputs it is on.
    pub(crate) outputs: Vec<String>,
    /// Its states, in ascending order.
    pub(crate) state: Vec<u32>,
}

/// A head as a display tool was told of it, as of its manager's latest `done`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToldOutput {
    pub(crate) name: String,
    pub(crate) enabled: bool,
    pub(crate) position: Option<(i32, i32)>,
    pub(crate) scale: Option<f64>,
}

/// What the bound clients were told, of what is live.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Told {
    /// The toplevels not closed, in the order the bar was told of them.
    pub(crate) toplevels: Vec<ToldToplevel>,
    /// Each output's workspaces not removed, by name in the order the group has them, with
    /// whether each is active.
    pub(crate) workspaces: BTreeMap<String, Vec<(String, bool)>>,
    /// The heads not finished.
    pub(crate) heads: Vec<ToldOutput>,
    /// The events of each output's power control, by output.
    pub(crate) powers: Vec<(String, Vec<OutputPowerEvent>)>,
}

impl Told {
    /// The live toplevels of what a bar's manager was `told`.
    pub(crate) fn toplevels(told: &[TaskbarToplevel]) -> Vec<ToldToplevel> {
        told.iter()
            .filter(|t| !t.closed)
            .map(|t| {
                let mut state = t.state.clone();
                state.sort_unstable();
                ToldToplevel {
                    app_id: t.app_id.clone(),
                    outputs: t.outputs.clone(),
                    state,
                }
            })
            .collect()
    }

    /// Each output's live workspaces of what a workspace manager told of its `groups` and
    /// `workspaces`.
    pub(crate) fn workspaces(
        groups: &[ToldGroup],
        workspaces: &[ToldWorkspace],
    ) -> BTreeMap<String, Vec<(String, bool)>> {
        let mut by_output = BTreeMap::new();
        for group in groups.iter().filter(|g| !g.removed) {
            let named: Vec<(String, bool)> = group
                .workspaces
                .iter()
                .filter_map(|&w| workspaces.get(w))
                .filter(|w| !w.removed)
                .map(|w| (w.name.clone(), w.state & WORKSPACE_ACTIVE != 0))
                .collect();
            for output in &group.outputs {
                by_output.insert(output.clone(), named.clone());
            }
        }
        by_output
    }

    /// The live heads of what an output manager `told`.
    pub(crate) fn heads(told: &[ToldHead]) -> Vec<ToldOutput> {
        told.iter()
            .filter(|h| !h.finished)
            .map(|h| ToldOutput {
                name: h.name.clone(),
                enabled: h.enabled,
                position: h.position,
                scale: h.scale,
            })
            .collect()
    }

    /// The names of the outputs whose groups have workspaces.
    pub(crate) fn outputs(&self) -> Vec<&str> {
        self.workspaces
            .iter()
            .filter(|(_, w)| !w.is_empty())
            .map(|(o, _)| o.as_str())
            .collect()
    }
}

/// Why the bound clients are not bound any more.
#[derive(Debug)]
pub(crate) enum Unbound {
    /// A client's connection failed (a protocol error, kokewm gone).
    Connection(&'static str, String),
    /// A manager said it sends nothing more.
    Finished(&'static str),
    /// A power control was told `failed`.
    PowerFailed(String),
    /// The subscriber's stream is not well-formed, or kokewm closed it.
    Stream(String),
}

impl fmt::Display for Unbound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connection(who, e) => write!(f, "the {who}'s connection failed: {e}"),
            Self::Finished(what) => write!(f, "the {what} finished"),
            Self::PowerFailed(output) => write!(f, "the power control of {output} failed"),
            Self::Stream(e) => write!(f, "the subscriber's stream: {e}"),
        }
    }
}

/// The handles the bar destroyed (closed toplevels, removed groups and workspaces).
#[derive(Default)]
struct Destroyed {
    toplevels: BTreeSet<usize>,
    groups: BTreeSet<usize>,
    workspaces: BTreeSet<usize>,
}

/// The shell's clients, bound to one kokewm.
pub(crate) struct ShellBound {
    bar: TestClient,
    taskbar: ClientTaskbar,
    workspaces: ClientWorkspaces,
    display: TestClient,
    heads: ClientOutputManager,
    power: TestClient,
    controls: Vec<(String, ClientOutputPower)>,
    events: Subscriber,
    destroyed: Destroyed,
}

impl ShellBound {
    /// Connects the bar, the display tool and the power watch to `kokewm`, and subscribes to
    /// its events over `ipc`. The power watch takes a control of each output it was told of.
    ///
    /// # Panics
    /// If a global is missing.
    pub(crate) fn bind(kokewm: &Kokewm, ipc: &Ipc) -> Self {
        let mut bar = kokewm.connect();
        bar.roundtrip_blocking().expect("a round trip");
        assert_eq!(
            bar.taskbar_global_version(),
            Some(3),
            "foreign-toplevel's version"
        );
        let taskbar = bar.bind_taskbar(3).expect("the foreign-toplevel manager");
        let workspaces = bar.bind_workspaces().expect("the workspace manager");
        let mut display = kokewm.connect();
        display.roundtrip_blocking().expect("a round trip");
        assert_eq!(
            display.output_manager_version(),
            Some(4),
            "output-management's version"
        );
        let heads = display.bind_output_manager(4).expect("the output manager");
        let mut power = kokewm.connect();
        power.roundtrip_blocking().expect("a round trip");
        let controls = power
            .output_names()
            .into_iter()
            .map(|name| {
                let control = power.output_power(&name).expect("a power control");
                (name, control)
            })
            .collect();
        Self {
            bar,
            taskbar,
            workspaces,
            display,
            heads,
            power,
            controls,
            events: ipc.subscribe(),
            destroyed: Destroyed::default(),
        }
    }

    /// Round trips each client, has the bar destroy what it was told is closed or removed,
    /// reads the subscriber, and gives what they were told; or why they are not bound.
    pub(crate) fn settle(&mut self) -> Result<Told, Unbound> {
        for (who, client) in [
            ("bar", &mut self.bar),
            ("display tool", &mut self.display),
            ("power watch", &mut self.power),
        ] {
            client
                .roundtrip_blocking()
                .map_err(|e| Unbound::Connection(who, format!("{e:?}")))?;
        }
        if self.destroy_the_gone() {
            self.bar
                .roundtrip_blocking()
                .map_err(|e| Unbound::Connection("bar", format!("{e:?}")))?;
        }
        self.events
            .read()
            .map_err(|e| Unbound::Stream(e.to_string()))?;
        self.still_live()?;
        Ok(self.told())
    }

    fn still_live(&self) -> Result<(), Unbound> {
        if self
            .bar
            .taskbar_events(self.taskbar)
            .contains(&TaskbarEvent::Finished)
        {
            return Err(Unbound::Finished("foreign-toplevel manager"));
        }
        if self.bar.workspaces_finished(self.workspaces) {
            return Err(Unbound::Finished("workspace manager"));
        }
        if self
            .display
            .output_management_events()
            .iter()
            .any(|e| matches!(e, OutputManagementEvent::ManagerFinished(m) if *m == self.heads))
        {
            return Err(Unbound::Finished("output manager"));
        }
        for (output, control) in &self.controls {
            if self
                .power
                .output_power_events(*control)
                .contains(&OutputPowerEvent::Failed)
            {
                return Err(Unbound::PowerFailed(output.clone()));
            }
        }
        Ok(())
    }

    /// What the clients were told so far (without a round trip).
    pub(crate) fn told(&self) -> Told {
        Told {
            toplevels: Told::toplevels(&self.bar.taskbar_toplevels(self.taskbar)),
            workspaces: Told::workspaces(
                self.bar.workspace_groups(self.workspaces),
                self.bar.told_workspaces(self.workspaces),
            ),
            heads: Told::heads(&self.display.told_heads(self.heads)),
            powers: self
                .controls
                .iter()
                .map(|(output, control)| (output.clone(), self.power.output_power_events(*control)))
                .collect(),
        }
    }

    /// Destroys the handles of closed toplevels and of removed groups and workspaces, once;
    /// whether it destroyed any.
    fn destroy_the_gone(&mut self) -> bool {
        let destroyed = self.destroyed.toplevels.len()
            + self.destroyed.groups.len()
            + self.destroyed.workspaces.len();
        let closed: Vec<usize> = self
            .bar
            .taskbar_toplevels(self.taskbar)
            .iter()
            .enumerate()
            .filter(|(i, t)| t.closed && !self.destroyed.toplevels.contains(i))
            .map(|(i, _)| i)
            .collect();
        for i in closed {
            self.bar
                .destroy_taskbar_handle(self.taskbar, i)
                .expect("a handle the bar was told of");
            self.destroyed.toplevels.insert(i);
        }
        let groups: Vec<usize> = self
            .bar
            .workspace_groups(self.workspaces)
            .iter()
            .enumerate()
            .filter(|(i, g)| g.removed && !self.destroyed.groups.contains(i))
            .map(|(i, _)| i)
            .collect();
        for i in groups {
            self.bar.destroy_workspace_group(self.workspaces, i);
            self.destroyed.groups.insert(i);
        }
        let workspaces: Vec<usize> = self
            .bar
            .told_workspaces(self.workspaces)
            .iter()
            .enumerate()
            .filter(|(i, w)| w.removed && !self.destroyed.workspaces.contains(i))
            .map(|(i, _)| i)
            .collect();
        for i in workspaces {
            self.bar.destroy_workspace(self.workspaces, i);
            self.destroyed.workspaces.insert(i);
        }
        destroyed
            != self.destroyed.toplevels.len()
                + self.destroyed.groups.len()
                + self.destroyed.workspaces.len()
    }

    /// Settles until `done` holds of what the clients were told.
    ///
    /// # Panics
    /// If they are not bound any more, or `done` does not hold within [`TOLD_TIMEOUT`].
    pub(crate) fn until(&mut self, what: &str, done: impl Fn(&Told) -> bool) -> Told {
        let reached = poll(TOLD_TIMEOUT, POLL, || {
            let told = self
                .settle()
                .unwrap_or_else(|e| panic!("{what}: the shell's clients are not bound: {e}"));
            done(&told).then_some(told)
        });
        reached.unwrap_or_else(|| panic!("{what} within {TOLD_TIMEOUT:?}: {:#?}", self.told()))
    }

    /// Settles until the clients were told `expected` again.
    ///
    /// # Panics
    /// If they are not bound any more, or are told something else for [`TOLD_TIMEOUT`].
    pub(crate) fn expect_told(&mut self, what: &str, expected: &Told) {
        let reached = poll(TOLD_TIMEOUT, POLL, || {
            let told = self
                .settle()
                .unwrap_or_else(|e| panic!("{what}: the shell's clients are not bound: {e}"));
            (told == *expected).then_some(())
        });
        assert!(
            reached.is_some(),
            "{what}: the shell's clients were told\n{:#?}\nwhere\n{expected:#?}\nwas due",
            self.told()
        );
    }

    /// Activates the workspace named by each `(output, name)` of `picks` in one commit, as a bar
    /// does, settles until each is active, and gives how many `done`s the manager was told
    /// meanwhile.
    pub(crate) fn commit(&mut self, picks: &[(&str, &str)]) -> usize {
        let mark = self.bar.workspace_events(self.workspaces).len();
        for &(output, name) in picks {
            let group = self
                .bar
                .workspace_group_of(self.workspaces, output)
                .unwrap_or_else(|| panic!("no group on {output}"));
            let workspace = self
                .bar
                .workspace_in(self.workspaces, group, name)
                .unwrap_or_else(|| panic!("no workspace {name} on {output}"));
            self.bar.activate_workspace(self.workspaces, workspace);
        }
        self.bar.commit_workspaces(self.workspaces);
        self.until("the committed workspaces are active", |told| {
            picks.iter().all(|(output, name)| {
                told.workspaces
                    .get(*output)
                    .is_some_and(|w| w.contains(&((*name).to_owned(), true)))
            })
        });
        self.bar.workspace_events(self.workspaces)[mark..]
            .iter()
            .filter(|e| **e == WorkspaceEvent::Done)
            .count()
    }

    /// What the subscriber received so far.
    pub(crate) fn events(&self) -> &[Received] {
        self.events.received()
    }
}

#[cfg(test)]
mod tests {
    use kokewm_core::testkit::client::{TaskbarToplevel, ToldGroup, ToldHead, ToldWorkspace};

    use super::{Told, ToldOutput, ToldToplevel};

    /// What is told of the live: closed toplevels, removed groups and workspaces and finished
    /// heads are left out, a toplevel's states sorted, each output of a group given its
    /// workspaces in the group's order.
    #[test]
    fn told_keeps_what_is_live() {
        let toplevel = |app_id: &str, state: Vec<u32>, closed| TaskbarToplevel {
            app_id: app_id.into(),
            outputs: vec!["HEADLESS-1".into()],
            state,
            closed,
            ..TaskbarToplevel::default()
        };
        assert_eq!(
            Told::toplevels(&[
                toplevel("foot", vec![2, 0], false),
                toplevel("gone", vec![], true)
            ]),
            [ToldToplevel {
                app_id: "foot".into(),
                outputs: vec!["HEADLESS-1".into()],
                state: vec![0, 2],
            }]
        );

        let group = |outputs: &[&str], workspaces: Vec<usize>, removed| ToldGroup {
            outputs: outputs.iter().map(|&o| o.to_owned()).collect(),
            workspaces,
            removed,
            ..ToldGroup::default()
        };
        let workspace = |name: &str, state, removed| ToldWorkspace {
            name: name.into(),
            state,
            removed,
            ..ToldWorkspace::default()
        };
        let by_output = Told::workspaces(
            &[
                group(&["HEADLESS-1"], vec![2, 0, 1], false),
                group(&["HEADLESS-2"], vec![3], true),
            ],
            &[
                workspace("1", 1, false),
                workspace("2", 0, true),
                workspace("3", 0, false),
                workspace("4", 1, false),
            ],
        );
        assert_eq!(
            by_output.into_iter().collect::<Vec<_>>(),
            [(
                "HEADLESS-1".to_owned(),
                vec![("3".to_owned(), false), ("1".to_owned(), true)]
            )]
        );

        let head = |name: &str, finished| ToldHead {
            name: name.into(),
            enabled: true,
            scale: Some(1.5),
            finished,
            ..ToldHead::default()
        };
        assert_eq!(
            Told::heads(&[head("HEADLESS-1", false), head("HEADLESS-2", true)]),
            [ToldOutput {
                name: "HEADLESS-1".into(),
                enabled: true,
                position: None,
                scale: Some(1.5),
            }]
        );
    }
}
