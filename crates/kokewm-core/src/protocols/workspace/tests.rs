// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 and L2 of the protocol alone (m6-plan 4.4a, C-05, C-36): the version gate, and a real
//! client against a display that serves only wl_output and this module, whose handler the
//! test plays: it records what clients ask, and tells a bound manager one group (of the one
//! output) with two workspaces in it and one in no group. The objects' lives
//! (`lifetime_<interface>_<state>_<request>`), the requests not advertised, the outputs a
//! group enters, and the census.

use std::os::unix::net::UnixStream;
use std::sync::Arc;

use koke_resource::census::{Census, CensusKey};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_server::backend::ClientData;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Display, DisplayHandle};
use smithay::wayland::compositor::{CompositorClientState, CompositorHandler, CompositorState};
use smithay::wayland::output::OutputHandler;
use wayland_protocols::ext::workspace::v1::server::{
    ext_workspace_group_handle_v1 as group, ext_workspace_handle_v1 as handle,
    ext_workspace_manager_v1 as manager,
};

use super::{ManagerId, WorkspaceHandler, WorkspaceInfo, WorkspaceManagers, create_global};
use crate::input::OutputId;
use crate::protocols::protocol_xml::Element::{Event, Request};
use crate::protocols::protocol_xml::Gate::{Never, Since};
use crate::protocols::protocol_xml::{EXT_WORKSPACE, GateRow, ProtocolXml};
use crate::testkit::client::{
    CAN_ACTIVATE, ClientWorkspaces, TestClient, WORKSPACE_ACTIVE, WorkspaceEvent,
};
use crate::wm::groups::GroupId;

const KEY: CensusKey = CensusKey::new("test.workspace_handles");
const MANAGERS: CensusKey = CensusKey::new("test.workspace_managers");
const OUTPUT: OutputId = OutputId(1);
const ONE: GroupId = GroupId(1);
const TWO: GroupId = GroupId(2);
const AWAY: GroupId = GroupId(3);

/// What the handler was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    Bound(ManagerId),
    Activate(ManagerId, GroupId),
    Commit(ManagerId),
    Forgotten(ManagerId, GroupId),
    Gone(ManagerId),
}

struct Server {
    display: DisplayHandle,
    /// wl_output's binds need a compositor's client state.
    compositor: CompositorState,
    managers: WorkspaceManagers,
    output: Output,
    asked: Vec<Asked>,
}

impl Server {
    /// Tells each manager `tell`, then `done`.
    fn tell_all(&mut self, tell: impl Fn(&mut super::Manager)) {
        for manager in self.managers.iter_mut() {
            tell(manager);
            manager.done();
        }
    }
}

impl WorkspaceHandler for Server {
    fn workspace_managers(&mut self) -> &mut WorkspaceManagers {
        &mut self.managers
    }

    fn workspace_manager_bound(&mut self, id: ManagerId) {
        self.asked.push(Asked::Bound(id));
        let display = self.display.clone();
        let output = self.output.clone();
        let manager = self
            .managers
            .iter_mut()
            .find(|m| m.id() == id)
            .expect("the manager bound");
        let client = manager.client().expect("its client");
        let bound: Vec<_> = output.client_outputs(&client).collect();
        manager.add_group::<Self>(&display, OUTPUT, &bound);
        for (id, name, cell, active) in [
            (ONE, "one", Some((0, 0)), true),
            (TWO, "two", Some((1, 0)), false),
            (AWAY, "away", None, false),
        ] {
            manager.add_workspace::<Self>(
                &display,
                id,
                WorkspaceInfo {
                    name,
                    coordinates: cell,
                    active,
                    can_activate: id != AWAY,
                },
            );
        }
        manager.enter(ONE, OUTPUT);
        manager.enter(TWO, OUTPUT);
        manager.done();
    }

    fn workspace_activate(&mut self, manager: ManagerId, workspace: GroupId) {
        self.asked.push(Asked::Activate(manager, workspace));
    }

    fn workspace_commit(&mut self, manager: ManagerId) {
        self.asked.push(Asked::Commit(manager));
    }

    fn workspace_forgotten(&mut self, manager: ManagerId, workspace: GroupId) {
        self.asked.push(Asked::Forgotten(manager, workspace));
    }

    fn workspace_manager_gone(&mut self, manager: ManagerId) {
        self.asked.push(Asked::Gone(manager));
    }
}

impl OutputHandler for Server {}

impl CompositorHandler for Server {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ServerClient>()
            .expect("the harness's client")
            .compositor
    }

    fn commit(&mut self, _surface: &WlSurface) {}
}

smithay::delegate_dispatch2!(Server);

#[derive(Default)]
struct ServerClient {
    compositor: CompositorClientState,
}

impl ClientData for ServerClient {}

/// The display, its census and one client, which has the globals and bound a manager.
struct Harness {
    display: Display<Server>,
    server: Server,
    census: Census,
    client: TestClient,
    manager: ClientWorkspaces,
}

impl Harness {
    fn new() -> Self {
        let mut display = Display::<Server>::new().expect("a display");
        let dh = display.handle();
        let census = Census::default();
        let output = Output::new(
            "test-1".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "test".into(),
                serial_number: String::new(),
            },
        );
        let mode = Mode {
            size: (800, 600).into(),
            refresh: 60_000,
        };
        output.change_current_state(Some(mode), None, None, None);
        output.set_preferred(mode);
        let _output_global = output.create_global::<Server>(&dh);
        let _global = create_global::<Server>(&dh, |_| true);
        let mut server = Server {
            display: dh.clone(),
            compositor: CompositorState::new::<Server>(&dh),
            managers: WorkspaceManagers::new(census.clone(), KEY, MANAGERS),
            output,
            asked: Vec::new(),
        };
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        dh.clone()
            .insert_client(ours, Arc::new(ServerClient::default()))
            .expect("the client");
        let mut client = TestClient::new(theirs).expect("a client");
        roundtrip(&mut display, &mut server, &mut client);
        roundtrip(&mut display, &mut server, &mut client);
        let manager = client.bind_workspaces().expect("the global");
        roundtrip(&mut display, &mut server, &mut client);
        Self {
            display,
            server,
            census,
            client,
            manager,
        }
    }

    /// One dispatch of what the client sent, and the client reads what came of it.
    fn dispatch(&mut self) {
        dispatch(&mut self.display, &mut self.server, &mut self.client);
    }

    fn roundtrip(&mut self) {
        roundtrip(&mut self.display, &mut self.server, &mut self.client);
    }

    fn events(&self) -> &[WorkspaceEvent] {
        self.client.workspace_events(self.manager)
    }

    /// The events since the first `skip`.
    fn events_after(&self, skip: usize) -> Vec<WorkspaceEvent> {
        self.events()[skip..].to_vec()
    }

    fn count(&self) -> u64 {
        self.census.snapshot().count(KEY)
    }
}

fn dispatch(display: &mut Display<Server>, server: &mut Server, client: &mut TestClient) {
    client.flush().expect("flushed");
    display.dispatch_clients(server).expect("dispatched");
    display.flush_clients().expect("flushed");
    client.read_and_dispatch().expect("read");
}

fn roundtrip(display: &mut Display<Server>, server: &mut Server, client: &mut TestClient) {
    let token = client.sync();
    for _ in 0..100 {
        dispatch(display, server, client);
        if client.is_synced(token) {
            return;
        }
    }
    panic!("no roundtrip");
}

const MANAGER: &str = "ext_workspace_manager_v1";
const GROUP: &str = "ext_workspace_group_handle_v1";
const HANDLE: &str = "ext_workspace_handle_v1";

/// What this module sends and takes (m6-plan 4.4a): the protocol has one version. A group's
/// `output_leave` is never sent (a group is of one output and goes with it: ADR-030
/// decision 12), nor is a workspace's `id` (decision 13).
const GATES: [GateRow; 25] = [
    (MANAGER, Event("workspace_group"), Since(1)),
    (MANAGER, Event("workspace"), Since(1)),
    (MANAGER, Event("done"), Since(1)),
    (MANAGER, Event("finished"), Since(1)),
    (MANAGER, Request("commit"), Since(manager::REQ_COMMIT_SINCE)),
    (MANAGER, Request("stop"), Since(manager::REQ_STOP_SINCE)),
    (GROUP, Event("capabilities"), Since(1)),
    (GROUP, Event("output_enter"), Since(1)),
    (GROUP, Event("output_leave"), Never),
    (GROUP, Event("workspace_enter"), Since(1)),
    (GROUP, Event("workspace_leave"), Since(1)),
    (GROUP, Event("removed"), Since(1)),
    (
        GROUP,
        Request("create_workspace"),
        Since(group::REQ_CREATE_WORKSPACE_SINCE),
    ),
    (GROUP, Request("destroy"), Since(group::REQ_DESTROY_SINCE)),
    (HANDLE, Event("id"), Never),
    (HANDLE, Event("name"), Since(1)),
    (HANDLE, Event("coordinates"), Since(1)),
    (HANDLE, Event("state"), Since(1)),
    (HANDLE, Event("capabilities"), Since(1)),
    (HANDLE, Event("removed"), Since(1)),
    (HANDLE, Request("destroy"), Since(handle::REQ_DESTROY_SINCE)),
    (
        HANDLE,
        Request("activate"),
        Since(handle::REQ_ACTIVATE_SINCE),
    ),
    (
        HANDLE,
        Request("deactivate"),
        Since(handle::REQ_DEACTIVATE_SINCE),
    ),
    (HANDLE, Request("assign"), Since(handle::REQ_ASSIGN_SINCE)),
    (HANDLE, Request("remove"), Since(handle::REQ_REMOVE_SINCE)),
];

/// ADR-030 decision 2 (C-36): every event and request against the XML's copy
/// (wayland-protocols 0.32.13).
#[test]
fn version_gate_every_event_and_request_against_the_xml() {
    let xml = ProtocolXml::read(&EXT_WORKSPACE);
    assert_eq!(
        xml.gate_mismatches(super::VERSION, &GATES),
        Vec::<String>::new()
    );
}

/// 4.4's bind: the group (no capability, its output), each workspace with its name,
/// coordinates (empty for none), state and capabilities, the workspaces entering the group,
/// then one `done`; no `id`.
#[test]
fn a_bound_manager_is_told_its_groups_and_workspaces_then_done() {
    let h = Harness::new();
    use WorkspaceEvent::*;
    assert_eq!(
        h.events(),
        [
            Group(0),
            GroupCapabilities(0, 0),
            OutputEnter(0, "test-1".into()),
            Workspace(0),
            Name(0, "one".into()),
            Coordinates(0, vec![0, 0]),
            State(0, WORKSPACE_ACTIVE),
            Capabilities(0, CAN_ACTIVATE),
            Workspace(1),
            Name(1, "two".into()),
            Coordinates(1, vec![1, 0]),
            State(1, 0),
            Capabilities(1, CAN_ACTIVATE),
            Workspace(2),
            Name(2, "away".into()),
            Coordinates(2, vec![]),
            State(2, 0),
            Capabilities(2, 0),
            WorkspaceEnter {
                group: 0,
                workspace: 0
            },
            WorkspaceEnter {
                group: 0,
                workspace: 1
            },
            Done,
        ]
    );
    assert_eq!(h.server.asked, [Asked::Bound(ManagerId(0))]);
}

/// 4.4a: `stop` is answered with `finished` in the same dispatch; the manager is gone, and
/// nothing is told it or its objects after.
#[test]
fn lifetime_manager_live_stop_is_finished_in_the_same_dispatch() {
    let mut h = Harness::new();
    let before = h.events().len();
    h.client.stop_workspaces(h.manager);
    h.dispatch();
    assert_eq!(h.events_after(before), [WorkspaceEvent::Finished]);
    assert_eq!(h.server.asked.last(), Some(&Asked::Gone(ManagerId(0))));
    assert_eq!(h.server.managers.iter_mut().count(), 0);
    h.server.tell_all(|m| m.set_name(ONE, "late"));
    h.roundtrip();
    assert_eq!(h.events_after(before), [WorkspaceEvent::Finished]);
}

/// 4.4a: a group removed after its workspaces left is inert: its `create_workspace` is
/// ignored, and no event names it.
#[test]
fn lifetime_group_inert_create_workspace_is_ignored() {
    let mut h = Harness::new();
    let before = h.events().len();
    h.server.tell_all(|m| {
        m.leave(ONE, OUTPUT);
        m.leave(TWO, OUTPUT);
        m.remove_group(OUTPUT);
    });
    h.roundtrip();
    use WorkspaceEvent::*;
    assert_eq!(
        h.events_after(before),
        [
            WorkspaceLeave {
                group: 0,
                workspace: 0
            },
            WorkspaceLeave {
                group: 0,
                workspace: 1
            },
            GroupRemoved(0),
            Done,
        ]
    );
    let asked = h.server.asked.len();
    h.client.create_workspace(h.manager, 0, "new");
    h.server.tell_all(|m| m.enter(ONE, OUTPUT));
    h.roundtrip();
    assert_eq!(h.events().last(), Some(&Done), "no event names the group");
    assert_eq!(h.events().len(), before + 5);
    assert_eq!(h.server.asked.len(), asked);
}

/// 4.4a: a group the client destroyed while it was live is named by no event; its
/// workspaces live on.
#[test]
fn lifetime_group_live_destroy_names_it_no_more() {
    let mut h = Harness::new();
    h.client.destroy_workspace_group(h.manager, 0);
    h.roundtrip();
    let manager = h.server.managers.iter_mut().next().expect("the manager");
    assert!(manager.groups().is_empty());
    let before = h.events().len();
    h.server.tell_all(|m| {
        m.leave(ONE, OUTPUT);
        m.set_name(ONE, "renamed");
    });
    h.roundtrip();
    assert_eq!(
        h.events_after(before),
        [
            WorkspaceEvent::Name(0, "renamed".into()),
            WorkspaceEvent::Done
        ]
    );
}

/// 4.4a: a removed workspace is inert: its `activate` is ignored.
#[test]
fn lifetime_workspace_inert_activate_is_ignored() {
    let mut h = Harness::new();
    h.server.tell_all(|m| m.remove_workspace(AWAY));
    h.server.tell_all(|m| {
        m.leave(TWO, OUTPUT);
        m.remove_workspace(TWO);
    });
    h.roundtrip();
    assert!(h.client.told_workspaces(h.manager)[1].removed);
    h.client.activate_workspace(h.manager, 1);
    h.client.activate_workspace(h.manager, 2);
    h.client.commit_workspaces(h.manager);
    h.roundtrip();
    assert_eq!(
        h.server.asked,
        [Asked::Bound(ManagerId(0)), Asked::Commit(ManagerId(0))]
    );
}

/// 4.4a: a live workspace the client destroys is forgotten (its activates not yet
/// committed with it), and named by no event.
#[test]
fn lifetime_workspace_live_destroy_forgets_it() {
    let mut h = Harness::new();
    h.client.activate_workspace(h.manager, 1);
    h.client.destroy_workspace(h.manager, 1);
    h.roundtrip();
    assert_eq!(
        h.server.asked[1..],
        [
            Asked::Activate(ManagerId(0), TWO),
            Asked::Forgotten(ManagerId(0), TWO)
        ]
    );
    let before = h.events().len();
    h.server.tell_all(|m| m.set_active(TWO, true));
    h.roundtrip();
    assert_eq!(h.events_after(before), [WorkspaceEvent::Done]);
    h.client.destroy_workspace(h.manager, 2);
    h.roundtrip();
    h.server.tell_all(|m| m.remove_workspace(AWAY));
    h.roundtrip();
    assert_eq!(
        h.server.asked.last(),
        Some(&Asked::Forgotten(ManagerId(0), AWAY)),
        "a live workspace in no group"
    );
}

/// 4.4: a workspace in no group cannot be activated (capabilities 0): its `activate` is
/// ignored; one in a group goes to the handler, as does the commit.
#[test]
fn only_a_workspace_that_advertises_activate_is_activated() {
    let mut h = Harness::new();
    h.client.activate_workspace(h.manager, 2);
    h.client.activate_workspace(h.manager, 0);
    h.client.commit_workspaces(h.manager);
    h.roundtrip();
    assert_eq!(
        h.server.asked[1..],
        [
            Asked::Activate(ManagerId(0), ONE),
            Asked::Commit(ManagerId(0))
        ]
    );
    h.server.tell_all(|m| m.set_can_activate(ONE, false));
    h.client.activate_workspace(h.manager, 0);
    h.roundtrip();
    assert_eq!(h.server.asked.len(), 3, "no longer advertised");
}

/// 4.4: `deactivate`, `assign`, `remove` and `create_workspace` are not advertised and are
/// ignored: nothing is asked, no error.
#[test]
fn the_requests_not_advertised_are_ignored() {
    let mut h = Harness::new();
    h.client.deactivate_workspace(h.manager, 0);
    h.client.assign_workspace(h.manager, 2, 0);
    h.client.remove_workspace(h.manager, 1);
    h.client.create_workspace(h.manager, 0, "new");
    h.roundtrip();
    assert_eq!(h.server.asked, [Asked::Bound(ManagerId(0))]);
    assert_eq!(h.events().last(), Some(&WorkspaceEvent::Done));
}

/// ADR-030 decision 12: a group enters each `wl_output` its client binds of its output, a
/// later one too, once.
#[test]
fn a_group_enters_each_wl_output_its_client_binds() {
    let mut h = Harness::new();
    h.client.bind_output_again(0).expect("a second wl_output");
    h.roundtrip();
    let output = h.server.output.clone();
    let mut entered = Vec::new();
    for manager in h.server.managers.iter_mut() {
        let client = manager.client().expect("its client");
        let bound: Vec<_> = output
            .client_outputs(&client)
            .map(|wl_output| (OUTPUT, wl_output))
            .collect();
        assert_eq!(bound.len(), 2);
        entered.push(manager.enter_outputs(&bound));
        entered.push(manager.enter_outputs(&bound));
        manager.done();
    }
    assert_eq!(entered, [true, false]);
    h.roundtrip();
    let enters = h
        .events()
        .iter()
        .filter(|e| matches!(e, WorkspaceEvent::OutputEnter(0, name) if name == "test-1"))
        .count();
    assert_eq!(enters, 2);
}

/// A manager keeps the id of the client that bound it (the caller matches its client's
/// binds by it): two clients' managers each have their own client's.
#[test]
fn a_manager_knows_its_clients_id() {
    let mut h = Harness::new();
    let (ours, theirs) = UnixStream::pair().expect("a socket pair");
    let second = h
        .display
        .handle()
        .insert_client(ours, Arc::new(ServerClient::default()))
        .expect("the client");
    let mut client = TestClient::new(theirs).expect("a client");
    roundtrip(&mut h.display, &mut h.server, &mut client);
    roundtrip(&mut h.display, &mut h.server, &mut client);
    client.bind_workspaces().expect("the global");
    roundtrip(&mut h.display, &mut h.server, &mut client);
    let ids: Vec<_> = h
        .server
        .managers
        .iter_mut()
        .map(|m| {
            let connected = m.client().expect("its client").id();
            (m.client_id().clone(), connected)
        })
        .collect();
    assert_eq!(ids.len(), 2);
    for (kept, connected) in &ids {
        assert_eq!(kept, connected);
    }
    assert_ne!(ids[0].0, ids[1].0);
    assert_eq!(ids[1].0, second.id());
}

/// ADR-030 decision 5: the census counts the manager and the objects it made, inert ones
/// too, until the client goes.
#[test]
fn the_objects_are_counted_until_their_client_goes() {
    let mut h = Harness::new();
    assert_eq!(h.count(), 5, "the manager, a group and three workspaces");
    h.server.tell_all(|m| m.remove_workspace(AWAY));
    h.roundtrip();
    assert_eq!(h.count(), 5, "inert until destroyed");
    h.client.destroy_workspace(h.manager, 2);
    h.roundtrip();
    assert_eq!(h.count(), 4);
    let Harness {
        mut display,
        mut server,
        census,
        client,
        ..
    } = h;
    drop(client);
    for _ in 0..10 {
        display.dispatch_clients(&mut server).expect("dispatched");
        display.flush_clients().ok();
    }
    assert_eq!(census.snapshot().count(KEY), 0);
    assert_eq!(server.asked.last(), Some(&Asked::Gone(ManagerId(0))));
}

/// Judgment-log 146.3: the managers are counted apart too: one for each bound, one less once a
/// `stop` was dispatched (read after that round: the manager's data goes with the resource its
/// `finished` destroyed), none once the client goes.
#[test]
fn the_managers_are_counted_apart() {
    let mut h = Harness::new();
    let managers = |h: &Harness| h.census.snapshot().count(MANAGERS);
    assert_eq!(managers(&h), 1, "the harness's manager");
    let second = h.client.bind_workspaces().expect("a second manager");
    h.roundtrip();
    assert_eq!(managers(&h), 2);
    h.client.stop_workspaces(second);
    h.roundtrip();
    assert_eq!(managers(&h), 1, "stopped");
    let Harness {
        mut display,
        mut server,
        census,
        client,
        ..
    } = h;
    drop(client);
    for _ in 0..10 {
        display.dispatch_clients(&mut server).expect("dispatched");
        display.flush_clients().ok();
    }
    assert_eq!(census.snapshot().count(MANAGERS), 0, "its client went");
}
