// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspaces taskbars see and activate (ext-workspace-v1; m6-plan 3 の 14–17, 4.4, W5;
//! ADR-030 decisions 12–15): the policy's groups as `shell::workspace::Model` shows them, told
//! on `protocols::workspace` to the clients that hold the workspace cap, and the taskbars'
//! commits, asked of the policy and applied as `shell::workspace::commits` bundles them.
//!
//! - Once a loop iteration ([`State::publish_workspaces`], from `State::refresh_published`)
//!   the model of the groups and outputs as they are is compared with the one told: every
//!   manager is told the changes, then its groups enter the `wl_output`s its client bound
//!   since the last publish (each bind recorded as it comes, [`State::workspace_output_bound`]),
//!   and it is told `done` if anything was told. With no change and no bind the publish
//!   visits no manager. A manager bound is told the model told last, then `done`; a group is
//!   made entering every `wl_output` its client bound of its output by then. The groups the
//!   policy declared last are shown while its host is away and while FloatingPolicy decides
//!   (the window manager keeps them).
//! - A commit asks the policy one switch of each output (`Request::ActivateGroup { cause:
//!   ExtWorkspace }`). Once each is answered (by the host in time, else by FloatingPolicy, at
//!   the deadline or at once with no host) or dropped, the bundle's answers apply in its
//!   order of outputs, each as the policy's other switches of groups do
//!   (`State::apply_group_switch`: the commands along it first), and the change is told once,
//!   at the end of the iteration. Switches that leave no window focused give the focus back
//!   to the window focused last of those their outputs show (J-4409: a switch away and back
//!   gives it back to the window that had it). Nothing is asked while the session is locked:
//!   the unlock asks for what was committed meanwhile.
//! - kokectl's `workspace activate` (m6-plan I4; [`State::kokectl_activate_workspace`]) is an
//!   activate and a commit at once, of a committer of its own: the same bundles, requests,
//!   drops and lock as a manager's. Its `workspace list` is the model as it is.
//! - The host is told of an answer kokeWM drops (`AnswerDropped`, with the commands decided
//!   along it): a later bundle asked for the same output, or the workspace left the output's
//!   group while its bundle waited. A switch an overview or a binding asks for and a bundle's
//!   switch of the same output do not drop each other: each applies as it is answered.

use std::collections::BTreeMap;

use koke_policy::contract::{self, ActivateGroupReply, GroupSwitchCause, Reply};
use koke_resource::census::Census;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{DisplayHandle, Resource, Weak};

use super::State;
use super::census_keys::{SHELL_WORKSPACE_HANDLES, SHELL_WORKSPACE_MANAGERS};
use super::client::ClientCaps;
use super::policy::bridge::Effect;
use super::policy::{Along, RequestId, Switch, SwitchOrigin};
use super::shell::workspace::commits::{Ask, Commits, Committed, Committer, ManagerId, Step};
use super::shell::workspace::{Change, Model, Workspace};
use crate::input::OutputId;
use crate::protocols::workspace::{
    self, Manager, WorkspaceHandler, WorkspaceInfo, WorkspaceManagers,
};
use crate::wm::groups::GroupId;
use crate::wm::ops::WmOp;

/// How many times one publication applies the bundles that the workspaces' changes settle
/// (the switches they apply change the workspaces again).
const MAX_SETTLES: usize = 4;

/// The policy's answer to one switch of a bundle and the commands decided along it; `None`:
/// an answer with no verdict, which applies nothing.
type Answer = Option<(ActivateGroupReply, Along)>;

/// The managers, the model they were told last, and the commits of their activates.
pub(crate) struct Workspaces {
    managers: WorkspaceManagers,
    told: Model,
    commits: Commits<Answer>,
    /// The switches of the bundles the policy was asked about, by request.
    asked: BTreeMap<RequestId, Ask>,
    /// The `wl_output`s clients bound since the last publish, by output, which the publish
    /// enters in the groups of their outputs.
    bound_since: Vec<(OutputId, Weak<WlOutput>)>,
    /// `(windows.groups_generation(), outputs.generation())` as last published.
    last_published: Option<(u64, u64)>,
    /// How many times a client's `wl_output`s of an output were listed (`client_outputs`).
    #[cfg(test)]
    scans: std::cell::Cell<u64>,
    /// How many times a publish visited a manager (`tell_workspaces`).
    #[cfg(test)]
    visits: u64,
}

impl Workspaces {
    /// No manager yet, and the global on `display` for the clients that hold the workspace
    /// cap; the protocol's objects are counted in `census`.
    pub(crate) fn new(display: &DisplayHandle, census: &Census) -> Self {
        let _global =
            workspace::create_global::<State>(display, ClientCaps::filter(ClientCaps::WORKSPACE));
        Self {
            managers: WorkspaceManagers::new(
                census.clone(),
                SHELL_WORKSPACE_HANDLES,
                SHELL_WORKSPACE_MANAGERS,
            ),
            told: Model::default(),
            commits: Commits::default(),
            asked: BTreeMap::new(),
            bound_since: Vec::new(),
            last_published: None,
            #[cfg(test)]
            scans: std::cell::Cell::new(0),
            #[cfg(test)]
            visits: 0,
        }
    }

    /// The switch of a bundle that `request` asked about, if one did: its answer is the
    /// bundle's.
    pub(super) fn take_ask(&mut self, request: RequestId) -> Option<Ask> {
        self.asked.remove(&request)
    }

    /// The `wl_output`s bound since the last publish that are still live, each with its
    /// client and output; none is kept for the next publish.
    fn take_binds(&mut self) -> Vec<(ClientId, OutputId, WlOutput)> {
        std::mem::take(&mut self.bound_since)
            .into_iter()
            .filter_map(|(output, bound)| {
                let wl_output = bound.upgrade().ok()?;
                let client = wl_output.client()?.id();
                Some((client, output, wl_output))
            })
            .collect()
    }
}

/// Why kokectl's `workspace activate` asks nothing.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum WorkspaceActivateError {
    /// The policy declared no such group.
    #[error("the policy declared no group {0}")]
    NotDeclared(u32),
    /// Its workspace is in no output's group: its monitor is away, or any output may show
    /// it.
    #[error(
        "workspace {0} is the workspace of no output (its monitor is away, or any output may \
         show it)"
    )]
    NoOutput(u32),
}

/// Tells `manager` of `change`; `bound` gives its client's `wl_output`s of an output.
fn tell(
    manager: &mut Manager,
    display: &DisplayHandle,
    change: &Change,
    bound: &impl Fn(OutputId) -> Vec<WlOutput>,
) {
    match change {
        Change::Leave { workspace, group } => manager.leave(*workspace, *group),
        Change::WorkspaceRemoved(id) => manager.remove_workspace(*id),
        Change::GroupRemoved(output) => manager.remove_group(*output),
        Change::GroupAdded(output) => {
            manager.add_group::<State>(display, *output, &bound(*output));
        }
        Change::WorkspaceAdded(w) => manager.add_workspace::<State>(
            display,
            w.id,
            WorkspaceInfo {
                name: &w.name,
                coordinates: w.coordinates,
                active: w.active,
                can_activate: w.can_activate(),
            },
        ),
        Change::Enter { workspace, group } => manager.enter(*workspace, *group),
        Change::Name(id, name) => manager.set_name(*id, name),
        Change::Coordinates(id, cell) => manager.set_coordinates(*id, *cell),
        Change::Capabilities(id, can) => manager.set_can_activate(*id, *can),
        Change::State(id, active) => manager.set_active(*id, *active),
    }
}

impl State {
    /// The workspace groups and workspaces of the groups and outputs as they are.
    fn workspace_model(&self) -> Model {
        let outputs: Vec<_> = self
            .outputs
            .iter()
            .map(|(id, entry)| (id, entry.identity.clone()))
            .collect();
        Model::of(&outputs, self.windows.declared_groups(), |output| {
            self.windows.shown_group(output)
        })
    }

    /// The workspaces as the groups and outputs are now, in the groups' declared order
    /// (kokectl's `workspace list`).
    pub(crate) fn workspace_list(&self) -> Vec<Workspace> {
        self.workspace_model().workspaces().to_vec()
    }

    /// kokectl's `workspace activate` (m6-plan I4): activates workspace `id` and commits at
    /// once, as kokectl's own committer, as a manager's activate and commit do (the policy
    /// asked for the switch, or held unasked while the session is locked); refused for a group
    /// the policy did not declare, and for one in no output's group, which a manager's commit
    /// would leave out without a word.
    pub(crate) fn kokectl_activate_workspace(
        &mut self,
        id: GroupId,
    ) -> Result<(), WorkspaceActivateError> {
        let model = self.workspace_model();
        let workspace = model
            .workspace(id)
            .ok_or(WorkspaceActivateError::NotDeclared(id.0))?;
        if !workspace.can_activate() {
            return Err(WorkspaceActivateError::NoOutput(id.0));
        }
        self.workspaces.commits.activate(Committer::Kokectl, id);
        self.commit_workspaces(Committer::Kokectl, &model);
        Ok(())
    }

    /// `by` commits its activates, with the workspaces as `model` has them: the switches its
    /// bundle drops are told to the host, and its own are asked (or held while locked).
    fn commit_workspaces(&mut self, by: Committer, model: &Model) {
        let Committed { asks, dropped } = self.workspaces.commits.commit(by, model);
        tracing::debug!(
            committer = ?by,
            asks = asks.len(),
            dropped = dropped.len(),
            "workspaces committed"
        );
        for answer in dropped {
            self.drop_workspace_answer(answer);
        }
        self.ask_workspace_switches(asks);
        self.settle_workspace_commits();
    }

    /// Tells the managers how the workspaces changed since they were told last (see the
    /// module documentation): first the bundles whose workspaces left their outputs' groups
    /// drop those switches, and the bundles that settles apply.
    pub(super) fn publish_workspaces(&mut self) {
        let key = (self.windows.groups_generation(), self.outputs.generation());
        if self.workspaces.last_published == Some(key)
            && !self.workspaces.commits.has_bundles()
            && self.workspaces.bound_since.is_empty()
        {
            return;
        }
        let mut now = self.workspace_model();
        for _ in 0..MAX_SETTLES {
            for answer in self.workspaces.commits.follow(&now) {
                self.drop_workspace_answer(answer);
            }
            if !self.settle_workspace_commits() {
                break;
            }
            now = self.workspace_model();
        }
        let changes = Model::diff(&self.workspaces.told, &now);
        self.workspaces.told = now;
        self.workspaces.last_published =
            Some((self.windows.groups_generation(), self.outputs.generation()));
        self.tell_workspaces(&changes, None);
    }

    /// Tells `changes` to every manager, or to `only` (just bound); at a publish (no `only`)
    /// each manager's groups then enter, in their order, the `wl_output`s its client bound
    /// since the last publish. A manager told anything is told `done` (`only` always is). A
    /// publish with no change and no bind visits no manager.
    fn tell_workspaces(&mut self, changes: &[Change], only: Option<ManagerId>) {
        let binds = match only {
            Some(_) => Vec::new(),
            None => self.workspaces.take_binds(),
        };
        if only.is_none() && changes.is_empty() && binds.is_empty() {
            return;
        }
        let Self {
            workspaces,
            outputs,
            display,
            ..
        } = self;
        #[cfg(test)]
        let scans = &workspaces.scans;
        let tells = only.is_some() || !changes.is_empty();
        for manager in workspaces.managers.iter_mut() {
            if only.is_some_and(|id| id != manager.id()) {
                continue;
            }
            #[cfg(test)]
            {
                workspaces.visits += 1;
            }
            if tells {
                let Some(client) = manager.client() else {
                    continue;
                };
                let bound = |output: OutputId| -> Vec<WlOutput> {
                    outputs
                        .get(output)
                        .map(|entry| {
                            #[cfg(test)]
                            scans.set(scans.get() + 1);
                            entry.output.client_outputs(&client).collect()
                        })
                        .unwrap_or_default()
                };
                for change in changes {
                    tell(manager, display, change, &bound);
                    if let Change::WorkspaceRemoved(id) = change {
                        workspaces.commits.forget_activate(manager.id(), *id);
                    }
                }
            }
            let its: Vec<(OutputId, WlOutput)> = binds
                .iter()
                .filter(|(client, ..)| client == manager.client_id())
                .map(|(_, output, wl_output)| (*output, wl_output.clone()))
                .collect();
            let entered = !its.is_empty() && manager.enter_outputs(&its);
            if tells || entered {
                manager.done();
            }
        }
    }

    /// A client bound `wl_output` of output `id`: the next publish enters it in that output's
    /// group of each of the client's managers, after the changes it tells, and tells them
    /// `done`. Nothing is sent now (a release, a `stop` or the output's removal in the same
    /// dispatch is told as if it had not been bound).
    pub(in crate::app) fn workspace_output_bound(&mut self, id: OutputId, wl_output: &WlOutput) {
        self.workspaces
            .bound_since
            .push((id, wl_output.downgrade()));
    }

    /// How many times a client's `wl_output`s of an output were listed (as a group is made:
    /// the tests' count of binding scans).
    #[cfg(test)]
    pub(crate) fn workspace_binding_scans(&self) -> u64 {
        self.workspaces.scans.get()
    }

    /// How many times a publish (or a manager's bind) visited a manager (the tests' count).
    #[cfg(test)]
    pub(crate) fn workspace_manager_visits(&self) -> u64 {
        self.workspaces.visits
    }

    /// How many binds wait for the next publish (the tests' look at the record).
    #[cfg(test)]
    pub(crate) fn workspace_binds_waiting(&self) -> usize {
        self.workspaces.bound_since.len()
    }

    /// The session locked or unlocked: while it is locked the commits are held unasked, and
    /// the bundles answered are not applied; the unlock asks for the ones held.
    pub(super) fn workspace_lock_changed(&mut self, locked: bool) {
        if locked {
            self.workspaces.commits.lock();
            return;
        }
        let asks = self.workspaces.commits.unlock();
        tracing::debug!(
            asks = asks.len(),
            "asking for the workspaces committed while locked"
        );
        self.ask_workspace_switches(asks);
        self.settle_workspace_commits();
    }

    /// Asks the policy for each switch of `asks`, and applies what it decided by now.
    fn ask_workspace_switches(&mut self, asks: Vec<Ask>) {
        if asks.is_empty() {
            return;
        }
        for ask in asks {
            let request = self.request_group_switch(
                ask.output,
                contract::GroupId(ask.group.0),
                GroupSwitchCause::ExtWorkspace,
            );
            self.workspaces.asked.insert(request, ask);
        }
        self.poll_policy();
    }

    /// The policy answered the switch `ask` of a bundle with `reply`, and decided `along` with
    /// it: the bundle keeps it, and applies once it settles.
    pub(super) fn workspace_switch_answered(&mut self, ask: Ask, reply: Reply, along: Along) {
        let answer = match reply {
            Reply::ActivateGroup(reply) => Some((reply, along)),
            _ => {
                tracing::warn!("the policy answered a taskbar's switch of a group with no verdict");
                None
            }
        };
        if let Some(dropped) = self
            .workspaces
            .commits
            .answer(ask.bundle, ask.output, answer)
        {
            self.drop_workspace_answer(dropped);
        }
        self.settle_workspace_commits();
    }

    /// kokeWM drops an answer to a bundle's switch: the host is told.
    fn drop_workspace_answer(&mut self, answer: Answer) {
        if let Some((_, along)) = answer {
            self.answer_dropped(along.seq);
        }
    }

    /// Applies the switches of the bundles that settled, in their order; whether any did.
    /// Switches that leave no window focused give the focus back to the window focused last
    /// of those they show ([`Self::focus_back_on`]).
    fn settle_workspace_commits(&mut self) -> bool {
        let steps = self.workspaces.commits.settle();
        if steps.is_empty() {
            return false;
        }
        tracing::debug!(switches = steps.len(), "the workspaces' commits settled");
        let mut switched = Vec::new();
        for Step {
            output,
            group,
            answer,
        } in steps
        {
            if let Some((reply, along)) = answer {
                let switch = Switch {
                    output,
                    group: contract::GroupId(group.0),
                };
                if self.apply_group_switch(switch, reply, along, SwitchOrigin::Taskbar) {
                    switched.push(output);
                }
            }
        }
        self.focus_back_on(&switched);
        true
    }

    /// A taskbar's switches of `outputs` left no window focused: the window focused most
    /// recently of those the outputs show gets the focus back (J-4409), as the host's own
    /// workspace keys focus the window in front of the workspace they show; the policy and
    /// the keyboard are told. A window the commands along the answers focused keeps it.
    fn focus_back_on(&mut self, outputs: &[OutputId]) {
        if outputs.is_empty() || self.windows.focus().is_some() {
            return;
        }
        let Some(back) = self.windows.recent_focus_on(outputs) else {
            return;
        };
        tracing::debug!(window = ?back, "a taskbar's switch gives the focus back");
        self.apply_effect(Effect::Wm(WmOp::Focus(Some(back))));
        self.tell_focus_change(None);
    }
}

impl WorkspaceHandler for State {
    fn workspace_managers(&mut self) -> &mut WorkspaceManagers {
        &mut self.workspaces.managers
    }

    fn workspace_manager_bound(&mut self, manager: ManagerId) {
        let changes = Model::diff(&Model::default(), &self.workspaces.told);
        self.tell_workspaces(&changes, Some(manager));
    }

    fn workspace_activate(&mut self, manager: ManagerId, workspace: GroupId) {
        self.workspaces.commits.activate(manager, workspace);
    }

    fn workspace_commit(&mut self, manager: ManagerId) {
        let model = self.workspace_model();
        self.commit_workspaces(Committer::Manager(manager), &model);
    }

    fn workspace_forgotten(&mut self, manager: ManagerId, workspace: GroupId) {
        self.workspaces.commits.forget_activate(manager, workspace);
    }

    fn workspace_manager_gone(&mut self, manager: ManagerId) {
        self.workspaces.commits.forget_manager(manager);
    }
}
