// SPDX-License-Identifier: GPL-3.0-or-later
//! E2e of the homes (m7 dog2, the user's Note 1 (e), Q1 and Q2; J-8150): kokeWM with the C#
//! default host (policy/Koke.Policy.Default, which scripts/check-cs.sh builds and names in
//! `KOKE_TEST_POLICY_HOST`) on three outputs. The middle monitor goes with windows on two of
//! its workspaces and comes back at another scale: every window kokeWM moved off it goes back
//! to its monitor, place, size mode and workspace (the hidden workspace's hidden again, the
//! one shown before shown again), but the one the user moved by hand onto the third output,
//! which stays in the workspace that output shows; choosing windows in turn with Alt+Tab
//! never switches a workspace, while the monitor is away or after.
//!
//! M8 (m8-plan 3.3, W-O's O3; J-8674): a window kokeWM moved off the middle
//! monitor, dragged in the default package's expo on the left output into another workspace
//! there, keeps its home; the host's `GroupWorkspaces` (`Follow`'s `Settle`, `Tag`, `Rejoin`)
//! keeps the workspace kokeWM's send gave it while the monitor is away and brings it back to
//! its place and workspace on the monitor when it comes back.

use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::Duration;

use koke_geom::{
    GlobalLogical, OutputFrame, OutputPhysical, Point, Rect, Scale120, Size, Transform,
};
use koke_policy::contract::{GridCell, World};
use koke_time::{ManualClock, MonoTime};
use nix::sys::wait::{WaitStatus, waitpid};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smithay::output::{Output, PhysicalProperties, Subpixel};

use super::super::bridge;
use super::super::remote::{ConnectionId, POLICY_FD_ENV, RemoteLimits};
use super::tier4_overview_open::later;
use crate::app::declared_copy::source::BuiltIns;
use crate::app::launch::{self, ClientEnv, Link};
use crate::app::overview::declared::mode::ItemId;
use crate::app::overview::{Mode, Phase};
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::output::render_state::show_frame;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_E, KEY_ESC, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
    KEY_RIGHT, KEY_TAB,
};
use crate::wm::WindowId;
use crate::wm::groups::GroupId as WmGroupId;
use crate::wm::ops::WindowMode;

/// The variable that names the default host's dll.
const CSHARP_HOST: &str = "KOKE_TEST_POLICY_HOST";
/// How many rounds of 50 ms the host may take to get somewhere (a debug .NET's first answers
/// take a while).
const ROUNDS: usize = 1200;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// kokeWM on three outputs of 1280x800 at scale 1 (fixture-1 to fixture-3, side by side),
/// with the C# default host connected, its client, and its windows by name.
struct Desk {
    fixture: Fixture,
    client: TestClient,
    conn: ConnectionId,
    watch: OwnedFd,
    host: launch::Started,
    /// The configures of each toplevel taken so far.
    taken: Vec<(ClientToplevel, usize)>,
    windows: Vec<(&'static str, WindowId)>,
}

impl Desk {
    fn new() -> Self {
        let spec = OutputSpec {
            mode: (1280, 800),
            scale: 120,
        };
        let mut fixture = Fixture::with_outputs(&[spec; 3]).expect("a fixture");
        // kokeWM's built-ins retired, as a session's backend retires them: Alt+Tab is the
        // switcher the host's default package declares.
        fixture.bypass_trial_markers();
        fixture.state_mut().set_built_ins(BuiltIns::Retired);
        // The policy's times are the test's: a slow start of .NET misses no handshake and
        // no ping, and every request waits for the host's answer.
        let clock = Arc::new(ManualClock::new(MonoTime::from_since_origin(
            Duration::from_secs(1),
        )));
        let policy = &mut fixture.state_mut().policy;
        policy.use_clock(clock);
        policy.use_remote_limits(RemoteLimits::default());
        let dll = std::env::var(CSHARP_HOST).expect("KOKE_TEST_POLICY_HOST names the host's dll");
        let mut env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
        env.set("DOTNET_EnableDiagnostics", "0");
        if let Some(tmp) = std::env::var_os("TMPDIR") {
            env.set("TMPDIR", tmp);
        }
        let argv = ["dotnet".to_owned(), dll];
        let mut host = launch::start(&argv, &env, Link::Channel(POLICY_FD_ENV)).expect("started");
        let stream = host.socket.take().expect("its channel");
        let watch = OwnedFd::from(stream.try_clone().expect("a copy"));
        let conn = fixture
            .state_mut()
            .connect_policy(stream)
            .expect("connected");
        let client = fixture.connect().expect("a client");
        let mut desk = Self {
            fixture,
            client,
            conn,
            watch,
            host,
            taken: Vec::new(),
            windows: Vec::new(),
        };
        desk.pump("the host's workspaces", |desk| {
            let world = desk.world();
            world.groups.len() == 36 && world.outputs.iter().all(|o| o.active_group.is_some())
        });
        desk
    }

    fn world(&mut self) -> World {
        self.fixture.state_mut().policy_world_now()
    }

    fn output(&self, n: usize) -> OutputId {
        self.fixture.output_ids()[n]
    }

    fn id(&self, name: &str) -> WindowId {
        self.windows
            .iter()
            .find(|(n, _)| *n == name)
            .map(|&(_, id)| id)
            .expect("a window of that name")
    }

    /// Lets kokeWM, the client and the host run until `done` holds: the client takes every
    /// configure (at the size it says, or its own), and kokeWM reads what the host sent.
    fn pump(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..ROUNDS {
            self.fixture
                .roundtrip(&mut self.client)
                .expect("a roundtrip");
            self.take_configures();
            if done(self) {
                return;
            }
            let mut fds = [PollFd::new(&self.watch, PollFlags::IN)];
            let patience = Timespec {
                tv_sec: 0,
                tv_nsec: 50_000_000,
            };
            if poll(&mut fds, Some(&patience)).expect("a poll") > 0 {
                assert!(
                    self.fixture.state_mut().policy_readable(self.conn),
                    "the host went"
                );
            }
            self.fixture.state_mut().policy_writable(self.conn);
        }
        panic!("the host never got to {what}: {}", self.describe());
    }

    /// Each window's place, mode, group, home and tag, and each output's shown group.
    fn describe(&mut self) -> String {
        let world = self.world();
        let windows = self.fixture.state().windows();
        let mut lines: Vec<String> = self
            .windows
            .iter()
            .map(|&(name, id)| {
                let tag = world
                    .windows
                    .iter()
                    .find(|w| w.id == bridge::policy_window(id))
                    .map(|w| w.tag.clone());
                format!(
                    "{name}: {:?} {:?} on {:?} in {:?} shown {} home {} tag {tag:?}",
                    windows.rect(id),
                    windows.mode(id),
                    windows.output_of(id),
                    windows.group(id),
                    windows.is_shown(id),
                    windows.home(id).is_some()
                )
            })
            .collect();
        for output in self.fixture.output_ids() {
            lines.push(format!(
                "{output:?} shows {:?}",
                windows.shown_group(output)
            ));
        }
        lines.join("\n")
    }

    /// Takes the configures each toplevel was sent since the last ones it took.
    fn take_configures(&mut self) {
        for (toplevel, seen) in &mut self.taken {
            let configures = self.client.configures(*toplevel);
            if configures.len() == *seen {
                continue;
            }
            *seen = configures.len();
            let (serial, configure) = *configures.last().expect("a configure");
            let (width, height) = configure.size;
            self.client.ack_configure(*toplevel, serial).expect("acked");
            let contents = if width > 0 && height > 0 {
                ShmContents::SizedPattern { width, height }
            } else {
                ShmContents::Zero
            };
            self.client
                .attach_shm(*toplevel, contents)
                .expect("committed");
        }
    }

    /// Opens window `name` with the pointer at (`x`, `y`): the host places it.
    fn open(&mut self, name: &'static str, x: f64, y: f64) -> ClientToplevel {
        self.fixture.pointer_at(x, y);
        let before = self.fixture.state().windows().len();
        let toplevel = self.client.create_toplevel().expect("a toplevel");
        self.taken.push((toplevel, 0));
        self.pump("mapping the window", |desk| {
            let windows = desk.fixture.state().windows();
            windows.len() > before && windows.iter().all(|(id, _)| windows.is_mapped(id))
        });
        let known: Vec<WindowId> = self.windows.iter().map(|&(_, id)| id).collect();
        let id = self
            .fixture
            .state()
            .windows()
            .iter()
            .map(|(id, _)| id)
            .find(|id| !known.contains(id))
            .expect("the new window");
        self.windows.push((name, id));
        toplevel
    }

    /// The group of the workspace at `column`, `row` of the monitor on `connector`, as the
    /// host declared it.
    fn workspace(&mut self, connector: &str, column: u32, row: u32) -> WmGroupId {
        let world = self.world();
        world
            .groups
            .iter()
            .find(|g| {
                g.output.as_ref().is_some_and(|h| h.connector == connector)
                    && g.cell == Some(GridCell { column, row })
            })
            .map(|g| WmGroupId(g.id.0))
            .unwrap_or_else(|| panic!("{connector}'s workspace {column},{row}"))
    }

    fn shown(&self, output: OutputId) -> Option<WmGroupId> {
        self.fixture.state().windows().shown_group(output)
    }

    /// Presses `keys` (modifiers first) and lets them go.
    fn press(&mut self, keys: &[u32]) {
        let (key, mods) = keys.split_last().expect("a key");
        for &m in mods {
            self.fixture.key(m, true);
        }
        self.fixture.key_combo(&[*key]);
        for &m in mods.iter().rev() {
            self.fixture.key(m, false);
        }
    }

    /// The user drags window `name` with Super, by a point 20 px inside its corner, until its
    /// corner is at (`x`, `y`), and lets kokeWM and the host take the drop.
    fn drag_to(&mut self, name: &str, x: f64, y: f64) {
        let id = self.id(name);
        let at = self.fixture.state().windows().rect(id).expect("placed");
        self.fixture.key(KEY_LEFTMETA, true);
        self.fixture.pointer_at(at.left() + 20.0, at.top() + 20.0);
        self.fixture.button(BTN_LEFT, true);
        self.fixture.key(KEY_LEFTMETA, false);
        self.fixture.pointer_at(x + 20.0, y + 20.0);
        self.fixture.button(BTN_LEFT, false);
        self.pump("the drop", |desk| {
            desk.fixture
                .state()
                .windows()
                .rect(id)
                .is_some_and(|r| (r.left(), r.top()) == (x, y))
        });
    }

    /// Alt+Tab four times with the pointer at (`x`, `y`): each time the focus goes to another
    /// window and no output switches its workspace.
    fn alt_tab_four_times(&mut self, x: f64, y: f64) {
        self.fixture.pointer_at(x, y);
        let outputs: Vec<OutputId> = self.fixture.output_ids().to_vec();
        let shown: Vec<_> = outputs.iter().map(|&o| self.shown(o)).collect();
        let mut focused = Vec::new();
        for _ in 0..4 {
            let before = self.fixture.state().windows().focus();
            self.fixture.key(KEY_LEFTALT, true);
            self.fixture.key_combo(&[KEY_TAB]);
            self.fixture
                .roundtrip(&mut self.client)
                .expect("a roundtrip");
            let state = self.fixture.state();
            let switcher = format!(
                "{:?} {:?} {}",
                state.overview_shown(),
                state.switcher_keys_now(),
                state.overview_source_name()
            );
            self.fixture.key(KEY_LEFTALT, false);
            self.pump(&format!("Alt+Tab's choice ({switcher})"), |desk| {
                desk.fixture.state().windows().focus() != before
            });
            let now: Vec<_> = outputs.iter().map(|&o| self.shown(o)).collect();
            assert_eq!(now, shown, "no output switches its workspace");
            focused.push(self.fixture.state().windows().focus());
        }
        assert!(
            focused.windows(2).all(|pair| pair[0] != pair[1]),
            "in turn: {focused:?}"
        );
    }

    /// Super+E with the pointer at (`x`, `y`) on `output` opens the default package's expo
    /// there, which is then drawn once fully open (the frame its hits and tiles are).
    fn open_expo(&mut self, output: OutputId, x: f64, y: f64) {
        self.fixture.pointer_at(x, y);
        self.press(&[KEY_LEFTMETA, KEY_E]);
        let shown = self.fixture.state().overview_shown();
        assert!(
            matches!(shown, Some((Mode::Declared(_), on)) if on == output),
            "the default package's expo opens on the output: {shown:?}\n{}",
            self.describe()
        );
        self.fixture.state_mut().overview_due(later(3000));
        let _scene = self.fixture.state_mut().scene_at(output, later(3000));
        assert_eq!(self.fixture.state().overview_phase(), Phase::Active);
    }

    /// Where the open expo's tile of `group` on `output` (at the origin, scale 1) draws the
    /// output's point (`x`, `y`), in the frame drawn last.
    fn on_tile(&self, output: OutputId, group: WmGroupId, x: f64, y: f64) -> (f64, f64) {
        let open = (self.fixture.state())
            .open_declared(output)
            .expect("the expo open");
        let node = (open.frame.as_ref().expect("a frame").draws().iter())
            .find(|n| n.item.is_some_and(|(_, item)| item == ItemId::Group(group)))
            .expect("the workspace's tile");
        let p: Point<f64, OutputPhysical> = node.map.map(Point::new(x, y)).expect("drawn");
        (p.x(), p.y())
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // The host exits once kokeWM closes its connection.
        self.fixture.state_mut().close_policy(self.conn);
        let ended = waitpid(self.host.pid, None);
        if !std::thread::panicking() {
            assert!(matches!(ended, Ok(WaitStatus::Exited(_, 0))), "{ended:?}");
        }
    }
}

fn monitor(name: &str, frame: &OutputFrame) -> Output {
    let output = Output::new(
        name.into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "fixture".into(),
            serial_number: String::new(),
        },
    );
    show_frame(&output, frame);
    output
}

#[test]
#[ignore = "needs the C# host: scripts/check-cs.sh builds it and runs this test"]
fn the_csharp_default_host_brings_every_window_home_but_the_one_moved_by_hand() {
    let mut desk = Desk::new();
    let [left, middle, right] = [desk.output(0), desk.output(1), desk.output(2)];
    let (l00, m00, m10, r00) = (
        desk.workspace("fixture-1", 0, 0),
        desk.workspace("fixture-2", 0, 0),
        desk.workspace("fixture-2", 1, 0),
        desk.workspace("fixture-3", 0, 0),
    );
    assert_eq!(
        [left, middle, right].map(|o| desk.shown(o)),
        [Some(l00), Some(m00), Some(r00)]
    );

    // On the middle monitor (at 1280), in its workspace 1,0 (each taken along there, which
    // is then left): `hidden`, which goes onto the left output when the monitor goes, and
    // `dragged`, nearer the right output, which it goes onto. In its workspace 0,0: a
    // maximized and a fullscreen window (onto the left output) and `by hand` (onto the right
    // one). On the left output, `native`.
    for (name, x) in [("hidden", 1380.0), ("dragged", 2180.0)] {
        desk.open(name, 1780.0, 300.0);
        desk.drag_to(name, x, 100.0);
        desk.press(&[KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_LEFTMETA, KEY_RIGHT]);
        desk.pump("taking it along", |desk| desk.shown(middle) == Some(m10));
        desk.press(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFT]);
        desk.pump("leaving workspace 1,0", |desk| {
            desk.shown(middle) == Some(m00)
        });
    }
    let maximized = desk.open("maximized", 1780.0, 300.0);
    desk.drag_to("maximized", 1380.0, 300.0);
    let fullscreen = desk.open("fullscreen", 1780.0, 300.0);
    desk.drag_to("fullscreen", 1580.0, 300.0);
    desk.open("by hand", 1780.0, 300.0);
    desk.drag_to("by hand", 2180.0, 400.0);
    desk.open("native", 500.0, 300.0);
    desk.client.set_maximized(maximized).expect("a request");
    desk.client.set_fullscreen(fullscreen).expect("a request");
    let area = desk
        .fixture
        .state()
        .output_frame(middle)
        .expect("a frame")
        .logical_rect()
        .to_f64();
    desk.pump("the maximize and the fullscreen", |desk| {
        let windows = desk.fixture.state().windows();
        let (m, f) = (desk.id("maximized"), desk.id("fullscreen"));
        windows.mode(m) == Some(WindowMode::Maximized)
            && windows.rect(m) == Some(area)
            && windows.mode(f) == Some(WindowMode::Fullscreen)
            && windows.rect(f) == Some(area)
    });
    let names = ["hidden", "maximized", "fullscreen", "dragged", "by hand"];
    let before: Vec<_> = names
        .iter()
        .map(|name| {
            let windows = desk.fixture.state().windows();
            let id = desk.id(name);
            (windows.rect(id), windows.mode(id), windows.group(id))
        })
        .collect();
    assert_eq!(
        before.iter().map(|b| b.2).collect::<Vec<_>>(),
        [Some(m10), Some(m00), Some(m00), Some(m10), Some(m00)],
        "{}",
        desk.describe()
    );
    assert!(!desk.fixture.state().windows().is_shown(desk.id("hidden")));
    assert!(!desk.fixture.state().windows().is_shown(desk.id("dragged")));
    let native = desk.id("native");
    assert_eq!(desk.fixture.state().windows().group(native), Some(l00));

    // The middle monitor goes: kokeWM moves its windows onto the nearest output, each keeping
    // its home; the host notes in its tag where it was.
    desk.fixture.remove_output(middle);
    desk.pump("the host's notes of the unplug", |desk| {
        let world = desk.world();
        names.iter().all(|name| {
            let id = bridge::policy_window(desk.id(name));
            world
                .windows
                .iter()
                .any(|w| w.id == id && w.home.is_some() && w.tag.contains("from="))
        })
    });
    let went: Vec<_> = names
        .iter()
        .map(|name| desk.fixture.state().windows().output_of(desk.id(name)))
        .collect();
    assert_eq!(
        went,
        [Some(left), Some(left), Some(left), Some(right), Some(right)],
        "{}",
        desk.describe()
    );

    // While it is away: `dragged` is dragged on the right output (which focuses it) and taken
    // along to that output's workspace 1,0, which is then left; `by hand` is moved onto the
    // left output, where it joins the workspace that output shows (the user's Q2).
    let at = desk
        .fixture
        .state()
        .windows()
        .rect(desk.id("dragged"))
        .expect("placed");
    desk.drag_to("dragged", at.left() + 40.0, at.top() + 30.0);
    assert!(
        desk.fixture
            .state()
            .windows()
            .home(desk.id("dragged"))
            .is_some(),
        "a drag on the neighbor keeps the home"
    );
    let r10 = desk.workspace("fixture-3", 1, 0);
    let dragged = desk.id("dragged");
    assert_eq!(desk.fixture.state().windows().focus(), Some(dragged));
    desk.press(&[KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_LEFTMETA, KEY_RIGHT]);
    desk.pump("taking `dragged` along on the right output", |desk| {
        desk.shown(right) == Some(r10) && desk.fixture.state().windows().group(dragged) == Some(r10)
    });
    desk.press(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFT]);
    desk.pump("leaving the right output's workspace 1,0", |desk| {
        desk.shown(right) == Some(r00)
    });
    let windows = desk.fixture.state().windows();
    assert!(!windows.is_shown(dragged), "hidden in its new workspace");
    assert!(
        windows.home(dragged).is_some(),
        "a group's change keeps the home"
    );
    desk.drag_to("by hand", 600.0, 500.0);
    desk.pump("`by hand` joining the left output's workspace", |desk| {
        let windows = desk.fixture.state().windows();
        windows.group(desk.id("by hand")) == Some(l00)
    });
    let by_hand = desk.id("by hand");
    assert_eq!(
        desk.fixture.state().windows().output_of(by_hand),
        Some(left)
    );
    assert_eq!(desk.fixture.state().windows().home(by_hand), None);
    let by_hand_rect = desk.fixture.state().windows().rect(by_hand);
    desk.alt_tab_four_times(600.0, 600.0);
    assert_eq!([left, right].map(|o| desk.shown(o)), [Some(l00), Some(r00)]);

    // The middle monitor comes back at scale 1.25 (1024x640): every window kokeWM moved off
    // it goes home, in its mode and workspace (`dragged` too, from the right output's
    // workspace it was taken to); the hidden workspace's windows are hidden again.
    let back_frame = OutputFrame::new(
        Point::new(1280, 0),
        Size::new(1280, 800).expect("a size"),
        Scale120::from_wire(150).expect("a scale"),
        Transform::Normal,
    )
    .expect("a frame");
    let middle = desk.fixture.state_mut().add_output(
        monitor("fixture-2", &back_frame),
        back_frame,
        HeadId(1),
    );
    let area = rect(1280.0, 0.0, 1024.0, 640.0);
    let home = ["hidden", "maximized", "fullscreen", "dragged"];
    desk.pump("the windows' way home", |desk| {
        let windows = desk.fixture.state().windows();
        home.iter().all(|name| {
            let id = desk.id(name);
            windows.output_of(id) == Some(middle) && windows.home(id).is_none()
        }) && windows.group(desk.id("hidden")) == Some(m10)
            && windows.group(desk.id("dragged")) == Some(m10)
            && windows.shown_group(middle) == Some(m00)
            && windows.rect(desk.id("maximized")) == Some(area)
            && windows.rect(desk.id("fullscreen")) == Some(area)
    });
    let report = desk.describe();
    let windows = desk.fixture.state().windows();
    for (name, (rect, mode, group)) in names.iter().zip(&before) {
        let id = desk.id(name);
        if *name == "by hand" {
            assert_eq!(windows.output_of(id), Some(left), "{name} stays\n{report}");
            assert_eq!(windows.rect(id), by_hand_rect, "{name} stays\n{report}");
            assert_eq!(windows.group(id), Some(l00), "{name} stays\n{report}");
            assert!(windows.is_shown(id), "{name}\n{report}");
            continue;
        }
        let place = match *name {
            "maximized" | "fullscreen" => Some(area),
            _ => *rect,
        };
        assert_eq!(windows.mode(id), *mode, "{name}'s mode\n{report}");
        assert_eq!(windows.rect(id), place, "{name}'s place\n{report}");
        assert_eq!(windows.group(id), *group, "{name}'s workspace\n{report}");
        let shown = !matches!(*name, "hidden" | "dragged");
        assert_eq!(windows.is_shown(id), shown, "{name}\n{report}");
    }
    assert_eq!(windows.group(native), Some(l00));
    assert_eq!(
        [left, middle, right].map(|o| windows.shown_group(o)),
        [Some(l00), Some(m00), Some(r00)],
        "each monitor shows the workspace it showed\n{report}"
    );
    let world = desk.world();
    assert!(world.windows.iter().all(|w| w.home.is_none()), "{world:?}");
    desk.alt_tab_four_times(600.0, 600.0);
    assert_eq!(
        [left, middle, right].map(|o| desk.shown(o)),
        [Some(l00), Some(m00), Some(r00)]
    );
    let windows = desk.fixture.state().windows();
    assert!(!windows.is_shown(desk.id("hidden")) && !windows.is_shown(desk.id("dragged")));
}

/// M8 (m8-plan 3.3's L2 row of the homes, W-O's O3; J-8674): the middle monitor goes
/// and kokeWM moves `sent` (in its shown workspace 0,0) onto the left output, keeping its home.
/// In the default package's expo on the left output, the window is pressed in the tile of the
/// workspace that output shows, carried and let go on the tile of its workspace 1,0: it goes
/// into that workspace, the point it was held by under the release (the user's Q9,
/// recommendation (a)), the expo open (Q8 (a)), the left output still showing its workspace
/// 0,0 (no follow), its home kept. The host's `GroupWorkspaces` keeps the workspace the send
/// gave it (`Follow`'s `Settle` does not put it back) and tags it with that workspace, the one
/// it had on the middle monitor and that monitor; Escape closes the expo. When the monitor
/// comes back, the window goes back to its place there and into its workspace 0,0 (`Rejoin`),
/// which the monitor shows again.
#[test]
#[ignore = "needs the C# host: scripts/check-cs.sh builds it and runs this test"]
fn the_csharp_default_host_brings_a_window_sent_in_the_expo_home() {
    let mut desk = Desk::new();
    let [left, middle, right] = [desk.output(0), desk.output(1), desk.output(2)];
    let (l00, l10, m00, r00) = (
        desk.workspace("fixture-1", 0, 0),
        desk.workspace("fixture-1", 1, 0),
        desk.workspace("fixture-2", 0, 0),
        desk.workspace("fixture-3", 0, 0),
    );
    desk.open("sent", 1780.0, 300.0);
    desk.drag_to("sent", 1380.0, 100.0);
    let sent = desk.id("sent");
    let before = desk.fixture.state().windows().rect(sent);
    let group = desk.fixture.state().windows().group(sent);
    assert_eq!(group, Some(m00), "{}", desk.describe());

    desk.fixture.remove_output(middle);
    desk.pump("the host's note of the unplug", |desk| {
        let world = desk.world();
        let id = bridge::policy_window(sent);
        (world.windows.iter()).any(|w| w.id == id && w.home.is_some() && w.tag.contains("from="))
    });
    let at = desk.fixture.state().windows().rect(sent).expect("placed");
    let went = desk.fixture.state().windows().output_of(sent);
    assert_eq!(went, Some(left), "{}", desk.describe());

    // Held 20 px inside its corner, let go 100 px toward the middle of the output and 50 down,
    // on the tile of the left output's workspace 1,0.
    desk.open_expo(left, 640.0, 400.0);
    let grab = (at.left() + 20.0, at.top() + 20.0);
    let by = (if grab.0 > 640.0 { -100.0 } else { 100.0 }, 50.0);
    let held = desk.on_tile(left, l00, grab.0, grab.1);
    let to = desk.on_tile(left, l10, grab.0 + by.0, grab.1 + by.1);
    desk.fixture.pointer_at(held.0, held.1);
    desk.fixture.button(BTN_LEFT, true);
    desk.fixture.pointer_at(to.0, to.1);
    desk.fixture.button(BTN_LEFT, false);
    let report = desk.describe();
    let windows = desk.fixture.state().windows();
    assert_eq!(windows.group(sent), Some(l10), "{report}");
    let now = windows.rect(sent).expect("placed");
    let moved = (now.left() - at.left(), now.top() - at.top());
    assert!(
        (moved.0 - by.0).abs() < 1e-6 && (moved.1 - by.1).abs() < 1e-6,
        "the held point under the release: moved by {moved:?}\n{report}"
    );
    assert!(windows.home(sent).is_some(), "the send keeps the home");
    assert_eq!(windows.output_of(sent), Some(left));
    assert!(
        !windows.is_shown(sent),
        "in a workspace the output does not show"
    );
    assert_eq!(windows.shown_group(left), Some(l00), "no follow");
    assert_eq!(desk.fixture.state().overview_phase(), Phase::Active);
    assert_eq!(desk.fixture.state().overview_sends(), (1, 0));

    desk.pump("the host's tag of the send", |desk| {
        let world = desk.world();
        let id = bridge::policy_window(sent);
        (world.windows.iter()).any(|w| {
            w.id == id
                && w.tag.starts_with("ws=1,0;")
                && w.tag.contains(";away=0,0;")
                && w.tag.contains(";from=")
        })
    });
    desk.fixture.key_combo(&[KEY_ESC]);
    desk.fixture.state_mut().overview_due(later(6000));
    let report = desk.describe();
    let windows = desk.fixture.state().windows();
    assert_eq!(
        windows.group(sent),
        Some(l10),
        "the host kept the send\n{report}"
    );
    assert_eq!(windows.shown_group(left), Some(l00));

    let frame = OutputFrame::new(
        Point::new(1280, 0),
        Size::new(1280, 800).expect("a size"),
        Scale120::from_wire(120).expect("a scale"),
        Transform::Normal,
    )
    .expect("a frame");
    let middle =
        desk.fixture
            .state_mut()
            .add_output(monitor("fixture-2", &frame), frame, HeadId(1));
    desk.pump("the window's way home", |desk| {
        let windows = desk.fixture.state().windows();
        windows.output_of(sent) == Some(middle)
            && windows.home(sent).is_none()
            && windows.group(sent) == Some(m00)
    });
    let report = desk.describe();
    let windows = desk.fixture.state().windows();
    assert_eq!(windows.rect(sent), before, "its place\n{report}");
    assert_eq!(windows.shown_group(middle), Some(m00), "{report}");
    assert!(windows.is_shown(sent), "{report}");
    assert_eq!(
        [left, right].map(|o| windows.shown_group(o)),
        [Some(l00), Some(r00)],
        "{report}"
    );
}
