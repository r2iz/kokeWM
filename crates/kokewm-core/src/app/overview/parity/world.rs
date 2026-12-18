// SPDX-License-Identifier: GPL-3.0-or-later
//! A world for the parity tool, built on one side (a fixture and a host of the fourth stage
//! the tool plays), and the steps a side takes.
//!
//! | Step | What the side does |
//! |---|---|
//! | `Key`, `Pointer`, `Button`, `Wheel` | the input, as a backend gives it (`testkit::fixture`), then a frame of each output |
//! | `Unmap` | the client unmaps the world's window of that name, then a frame of each output |
//! | `Map` | a new window of that name maps at that place with the focus, then a frame of each output |
//! | `Answer` | the host answers every activation and group switch asked since (allowed or refused), then a frame of each output |
//! | `Window` | the host shows, minimizes or hides a window of the world, then a frame of each output |
//! | `ShowGroup` | the host shows a group on an output of its own accord, then a frame of each output |
//! | `At` | the clock is at that time (the run pins it); the policy's deadlines and a frame of each output |
//! | `Sample` | each output's frame drawn and copied ([`super::copy`]) |
//!
//! A frame follows each step at its time as the product draws one after an input that moves
//! anything (`redraw_moved`): a declared mode's driven values head for a target an input
//! changed from that input's time, as today's modes move from it, and not from the next `At`.
//!
//! What the side asks the policy is gathered after each step, and told in the next copy.

use std::time::Duration;

use koke_policy::contract::{
    ActivateGroupReply, Answer, Command, DecorationMode, FromPolicy, GridCell, GroupDecl,
    GroupId as PolicyGroupId, HeadIdentity, ManageReply, PolicyOutputId, Reply, Request,
    RequestKind, Size, ToPolicy, WindowState,
};
use koke_time::MonoTime;

use super::copy::{Copy, copy_of};
use crate::app::policy::bridge::policy_window;
use crate::app::policy::remote::ConnectionId;
use crate::app::trial::{TrialPlace, Trials};
use crate::config::Config;
use crate::input::{AxisFrame, AxisSource, InputEvent};
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::wm::WindowId;

/// How a window of the world is when the steps start.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Visibility {
    Shown,
    Minimized,
    /// Hidden by the policy (`SetVisible`).
    Hidden,
}

/// A window of the world.
#[derive(Clone, Debug)]
pub(crate) struct WindowSpec {
    /// How the copies name it.
    pub(crate) name: &'static str,
    /// Its frame's rectangle, global logical: x, y, width, height.
    pub(crate) rect: (f64, f64, f64, f64),
    /// Its group (the policy's id); none: the group its output shows.
    pub(crate) group: Option<u32>,
    pub(crate) shown: Visibility,
}

/// A group of the world.
#[derive(Clone, Debug)]
pub(crate) struct GroupSpec {
    /// The policy's id.
    pub(crate) id: u32,
    /// Its cell on the grid: (column, row).
    pub(crate) cell: Option<(u32, u32)>,
    /// The output it is on (an index into [`World::outputs`]); none: any.
    pub(crate) output: Option<usize>,
}

/// One world the parity tool drives twice.
#[derive(Clone, Debug)]
pub(crate) struct World {
    /// Side by side from the origin (the fixture's way); at least one.
    pub(crate) outputs: Vec<OutputSpec>,
    pub(crate) groups: Vec<GroupSpec>,
    /// In the order they map (the last one mapped has the focus).
    pub(crate) windows: Vec<WindowSpec>,
    /// The group each output shows: (output index, group id).
    pub(crate) shown: Vec<(usize, u32)>,
    /// config.toml's values (none: the defaults).
    pub(crate) config: Option<Config>,
}

/// A step both sides take (the module's table).
#[derive(Clone, Debug)]
pub(crate) enum Step {
    /// An evdev key down or up.
    Key(u32, bool),
    /// The pointer to a global logical point.
    Pointer(f64, f64),
    /// An evdev button down or up.
    Button(u32, bool),
    /// A vertical scroll of the wheel: its value (logical px) and v120 (0: none).
    Wheel { value: f64, v120: i32 },
    /// The world's window of that name unmaps (a window going while a mode is open).
    Unmap(&'static str),
    /// A new window of that name maps at (x, y, width, height) with the focus (a window coming
    /// while a mode is open).
    Map(&'static str, (f64, f64, f64, f64)),
    /// The host answers what was asked since.
    Answer(bool),
    /// The host shows, minimizes or hides the world's window of this name (a window that
    /// goes while a mode is open).
    Window(&'static str, Visibility),
    /// The host shows this group (its id) on this output (an index) of its own accord (a
    /// switch while a mode is open).
    ShowGroup(usize, u32),
    /// The clock at this many ms past the run's start.
    At(u64),
    /// Both sides' copies compared, the pointer's answers at `probes` (global logical) too.
    Sample {
        name: String,
        probes: Vec<(f64, f64)>,
    },
}

/// `t` and `ms` past it.
pub(crate) fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// One side: the world in a fixture, with a host of the fourth stage.
pub(crate) struct Side {
    pub(crate) fixture: Fixture,
    host: FakePolicy,
    conn: ConnectionId,
    client: TestClient,
    /// The world's windows: their names and ids.
    pub(crate) windows: Vec<(&'static str, WindowId)>,
    /// Their toplevels, in the same order.
    toplevels: Vec<ClientToplevel>,
    start: MonoTime,
    now: MonoTime,
    /// What was asked and not answered yet.
    open_requests: Vec<Request>,
    /// What was asked since the last copy, as the copies tell it.
    asked: Vec<String>,
}

impl Side {
    /// `world` built in a fixture whose host then sends `declared` (a batch of declarations;
    /// none: the host declares no mode, and today's Rust modes are the ones the keys open).
    /// The heavy effects' trials are bypassed (today's L2 tests' way).
    pub(crate) fn new(world: &World, declared: Vec<Command>, start: MonoTime) -> Self {
        let mut fixture = Fixture::with_outputs(&world.outputs).expect("a fixture");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        if let Some(config) = &world.config {
            fixture.state_mut().use_config(config.clone());
        }
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let conn = fixture.state_mut().connect_policy(ours).expect("connected");
        host.hello_in(4);
        assert!(fixture.state_mut().policy_readable(conn));
        host.pending();
        let client = fixture.connect().expect("a client");
        let mut side = Self {
            fixture,
            host,
            conn,
            client,
            windows: Vec::new(),
            toplevels: Vec::new(),
            start,
            now: start,
            open_requests: Vec::new(),
            asked: Vec::new(),
        };
        side.build(world);
        if !declared.is_empty() {
            side.send(declared);
        }
        side.host.pending();
        side
    }

    /// The windows, the groups, what each output shows and how each window is.
    fn build(&mut self, world: &World) {
        for spec in &world.windows {
            let (id, toplevel) = self.map(spec.rect);
            self.windows.push((spec.name, id));
            self.toplevels.push(toplevel);
        }
        let outputs = self.fixture.output_ids();
        let output = |at: usize| PolicyOutputId(outputs[at].0);
        let groups = (world.groups.iter())
            .map(|g| GroupDecl {
                id: PolicyGroupId(g.id),
                name: format!("{}", g.id),
                // The fixture names its outputs `fixture-1`, `fixture-2`, … in order.
                output: g.output.map(|at| HeadIdentity {
                    make: String::new(),
                    model: String::new(),
                    serial: String::new(),
                    connector: format!("fixture-{}", at + 1),
                }),
                cell: g.cell.map(|(column, row)| GridCell { column, row }),
            })
            .collect();
        let mut commands = vec![Command::DeclareGroups(groups)];
        for (spec, &(_, id)) in world.windows.iter().zip(&self.windows) {
            commands.push(Command::SetGroup {
                id: policy_window(id),
                group: spec.group.map(PolicyGroupId),
            });
        }
        for &(at, group) in &world.shown {
            commands.push(Command::ActivateGroup {
                output: output(at),
                group: PolicyGroupId(group),
                transition: None,
            });
        }
        for (spec, &(_, id)) in world.windows.iter().zip(&self.windows) {
            match spec.shown {
                Visibility::Shown => {}
                Visibility::Minimized => commands.push(Command::SetMinimized {
                    id: policy_window(id),
                    minimized: true,
                    transition: None,
                }),
                Visibility::Hidden => commands.push(Command::SetVisible {
                    id: policy_window(id),
                    visible: false,
                }),
            }
        }
        self.send(commands);
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    /// Maps a toplevel the host places at `rect` (x, y, width, height) with the focus, its
    /// buffer of that size; its id and its toplevel.
    fn map(&mut self, (x, y, width, height): (f64, f64, f64, f64)) -> (WindowId, ClientToplevel) {
        let before: Vec<WindowId> = (self.fixture.state().windows().iter())
            .map(|(id, _)| id)
            .collect();
        let toplevel = self.client.create_toplevel().expect("a toplevel");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        let request = loop {
            match self.host.recv() {
                Some(ToPolicy::Request(request)) => break request,
                Some(_) => {}
                None => panic!("no Manage request came"),
            }
        };
        assert!(matches!(request.kind, RequestKind::Manage { .. }));
        self.reply(
            &request,
            Reply::Manage(ManageReply {
                x,
                y,
                size: Some(Size { width, height }),
                state: WindowState::Normal,
                focus: true,
                decoration: DecorationMode::Client,
                open: None,
                group: None,
                tiled: koke_policy::contract::TiledEdges::NONE,
            }),
        );
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        // Whole logical pixels at the buffer's scale 1 (the world's sizes are).
        let (w, h) = (width as i32, height as i32);
        self.client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::Sparse {
                    width: w,
                    height: h,
                    stride: w * 4,
                },
            )
            .expect("attached");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        let id = (self.fixture.state().windows().iter())
            .map(|(id, _)| id)
            .find(|id| !before.contains(id))
            .expect("a new window");
        (id, toplevel)
    }

    /// The host sends `commands`, and the loop reads them.
    pub(crate) fn send(&mut self, commands: Vec<Command>) {
        self.host.send(FromPolicy::Commands(commands));
        assert!(self.fixture.state_mut().policy_readable(self.conn));
    }

    fn reply(&mut self, request: &Request, reply: Reply) {
        self.host.send(FromPolicy::Answer(Answer {
            seq: request.seq,
            reply,
            along: Vec::new(),
        }));
        assert!(self.fixture.state_mut().policy_readable(self.conn));
    }

    /// Takes `step` (the module's table).
    pub(crate) fn step(&mut self, step: &Step) {
        match step {
            Step::Key(code, pressed) => self.fixture.key(*code, *pressed),
            Step::Pointer(x, y) => self.fixture.pointer_at(*x, *y),
            Step::Button(button, pressed) => self.fixture.button(*button, *pressed),
            Step::Wheel { value, v120 } => {
                self.fixture.inject(InputEvent::PointerAxis(AxisFrame {
                    source: AxisSource::Wheel,
                    relative_direction: [smithay::backend::input::AxisRelativeDirection::Identical;
                        2],
                    value: [0.0, *value],
                    v120: [0, *v120],
                    stop: [false, false],
                    time_us: 0,
                }));
            }
            Step::Unmap(name) => {
                let at = (self.windows.iter())
                    .position(|(n, _)| n == name)
                    .expect("a window of the world");
                self.client.unmap(self.toplevels[at]).expect("unmapped");
                self.fixture
                    .roundtrip(&mut self.client)
                    .expect("a roundtrip");
            }
            Step::Map(name, rect) => {
                let (id, toplevel) = self.map(*rect);
                self.windows.push((name, id));
                self.toplevels.push(toplevel);
            }
            Step::Answer(allow) => {
                for request in std::mem::take(&mut self.open_requests) {
                    let reply = match request.kind {
                        RequestKind::ActivateGroup { .. } => {
                            Reply::ActivateGroup(ActivateGroupReply {
                                allow: *allow,
                                transition: None,
                            })
                        }
                        _ => Reply::Allow(*allow),
                    };
                    self.reply(&request, reply);
                }
            }
            Step::Window(name, shown) => {
                let id = (self.windows.iter())
                    .find(|(n, _)| n == name)
                    .map(|&(_, id)| policy_window(id))
                    .expect("a window of the world");
                self.send(vec![
                    Command::SetMinimized {
                        id,
                        minimized: *shown == Visibility::Minimized,
                        transition: None,
                    },
                    Command::SetVisible {
                        id,
                        visible: *shown != Visibility::Hidden,
                    },
                ]);
            }
            Step::ShowGroup(at, group) => {
                let output = PolicyOutputId(self.fixture.output_ids()[*at].0);
                self.send(vec![Command::ActivateGroup {
                    output,
                    group: PolicyGroupId(*group),
                    transition: None,
                }]);
            }
            Step::At(ms) => {
                self.now = after(self.start, *ms);
                self.fixture.state_mut().policy_due();
            }
            Step::Sample { .. } => {}
        }
        if !matches!(step, Step::Sample { .. }) {
            for output in self.fixture.output_ids() {
                let _ = self.fixture.state_mut().scene_at(output, self.now);
            }
        }
        self.gather();
    }

    /// What the host was told since: the activations and group switches asked (kept to be
    /// answered) and the Custom actions.
    fn gather(&mut self) {
        for msg in self.host.pending() {
            match msg {
                ToPolicy::Request(request) => {
                    let told = match &request.kind {
                        RequestKind::Activate { id, source, .. } => Some(format!(
                            "activate {} ({source:?})",
                            self.name_of_policy(*id)
                        )),
                        RequestKind::ActivateGroup {
                            output,
                            group,
                            cause,
                            ..
                        } => Some(format!(
                            "group {} on output {} ({cause:?})",
                            group.0,
                            self.output_index(*output)
                        )),
                        _ => None,
                    };
                    if let Some(told) = told {
                        self.asked.push(told);
                        self.open_requests.push(request);
                    }
                }
                ToPolicy::Event(koke_policy::contract::Event::OverviewCustom(custom)) => {
                    self.asked.push(format!("custom {}", custom.action));
                }
                _ => {}
            }
        }
    }

    /// The name of the world's window `id` (a policy's id).
    fn name_of_policy(&self, id: koke_policy::contract::PolicyWindowId) -> String {
        (self.windows.iter())
            .find(|(_, w)| policy_window(*w) == id)
            .map_or_else(|| format!("{id:?}"), |(name, _)| (*name).to_owned())
    }

    fn output_index(&self, output: PolicyOutputId) -> usize {
        (self.fixture.output_ids().iter())
            .position(|o| o.0 == output.0)
            .unwrap_or(usize::MAX)
    }

    /// Each output's frame of now drawn and copied, the pointer's answers at `probes` (global
    /// logical), and what was asked since the last copy.
    pub(crate) fn copy(&mut self, probes: &[(f64, f64)]) -> Copy {
        let asked = std::mem::take(&mut self.asked);
        copy_of(self, probes, asked)
    }

    /// The time of the side's clock.
    pub(crate) fn now(&self) -> MonoTime {
        self.now
    }
}
