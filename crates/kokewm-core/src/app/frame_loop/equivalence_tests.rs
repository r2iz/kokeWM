// SPDX-License-Identifier: GPL-3.0-or-later
//! The equivalence of the asks (judgment-log 146.5's J-11869): two fixtures given the same
//! clients and steps at the same pinned times, one asked as the backends ask (routed), one
//! with every output asked on any damage and every commit asked of every output; after each
//! step both settle, and an output not asked never has something new to draw, the routed
//! side asks no output the other does not, and the clients see the same on both.

use std::collections::BTreeSet;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;
use proptest::prelude::*;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::TraversalAction;
use smithay::wayland::compositor::with_surface_tree_downward;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::{Asks, FRAME_60, FrameLoop, Turn, applied};
use crate::app::clock::pinned::Pin;
use crate::app::color::revision::WindowColors;
use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::testkit::client::{
    ClientLayerSurface, ClientPopup, ClientSubsurface, ClientToplevel, LayerSpec, PopupParent,
    PopupSpec, ShmContents, TestClient,
};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// Three 1280x800 outputs at scale 1, side by side: A, B, C.
const OUTPUTS: [OutputSpec; 3] = [OutputSpec {
    mode: (1280, 800),
    scale: 120,
}; 3];
const NAMES: [&str; 3] = ["fixture-1", "fixture-2", "fixture-3"];
/// The windows: on A, across A|B, on C.
const WINDOWS: usize = 3;
/// The turns a step may take to settle.
const SETTLE_BOUND: usize = 16;

/// Where a step puts a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Spot {
    A,
    /// On A, its right edge 40 px left of the A|B seam: a grown buffer or a popup past its
    /// edge crosses into B by the window's own commit.
    NearAB,
    AcrossAB,
    C,
}

impl Spot {
    fn rect(self) -> Rect<f64, GlobalLogical> {
        let x = match self {
            Self::A => 100.0,
            Self::NearAB => 940.0,
            Self::AcrossAB => 1150.0,
            Self::C => 2700.0,
        };
        Rect::new(
            Point::new(x, 200.0),
            Size::new(300.0, 200.0).expect("a size"),
        )
        .expect("a rect")
    }

    fn point(self) -> (f64, f64) {
        match self {
            Self::A => (640.0, 700.0),
            Self::NearAB => (1100.0, 700.0),
            Self::AcrossAB => (1280.0, 700.0),
            Self::C => (3200.0, 700.0),
        }
    }
}

/// One step of a scripted sequence, done the same on both sides.
#[derive(Clone, Debug)]
pub(super) enum Step {
    /// Window `w` commits its buffer again with damage and a frame request.
    Buffer(usize),
    /// Window `w` commits a buffer of a new size (grows past or shrinks back).
    Resize(usize, bool),
    /// Window `w` commits only a frame request.
    Frame(usize),
    /// Window `w`'s subsurface (windows 0 and 1 have one first), if it has one, goes to `x`
    /// in its parent, with its own commit and its parent's.
    MoveSub(usize, i32),
    /// Window `w`'s subsurface, if it has one, loses its parent: its `wl_subsurface` goes
    /// with nothing pending (P4-01).
    Unparent(usize),
    /// Window `w` (0 or 1) makes a new subsurface if it has none, with its parent's commit.
    NewSub(usize),
    /// Window `w`'s subsurface loses its role and is made a subsurface of window `to`'s
    /// surface (its own again if `to` is `w`; another only if that has none) in the same
    /// batch, with no commit: Smithay takes it from its first parent at once (PC-01).
    Remake(usize, usize),
    /// Window `w`'s viewport source changes at the same size, with its commit.
    Viewport(usize, bool),
    /// The policy places window `w` at a spot.
    Place(usize, Spot),
    /// The policy hides or shows window `w`.
    Hide(usize, bool),
    /// The pointer goes to a spot.
    Pointer(Spot),
    /// Window `w` opens a popup (one at most) past its right edge, repositions it, or
    /// closes it.
    Popup(usize, PopupStep),
    /// Output `o`'s panel commits its buffer again.
    Panel(usize),
    /// Window `w` turns by wrot's path (`fx.set_rotation`, then the redraw wrot makes).
    Rotate(usize, bool),
    /// Output `o`'s frames are held, shown or discarded.
    Frames(usize, FrameStep),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum PopupStep {
    Open,
    Reposition,
    Close,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum FrameStep {
    Hold,
    Show,
    Discard,
}

/// One side: a fixture, its client and its loop.
pub(super) struct Side {
    pub(super) fixture: Fixture,
    pub(super) client: TestClient,
    pub(super) toplevels: Vec<ClientToplevel>,
    pub(super) windows: Vec<WindowId>,
    subsurfaces: Vec<Option<ClientSubsurface>>,
    popups: Vec<Option<ClientPopup>>,
    panels: Vec<ClientLayerSurface>,
    pub(super) frame_loop: FrameLoop,
}

impl Side {
    /// The initial world: three windows kokeWM does not decorate (on A, across A|B, on C),
    /// a desync subsurface on the first two, a panel per output.
    fn new(asks: Asks) -> Self {
        let mut fixture = Fixture::with_outputs(&OUTPUTS).expect("a fixture");
        fixture.bypass_trial_markers();
        let mut client = fixture.connect().expect("a client");
        let mut toplevels = Vec::new();
        for _ in 0..WINDOWS {
            let toplevel = fixture
                .map_toplevel_with(
                    &mut client,
                    ShmContents::White {
                        width: 300,
                        height: 200,
                    },
                    // Its geometry is its own surface's: a subsurface past its edge does not
                    // grow the window's frame.
                    |client, toplevel| client.set_window_geometry(toplevel, [0, 0, 300, 200]),
                )
                .expect("a mapped toplevel");
            toplevels.push(toplevel);
        }
        let windows: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
        assert_eq!(windows.len(), WINDOWS);
        for (&id, spot) in windows.iter().zip([Spot::A, Spot::AcrossAB, Spot::C]) {
            fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, spot.rect())));
        }
        let mut subsurfaces = Vec::new();
        for (w, &toplevel) in toplevels.iter().enumerate() {
            if w == 2 {
                subsurfaces.push(None);
                continue;
            }
            let sub = client
                .create_subsurface(toplevel, (10, 10))
                .expect("a subsurface");
            client
                .attach_subsurface_shm(sub, ShmContents::Zero)
                .expect("its buffer");
            client.commit(toplevel).expect("the parent's commit");
            subsurfaces.push(Some(sub));
        }
        let mut panels = Vec::new();
        for name in NAMES {
            let panel = client
                .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30).on(name))
                .expect("a panel");
            panels.push(panel);
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        for &panel in &panels {
            client.ack_layer_and_attach(panel).expect("a drawn panel");
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        if asks == Asks::Everywhere {
            fixture.state_mut().route_every_commit_everywhere();
        }
        Self {
            fixture,
            client,
            toplevels,
            windows,
            subsurfaces,
            popups: vec![None; WINDOWS],
            panels,
            frame_loop: FrameLoop::new(asks),
        }
    }

    fn output(&self, o: usize) -> OutputId {
        self.fixture.output_ids()[o]
    }

    fn turn(&mut self, now: MonoTime) -> Turn {
        self.frame_loop
            .turn(&mut self.fixture, &mut [&mut self.client], now)
    }

    /// Does `step` at `now`.
    fn apply(&mut self, step: &Step, now: MonoTime) {
        let client = &mut self.client;
        match *step {
            Step::Buffer(w) => {
                client
                    .redraw(self.toplevels[w], [0, 0, 10, 10])
                    .expect("a buffer commit");
            }
            Step::Resize(w, grow) => {
                let width = if grow { 420 } else { 300 };
                client
                    .attach_shm(self.toplevels[w], ShmContents::White { width, height: 200 })
                    .expect("a sized buffer");
            }
            Step::Frame(w) => client.request_frame(self.toplevels[w]).expect("a frame"),
            Step::MoveSub(w, x) => {
                if let Some(sub) = self.subsurfaces[w] {
                    client.set_subsurface_position(sub, (x, 10)).expect("moved");
                    // Smithay applies a desynchronized subsurface's position with its own
                    // commit.
                    client
                        .attach_subsurface_shm(sub, ShmContents::Zero)
                        .expect("its commit");
                    client
                        .commit(self.toplevels[w])
                        .expect("the parent's commit");
                }
            }
            Step::Unparent(w) => {
                if let Some(sub) = self.subsurfaces[w].take() {
                    client.destroy_subsurface_role(sub).expect("its role goes");
                }
            }
            Step::NewSub(w) => {
                if self.subsurfaces[w].is_none() {
                    let sub = client
                        .create_subsurface(self.toplevels[w], (10, 10))
                        .expect("a subsurface");
                    client
                        .attach_subsurface_shm(sub, ShmContents::Zero)
                        .expect("its buffer");
                    client
                        .commit(self.toplevels[w])
                        .expect("the parent's commit");
                    self.subsurfaces[w] = Some(sub);
                }
            }
            Step::Remake(w, to) => {
                if let Some(sub) = self.subsurfaces[w]
                    && (to == w || self.subsurfaces[to].is_none())
                {
                    client.destroy_subsurface_role(sub).expect("its role goes");
                    client
                        .make_subsurface_again(sub, self.toplevels[to])
                        .expect("a subsurface again");
                    self.subsurfaces[w] = None;
                    self.subsurfaces[to] = Some(sub);
                }
            }
            Step::Viewport(w, cropped) => {
                let source = cropped.then_some([0.0, 0.0, 150.0, 100.0]);
                client
                    .set_viewport(self.toplevels[w], source, Some((300, 200)))
                    .expect("a viewport");
                client.commit(self.toplevels[w]).expect("a commit");
            }
            Step::Place(w, spot) => {
                let id = self.windows[w];
                self.fixture
                    .state_mut()
                    .apply_effect(Effect::Wm(WmOp::Place(id, spot.rect())));
            }
            Step::Hide(w, hidden) => {
                let id = self.windows[w];
                self.fixture
                    .state_mut()
                    .apply_effect(Effect::Wm(WmOp::SetHidden(id, hidden)));
            }
            Step::Pointer(spot) => {
                let (x, y) = spot.point();
                self.fixture.pointer_at(x, y);
            }
            Step::Popup(w, popup) => match (popup, self.popups[w]) {
                (PopupStep::Open, None) => {
                    let opened = client
                        .create_popup(
                            PopupParent::Toplevel(self.toplevels[w]),
                            PopupSpec::at((250, 50), (200, 80)),
                        )
                        .expect("a popup");
                    client.commit_popup(opened).expect("the initial commit");
                    self.fixture.roundtrip(client).expect("a roundtrip");
                    client
                        .ack_popup_and_attach(opened, ShmContents::Zero)
                        .expect("a drawn popup");
                    self.popups[w] = Some(opened);
                }
                (PopupStep::Reposition, Some(popup)) => {
                    client
                        .reposition_popup(popup, PopupSpec::at((20, 20), (200, 80)), 1)
                        .expect("repositioned");
                    self.fixture.roundtrip(client).expect("a roundtrip");
                    client
                        .ack_popup_and_attach(popup, ShmContents::Zero)
                        .expect("drawn again");
                }
                (PopupStep::Close, Some(popup)) => {
                    client.destroy_popup(popup).expect("closed");
                    self.popups[w] = None;
                }
                _ => {}
            },
            Step::Panel(o) => client.redraw_layer(self.panels[o]).expect("a panel commit"),
            Step::Rotate(w, turned) => {
                let id = self.windows[w];
                let state = self.fixture.state_mut();
                state.fx.set_rotation(id, if turned { 0.3 } else { 0.0 });
                state.redraw_moved();
            }
            Step::Frames(o, frames) => {
                let id = self.output(o);
                match frames {
                    FrameStep::Hold => self.frame_loop.hold(id),
                    FrameStep::Show => {
                        self.frame_loop.show_held(self.fixture.state_mut(), id, now);
                    }
                    FrameStep::Discard => {
                        self.frame_loop.discard_held(self.fixture.state_mut(), id);
                    }
                }
            }
        }
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    /// Whether the side has nothing left to do before `next` (the next step's time).
    fn settled(&self, next: MonoTime) -> bool {
        let state = self.fixture.state();
        !state.redraw_pending()
            && state.frame_callbacks_deadline().is_none_or(|at| at > next)
            && self.frame_loop.settled()
    }

    /// Whether output `o`'s screen shows window `w` (`None` while its screen is not known).
    fn shows(&self, o: usize, w: usize) -> Option<bool> {
        let screen = self.fixture.state().drawn_roots.screen(self.output(o))?;
        Some(screen.contains(&self.windows[w]))
    }

    /// What the clients see and what applied, by the test's names: per toplevel its frames
    /// done, per surface of its tree (in tree order) its applied commits, and its colors'
    /// revisions; per subsurface and panel its frames done.
    fn seen(&self) -> Vec<(usize, usize, Vec<u64>, Vec<u64>)> {
        let mut seen = Vec::new();
        for (w, (&toplevel, &id)) in self.toplevels.iter().zip(&self.windows).enumerate() {
            let sub = self.subsurfaces[w].map_or(0, |sub| self.client.subsurface_frames_done(sub));
            let (commits, colors) = self
                .fixture
                .state()
                .windows()
                .get(id)
                .map(|record| {
                    let window = record.window();
                    let commits = window
                        .toplevel()
                        .map(|t| tree_applied(t.wl_surface()))
                        .unwrap_or_default();
                    (commits, WindowColors::of(window).revisions())
                })
                .unwrap_or_default();
            seen.push((self.client.frames_done(toplevel), sub, commits, colors));
        }
        for &panel in &self.panels {
            seen.push((
                self.client.layer_frames_done(panel),
                0,
                Vec::new(),
                Vec::new(),
            ));
        }
        seen
    }
}

/// The applied commits of each surface of `root`'s tree, in tree order.
fn tree_applied(root: &WlSurface) -> Vec<u64> {
    let mut counts = Vec::new();
    with_surface_tree_downward(
        root,
        (),
        |_, _, ()| TraversalAction::DoChildren(()),
        |_, states, ()| counts.push(applied(states)),
        |_, _, ()| true,
    );
    counts
}

/// Both sides of the equivalence, turned together at the same pinned times.
pub(super) struct Lockstep {
    now: MonoTime,
    pin: Pin,
    pub(super) routed: Side,
    pub(super) everywhere: Side,
}

impl Lockstep {
    pub(super) fn new() -> Self {
        let now = MonoTime::from_since_origin(Duration::from_secs(1000));
        let pin = Pin::at(now);
        let mut lockstep = Self {
            now,
            pin,
            routed: Side::new(Asks::Routed),
            everywhere: Side::new(Asks::Everywhere),
        };
        lockstep.settle();
        lockstep
    }

    fn tick(&mut self) {
        self.now = self.now.checked_add(FRAME_60).expect("a time");
        self.pin.set(self.now);
    }

    /// One turn of both sides at the next frame's time.
    pub(super) fn turn(&mut self) -> (Turn, Turn) {
        self.tick();
        let now = self.now;
        (self.routed.turn(now), self.everywhere.turn(now))
    }

    /// Turns once, then until neither side has anything left before the next step; fails at
    /// [`SETTLE_BOUND`] turns naming what is left. Each turn is checked: no stale output on
    /// either side, and the routed side asks no output the other does not. The first turn
    /// is made though nothing is pending: a change that recorded nothing (a role destroyed
    /// with nothing pending) is looked at too (PC-03a).
    pub(super) fn settle(&mut self) -> Vec<(Turn, Turn)> {
        let mut turns = Vec::new();
        for n in 0..SETTLE_BOUND {
            let next = self.now.checked_add(FRAME_60).expect("a time");
            if n > 0 && self.routed.settled(next) && self.everywhere.settled(next) {
                return turns;
            }
            let (routed, everywhere) = self.turn();
            assert!(
                routed.stale.is_empty(),
                "the routed side left an output stale: {:?}",
                routed.stale
            );
            assert!(
                everywhere.stale.is_empty(),
                "a change asked no output at all: {:?}",
                everywhere.stale
            );
            assert!(
                routed.asked.is_subset(&everywhere.asked),
                "routed {:?}, everywhere {:?}",
                routed.asked,
                everywhere.asked
            );
            turns.push((routed, everywhere));
        }
        panic!(
            "not settled in {SETTLE_BOUND} turns: routed pending {}, loop settled {}; \
             everywhere pending {}, loop settled {}",
            self.routed.fixture.state().redraw_pending(),
            self.routed.frame_loop.settled(),
            self.everywhere.fixture.state().redraw_pending(),
            self.everywhere.frame_loop.settled(),
        );
    }

    /// Whether output `o`'s screen shows window `w`, on the routed side and on the other.
    fn shows(&self, o: usize, w: usize) -> [Option<bool>; 2] {
        [self.routed.shows(o, w), self.everywhere.shows(o, w)]
    }

    /// Does `step` on both sides, settles them, and checks that the clients see the same.
    pub(super) fn step(&mut self, step: &Step) -> Vec<(Turn, Turn)> {
        self.tick();
        let now = self.now;
        self.routed.apply(step, now);
        self.everywhere.apply(step, now);
        let turns = self.settle();
        assert_eq!(
            self.routed.seen(),
            self.everywhere.seen(),
            "the clients see the same after {step:?}"
        );
        turns
    }
}

fn spot() -> impl Strategy<Value = Spot> {
    prop_oneof![
        Just(Spot::A),
        Just(Spot::NearAB),
        Just(Spot::AcrossAB),
        Just(Spot::C)
    ]
}

fn step() -> impl Strategy<Value = Step> {
    let w = 0..WINDOWS;
    let o = 0..3_usize;
    prop_oneof![
        w.clone().prop_map(Step::Buffer),
        (w.clone(), any::<bool>()).prop_map(|(w, grow)| Step::Resize(w, grow)),
        w.clone().prop_map(Step::Frame),
        (0..2_usize, prop_oneof![Just(10), Just(280), Just(1200)])
            .prop_map(|(w, x)| Step::MoveSub(w, x)),
        (0..2_usize).prop_map(Step::Unparent),
        (0..2_usize).prop_map(Step::NewSub),
        (0..2_usize, w.clone()).prop_map(|(w, to)| Step::Remake(w, to)),
        (w.clone(), any::<bool>()).prop_map(|(w, cropped)| Step::Viewport(w, cropped)),
        (w.clone(), spot()).prop_map(|(w, spot)| Step::Place(w, spot)),
        (w.clone(), any::<bool>()).prop_map(|(w, hidden)| Step::Hide(w, hidden)),
        spot().prop_map(Step::Pointer),
        (
            w.clone(),
            prop_oneof![
                Just(PopupStep::Open),
                Just(PopupStep::Reposition),
                Just(PopupStep::Close)
            ]
        )
            .prop_map(|(w, popup)| Step::Popup(w, popup)),
        o.clone().prop_map(Step::Panel),
        (w, any::<bool>()).prop_map(|(w, turned)| Step::Rotate(w, turned)),
        (
            o,
            prop_oneof![
                Just(FrameStep::Hold),
                Just(FrameStep::Show),
                Just(FrameStep::Discard)
            ]
        )
            .prop_map(|(o, frames)| Step::Frames(o, frames)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Any sequence of steps: the routed asks leave no output stale and the clients see the
    /// same as with every output asked.
    #[test]
    fn routed_asks_draw_what_every_output_would(steps in prop::collection::vec(step(), 1..14)) {
        let mut lockstep = Lockstep::new();
        for step in &steps {
            lockstep.step(step);
        }
    }
}

/// plan.md 4.5's sequence: a window moves across the seams, grows, shrinks, its subsurface
/// leaves and comes back, a popup opens past the seam and closes, the pointer crosses.
#[test]
fn routed_outputs_draw_what_every_output_would() {
    let mut lockstep = Lockstep::new();
    for step in [
        Step::Buffer(0),
        Step::Place(0, Spot::AcrossAB),
        Step::Buffer(0),
        Step::Resize(0, true),
        Step::Place(0, Spot::A),
        Step::Resize(0, false),
        Step::MoveSub(0, 1200),
        Step::Buffer(0),
        Step::MoveSub(0, 10),
        Step::Popup(1, PopupStep::Open),
        Step::Popup(1, PopupStep::Reposition),
        Step::Popup(1, PopupStep::Close),
        Step::Pointer(Spot::C),
        Step::Buffer(2),
        Step::Panel(1),
        Step::Viewport(1, true),
        Step::Viewport(1, false),
        Step::Place(1, Spot::AcrossAB),
        Step::MoveSub(1, 280),
        Step::Unparent(1),
        Step::Buffer(1),
        Step::NewSub(1),
        Step::Buffer(1),
    ] {
        lockstep.step(&step);
    }
}

/// Codex's sequence on B: shown, then its frames held, a shrink, a skip, the held frame
/// discarded, a commit.
#[test]
fn a_held_then_discarded_frame_leaves_nothing_stale() {
    let mut lockstep = Lockstep::new();
    for step in [
        Step::Buffer(1),
        Step::Frames(1, FrameStep::Hold),
        Step::Resize(1, false),
        Step::Place(1, Spot::A),
        Step::Frame(1),
        Step::Frames(1, FrameStep::Discard),
        Step::Buffer(1),
        Step::Place(1, Spot::AcrossAB),
        Step::Buffer(1),
    ] {
        lockstep.step(&step);
    }
}

/// PC-01: a subsurface made a subsurface again, of another window and of its own, with no
/// commit: the outputs that showed it under its first parent drop it.
#[test]
fn a_subsurface_made_again_leaves_nothing_stale() {
    let mut lockstep = Lockstep::new();
    for step in [
        Step::Remake(0, 2),
        Step::Remake(2, 2),
        Step::MoveSub(2, 280),
        Step::Remake(2, 0),
        Step::Buffer(0),
        Step::Remake(1, 1),
    ] {
        lockstep.step(&step);
    }
}

/// PC-03a: a step that records nothing is still looked at: a role destroyed with nothing
/// pending, as the last step. Its first turn finds the orphan and asks every output on both
/// sides (RC-04 (a)).
#[test]
fn a_role_lost_with_nothing_pending_is_looked_at() {
    let mut lockstep = Lockstep::new();
    let turns = lockstep.step(&Step::Unparent(1));
    let (routed, everywhere) = turns.first().expect("a turn after the step");
    let every = |side: &Side| BTreeSet::from_iter(side.fixture.output_ids());
    assert_eq!(routed.asked, every(&lockstep.routed), "the routed side");
    assert_eq!(everywhere.asked, every(&lockstep.everywhere), "the other");
}

/// The review's m4 (b): a window near the A|B seam crosses it by its own commits (a grown
/// buffer, a popup past its edge) and comes back. B's screen tells that it crossed (RC-04
/// (b)): placed near the seam, B does not show it; grown, B does; shrunk back, B no longer
/// does.
#[test]
fn a_window_near_the_seam_crosses_it_by_its_own_commits() {
    let mut lockstep = Lockstep::new();
    lockstep.step(&Step::Place(0, Spot::NearAB));
    assert_eq!(
        lockstep.shows(1, 0),
        [Some(false); 2],
        "placed near the seam"
    );
    lockstep.step(&Step::Resize(0, true));
    assert_eq!(lockstep.shows(1, 0), [Some(true); 2], "grown past the seam");
    lockstep.step(&Step::Buffer(0));
    lockstep.step(&Step::Resize(0, false));
    assert_eq!(lockstep.shows(1, 0), [Some(false); 2], "shrunk back");
    for step in [
        Step::Buffer(0),
        Step::Popup(0, PopupStep::Open),
        Step::Popup(0, PopupStep::Reposition),
        Step::Popup(0, PopupStep::Close),
        Step::Place(0, Spot::A),
    ] {
        lockstep.step(&step);
    }
}
