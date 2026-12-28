// SPDX-License-Identifier: GPL-3.0-or-later
//! JOIN's release measurement (not a gate; J-6105: recorded, not chased): an open declared
//! mode's frame on the main thread through the app's path, against the overview's share of
//! 150 µs (m7-plan 4.11): the mode moved on and its frame evaluated from the world, then its
//! scene built (`State::scene_declared_overview`), and its elements built
//! (`output_elements` of the declared part, the thumbnails stood in for by the recording
//! renderer's). KO's sample's mode 1 (a group grid: expo's shape) over 12 groups on a 4x3 grid
//! holding 24 windows, and its mode 2 (a group row: the cube's shape) over 4, 6 and 8 groups
//! holding them, its row turned by a held drag. On the main thread's CPU clock. Run in
//! release, alone, under `scripts/capped.sh --mem 4G --timeout 1800`:
//! `cargo test --release -p kokewm-core --lib -- --ignored --exact
//! app::overview_draw::measure::declared_frames_against_the_share --nocapture`.
//!
//! O4's release measurement (J-6105: recorded, not a gate), the same way:
//! `default_modes_against_the_share` opens each of the default package's four modes on the
//! product path (`overview::product_tests::product`) over 24 windows in 9 groups, on one output
//! and on two (the mode on the first, the windows split between them), and
//! `alt_tab_to_the_first_frame` times Alt+Tab from the key to its first frame built (the scene
//! and its elements: the thumbnails' GPU work aside) for the default package's switcher against
//! today's Rust switcher (the built-ins standing in).
//!
//! M8 F's measurement of the sends (m8-plan 3.3 and 7; recorded, not a gate), the same way:
//! `a_send_s_carry_and_flight_against_the_share` lifts a window in the default expo, carries it
//! to another workspace's tile, drops it where it flies to its new place, and back, the
//! frames read by phase (at rest, carrying, a flight) against the same share.
//!
//! A short run of each (no thresholds) runs in any build, so that the gates keep them working.

use std::sync::Arc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, OverviewAction, OverviewInput,
    OverviewModeId, OverviewSend, OverviewSendTarget, OverviewSendWindow, OverviewSource,
    OverviewTrigger, OverviewView, PolicyOutputId,
};
use koke_time::{Clock as _, MonoTime};

use crate::app::clock::pinned::Pin;
use crate::app::overview::declared::mode::ItemId;
use crate::app::overview::open::Opening;
use crate::app::overview::{Mode, Phase};
use crate::app::policy::bridge::{Effect as Apply, policy_window};
use crate::app::ui::ui_clock::{CpuTime as _, ThreadCpu};
use crate::elements::declared::{NodeContent, NodePicture};
use crate::elements::effect::ThumbnailKey;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{SceneSnapshot, SceneThumbnail};
use crate::input::OutputId;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::input_codes::{BTN_LEFT, KEY_ESC, KEY_LEFTALT, KEY_RIGHT, KEY_TAB};
use crate::testkit::recording::RecordingRenderer;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The windows the groups hold.
const WINDOWS: u32 = 24;

/// How much of the scenario a run takes.
#[derive(Debug, Clone, Copy)]
struct Plan {
    /// The frames measured, after the first ones (the opening's: past every mode's opening;
    /// KO's sample's expo, the longest, opens in about 130 frames).
    frames: u64,
    warm: u64,
    /// The frames between two keys pressed on an open mode.
    every: u64,
    /// Alt+Tab's rounds timed, after its first ones.
    rounds: usize,
    warm_rounds: usize,
    /// The sends' cycles ([`SEND_CYCLE`] frames each).
    cycles: u64,
}

impl Plan {
    /// The short run that runs in any build.
    const SHORT: Self = Self {
        frames: 8,
        warm: 200,
        every: 3,
        rounds: 2,
        warm_rounds: 1,
        cycles: 2,
    };
    /// The release measurement's.
    const MEASURED: Self = Self {
        frames: 2000,
        warm: 200,
        every: 120,
        rounds: 500,
        warm_rounds: 50,
        cycles: 10,
    };

    /// Whether a key is pressed after frame `f`.
    fn presses_after(self, f: u64) -> bool {
        f % self.every == self.every - 1
    }
}

fn percentile(mut values: Vec<Duration>, p: f64) -> Duration {
    values.sort_unstable();
    values[((values.len() - 1) as f64 * p).round() as usize]
}

fn us(d: Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

/// A fixture with [`WINDOWS`] 400x300 windows (each `n` at a place of its own) in `groups`
/// groups (window `n` in group `n % groups + 1`) laid out `columns` a row, the output showing
/// group 1, and KO's sample declared at the fourth stage; with the windows' client.
fn world(groups: u32, columns: u32) -> (Fixture, TestClient) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    let mut ids: Vec<WindowId> = Vec::new();
    for n in 0..WINDOWS {
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let id = fixture.state().windows().focus().expect("the window");
        let at =
            Point::<f64, GlobalLogical>::new(f64::from(n % 6) * 140.0, f64::from(n / 6) * 110.0);
        let rest = Rect::new(at, Size::new(400.0, 300.0).expect("a size")).expect("a rect");
        fixture
            .state_mut()
            .apply_effect(Apply::Wm(WmOp::Place(id, rest)));
        ids.push(id);
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let output = PolicyOutputId(fixture.output_id().0);
    let mut commands = vec![Command::DeclareGroups(
        (0..groups)
            .map(|i| GroupDecl {
                id: PolicyGroupId(i + 1),
                name: format!("{}", i + 1),
                output: None,
                cell: Some(GridCell {
                    column: i % columns,
                    row: i / columns,
                }),
            })
            .collect(),
    )];
    commands.extend((ids.iter().enumerate()).map(|(n, &id)| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(n as u32 % groups + 1)),
    }));
    commands.push(Command::ActivateGroup {
        output,
        group: PolicyGroupId(1),
        transition: None,
    });
    commands.push(Command::ResetDeclarations);
    commands.extend(
        (crate::app::overview::modes::sample::modes().into_iter())
            .map(|m| Command::DeclareOverview(Box::new(m))),
    );
    fixture.state_mut().apply_commands(commands, 4);
    (fixture, client)
}

/// Mode `id` opened on `fixture`'s output (by `opening`) and drawn `plan`'s frames at 144 Hz,
/// `between` acting on it between frames (untimed): each frame's CPU time to move on,
/// evaluate and build the scene, and to build the elements; printed, and returned with the
/// nodes each frame drew (the frames measured, in order).
fn measure(
    name: &str,
    (mut fixture, client): (Fixture, TestClient),
    id: u32,
    opening: Opening,
    mut between: impl FnMut(&mut Fixture, u64),
    plan: Plan,
) -> Vec<Measured> {
    let output = fixture.output_id();
    let frame = fixture.state().output_frame(output).expect("the output");
    assert!(
        fixture
            .state_mut()
            .open_declared_mode(OverviewModeId(id), output, opening),
        "{name}: it opens"
    );
    let start = fixture.state().clock.now();
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let (mut scenes, mut elements, mut totals) = (Vec::new(), Vec::new(), Vec::new());
    let (mut nodes, mut thumbnails) = (0usize, 0usize);
    let mut measured = Vec::new();
    let mut added = std::collections::HashSet::new();
    for f in 0..plan.frames + plan.warm {
        between(&mut fixture, f);
        if f == plan.warm {
            assert_eq!(
                fixture.state().overview_phase(),
                Phase::Active,
                "{name}: the frames measured are the mode's own, past its opening"
            );
        }
        let target: MonoTime = start
            .checked_add(Duration::from_micros(f * 6944))
            .expect("a time");
        let before = ThreadCpu.taken();
        let declared = fixture
            .state_mut()
            .scene_declared_overview(output, target, true);
        let built = ThreadCpu.taken();
        let mut snapshot = SceneSnapshot {
            declared,
            ..SceneSnapshot::default()
        };
        let mut shown = 0;
        let nodes_of = snapshot.declared.as_mut().map(|d| d.nodes.as_mut_slice());
        for (n, node) in nodes_of.unwrap_or_default().iter_mut().enumerate() {
            if let NodeContent::Thumbnails { windows, .. } = &mut node.content {
                for (k, w) in windows.iter_mut().enumerate() {
                    // A key of its own for each node's window, kept across the frames as the
                    // thumbnails' are.
                    let key = ThumbnailKey((n * 64 + k) as u64 + 1);
                    if added.insert(key) {
                        renderer.add_thumbnail(key, (200, 150).into());
                    }
                    w.picture = Some(NodePicture::Thumbnail(SceneThumbnail {
                        key,
                        rest: Rect::new(w.loc, Size::new(400.0, 300.0).expect("a size"))
                            .expect("a rect"),
                        revision: 1,
                        decodes: Vec::new(),
                        names: crate::capture::AllNames::default(),
                    }));
                    shown += 1;
                }
            }
        }
        let placed_before = ThreadCpu.taken();
        let placed =
            output_elements(&mut renderer, &snapshot, &frame, &mut cache).expect("the elements");
        let placed_after = ThreadCpu.taken();
        if f >= plan.warm {
            let scene = built.saturating_sub(before);
            let element = placed_after.saturating_sub(placed_before);
            scenes.push(scene);
            elements.push(element);
            totals.push(scene + element);
            nodes += drawn_nodes(&snapshot);
            thumbnails += shown;
            measured.push(Measured {
                total: scene + element,
                nodes: drawn_nodes(&snapshot),
                in_front: drawn_in_front(&fixture, output, &snapshot),
            });
        }
        drop(placed);
    }
    drop(client);
    println!(
        "{name}: scene (move on, evaluate, build) median {:.2} µs p99 {:.2} µs longest {:.2} µs; \
         elements median {:.2} µs p99 {:.2} µs; frame median {:.2} µs p99 {:.2} µs longest \
         {:.2} µs; {:.2} nodes and {:.2} thumbnails a frame (share 150 µs)",
        us(percentile(scenes.clone(), 0.5)),
        us(percentile(scenes.clone(), 0.99)),
        us(scenes.iter().max().copied().unwrap_or_default()),
        us(percentile(elements.clone(), 0.5)),
        us(percentile(elements, 0.99)),
        us(percentile(totals.clone(), 0.5)),
        us(percentile(totals.clone(), 0.99)),
        us(totals.iter().max().copied().unwrap_or_default()),
        nodes as f64 / plan.frames as f64,
        thumbnails as f64 / plan.frames as f64,
    );
    measured
}

/// A frame [`measure`] measured: its CPU time (the scene and the elements), the nodes it
/// drew, and the windows it drew in front of them, nearest first.
#[derive(Clone, Debug)]
struct Measured {
    total: Duration,
    nodes: usize,
    in_front: Vec<WindowId>,
}

fn drawn_nodes(snapshot: &SceneSnapshot) -> usize {
    snapshot.declared.as_ref().map_or(0, |d| d.nodes.len())
}

/// The windows `snapshot` (output `output`'s frame) draws in front of the open mode's nodes,
/// nearest first: those the mode carries (lifted, or flying to a tile) whose own nodes the frame
/// draws first, each of that one window.
fn drawn_in_front(fixture: &Fixture, output: OutputId, snapshot: &SceneSnapshot) -> Vec<WindowId> {
    let state = fixture.state();
    let Some(open) = state.open_declared(output) else {
        return Vec::new();
    };
    let nodes = snapshot.declared.as_ref().map_or(&[][..], |d| &d.nodes[..]);
    (open.carried.iter().zip(nodes))
        .filter(|(carried, node)| match &node.content {
            NodeContent::Thumbnails { windows, .. } => {
                let window = state.windows().get(carried.window).map(|r| r.window());
                windows.len() == 1 && window == Some(&windows[0].window)
            }
            _ => false,
        })
        .map(|(carried, _)| carried.window)
        .collect()
}

/// KO's sample's modes 1 and 2 drawn in `plan`, printed.
fn declared_frames(plan: Plan) {
    measure(
        "expo-like (sample mode 1), 12 tiles, 24 windows",
        world(12, 4),
        1,
        Opening::default(),
        |fixture, f| {
            if plan.presses_after(f) {
                fixture.key_combo(&[KEY_RIGHT]);
            }
        },
        plan,
    );
    for faces in [4u32, 6, 8] {
        let (mut fixture, client) = world(faces, faces);
        fixture.pointer_at(400.0, 300.0);
        measure(
            &format!("cube-like (sample mode 2), {faces} faces, 24 windows"),
            (fixture, client),
            2,
            Opening {
                pointer: true,
                ..Opening::default()
            },
            |fixture, f| {
                let x = 400.0 + (f % 400) as f64;
                fixture.pointer_at(x, 300.0);
            },
            plan,
        );
    }
}

#[test]
#[ignore = "JOIN's release measurement: run alone, in release (the module's documentation)"]
fn declared_frames_against_the_share() {
    declared_frames(Plan::MEASURED);
}

/// O4's world: [`WINDOWS`] 400x300 windows in 9 groups laid out `columns` a row, on `outputs`
/// 1920x1080 outputs side by side (window `n` on output `n % outputs`, in group `n % 9 + 1`),
/// each output showing a group of its own; on the product path (the default package's modes,
/// the built-ins retired).
fn default_world(outputs: usize, columns: u32) -> (Fixture, TestClient) {
    let spec = OutputSpec {
        mode: (1920, 1080),
        scale: 120,
    };
    let mut fixture = Fixture::with_outputs(&vec![spec; outputs]).expect("a fixture");
    fixture.bypass_trial_markers();
    crate::app::overview::product_tests::product(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    let mut ids: Vec<WindowId> = Vec::new();
    for n in 0..WINDOWS {
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let id = fixture.state().windows().focus().expect("the window");
        let on = f64::from(n % outputs as u32) * 1920.0;
        let at = Point::<f64, GlobalLogical>::new(
            on + f64::from(n % 6) * 140.0,
            f64::from(n / 6) * 110.0,
        );
        let rest = Rect::new(at, Size::new(400.0, 300.0).expect("a size")).expect("a rect");
        fixture
            .state_mut()
            .apply_effect(Apply::Wm(WmOp::Place(id, rest)));
        ids.push(id);
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let mut commands = vec![Command::DeclareGroups(
        (0..9)
            .map(|i| GroupDecl {
                id: PolicyGroupId(i + 1),
                name: format!("{}", i + 1),
                output: None,
                cell: Some(GridCell {
                    column: i % columns,
                    row: i / columns,
                }),
            })
            .collect(),
    )];
    // Each output shows a group of the windows it holds: the first group 1, the second 2.
    commands.extend((ids.iter().enumerate()).map(|(n, &id)| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(n as u32 % 9 + 1)),
    }));
    for (at, output) in fixture.output_ids().into_iter().enumerate() {
        commands.push(Command::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: PolicyGroupId(at as u32 + 1),
            transition: None,
        });
    }
    fixture.state_mut().apply_commands(commands, 4);
    fixture.pointer_at(400.0, 300.0);
    (fixture, client)
}

/// The default package's four modes drawn in `plan` on one output and on two, printed.
fn default_modes(plan: Plan) {
    for outputs in [1usize, 2] {
        let on = |name: &str| format!("{name}, {outputs} output(s), 9 groups, 24 windows");
        measure(
            &on("default expo (3x3 grid)"),
            default_world(outputs, 3),
            1,
            Opening::default(),
            |fixture, f| {
                if plan.presses_after(f) {
                    fixture.key_combo(&[KEY_RIGHT]);
                }
            },
            plan,
        );
        for columns in [3u32, 9] {
            let label = format!("default cube ({columns} faces on its row, dragged)");
            measure(
                &on(&label),
                default_world(outputs, columns),
                2,
                Opening {
                    pointer: true,
                    ..Opening::default()
                },
                |fixture, f| {
                    let x = 400.0 + (f % 400) as f64;
                    fixture.pointer_at(x, 300.0);
                },
                plan,
            );
        }
        measure(
            &on("default switcher"),
            default_world(outputs, 3),
            3,
            Opening::default(),
            |fixture, f| {
                if plan.presses_after(f) {
                    fixture.key_combo(&[KEY_TAB]);
                }
            },
            plan,
        );
        measure(
            &on("default fast switcher (in place)"),
            default_world(outputs, 3),
            4,
            Opening::default(),
            |fixture, f| {
                if plan.presses_after(f) {
                    fixture.key_combo(&[KEY_ESC]);
                }
            },
            plan,
        );
    }
}

#[test]
#[ignore = "O4's release measurement: run alone, in release (the module's documentation)"]
fn default_modes_against_the_share() {
    default_modes(Plan::MEASURED);
}

/// Alt+Tab from the key down to its first frame built (`State::scene_at` and the elements), and
/// Alt let go, `rounds` times on [`default_world`]'s one output: the default package's switcher
/// (`declared`) or today's Rust switcher (the built-ins standing in). Monotonic wall-clock
/// times.
fn alt_tab_rounds(declared: bool, rounds: usize) -> Vec<Duration> {
    let (mut fixture, client) = default_world(1, 3);
    if !declared {
        fixture
            .state_mut()
            .set_built_ins(crate::app::declared_copy::source::BuiltIns::StandIn);
        // Today's switcher answers `switcher` only while no declared mode names it.
        let empty = crate::app::policy::declarations::overviews::OverviewSet::default();
        fixture
            .state_mut()
            .policy
            .declarations_mut()
            .declare_overviews(empty);
        fixture.state_mut().follow_declared_overviews();
    }
    let output = fixture.output_id();
    let frame = fixture.state().output_frame(output).expect("the output");
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let mut times = Vec::new();
    for _ in 0..rounds {
        let start = crate::app::clock::MonotonicClock.now();
        fixture.key(KEY_LEFTALT, true);
        fixture.key(KEY_TAB, true);
        let now = fixture.state().clock.now();
        let scene = fixture.state_mut().scene_at(output, now);
        let placed =
            output_elements(&mut renderer, &scene, &frame, &mut cache).expect("the elements");
        let end = crate::app::clock::MonotonicClock.now();
        times.push(end.since_origin().saturating_sub(start.since_origin()));
        drop(placed);
        let shown = fixture.state().overview_shown().map(|(mode, _)| mode);
        let asked = if declared {
            Mode::Declared(3)
        } else {
            Mode::Switcher
        };
        assert_eq!(shown, Some(asked), "the switcher asked for opened");
        fixture.key(KEY_TAB, false);
        fixture.key(KEY_ESC, true);
        fixture.key(KEY_ESC, false);
        fixture.key(KEY_LEFTALT, false);
        let now = fixture.state().clock.now();
        drop(fixture.state_mut().scene_at(output, now));
        assert!(
            !fixture.state().overview_owns_keyboard(),
            "the input returns"
        );
    }
    drop(client);
    times
}

/// Alt+Tab to its first frame in `plan`'s rounds, for both switchers, printed.
fn alt_tab(plan: Plan) {
    for (name, declared) in [
        ("today's Rust switcher", false),
        ("default package's", true),
    ] {
        let mut times = alt_tab_rounds(declared, plan.warm_rounds + plan.rounds);
        times.drain(..plan.warm_rounds);
        println!(
            "Alt+Tab to its first frame, {name}: median {:.1} µs p99 {:.1} µs longest {:.1} µs \
             ({} rounds, 24 windows, the thumbnails' GPU work aside)",
            us(percentile(times.clone(), 0.5)),
            us(percentile(times.clone(), 0.99)),
            us(times.iter().max().copied().unwrap_or_default()),
            times.len(),
        );
    }
}

#[test]
#[ignore = "O4's release measurement: run alone, in release (the module's documentation)"]
fn alt_tab_to_the_first_frame() {
    alt_tab(Plan::MEASURED);
}

/// A send's cycle in [`send_flights`], in frames (two seconds): the press, then the window
/// carried [`CARRY`] frames, the drop, and its flight until it landed.
const SEND_CYCLE: u64 = 288;
const CARRY: u64 = 24;

/// Where the default expo's tile of group `group` draws the output's logical point (`x`, `y`)
/// (the output is at the origin at scale 1), in the frame evaluated last.
fn on_tile(fixture: &Fixture, group: u32, (x, y): (f64, f64)) -> (f64, f64) {
    let output = fixture.output_id();
    let open = fixture.state().open_declared(output).expect("open");
    let tile = ItemId::Group(crate::wm::groups::GroupId(group));
    let node = (open.frame.as_ref().expect("a frame").draws().iter())
        .find(|n| n.item.is_some_and(|(_, item)| item == tile))
        .expect("the group's tile");
    let p = node.map.map(Point::new(x, y)).expect("drawn");
    (p.x(), p.y())
}

/// [`default_world`]'s one output on the default package as a stage-5 host sends it: its expo
/// drops a lifted window on a workspace's tile, `SendDragged()` (J-8675).
fn default_world_of_the_fifth_stage() -> (Fixture, TestClient) {
    let (mut fixture, client) = default_world(1, 3);
    let modes =
        (crate::app::overview::modes::sample::default_modes().into_iter()).map(|mut mode| {
            let expo = (mode.body.as_mut())
                .filter(|b| b.source == OverviewSource::GroupGrid && b.drag.is_none());
            if let Some(body) = expo {
                let tile = (body.nodes.iter())
                    .position(|n| n.view == OverviewView::Group && n.for_each)
                    .expect("a workspace's tile");
                body.inputs.push(OverviewInput {
                    on: OverviewTrigger::Drop(u32::try_from(tile).expect("a place")),
                    action: Some(OverviewAction::SendWindow(OverviewSend {
                        window: Some(OverviewSendWindow::Dragged),
                        to: Some(OverviewSendTarget::UnderPointer),
                        follow: false,
                    })),
                });
            }
            Arc::new(mode)
        });
    let state = fixture.state_mut();
    let set = crate::app::policy::declarations::overviews::OverviewSet::of(modes);
    state.policy.declarations_mut().declare_overviews(set);
    state.follow_declared_overviews();
    (fixture, client)
}

/// The frames of [`send_flights`] by what the expo drew of the window it sends: in its tile,
/// lifted (in front while the button is held), or flying to its tile (in front after the
/// release).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SendPhase {
    Rest,
    Carry,
    Flight,
}

/// The cycles of `phases` (one in each [`SEND_CYCLE`] frames, in order) that did not draw their
/// window carried, then flying, and at rest at their end.
fn incomplete_cycles(phases: &[SendPhase]) -> Vec<usize> {
    let complete = |cycle: &[SendPhase]| {
        let carried = cycle.iter().position(|p| *p == SendPhase::Carry);
        carried.is_some_and(|k| cycle[k..].contains(&SendPhase::Flight))
            && cycle.last() == Some(&SendPhase::Rest)
    };
    (phases.chunks(SEND_CYCLE as usize).enumerate())
        .filter(|(_, cycle)| !complete(cycle))
        .map(|(c, _)| c)
        .collect()
}

/// M8 F's measurement of the overview's sends (m8-plan 3.3 and 7's measurements; J-6105:
/// recorded, not a gate): the default expo on the product path as a stage-5 host sends it
/// ([`default_world_of_the_fifth_stage`]), the window at the origin lifted from its workspace's
/// tile, carried to the next tile of
/// group 1 or 2 and dropped at that tile's bottom right corner, so that it is kept inside the
/// output and flies to where its new tile draws it, then back the next cycle (`plan.cycles`).
/// The clock is pinned at each frame's target, so that the input and the flights run on the
/// frames' time. Each frame's CPU time (as [`measure`]'s) by phase against the overview's share
/// of 150 µs, and the drops' input (the send resolved and applied, untimed by the frames);
/// printed. It checks, in any build, that every drop sent, and that each cycle drew the window
/// in front lifted, then flying, and landed before the next press (M8 R C9-8: what each frame
/// drew, not the input's schedule or the nodes' count).
fn send_flights(plan: Plan) {
    let world = default_world_of_the_fifth_stage();
    let windows = world.0.state().windows();
    // The front one of group 1's windows at the origin: the one a press there lifts (more than
    // one window of the world is placed there).
    let shown = windows.shown_with(world.0.output_id(), crate::wm::groups::GroupId(1));
    let window = (shown.into_iter().map(|(id, _)| id))
        .find(|&id| {
            windows
                .rect(id)
                .is_some_and(|r| r.left() == 0.0 && r.top() == 0.0)
        })
        .expect("the front window at the origin, in group 1");
    let pin = Pin::at(world.0.state().clock.now());
    let start = world.0.state().clock.now();
    let at = |f: u64| (start.checked_add(Duration::from_micros(f * 6944))).expect("a time");
    let mut held = Vec::new();
    let mut drops = Vec::new();
    let mut sends = (0, 0);
    let (mut press, mut drop_at) = ((0.0, 0.0), (0.0, 0.0));
    let frames = measure(
        "default expo's sends (1 output, 9 groups, 24 windows)",
        world,
        1,
        Opening::default(),
        |fixture, f| {
            pin.set(at(f));
            // The input timer's, which runs on the loop's clock (not the pinned one).
            fixture.state_mut().overview_due(at(f));
            if f < plan.warm {
                return;
            }
            let k = (f - plan.warm) % SEND_CYCLE;
            if k == 0 {
                let state = fixture.state();
                let from = state.windows().group(window).expect("a group").0;
                let rect = state.windows().rect(window).expect("placed");
                press = on_tile(fixture, from, (rect.left() + 20.0, rect.top() + 20.0));
                drop_at = on_tile(fixture, 3 - from, (1915.0, 1075.0));
                fixture.pointer_at(press.0, press.1);
                fixture.button(BTN_LEFT, true);
            } else if k <= CARRY {
                let p = k as f64 / CARRY as f64;
                let x = press.0 + (drop_at.0 - press.0) * p;
                let y = press.1 + (drop_at.1 - press.1) * p;
                fixture.pointer_at(x, y);
            } else if k == CARRY + 1 {
                let before = ThreadCpu.taken();
                fixture.button(BTN_LEFT, false);
                drops.push(ThreadCpu.taken().saturating_sub(before));
                sends = fixture.state().overview_sends();
            }
            held.push((1..=CARRY).contains(&k));
        },
        Plan {
            frames: plan.cycles * SEND_CYCLE,
            ..plan
        },
    );
    drop(pin);
    let rest = frames.iter().map(|m| m.nodes).min().unwrap_or_default();
    let phases: Vec<SendPhase> = (frames.iter().zip(&held))
        .map(|(m, &held)| match (m.in_front.contains(&window), held) {
            (true, true) => SendPhase::Carry,
            (true, false) => SendPhase::Flight,
            (false, _) => SendPhase::Rest,
        })
        .collect();
    for phase in [SendPhase::Rest, SendPhase::Carry, SendPhase::Flight] {
        let of: Vec<Duration> = (frames.iter().zip(&phases))
            .filter(|(_, p)| **p == phase)
            .map(|(m, _)| m.total)
            .collect();
        let over = of.iter().filter(|d| us(**d) > 150.0).count();
        if of.is_empty() {
            println!("  {phase:?}: no frame");
            continue;
        }
        println!(
            "  {phase:?}: frame median {:.2} µs p99 {:.2} µs longest {:.2} µs ({} frames, {over} \
             over the share of 150 µs)",
            us(percentile(of.clone(), 0.5)),
            us(percentile(of.clone(), 0.99)),
            us(of.iter().max().copied().unwrap_or_default()),
            of.len(),
        );
    }
    println!(
        "  the drops' input (the send resolved and applied): median {:.2} µs longest {:.2} µs \
         ({} drops); sent {}, not sent {}; {rest} nodes at rest",
        us(percentile(drops.clone(), 0.5)),
        us(drops.iter().max().copied().unwrap_or_default()),
        drops.len(),
        sends.0,
        sends.1,
    );
    assert_eq!(sends, (plan.cycles, 0), "every drop sent its window");
    let incomplete = incomplete_cycles(&phases);
    let drawn: Vec<String> = (incomplete.iter())
        .map(|&c| {
            let mut runs: Vec<(SendPhase, usize)> = Vec::new();
            for &p in phases
                .chunks(SEND_CYCLE as usize)
                .nth(c)
                .unwrap_or_default()
            {
                match runs.last_mut() {
                    Some((q, n)) if *q == p => *n += 1,
                    _ => runs.push((p, 1)),
                }
            }
            format!("cycle {c}: {runs:?}")
        })
        .collect();
    assert_eq!(
        incomplete, [0usize; 0],
        "each cycle drew its window lifted, then flying, and landed before the next press (the \
         runs of what the incomplete cycles drew of window {window:?}: {drawn:?})"
    );
}

#[test]
#[ignore = "M8 F's release measurement: run alone, in release (the module's documentation)"]
fn a_send_s_carry_and_flight_against_the_share() {
    send_flights(Plan::MEASURED);
}

/// In any build: JOIN's scenario opens and draws each mode (no thresholds; the release run
/// measures).
#[test]
fn declared_frames_in_a_short_run() {
    declared_frames(Plan::SHORT);
}

/// In any build: O4's scenario opens and draws each default mode on one output and on two.
#[test]
fn default_modes_in_a_short_run() {
    default_modes(Plan::SHORT);
}

/// In any build: Alt+Tab opens both switchers to their first frame.
#[test]
fn alt_tab_in_a_short_run() {
    alt_tab(Plan::SHORT);
}

/// In any build: the default expo's sends carry, drop and fly, each flight landing.
#[test]
fn a_send_s_carry_and_flight_in_a_short_run() {
    send_flights(Plan::SHORT);
}

/// M8 R C9-8: the sends' check is each cycle's: a cycle that drew its window neither carried nor
/// flying after it, or not at rest at its end, is found, however the other cycles carried and
/// flew.
#[test]
fn a_send_cycle_that_did_not_carry_fly_and_land_is_found() {
    use std::ops::Range;
    let cycle = |carry: Range<u64>, flight: Range<u64>| {
        (0..SEND_CYCLE).map(move |k| {
            if carry.contains(&k) {
                SendPhase::Carry
            } else if flight.contains(&k) {
                SendPhase::Flight
            } else {
                SendPhase::Rest
            }
        })
    };
    let (carried, flown, none) = (1..CARRY + 1, CARRY + 1..100, 0..0);
    let phases: Vec<SendPhase> = [
        cycle(carried.clone(), flown.clone()).collect::<Vec<_>>(),
        cycle(carried.clone(), none.clone()).collect(),
        cycle(none, flown.clone()).collect(),
        cycle(carried.clone(), CARRY + 1..SEND_CYCLE).collect(),
        cycle(11..CARRY + 1, 1..11).collect(),
        cycle(carried, flown).collect(),
    ]
    .concat();
    assert_eq!(incomplete_cycles(&phases), [1, 2, 3, 4]);
}
