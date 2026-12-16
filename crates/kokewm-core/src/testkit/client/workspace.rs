// SPDX-License-Identifier: GPL-3.0-or-later
//! ext-workspace-v1 as a [`TestClient`] uses it: a taskbar binds a manager (or several:
//! each bind is its own, [`ClientWorkspaces`]), reads its groups and workspaces as of each
//! `done`, activates workspaces and commits. Every event a manager's objects get is kept in
//! the order it came ([`TestClient::workspace_events`]), so that a test sees what came
//! before which `done`, and which of the client's `wl_output`s each group's `output_enter`
//! named ([`TestClient::workspace_output_enters`]). Groups and workspaces are numbered in the
//! order the manager made them, from 0; nothing is destroyed but what the test destroys.

use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, QueueHandle, event_created_child};
use wayland_protocols::ext::workspace::v1::client::ext_workspace_group_handle_v1::{
    self, ExtWorkspaceGroupHandleV1,
};
use wayland_protocols::ext::workspace::v1::client::ext_workspace_handle_v1::{
    self, ExtWorkspaceHandleV1,
};
use wayland_protocols::ext::workspace::v1::client::ext_workspace_manager_v1::{
    self, ExtWorkspaceManagerV1,
};

use super::{ClientError, Events, TestClient};

/// One `ext_workspace_manager_v1` the client bound.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientWorkspaces(usize);

/// An event of a manager or of one of its groups and workspaces (by their numbers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceEvent {
    /// `workspace_group`: the manager made group `n`.
    Group(usize),
    /// The group's `capabilities`.
    GroupCapabilities(usize, u32),
    /// The group's `output_enter`, by the output's name (`?` if it told none).
    OutputEnter(usize, String),
    /// The group's `output_leave`.
    OutputLeave(usize, String),
    /// The group's `workspace_enter`.
    WorkspaceEnter { group: usize, workspace: usize },
    /// The group's `workspace_leave`.
    WorkspaceLeave { group: usize, workspace: usize },
    /// The group's `removed`.
    GroupRemoved(usize),
    /// `workspace`: the manager made workspace `n`.
    Workspace(usize),
    /// The workspace's `id`.
    Id(usize, String),
    /// The workspace's `name`.
    Name(usize, String),
    /// The workspace's `coordinates`.
    Coordinates(usize, Vec<u32>),
    /// The workspace's `state`.
    State(usize, u32),
    /// The workspace's `capabilities`.
    Capabilities(usize, u32),
    /// The workspace's `removed`.
    Removed(usize),
    /// The manager's `done`.
    Done,
    /// The manager's `finished`.
    Finished,
}

/// A group as of its manager's latest `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToldGroup {
    /// The names of the outputs it entered and did not leave.
    pub outputs: Vec<String>,
    /// The workspaces in it, in the order they entered.
    pub workspaces: Vec<usize>,
    pub capabilities: u32,
    pub removed: bool,
}

/// A workspace as of its manager's latest `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToldWorkspace {
    pub name: String,
    pub coordinates: Vec<u32>,
    pub state: u32,
    pub capabilities: u32,
    /// The group it is in.
    pub group: Option<usize>,
    pub removed: bool,
}

/// The `active` bit of a workspace's state.
pub const WORKSPACE_ACTIVE: u32 = 1;
/// The `activate` bit of a workspace's capabilities.
pub const CAN_ACTIVATE: u32 = 1;

#[derive(Clone, Default)]
struct Told {
    groups: Vec<ToldGroup>,
    workspaces: Vec<ToldWorkspace>,
}

struct ManagerObjects {
    manager: ExtWorkspaceManagerV1,
    groups: Vec<ExtWorkspaceGroupHandleV1>,
    workspaces: Vec<ExtWorkspaceHandleV1>,
    events: Vec<WorkspaceEvent>,
    /// Each `output_enter`: the group, and the index of the `wl_output` it named.
    output_enters: Vec<(usize, Option<usize>)>,
    pending: Told,
    done: Told,
}

/// The global, the bound managers and what they told.
#[derive(Default)]
pub(super) struct Workspaces {
    global: Option<(WlRegistry, u32)>,
    managers: Vec<ManagerObjects>,
}

impl Workspaces {
    /// The registry announced the global as `name`.
    pub(super) fn announced(&mut self, registry: &WlRegistry, name: u32) {
        self.global = Some((registry.clone(), name));
    }

    fn of_group(
        &mut self,
        group: &ExtWorkspaceGroupHandleV1,
    ) -> Option<(&mut ManagerObjects, usize)> {
        self.managers.iter_mut().find_map(|m| {
            let n = m.groups.iter().position(|g| g == group)?;
            Some((m, n))
        })
    }

    fn of_workspace(
        &mut self,
        workspace: &ExtWorkspaceHandleV1,
    ) -> Option<(&mut ManagerObjects, usize)> {
        self.managers.iter_mut().find_map(|m| {
            let n = m.workspaces.iter().position(|w| w == workspace)?;
            Some((m, n))
        })
    }

    fn manager(&self, key: ClientWorkspaces) -> &ManagerObjects {
        &self.managers[key.0]
    }
}

impl TestClient {
    /// Binds ext_workspace_manager_v1 (again, if bound before: another manager); the
    /// compositor then tells it every group and workspace, then `done`.
    pub fn bind_workspaces(&mut self) -> Result<ClientWorkspaces, ClientError> {
        let (registry, name) = self
            .events
            .workspaces
            .global
            .clone()
            .ok_or(ClientError::MissingGlobal("ext_workspace_manager_v1"))?;
        let key = ClientWorkspaces(self.events.workspaces.managers.len());
        let manager = registry.bind(name, 1, &self.queue.handle(), key.0);
        self.events.workspaces.managers.push(ManagerObjects {
            manager,
            groups: Vec::new(),
            workspaces: Vec::new(),
            events: Vec::new(),
            output_enters: Vec::new(),
            pending: Told::default(),
            done: Told::default(),
        });
        Ok(key)
    }

    /// Every event `manager` and its objects got, in order.
    pub fn workspace_events(&self, manager: ClientWorkspaces) -> &[WorkspaceEvent] {
        &self.events.workspaces.manager(manager).events
    }

    /// Each `output_enter` `manager`'s groups got, in order: the group, and which of the
    /// client's `wl_output`s it named (its index in the order they were bound; `None`: none of
    /// them).
    pub fn workspace_output_enters(&self, manager: ClientWorkspaces) -> &[(usize, Option<usize>)] {
        &self.events.workspaces.manager(manager).output_enters
    }

    /// `manager`'s groups as of its latest `done`.
    pub fn workspace_groups(&self, manager: ClientWorkspaces) -> &[ToldGroup] {
        &self.events.workspaces.manager(manager).done.groups
    }

    /// `manager`'s workspaces as of its latest `done`.
    pub fn told_workspaces(&self, manager: ClientWorkspaces) -> &[ToldWorkspace] {
        &self.events.workspaces.manager(manager).done.workspaces
    }

    /// How many `done` events `manager` got.
    pub fn workspace_dones(&self, manager: ClientWorkspaces) -> usize {
        self.workspace_events(manager)
            .iter()
            .filter(|e| **e == WorkspaceEvent::Done)
            .count()
    }

    /// Whether `manager` said it sends nothing more (`finished`).
    pub fn workspaces_finished(&self, manager: ClientWorkspaces) -> bool {
        self.workspace_events(manager)
            .contains(&WorkspaceEvent::Finished)
    }

    /// The live workspace named `name` in `manager`'s group `group`, as of the latest `done`.
    pub fn workspace_in(
        &self,
        manager: ClientWorkspaces,
        group: usize,
        name: &str,
    ) -> Option<usize> {
        self.told_workspaces(manager)
            .iter()
            .position(|w| !w.removed && w.group == Some(group) && w.name == name)
    }

    /// The live group whose output is `output`, as of `manager`'s latest `done`.
    pub fn workspace_group_of(&self, manager: ClientWorkspaces, output: &str) -> Option<usize> {
        self.workspace_groups(manager)
            .iter()
            .position(|g| !g.removed && g.outputs.iter().any(|o| o == output))
    }

    fn workspace_handle(
        &self,
        manager: ClientWorkspaces,
        workspace: usize,
    ) -> &ExtWorkspaceHandleV1 {
        &self.events.workspaces.manager(manager).workspaces[workspace]
    }

    /// Asks to activate `manager`'s workspace `workspace` (at the next commit).
    pub fn activate_workspace(&mut self, manager: ClientWorkspaces, workspace: usize) {
        self.workspace_handle(manager, workspace).activate();
    }

    /// Asks to deactivate it (not advertised).
    pub fn deactivate_workspace(&mut self, manager: ClientWorkspaces, workspace: usize) {
        self.workspace_handle(manager, workspace).deactivate();
    }

    /// Asks to remove it (not advertised).
    pub fn remove_workspace(&mut self, manager: ClientWorkspaces, workspace: usize) {
        self.workspace_handle(manager, workspace).remove();
    }

    /// Asks to assign it to `manager`'s group `group` (not advertised).
    pub fn assign_workspace(&mut self, manager: ClientWorkspaces, workspace: usize, group: usize) {
        let objects = self.events.workspaces.manager(manager);
        objects.workspaces[workspace].assign(&objects.groups[group]);
    }

    /// Asks `manager`'s group `group` to create a workspace (not advertised).
    pub fn create_workspace(&mut self, manager: ClientWorkspaces, group: usize, name: &str) {
        self.events.workspaces.manager(manager).groups[group].create_workspace(name.to_owned());
    }

    /// Destroys `manager`'s handle of workspace `workspace`.
    pub fn destroy_workspace(&mut self, manager: ClientWorkspaces, workspace: usize) {
        self.workspace_handle(manager, workspace).destroy();
    }

    /// Destroys `manager`'s handle of group `group`.
    pub fn destroy_workspace_group(&mut self, manager: ClientWorkspaces, group: usize) {
        self.events.workspaces.manager(manager).groups[group].destroy();
    }

    /// Commits `manager`'s requests since its last commit.
    pub fn commit_workspaces(&mut self, manager: ClientWorkspaces) {
        self.events.workspaces.manager(manager).manager.commit();
    }

    /// Asks `manager` to stop (`stop`); it says when it did (`finished`).
    pub fn stop_workspaces(&mut self, manager: ClientWorkspaces) {
        self.events.workspaces.manager(manager).manager.stop();
    }
}

impl Dispatch<ExtWorkspaceManagerV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ExtWorkspaceManagerV1,
        event: ext_workspace_manager_v1::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(m) = events.workspaces.managers.get_mut(index) else {
            return;
        };
        match event {
            ext_workspace_manager_v1::Event::WorkspaceGroup { workspace_group } => {
                m.events.push(WorkspaceEvent::Group(m.groups.len()));
                m.groups.push(workspace_group);
                m.pending.groups.push(ToldGroup::default());
            }
            ext_workspace_manager_v1::Event::Workspace { workspace } => {
                m.events.push(WorkspaceEvent::Workspace(m.workspaces.len()));
                m.workspaces.push(workspace);
                m.pending.workspaces.push(ToldWorkspace::default());
            }
            ext_workspace_manager_v1::Event::Done => {
                m.events.push(WorkspaceEvent::Done);
                m.done = m.pending.clone();
            }
            ext_workspace_manager_v1::Event::Finished => {
                m.events.push(WorkspaceEvent::Finished);
            }
            _ => {}
        }
    }

    event_created_child!(Events, ExtWorkspaceManagerV1, [
        ext_workspace_manager_v1::EVT_WORKSPACE_GROUP_OPCODE => (ExtWorkspaceGroupHandleV1, ()),
        ext_workspace_manager_v1::EVT_WORKSPACE_OPCODE => (ExtWorkspaceHandleV1, ()),
    ]);
}

/// The name `output` told, or `?`.
fn output_name(events: &Events, output: &WlOutput) -> String {
    events
        .outputs
        .iter()
        .find(|b| b.output == *output)
        .and_then(|b| b.name.clone())
        .unwrap_or_else(|| "?".into())
}

impl Dispatch<ExtWorkspaceGroupHandleV1, ()> for Events {
    fn event(
        events: &mut Self,
        group: &ExtWorkspaceGroupHandleV1,
        event: ext_workspace_group_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let (named, index) = match &event {
            ext_workspace_group_handle_v1::Event::OutputEnter { output }
            | ext_workspace_group_handle_v1::Event::OutputLeave { output } => (
                output_name(events, output),
                events.outputs.iter().position(|b| b.output == *output),
            ),
            _ => (String::new(), None),
        };
        let Some((m, n)) = events.workspaces.of_group(group) else {
            return;
        };
        let workspace_of = |m: &ManagerObjects, workspace: &ExtWorkspaceHandleV1| {
            m.workspaces.iter().position(|w| w == workspace)
        };
        match event {
            ext_workspace_group_handle_v1::Event::Capabilities { capabilities } => {
                let bits = capabilities.into_result().map_or(0, |c| c.bits());
                m.events.push(WorkspaceEvent::GroupCapabilities(n, bits));
                m.pending.groups[n].capabilities = bits;
            }
            ext_workspace_group_handle_v1::Event::OutputEnter { .. } => {
                m.events.push(WorkspaceEvent::OutputEnter(n, named.clone()));
                m.output_enters.push((n, index));
                m.pending.groups[n].outputs.push(named);
            }
            ext_workspace_group_handle_v1::Event::OutputLeave { .. } => {
                m.events.push(WorkspaceEvent::OutputLeave(n, named.clone()));
                let outputs = &mut m.pending.groups[n].outputs;
                if let Some(at) = outputs.iter().position(|o| *o == named) {
                    outputs.remove(at);
                }
            }
            ext_workspace_group_handle_v1::Event::WorkspaceEnter { workspace } => {
                let Some(w) = workspace_of(m, &workspace) else {
                    return;
                };
                m.events.push(WorkspaceEvent::WorkspaceEnter {
                    group: n,
                    workspace: w,
                });
                m.pending.groups[n].workspaces.push(w);
                m.pending.workspaces[w].group = Some(n);
            }
            ext_workspace_group_handle_v1::Event::WorkspaceLeave { workspace } => {
                let Some(w) = workspace_of(m, &workspace) else {
                    return;
                };
                m.events.push(WorkspaceEvent::WorkspaceLeave {
                    group: n,
                    workspace: w,
                });
                m.pending.groups[n].workspaces.retain(|&x| x != w);
                if m.pending.workspaces[w].group == Some(n) {
                    m.pending.workspaces[w].group = None;
                }
            }
            ext_workspace_group_handle_v1::Event::Removed => {
                m.events.push(WorkspaceEvent::GroupRemoved(n));
                m.pending.groups[n].removed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtWorkspaceHandleV1, ()> for Events {
    fn event(
        events: &mut Self,
        workspace: &ExtWorkspaceHandleV1,
        event: ext_workspace_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((m, n)) = events.workspaces.of_workspace(workspace) else {
            return;
        };
        let told = &mut m.pending.workspaces[n];
        match event {
            ext_workspace_handle_v1::Event::Id { id } => m.events.push(WorkspaceEvent::Id(n, id)),
            ext_workspace_handle_v1::Event::Name { name } => {
                told.name.clone_from(&name);
                m.events.push(WorkspaceEvent::Name(n, name));
            }
            ext_workspace_handle_v1::Event::Coordinates { coordinates } => {
                let values: Vec<u32> = coordinates
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&c| u32::from_ne_bytes(c))
                    .collect();
                told.coordinates.clone_from(&values);
                m.events.push(WorkspaceEvent::Coordinates(n, values));
            }
            ext_workspace_handle_v1::Event::State { state } => {
                let bits = state.into_result().map_or(0, |s| s.bits());
                told.state = bits;
                m.events.push(WorkspaceEvent::State(n, bits));
            }
            ext_workspace_handle_v1::Event::Capabilities { capabilities } => {
                let bits = capabilities.into_result().map_or(0, |c| c.bits());
                told.capabilities = bits;
                m.events.push(WorkspaceEvent::Capabilities(n, bits));
            }
            ext_workspace_handle_v1::Event::Removed => {
                told.removed = true;
                m.events.push(WorkspaceEvent::Removed(n));
            }
            _ => {}
        }
    }
}
