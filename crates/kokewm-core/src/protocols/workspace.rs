// SPDX-License-Identifier: GPL-3.0-or-later
//! ext-workspace-v1, version 1, as kokeWM serves it (m6-plan 3 の 14–17, 4.4, 4.4a; ADR-030
//! decisions 1, 2, 5, 12–15). This module only speaks the protocol: the table of each bound
//! manager's objects ([`WorkspaceManagers`]), the version gate, and the objects' lives. What
//! a manager is told is the caller's: it adds and removes groups (by their outputs) and
//! workspaces (by their groups' ids), moves workspaces in and out of groups, changes what
//! they show, and ends each set of changes with [`Manager::done`]. What clients ask goes to
//! the [`WorkspaceHandler`]: a manager's bind (to be told everything there is), each
//! `activate` and `commit`, and the objects that go.
//!
//! Lives (m6-plan 4.4a):
//! - A manager's `stop` is answered with `finished` in the same dispatch, which destroys it;
//!   its groups and workspaces are told nothing after it (their `done` was the manager's).
//! - A group or a workspace the caller removes is told `removed` and is inert: its requests
//!   are ignored until the client destroys it, and no event names it. One the client
//!   destroys while it is live is named by no event either (a workspace's activates not yet
//!   committed are the handler's to forget).
//! - Groups advertise no capability (`create_workspace` is ignored); a workspace advertises
//!   activate while it is in a group, and `deactivate`, `assign` and `remove` are ignored. A
//!   workspace's `id` is never sent.
//! - A group enters each `wl_output` its client bound of its output, but for those the
//!   client destroyed: those bound when it is made ([`Manager::add_group`]), and each one
//!   bound later that the caller hands it ([`Manager::enter_outputs`], in the order of the
//!   groups; kokeWM records the binds and hands them at its next publish, matched by
//!   [`Manager::client_id`]).
//!
//! Every object the protocol makes is counted in the census under the key the caller gives,
//! until its client destroys it (or goes); the managers also under a key of their own.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use koke_resource::census::{Census, CensusKey, Tracked};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::ext::workspace::v1::server::ext_workspace_group_handle_v1::{
    self, ExtWorkspaceGroupHandleV1, GroupCapabilities,
};
use wayland_protocols::ext::workspace::v1::server::ext_workspace_handle_v1::{
    self, ExtWorkspaceHandleV1, WorkspaceCapabilities,
};
use wayland_protocols::ext::workspace::v1::server::ext_workspace_manager_v1::{
    self, ExtWorkspaceManagerV1,
};

use crate::input::OutputId;
use crate::wm::groups::GroupId;

/// The version of the global (the protocol has one).
pub(crate) const VERSION: u32 = 1;

/// A client's bound `ext_workspace_manager_v1` (each bind its own), numbered as bound and
/// never reused.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ManagerId(pub(crate) u64);

/// What a workspace is as it is added: its name and coordinates (`[column, row]`, `None`:
/// the empty array), whether it is active, and whether it can be activated.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkspaceInfo<'a> {
    pub(crate) name: &'a str,
    pub(crate) coordinates: Option<(u32, u32)>,
    pub(crate) active: bool,
    pub(crate) can_activate: bool,
}

/// What the compositor does with what the managers' clients ask.
pub(crate) trait WorkspaceHandler {
    /// The table of the bound managers.
    fn workspace_managers(&mut self) -> &mut WorkspaceManagers;

    /// A client bound `manager`: it is to be told every group and workspace there is, then
    /// `done` (through [`WorkspaceManagers::iter_mut`]).
    fn workspace_manager_bound(&mut self, manager: ManagerId);

    /// `manager`'s client asks to activate `workspace` at its next commit.
    fn workspace_activate(&mut self, manager: ManagerId, workspace: GroupId);

    /// `manager`'s client committed the requests it sent since its last commit.
    fn workspace_commit(&mut self, manager: ManagerId);

    /// `manager`'s client destroyed its live handle of `workspace`: its activates not yet
    /// committed are to be forgotten.
    fn workspace_forgotten(&mut self, manager: ManagerId, workspace: GroupId);

    /// `manager` stopped, or its client went: it is told nothing more.
    fn workspace_manager_gone(&mut self, manager: ManagerId);
}

/// Creates the `ext_workspace_manager_v1` global on `display`, for the clients `can_view`
/// lets see it.
pub(crate) fn create_global<D>(
    display: &DisplayHandle,
    can_view: impl Fn(&Client) -> bool + Send + Sync + 'static,
) -> GlobalId
where
    D: GlobalDispatch<ExtWorkspaceManagerV1, ManagerGlobal> + 'static,
{
    display.create_global::<D, ExtWorkspaceManagerV1, _>(
        VERSION,
        ManagerGlobal {
            can_view: Box::new(can_view),
        },
    )
}

/// The global's data: who may see it.
pub(crate) struct ManagerGlobal {
    can_view: Box<dyn Fn(&Client) -> bool + Send + Sync>,
}

/// The managers bound, each with the groups and workspaces it was told of that are live.
#[derive(Debug)]
pub(crate) struct WorkspaceManagers {
    census: Census,
    key: CensusKey,
    /// The managers are also counted apart under this key.
    managers_key: CensusKey,
    next: u64,
    managers: BTreeMap<ManagerId, Manager>,
}

impl WorkspaceManagers {
    /// No manager yet; every object the protocol makes is counted in `census` as `key`, and
    /// each bound manager also as `managers_key`.
    pub(crate) fn new(census: Census, key: CensusKey, managers_key: CensusKey) -> Self {
        Self {
            census,
            key,
            managers_key,
            next: 0,
            managers: BTreeMap::new(),
        }
    }

    /// The managers, in the order they were bound.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Manager> {
        self.managers.values_mut()
    }

    /// Whether manager `id` is bound.
    pub(crate) fn is_bound(&self, id: ManagerId) -> bool {
        self.managers.contains_key(&id)
    }

    fn track(&self) -> Tracked {
        self.census.track(self.key)
    }

    fn insert(&mut self, id: ManagerId, resource: ExtWorkspaceManagerV1, client: ClientId) {
        self.managers.insert(
            id,
            Manager {
                id,
                resource,
                client,
                census: self.census.clone(),
                key: self.key,
                groups: Vec::new(),
                workspaces: Vec::new(),
            },
        );
    }

    /// Forgets manager `id`; whether it was bound.
    fn forget(&mut self, id: ManagerId) -> bool {
        self.managers.remove(&id).is_some()
    }

    /// The client destroyed `group`, a group of manager `id`.
    fn group_destroyed(&mut self, id: ManagerId, group: &ExtWorkspaceGroupHandleV1) {
        if let Some(manager) = self.managers.get_mut(&id) {
            manager.groups.retain(|g| g.resource != *group);
        }
    }

    /// The client destroyed `workspace`, a workspace of manager `id`; whether it was live.
    fn workspace_destroyed(&mut self, id: ManagerId, workspace: &ExtWorkspaceHandleV1) -> bool {
        let Some(manager) = self.managers.get_mut(&id) else {
            return false;
        };
        let live = manager.workspaces.len();
        manager.workspaces.retain(|w| w.resource != *workspace);
        manager.workspaces.len() < live
    }

    /// Whether `workspace` of manager `id` is live and advertises activate.
    fn can_activate(&self, id: ManagerId, workspace: &ExtWorkspaceHandleV1) -> bool {
        self.managers.get(&id).is_some_and(|manager| {
            manager
                .workspaces
                .iter()
                .any(|w| w.resource == *workspace && w.can_activate)
        })
    }
}

/// A bound manager, and the live groups and workspaces it was told of.
#[derive(Debug)]
pub(crate) struct Manager {
    id: ManagerId,
    resource: ExtWorkspaceManagerV1,
    /// The client that bound it.
    client: ClientId,
    census: Census,
    key: CensusKey,
    groups: Vec<GroupHandle>,
    workspaces: Vec<WorkspaceHandle>,
}

#[derive(Debug)]
struct GroupHandle {
    output: OutputId,
    resource: ExtWorkspaceGroupHandleV1,
    /// The `wl_output`s it entered.
    entered: Vec<WlOutput>,
}

impl GroupHandle {
    /// Enters each of `bound` it has not entered; whether it entered any.
    fn enter<'a>(&mut self, bound: impl IntoIterator<Item = &'a WlOutput>) -> bool {
        self.entered.retain(Resource::is_alive);
        let mut told = false;
        for output in bound {
            if output.is_alive() && !self.entered.contains(output) {
                self.resource.output_enter(output);
                self.entered.push(output.clone());
                told = true;
            }
        }
        told
    }
}

#[derive(Debug)]
struct WorkspaceHandle {
    id: GroupId,
    resource: ExtWorkspaceHandleV1,
    /// Whether it advertises activate.
    can_activate: bool,
}

impl Manager {
    /// The manager's number.
    pub(crate) fn id(&self) -> ManagerId {
        self.id
    }

    /// The manager's client, while it is connected.
    pub(crate) fn client(&self) -> Option<Client> {
        self.resource.client()
    }

    /// The id of the client that bound it, to match that client's objects by without asking
    /// the display for the client.
    pub(crate) fn client_id(&self) -> &ClientId {
        &self.client
    }

    /// The outputs of its live groups.
    #[cfg(test)]
    pub(crate) fn groups(&self) -> Vec<OutputId> {
        self.groups.iter().map(|g| g.output).collect()
    }

    fn group(&self, output: OutputId) -> Option<&GroupHandle> {
        self.groups.iter().find(|g| g.output == output)
    }

    fn workspace(&self, id: GroupId) -> Option<&WorkspaceHandle> {
        self.workspaces.iter().find(|w| w.id == id)
    }

    /// A group for `output` (`workspace_group`, no capability), which enters `bound`, the
    /// client's `wl_output`s of it.
    pub(crate) fn add_group<D>(
        &mut self,
        display: &DisplayHandle,
        output: OutputId,
        bound: &[WlOutput],
    ) where
        D: Dispatch<ExtWorkspaceGroupHandleV1, GroupData> + 'static,
    {
        let Some(client) = self.client() else {
            return;
        };
        let data = GroupData {
            manager: self.id,
            _tracked: self.census.track(self.key),
        };
        let Ok(resource) = client.create_resource::<ExtWorkspaceGroupHandleV1, _, D>(
            display,
            self.resource.version(),
            data,
        ) else {
            return;
        };
        self.resource.workspace_group(&resource);
        resource.capabilities(GroupCapabilities::empty());
        let mut group = GroupHandle {
            output,
            resource,
            entered: Vec::new(),
        };
        group.enter(bound);
        self.groups.push(group);
    }

    /// `output`'s group, with no workspace in it any more, went (`removed`).
    pub(crate) fn remove_group(&mut self, output: OutputId) {
        if let Some(at) = self.groups.iter().position(|g| g.output == output) {
            self.groups.remove(at).resource.removed();
        }
    }

    /// Each of its groups, in their order, enters those of `bound` (`wl_output`s of the
    /// client, each with its output, in the order they were bound) that are of its output and
    /// that it has not entered; whether it entered any.
    pub(crate) fn enter_outputs(&mut self, bound: &[(OutputId, WlOutput)]) -> bool {
        let mut told = false;
        for group in &mut self.groups {
            let output = group.output;
            told |= group.enter(
                bound
                    .iter()
                    .filter(|(of, _)| *of == output)
                    .map(|(_, wl_output)| wl_output),
            );
        }
        told
    }

    /// A new workspace `id`, in no group yet (`workspace`, `name`, `coordinates`, `state`,
    /// `capabilities`).
    pub(crate) fn add_workspace<D>(
        &mut self,
        display: &DisplayHandle,
        id: GroupId,
        info: WorkspaceInfo<'_>,
    ) where
        D: Dispatch<ExtWorkspaceHandleV1, WorkspaceData> + 'static,
    {
        let Some(client) = self.client() else {
            return;
        };
        let data = WorkspaceData {
            manager: self.id,
            workspace: id,
            _tracked: self.census.track(self.key),
        };
        let Ok(resource) = client.create_resource::<ExtWorkspaceHandleV1, _, D>(
            display,
            self.resource.version(),
            data,
        ) else {
            return;
        };
        self.resource.workspace(&resource);
        resource.name(info.name.to_owned());
        resource.coordinates(coordinates(info.coordinates));
        resource.state(state(info.active));
        resource.capabilities(capabilities(info.can_activate));
        self.workspaces.push(WorkspaceHandle {
            id,
            resource,
            can_activate: info.can_activate,
        });
    }

    /// Workspace `id`, in no group, went (`removed`).
    pub(crate) fn remove_workspace(&mut self, id: GroupId) {
        if let Some(at) = self.workspaces.iter().position(|w| w.id == id) {
            self.workspaces.remove(at).resource.removed();
        }
    }

    /// Workspace `id` enters `output`'s group (`workspace_enter`).
    pub(crate) fn enter(&mut self, id: GroupId, output: OutputId) {
        if let (Some(group), Some(workspace)) = (self.group(output), self.workspace(id)) {
            group.resource.workspace_enter(&workspace.resource);
        }
    }

    /// Workspace `id` leaves `output`'s group (`workspace_leave`).
    pub(crate) fn leave(&mut self, id: GroupId, output: OutputId) {
        if let (Some(group), Some(workspace)) = (self.group(output), self.workspace(id)) {
            group.resource.workspace_leave(&workspace.resource);
        }
    }

    /// Workspace `id`'s name is `name` now.
    pub(crate) fn set_name(&mut self, id: GroupId, name: &str) {
        if let Some(workspace) = self.workspace(id) {
            workspace.resource.name(name.to_owned());
        }
    }

    /// Workspace `id`'s coordinates are these now.
    pub(crate) fn set_coordinates(&mut self, id: GroupId, cell: Option<(u32, u32)>) {
        if let Some(workspace) = self.workspace(id) {
            workspace.resource.coordinates(coordinates(cell));
        }
    }

    /// Whether workspace `id` can be activated now.
    pub(crate) fn set_can_activate(&mut self, id: GroupId, can_activate: bool) {
        if let Some(workspace) = self.workspaces.iter_mut().find(|w| w.id == id) {
            workspace.can_activate = can_activate;
            workspace.resource.capabilities(capabilities(can_activate));
        }
    }

    /// Whether workspace `id` is active now.
    pub(crate) fn set_active(&mut self, id: GroupId, active: bool) {
        if let Some(workspace) = self.workspace(id) {
            workspace.resource.state(state(active));
        }
    }

    /// Ends a set of changes (`done`).
    pub(crate) fn done(&mut self) {
        self.resource.done();
    }
}

/// `[column, row]` as the wire's array of native-endian u32s; nothing for none.
fn coordinates(cell: Option<(u32, u32)>) -> Vec<u8> {
    cell.map_or_else(Vec::new, |(column, row)| {
        [column, row].iter().flat_map(|c| c.to_ne_bytes()).collect()
    })
}

fn state(active: bool) -> ext_workspace_handle_v1::State {
    if active {
        ext_workspace_handle_v1::State::Active
    } else {
        ext_workspace_handle_v1::State::empty()
    }
}

fn capabilities(can_activate: bool) -> WorkspaceCapabilities {
    if can_activate {
        WorkspaceCapabilities::Activate
    } else {
        WorkspaceCapabilities::empty()
    }
}

/// A bound manager's data.
#[derive(Debug)]
pub(crate) struct ManagerData {
    id: ManagerId,
    _tracked: Tracked,
    _manager: Tracked,
}

/// A group's data.
#[derive(Debug)]
pub(crate) struct GroupData {
    manager: ManagerId,
    _tracked: Tracked,
}

/// A workspace's data.
#[derive(Debug)]
pub(crate) struct WorkspaceData {
    manager: ManagerId,
    workspace: GroupId,
    _tracked: Tracked,
}

impl<D> GlobalDispatch2<ExtWorkspaceManagerV1, D> for ManagerGlobal
where
    D: Dispatch<ExtWorkspaceManagerV1, ManagerData> + WorkspaceHandler + 'static,
{
    fn bind(
        &self,
        state: &mut D,
        _handle: &DisplayHandle,
        client: &Client,
        resource: New<ExtWorkspaceManagerV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        let managers = state.workspace_managers();
        let id = ManagerId(managers.next);
        managers.next += 1;
        let data = ManagerData {
            id,
            _tracked: managers.track(),
            _manager: managers.census.track(managers.managers_key),
        };
        let resource = data_init.init(resource, data);
        managers.insert(id, resource, client.id());
        state.workspace_manager_bound(id);
    }

    fn can_view(&self, client: &Client) -> bool {
        (self.can_view)(client)
    }
}

impl<D> Dispatch2<ExtWorkspaceManagerV1, D> for ManagerData
where
    D: WorkspaceHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &ExtWorkspaceManagerV1,
        request: ext_workspace_manager_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            ext_workspace_manager_v1::Request::Commit => {
                if state.workspace_managers().is_bound(self.id) {
                    state.workspace_commit(self.id);
                }
            }
            ext_workspace_manager_v1::Request::Stop => {
                resource.finished();
                if state.workspace_managers().forget(self.id) {
                    state.workspace_manager_gone(self.id);
                }
            }
            _ => unreachable!("ext_workspace_manager_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &ExtWorkspaceManagerV1) {
        if state.workspace_managers().forget(self.id) {
            state.workspace_manager_gone(self.id);
        }
    }
}

impl<D> Dispatch2<ExtWorkspaceGroupHandleV1, D> for GroupData
where
    D: WorkspaceHandler + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &ExtWorkspaceGroupHandleV1,
        request: ext_workspace_group_handle_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            // Not advertised: ignored (the XML), as is every request of an inert group.
            ext_workspace_group_handle_v1::Request::CreateWorkspace { .. }
            | ext_workspace_group_handle_v1::Request::Destroy => {}
            _ => unreachable!("ext_workspace_group_handle_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, resource: &ExtWorkspaceGroupHandleV1) {
        state
            .workspace_managers()
            .group_destroyed(self.manager, resource);
    }
}

impl<D> Dispatch2<ExtWorkspaceHandleV1, D> for WorkspaceData
where
    D: WorkspaceHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &ExtWorkspaceHandleV1,
        request: ext_workspace_handle_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            ext_workspace_handle_v1::Request::Activate => {
                if state
                    .workspace_managers()
                    .can_activate(self.manager, resource)
                {
                    state.workspace_activate(self.manager, self.workspace);
                }
            }
            // Not advertised: ignored (the XML).
            ext_workspace_handle_v1::Request::Deactivate
            | ext_workspace_handle_v1::Request::Assign { .. }
            | ext_workspace_handle_v1::Request::Remove
            | ext_workspace_handle_v1::Request::Destroy => {}
            _ => unreachable!("ext_workspace_handle_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, resource: &ExtWorkspaceHandleV1) {
        if state
            .workspace_managers()
            .workspace_destroyed(self.manager, resource)
        {
            state.workspace_forgotten(self.manager, self.workspace);
        }
    }
}
