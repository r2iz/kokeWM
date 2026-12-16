// SPDX-License-Identifier: GPL-3.0-or-later
//! The routes of the clients' changes (judgment-log 146.5), on three 1280x800 outputs side
//! by side (A, B, C), driven by the test loop (`app::frame_loop`) and settled first so that
//! every screen is known. Each case reads what every output is asked; the windows are ones
//! kokeWM does not decorate, so that no decoration's revision asks every output.

use std::collections::BTreeSet;
use std::time::Duration;

use koke_geom::{OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_time::MonoTime;
use koke_timing::ClockEvent;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use crate::app::clock::pinned::Pin;
use crate::app::frame_loop::{Asks, FRAME_60, FrameLoop, Turn};
use crate::app::policy::bridge::Effect;
use crate::app::redraw::DamageCause::{self, Commit, Cursor, Destroyed, Scene};
use crate::app::redraw::DamageCauses;
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::testkit::client::{
    ClientSurface, ClientToplevel, LayerSpec, ParamsRequest, PopupParent, PopupSpec, ShmContents,
    TestClient,
};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

const OUTPUTS: [OutputSpec; 3] = [OutputSpec {
    mode: (1280, 800),
    scale: 120,
}; 3];
/// The turns a settle may take.
const SETTLE_BOUND: usize = 16;

fn only(causes: &[DamageCause]) -> Option<DamageCauses> {
    Some(
        causes
            .iter()
            .fold(DamageCauses::default(), |set, &c| set.with(c, true)),
    )
}

/// A fixture with three outputs, its client, the test loop and the clock pinned, a frame of
/// time per turn.
struct World {
    fixture: Fixture,
    client: TestClient,
    frame_loop: FrameLoop,
    pin: Pin,
    now: MonoTime,
}

impl World {
    fn new() -> Self {
        let now = MonoTime::from_since_origin(Duration::from_secs(1000));
        let pin = Pin::at(now);
        let mut fixture = Fixture::with_outputs(&OUTPUTS).expect("a fixture");
        fixture.bypass_trial_markers();
        let client = fixture.connect().expect("a client");
        Self {
            fixture,
            client,
            frame_loop: FrameLoop::new(Asks::Routed),
            pin,
            now,
        }
    }

    fn outputs(&self) -> [OutputId; 3] {
        let ids = self.fixture.output_ids();
        [ids[0], ids[1], ids[2]]
    }

    /// Maps a 300x200 window kokeWM does not decorate and puts its frame at `x` (y 200).
    fn window(&mut self, x: f64) -> (ClientToplevel, WindowId) {
        let toplevel = self
            .fixture
            .map_toplevel_with(
                &mut self.client,
                ShmContents::White {
                    width: 300,
                    height: 200,
                },
                |_, _| Ok(()),
            )
            .expect("a mapped toplevel");
        let id = self
            .fixture
            .state()
            .windows()
            .iter()
            .map(|(id, _)| id)
            .last()
            .expect("a window");
        self.place(id, x);
        (toplevel, id)
    }

    /// Moves window `id`'s frame to `x` at its size (no configure).
    fn place(&mut self, id: WindowId, x: f64) {
        let size = self
            .fixture
            .state()
            .windows()
            .rect(id)
            .expect("placed")
            .size();
        let at = Rect::new(Point::new(x, 200.0), size).expect("a rect");
        self.fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, at)));
        self.roundtrip();
    }

    fn roundtrip(&mut self) {
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    fn turn(&mut self) -> Turn {
        self.now = self.now.checked_add(FRAME_60).expect("a time");
        self.pin.set(self.now);
        self.frame_loop
            .turn(&mut self.fixture, &mut [&mut self.client], self.now)
    }

    /// Turns until nothing is left to draw, answer or tick.
    fn settle(&mut self) -> Vec<Turn> {
        let mut turns = Vec::new();
        for _ in 0..SETTLE_BOUND {
            if !self.fixture.state().redraw_pending() && self.frame_loop.settled() {
                return turns;
            }
            let turn = self.turn();
            assert!(turn.stale.is_empty(), "stale: {:?}", turn.stale);
            turns.push(turn);
        }
        panic!("not settled in {SETTLE_BOUND} turns");
    }

    /// Hides window `id` (of `toplevel`): the hide applies with the client's next commit.
    fn hide(&mut self, toplevel: ClientToplevel, id: WindowId) {
        self.fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetHidden(id, true)));
        self.roundtrip();
        self.client.request_frame(toplevel).expect("a commit");
        self.roundtrip();
        self.settle();
    }

    /// What each output (A, B, C) is asked by what was recorded since the last turn.
    fn asked(&self) -> [Option<DamageCauses>; 3] {
        let redraw = &self.fixture.state().redraw;
        self.outputs()
            .map(|o| redraw.damage_of(o).map(|damage| damage.causes()))
    }

    /// The causes of all the damage recorded since the last turn.
    fn recorded(&self) -> DamageCauses {
        self.fixture.state().redraw.causes()
    }
}

/// Case 1 (the first that P4 changes): a commit of a window at rest on A asks A alone.
#[test]
fn a_resting_windows_commit_asks_the_outputs_it_is_drawn_on() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    world.settle();
    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert!(!world.recorded().contains(Scene));
    assert_eq!(world.asked(), [only(&[Commit]), None, None]);
}

#[test]
fn a_window_across_two_outputs_asks_both() {
    let mut world = World::new();
    let (toplevel, _) = world.window(1150.0);
    world.settle();
    world
        .client
        .redraw(toplevel, [0, 0, 10, 10])
        .expect("a buffer commit");
    world.roundtrip();
    assert!(!world.recorded().contains(Scene));
    assert_eq!(world.asked(), [only(&[Commit]), only(&[Commit]), None]);
}

/// A window whose subsurface leaves B by its own commit asks B once more (B's screen still
/// shows the subsurface), then no more.
#[test]
fn a_window_that_leaves_an_output_asks_it_once_more() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    // The window's geometry stays its own surface's: only the subsurface crosses into B.
    world
        .client
        .set_window_geometry(toplevel, [0, 0, 300, 200])
        .expect("a geometry");
    let sub = world
        .client
        .create_subsurface(toplevel, (1200, 10))
        .expect("a subsurface");
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its buffer");
    world.client.commit(toplevel).expect("its place");
    world.roundtrip();
    world.settle();

    world
        .client
        .set_subsurface_position(sub, (10, 10))
        .expect("moved back");
    // Smithay applies a desynchronized subsurface's position with its own commit.
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its commit");
    world.client.commit(toplevel).expect("the parent's commit");
    world.roundtrip();
    assert!(!world.recorded().contains(Scene));
    assert_eq!(world.asked(), [only(&[Commit]), only(&[Commit]), None]);
    world.settle();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked(), [only(&[Commit]), None, None]);
}

/// P4-02a: a panel's subsurface and its popup are drawn on its output alone.
#[test]
fn a_panels_subsurface_and_popup_ask_its_output_alone() {
    let mut world = World::new();
    world.window(100.0);
    let panel = world
        .client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30).on("fixture-2"))
        .expect("a panel");
    world.roundtrip();
    world.client.ack_layer_and_attach(panel).expect("drawn");
    let sub = world
        .client
        .create_subsurface(panel, (5, 5))
        .expect("a subsurface");
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its buffer");
    world.client.commit_layer(panel).expect("its place");
    let popup = world
        .client
        .create_popup(
            PopupParent::Layer(panel),
            PopupSpec::at((10, 20), (100, 80)),
        )
        .expect("a popup");
    world
        .client
        .commit_popup(popup)
        .expect("the initial commit");
    world.roundtrip();
    world
        .client
        .ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("drawn");
    world.roundtrip();
    world.settle();

    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("the subsurface's commit");
    world.roundtrip();
    assert_eq!(
        world.asked(),
        [None, only(&[Commit]), None],
        "the subsurface"
    );
    world.settle();

    world
        .client
        .commit_popup(popup)
        .expect("the popup's commit");
    world.roundtrip();
    assert_eq!(world.asked(), [None, only(&[Commit]), None], "the popup");
}

/// P4-02: a panel's own commit asks every output (the layers' change: appendix A).
#[test]
fn a_panels_own_commit_still_asks_every_output() {
    let mut world = World::new();
    let panel = world
        .client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30).on("fixture-2"))
        .expect("a panel");
    world.roundtrip();
    world.client.ack_layer_and_attach(panel).expect("drawn");
    world.roundtrip();
    world.settle();

    world.client.redraw_layer(panel).expect("its commit");
    world.roundtrip();
    assert_eq!(
        world.asked(),
        [only(&[Scene]), only(&[Commit, Scene]), only(&[Scene])]
    );
}

/// CL-03: a lock surface and its subsurface are drawn on its output alone.
#[test]
fn a_lock_surface_asks_its_output_alone() {
    let mut world = World::new();
    world.window(100.0);
    world.settle();
    let mut locker = world.fixture.connect().expect("a locker");
    locker.lock_session().expect("a lock");
    world.fixture.roundtrip(&mut locker).expect("a roundtrip");
    let surfaces: Vec<_> = ["fixture-1", "fixture-2", "fixture-3"]
        .into_iter()
        .map(|name| locker.lock_surface(name).expect("a lock surface"))
        .collect();
    world.fixture.roundtrip(&mut locker).expect("a roundtrip");
    for &surface in &surfaces {
        locker
            .ack_lock_surface_and_attach(surface)
            .expect("a drawn lock surface");
    }
    let sub = locker
        .create_subsurface(ClientSurface::Lock(surfaces[1]), (5, 5))
        .expect("a subsurface");
    locker
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its buffer");
    locker.request_lock_frame(surfaces[1]).expect("its place");
    world.fixture.roundtrip(&mut locker).expect("a roundtrip");
    world.settle();
    world.fixture.roundtrip(&mut locker).expect("a roundtrip");
    world.settle();

    locker
        .request_lock_frame(surfaces[1])
        .expect("a lock surface's commit");
    world.fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(world.asked(), [None, only(&[Commit]), None], "the surface");
    world.settle();

    locker
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("the subsurface's commit");
    world.fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(
        world.asked(),
        [None, only(&[Commit]), None],
        "its subsurface"
    );
}

/// A hidden window's commit asks no output; the fallback answers its frame callback.
#[test]
fn a_hidden_windows_commit_asks_no_output_and_the_fallback_answers_it() {
    let mut world = World::new();
    let (toplevel, id) = world.window(100.0);
    world.settle();
    world.hide(toplevel, id);
    let done = world.client.frames_done(toplevel);

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked(), [None, None, None]);
    assert_eq!(world.recorded(), DamageCauses::from([Commit]));
    world.settle();
    let deadline = world
        .fixture
        .state()
        .frame_callbacks_deadline()
        .expect("the fallback waits");
    world.now = deadline;
    world.turn();
    assert_eq!(world.client.frames_done(toplevel), done + 1);
}

/// GF-A–GF-C of the GPU run (judgment-log 146.8): once every screen is known, a toplevel's
/// initial commit, before its first buffer, changes no output's picture and asks no output.
/// (The GPU tests that waited for the outputs to settle after the buffer commit had counted on
/// that commit's frames to wait for the client.)
#[test]
fn a_toplevels_initial_commit_asks_no_output() {
    let mut world = World::new();
    world.window(100.0);
    world.settle();
    let toplevel = world
        .client
        .create_toplevel_without_commit()
        .expect("a toplevel");
    world.client.commit(toplevel).expect("the initial commit");
    world.roundtrip();
    assert_eq!(world.recorded(), DamageCauses::from([Commit]));
    assert_eq!(world.asked(), [None, None, None]);
}

/// An unmapped window's last commit erases it where it showed (its `Scene` asks every
/// output; a behaviour test, no route is shown red by it).
#[test]
fn an_unmapped_windows_last_commit_erases_it_where_it_showed() {
    let mut world = World::new();
    let (toplevel, id) = world.window(1150.0);
    world.settle();
    let [a, b, _] = world.outputs();
    world.client.unmap(toplevel).expect("unmapped");
    world.roundtrip();
    let asked = world.asked();
    assert!(asked[0].is_some() && asked[1].is_some(), "{asked:?}");
    world.settle();
    for o in [a, b] {
        let screen = world.fixture.state().drawn_roots.screen(o).cloned();
        assert!(screen.is_some_and(|s| !s.contains(&id)), "{o:?}");
    }
}

/// CPU-11a: a frame of B that never showed leaves B's screen not known: a commit on A asks B
/// too, until B's next frame shows.
#[test]
fn a_discarded_frame_leaves_its_output_asked_until_one_shows() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    world.settle();
    let [_, b, _] = world.outputs();
    world.frame_loop.hold(b);
    // Something new on every output: B queues a frame.
    world.fixture.pointer_at(1500.0, 700.0);
    world.turn();
    world.frame_loop.discard_held(world.fixture.state_mut(), b);

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked(), [only(&[Commit]), only(&[Commit]), None]);
    world.settle();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked(), [only(&[Commit]), None, None]);
}

/// A window moved from A to B while A's frame waits: its commits ask A (its screen still
/// shows it) and B, until A's frame shows.
#[test]
fn a_queued_frame_keeps_asking_for_what_its_screen_shows() {
    let mut world = World::new();
    let (toplevel, id) = world.window(100.0);
    world.settle();
    let [a, _, _] = world.outputs();
    world.frame_loop.hold(a);
    world.place(id, 1400.0);
    world.settle();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert!(!world.recorded().contains(Scene));
    assert_eq!(world.asked(), [only(&[Commit]), only(&[Commit]), None]);
    world.settle();
    world
        .frame_loop
        .show_held(world.fixture.state_mut(), a, world.now);
    world.settle();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked(), [None, only(&[Commit]), None]);
}

/// A new output's screen is not known until its first frame shows: commits ask it.
#[test]
fn a_new_output_is_asked_until_its_first_frame_shows() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    world.settle();
    let frame = OutputFrame::new(
        Point::new(3840, 0),
        Size::new(1280, 800).expect("a size"),
        Scale120::from_wire(120).expect("a scale"),
        Transform::Normal,
    )
    .expect("a frame");
    let d = world.fixture.plug_output("fixture-4", frame, HeadId(3));
    world.fixture.state_mut().take_redraw();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    let redraw = &world.fixture.state().redraw;
    assert_eq!(
        redraw.damage_of(d).map(|damage| damage.causes()),
        only(&[Commit]),
        "not known yet"
    );
    world.settle();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(
        world.fixture.state().redraw.damage_of(d),
        None,
        "its frame showed"
    );
}

/// CPU-11c: a commit that changes only a surface's color asks the window's output.
#[test]
fn a_color_only_commit_asks_the_windows_outputs() {
    let mut world = World::new();
    let manager = world.client.bind_color_manager(2).expect("a manager");
    world.roundtrip();
    let (toplevel, _) = world.window(100.0);
    let surface = world
        .client
        .get_color_surface(manager, toplevel)
        .expect("a color surface");
    let creator = world.client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::Gamma22.into()),
        ParamsRequest::PrimariesNamed(Primaries::Srgb.into()),
    ] {
        world.client.params(creator, request).expect("a request");
    }
    let description = world
        .client
        .create_from_params(creator)
        .expect("a description");
    world.roundtrip();
    world.settle();

    world
        .client
        .set_surface_description(surface, description, 0)
        .expect("described");
    world.client.commit_surface(toplevel).expect("a commit");
    world.roundtrip();
    assert!(!world.recorded().contains(Scene));
    assert_eq!(world.asked(), [only(&[Commit]), None, None]);
}

/// A fifo barrier of a routed commit clears at its output's frame after the redraw that
/// latched it (not in that turn), and no other output is asked for it.
#[test]
fn a_routed_commits_fifo_barrier_clears_at_its_outputs_frame() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    world.client.create_fifo(toplevel).expect("a fifo");
    world.roundtrip();
    world.settle();
    let [a, _, _] = world.outputs();

    let first = world.client.shm_buffer(toplevel).expect("a buffer");
    world.client.fifo(toplevel, true, false).expect("set");
    world
        .client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a commit that sets a barrier");
    world.roundtrip();
    assert!(world.client.is_released(first));
    let second = world.client.shm_buffer(toplevel).expect("a buffer");
    world
        .client
        .fifo(toplevel, true, true)
        .expect("set and wait");
    world
        .client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a commit that waits");
    world.roundtrip();
    assert!(!world.client.is_released(second), "it waits");

    let latched = world.turn();
    assert_eq!(latched.asked, BTreeSet::from([a]));
    world.roundtrip();
    assert!(
        !world.client.is_released(second),
        "not at the redraw itself"
    );
    let turns = world.settle();
    world.roundtrip();
    assert!(world.client.is_released(second), "at A's next frame");
    for turn in turns {
        assert!(turn.asked.iter().all(|&o| o == a), "{:?}", turn.asked);
    }
}

/// P4-01: a subsurface whose `wl_subsurface` goes with nothing pending applies nothing in
/// Smithay, so no handler records damage: the next take finds it and asks every output
/// once; the outputs drop the child.
#[test]
fn a_subsurface_that_loses_its_parent_asks_every_output_once() {
    let mut world = World::new();
    let (left, _) = world.window(100.0);
    let (right, on_b) = world.window(1500.0);
    let sub = world
        .client
        .create_subsurface(right, (20, 20))
        .expect("a subsurface");
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its buffer");
    world.client.commit(right).expect("its place");
    world.roundtrip();
    world.settle();

    world
        .client
        .destroy_subsurface_role(sub)
        .expect("its role goes");
    world.roundtrip();
    let redraw = world.fixture.state_mut().take_redraw();
    let asked = world
        .outputs()
        .map(|o| redraw.damage_of(o).map(|damage| damage.causes()));
    assert_eq!(asked, [only(&[Destroyed]); 3], "{redraw:?}");
    assert_eq!(
        world.fixture.state_mut().take_redraw().iteration_damage(),
        None,
        "once"
    );
    world.fixture.state_mut().redraw_moved();
    world.settle();

    world.client.request_frame(left).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked()[1], None, "B is not asked by A's window");
    let surfaces = {
        let mut n = 0;
        world
            .fixture
            .state()
            .windows()
            .get(on_b)
            .expect("the window")
            .window()
            .with_surfaces(|_, _| n += 1);
        n
    };
    assert_eq!(surfaces, 1, "B's window has no child left");
}

/// PC-01: a subsurface whose `wl_subsurface` goes and whose surface is made a subsurface of
/// another window in the same batch (Smithay takes it out of its first parent's tree at once
/// and applies nothing for it) asks every output once: A, whose window showed it, drops it;
/// B draws it under its new parent.
#[test]
fn a_subsurface_made_again_on_another_window_asks_every_output_once() {
    let mut world = World::new();
    let (left, on_a) = world.window(100.0);
    let (right, on_b) = world.window(1500.0);
    let sub = world
        .client
        .create_subsurface(left, (20, 20))
        .expect("a subsurface");
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its buffer");
    world.client.commit(left).expect("its place");
    world.roundtrip();
    world.settle();

    world
        .client
        .destroy_subsurface_role(sub)
        .expect("its role goes");
    world
        .client
        .make_subsurface_again(sub, right)
        .expect("a subsurface of B's window");
    world.client.commit(right).expect("its new parent's commit");
    world.roundtrip();
    // The parent's commit applies the synchronized child's tree too: the child's commit also
    // asks the output that paced it under its first parent (A), until its new window paces
    // it.
    let asked = world.asked();
    assert!(
        asked
            .iter()
            .all(|causes| causes.is_some_and(|c| c.contains(Destroyed))),
        "every output is asked: {asked:?}"
    );
    assert!(
        asked[1].is_some_and(|c| c.contains(Commit)),
        "B draws its new parent: {asked:?}"
    );
    world.settle();
    assert_eq!(
        world.fixture.state_mut().take_redraw().iteration_damage(),
        None,
        "once"
    );
    let surfaces = |id: WindowId| {
        let mut n = 0;
        world
            .fixture
            .state()
            .windows()
            .get(id)
            .expect("the window")
            .window()
            .with_surfaces(|_, _| n += 1);
        n
    };
    assert_eq!([surfaces(on_a), surfaces(on_b)], [1, 2], "the child moved");
}

/// PC-01 (the review's m3): made a subsurface of the same window again in one batch, with no
/// commit, the child starts at its parent's corner: every output is asked once.
#[test]
fn a_subsurface_made_again_on_its_window_asks_every_output_once() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    let sub = world
        .client
        .create_subsurface(toplevel, (20, 20))
        .expect("a subsurface");
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its buffer");
    world.client.commit(toplevel).expect("its place");
    world.roundtrip();
    world.settle();

    world
        .client
        .destroy_subsurface_role(sub)
        .expect("its role goes");
    world
        .client
        .make_subsurface_again(sub, toplevel)
        .expect("a subsurface again");
    world.roundtrip();
    assert_eq!(world.asked(), [only(&[Destroyed]); 3]);
    world.settle();
    assert_eq!(
        world.fixture.state_mut().take_redraw().iteration_damage(),
        None,
        "once"
    );
}

/// PC-04: a window that came onto B only in a frame B queued, and leaves B by its own commit
/// before that frame shows, still asks B: B's queued frame holds it, though B's screen does
/// not.
#[test]
fn a_window_only_a_queued_frame_holds_asks_that_output() {
    let mut world = World::new();
    let (toplevel, id) = world.window(100.0);
    // The window's geometry stays its own surface's: only the subsurface crosses into B.
    world
        .client
        .set_window_geometry(toplevel, [0, 0, 300, 200])
        .expect("a geometry");
    let sub = world
        .client
        .create_subsurface(toplevel, (10, 10))
        .expect("a subsurface");
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its buffer");
    world.client.commit(toplevel).expect("its place");
    world.roundtrip();
    world.settle();
    let [_, b, _] = world.outputs();
    world.frame_loop.hold(b);

    world
        .client
        .set_subsurface_position(sub, (1200, 10))
        .expect("onto B");
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its commit");
    world.client.commit(toplevel).expect("the parent's commit");
    world.roundtrip();
    world.settle();
    let roots = &world.fixture.state().drawn_roots;
    assert_eq!(roots.screen(b), Some(&BTreeSet::new()), "B's screen");
    assert_eq!(
        roots.waiting(b),
        Some(BTreeSet::from([id])),
        "B's queued frame"
    );

    world
        .client
        .set_subsurface_position(sub, (10, 10))
        .expect("back");
    world
        .client
        .attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("its commit");
    world.client.commit(toplevel).expect("the parent's commit");
    world.roundtrip();
    assert!(!world.recorded().contains(Scene));
    assert_eq!(world.asked(), [only(&[Commit]), only(&[Commit]), None]);
    world.settle();
    world
        .frame_loop
        .show_held(world.fixture.state_mut(), b, world.now);
    world.settle();
}

/// P4-10: the root of a commit is found through its trees: a two-level subsurface and a
/// popup's subsurface of A's window, a child whose tree's edge crosses into B, a subsurface
/// of B's panel's popup, a synchronized child at its parent's commit.
#[test]
fn the_root_of_a_commit_is_found_through_its_trees() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    let (edge, _) = world.window(900.0);
    let client = &mut world.client;
    let first = client
        .create_subsurface(toplevel, (10, 10))
        .expect("a child");
    client
        .attach_subsurface_shm(first, ShmContents::Zero)
        .expect("its buffer");
    let second = client
        .create_subsurface(first, (5, 5))
        .expect("a grandchild");
    client
        .attach_subsurface_shm(second, ShmContents::Zero)
        .expect("its buffer");
    client.commit(toplevel).expect("their places");
    let popup = client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            PopupSpec::at((20, 20), (100, 80)),
        )
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    let crossing = client.create_subsurface(edge, (350, 10)).expect("a child");
    client
        .attach_subsurface_shm(crossing, ShmContents::Zero)
        .expect("its buffer");
    client.commit(edge).expect("its place");
    let panel = client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30).on("fixture-2"))
        .expect("a panel");
    world.roundtrip();
    let client = &mut world.client;
    client
        .ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("drawn");
    let in_popup = client.create_subsurface(popup, (5, 5)).expect("a child");
    client
        .attach_subsurface_shm(in_popup, ShmContents::Zero)
        .expect("its buffer");
    client.commit_popup(popup).expect("its place");
    client.ack_layer_and_attach(panel).expect("drawn");
    let panel_popup = client
        .create_popup(
            PopupParent::Layer(panel),
            PopupSpec::at((10, 10), (100, 80)),
        )
        .expect("a popup");
    client
        .commit_popup(panel_popup)
        .expect("the initial commit");
    world.roundtrip();
    let client = &mut world.client;
    client
        .ack_popup_and_attach(panel_popup, ShmContents::Zero)
        .expect("drawn");
    let in_panel_popup = client
        .create_subsurface(panel_popup, (5, 5))
        .expect("a child");
    client
        .attach_subsurface_shm(in_panel_popup, ShmContents::Zero)
        .expect("its buffer");
    client.commit_popup(panel_popup).expect("its place");
    world.roundtrip();
    world.settle();

    for (sub, want, what) in [
        (second, [only(&[Commit]), None, None], "a grandchild"),
        (in_popup, [only(&[Commit]), None, None], "a popup's child"),
        (
            crossing,
            [only(&[Commit]), only(&[Commit]), None],
            "a child across",
        ),
        (
            in_panel_popup,
            [None, only(&[Commit]), None],
            "a panel popup's child",
        ),
    ] {
        world
            .client
            .attach_subsurface_shm(sub, ShmContents::Zero)
            .expect("a child's commit");
        world.roundtrip();
        assert_eq!(world.asked(), want, "{what}");
        world.settle();
    }

    world
        .client
        .set_subsurface_sync(first, true)
        .expect("synchronized");
    world.client.commit(toplevel).expect("applies it");
    world.roundtrip();
    world.settle();
    world
        .client
        .attach_subsurface_shm(first, ShmContents::Zero)
        .expect("a held commit");
    world.roundtrip();
    assert_eq!(world.asked(), [None, None, None], "held for its parent");
    world.client.commit(toplevel).expect("the parent's commit");
    world.roundtrip();
    assert_eq!(
        world.asked(),
        [only(&[Commit]), None, None],
        "with its parent"
    );
}

/// P4-06: a commit asked of no output still makes the iteration's event and VRR's notice as
/// any damage does; with the cursor moving in the same iteration every output is asked.
#[test]
fn a_commit_routed_nowhere_keeps_the_iterations_event_and_vrr() {
    let mut world = World::new();
    let (toplevel, id) = world.window(100.0);
    world.hide(toplevel, id);
    let outputs = world.outputs();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    let redraw = world.fixture.state_mut().take_redraw();
    assert_eq!(
        redraw.iteration_damage().map(|d| d.causes()),
        only(&[Commit])
    );
    let hand_out = redraw.hand_out(outputs, false, world.now);
    assert_eq!(
        (hand_out.event, hand_out.vrr, hand_out.asked.len()),
        (ClockEvent::Damage, true, 0)
    );

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    world.fixture.pointer_at(640.0, 700.0);
    let redraw = world.fixture.state_mut().take_redraw();
    let hand_out = redraw.hand_out(outputs, false, world.now);
    assert_eq!(hand_out.event, ClockEvent::Damage);
    assert_eq!(
        hand_out.asked.iter().map(|&(o, _)| o).collect::<Vec<_>>(),
        outputs
    );
    for o in outputs {
        assert_eq!(
            redraw.damage_of(o).map(|d| d.causes()),
            only(&[Cursor]),
            "{o:?}"
        );
    }
}

/// CPU-10 (critical): the cursor asks every output (its footprint is not the drawn one).
#[test]
fn the_cursor_asks_every_output() {
    let mut world = World::new();
    world.window(100.0);
    world.settle();
    world.fixture.pointer_at(640.0, 700.0);
    assert_eq!(world.asked(), [only(&[Cursor]); 3]);
}

/// While a mode shows, a window's commit asks every output (it may draw any window).
#[test]
fn while_a_mode_shows_a_commit_asks_every_output() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    world.settle();
    world.fixture.state_mut().switch(false);
    assert!(world.fixture.state().overview_shown().is_some());
    world.fixture.state_mut().take_redraw();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked(), [only(&[Commit]); 3]);
}

/// A turned window does not rest: its commit asks every output.
#[test]
fn a_moving_windows_commit_asks_every_output() {
    let mut world = World::new();
    let (toplevel, id) = world.window(100.0);
    world.settle();
    let state = world.fixture.state_mut();
    state.fx.set_rotation(id, 0.3);
    state.redraw_moved();
    world.settle();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked(), [only(&[Commit]); 3]);
}

/// A window a capture samples offscreen does not rest: its commit asks every output.
#[test]
fn a_capture_sources_commit_asks_every_output() {
    let mut world = World::new();
    let (toplevel, _) = world.window(100.0);
    let mut lister = world.fixture.connect().expect("a lister");
    lister.bind_toplevel_list().expect("the list");
    world.fixture.roundtrip(&mut lister).expect("a roundtrip");
    world.fixture.roundtrip(&mut lister).expect("a roundtrip");
    let _capture = lister.capture_foreign_toplevel(0).expect("a capture");
    world.fixture.roundtrip(&mut lister).expect("a roundtrip");
    world.settle();
    world.fixture.roundtrip(&mut lister).expect("a roundtrip");
    world.settle();

    world.client.request_frame(toplevel).expect("a commit");
    world.roundtrip();
    assert_eq!(world.asked(), [only(&[Commit]); 3]);
}
