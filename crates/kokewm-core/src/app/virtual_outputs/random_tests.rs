// SPDX-License-Identifier: GPL-3.0-or-later
//! What a virtual output shows (ADR-051) after any sequence of what the user, the policy, the
//! clients and the outputs do: after every step, each window shows only on the side that it was
//! last taken or sent to, the monitors or one virtual output, or, until its client answered, on
//! the one it was on before; the pointer is on a virtual output only where the user took it
//! there; a window that the user let go stays where that was; and no window is out of sight of
//! every output while there is a monitor.
//!
//! The sides are worked out here from the steps. What kokeWM made of these is read only where no
//! step tells it: how the user has hold of a window (its mode, its snap, and whether that lasts
//! as the outputs change), whether one the policy placed meanwhile is back in the hand, and
//! whether a new size or a change of the outputs put one off its virtual output. It takes a side
//! to the pointer's or to the monitors, and lets no window onto a virtual output that the user
//! has no hold of.
//!
//! Some of what is left open (docs/design/open-items.md) is kept out of the steps: the user
//! resizes by the right and lower edges only, to no less than [`SEEN`], and moves the pointer onto
//! an output before letting go.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_time::Clock as _;

use super::VirtualId;
use super::belonging_tests::{drawn_on, drawn_window, hit_at};
use super::desk_tests::{area, come, go, rect_of};
use crate::app::agent::Scope;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge::Effect;
use crate::input::{InputEvent, OutputId};
use crate::output::configure::HeadId;
use crate::testkit::client::{
    ClientError, ClientToplevel, ClientToplevelDrag, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::interactive::{Interaction, ResizeEdges};
use crate::wm::ops::{WindowMode, WmOp};
use crate::wm::snap::far_enough;
use crate::wm::{Desk, WindowId};

const SEQUENCES: u64 = 300;
const STEPS: usize = 60;
const MIME: &str = "application/x-tab";
const MODES: [WindowMode; 3] = [
    WindowMode::Normal,
    WindowMode::Maximized,
    WindowMode::Fullscreen,
];
/// How much of a window shows at the least, each way, unless the user left it so.
const SEEN: f64 = 32.0;
/// Where the user takes hold of a window, from its corner, and where the client says so.
const GRIP: f64 = 20.0;
const OFFSET: (i32, i32) = (20, 8);
/// How much shows at the least of one the user let go at the size it had when taken: the pointer
/// was on it.
const LET_GO: f64 = 8.0;

/// Xorshift64*: the same sequence for the same seed, everywhere.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }

    fn of<T: Copy>(&mut self, among: &[T]) -> Option<T> {
        (!among.is_empty()).then(|| among[self.below(among.len())])
    }

    fn within(&mut self, side: f64) -> f64 {
        self.below(side as usize) as f64
    }
}

/// The outputs a window can be on: the monitors, or a virtual output.
type Side = Option<OutputId>;
const MONITORS: Side = None;

#[derive(Copy, Clone, Debug)]
enum Held {
    /// By the user's own move of a window.
    Move(Grab),
    /// By the user's own resize, which takes the window nowhere.
    Resize(WindowId),
    /// By the button alone, as a move ended under it.
    Nothing,
    /// By the client's drag, which has a window along or not.
    Drag(Option<Grab>),
}

/// A window that goes with the pointer.
#[derive(Copy, Clone, Debug)]
struct Grab {
    id: WindowId,
    /// It was at a size of its own when it was taken, and goes along from the start.
    own: bool,
    /// Another one goes once the pointer is far enough `from` there, and once its client took its
    /// size, which it waits for.
    waits: bool,
    from: Point<f64, GlobalLogical>,
    gone: bool,
}

/// What the user's hand left a window at.
#[derive(Copy, Clone, Debug)]
struct Left {
    /// How much of it shows at the least.
    seen: f64,
    /// Where its corner is, until something else puts it elsewhere.
    at: Option<Point<f64, GlobalLogical>>,
    by: Hand,
}

/// What decided last where a window that the user moved goes.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Hand {
    User,
    /// The outputs, a mode, or a send, which keep what is seen of it.
    Another,
    /// The policy, which has it seen as it does any window, once its client answered.
    Policy,
}

/// No window is made so small, by hand, that what is seen of it is all there is.
fn at_least_seen(app: &mut TestClient, window: ClientToplevel) {
    let least = SEEN as i32;
    let taken = app.set_min_size(window, least, least);
    taken.expect("a request");
}

struct Desktop {
    fixture: Fixture,
    app: TestClient,
    windows: Vec<(ClientToplevel, WindowId)>,
    /// Tabs that were made and not shown yet.
    unmapped: Vec<(ClientToplevel, WindowId)>,
    monitors: Vec<OutputId>,
    shares: Vec<(VirtualId, OutputId)>,
    plugged: u32,
    held: Option<Held>,
    /// The client's drag, while it has no window along.
    drag: Option<ClientToplevelDrag>,
    /// What the user pressed on last, unless it was sent to the other side since.
    pressed: Option<WindowId>,
    /// The virtual outputs that windows were last taken or sent to. Any other is on the monitors.
    on: BTreeMap<WindowId, OutputId>,
    /// The sides that a window was on before, where it may show until its client answers.
    before: Vec<(WindowId, Side)>,
    /// The side that the user took the pointer to, and where it was last.
    pointer_on: Side,
    pointer_at: Point<f64, GlobalLogical>,
    /// The side that the user had the pointer on last, if the policy put it elsewhere since.
    hand_on: Option<Side>,
    left: BTreeMap<WindowId, Left>,
    /// A tab that was let go of before it opened, and the outputs changed since: where it was let
    /// go may be elsewhere now, and then it opens on the monitors.
    stray: Option<WindowId>,
    /// The window of the last step, which the next is often about too.
    last: Option<WindowId>,
    /// An agent that asks for a window, once the policy put the pointer somewhere.
    agent: Option<u64>,
    done: Vec<String>,
    _clock: Pin,
}

impl Desktop {
    fn new() -> Self {
        let clock = Pin::at(MonotonicClock.now());
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let monitors = fixture.output_ids();
        let (mut app, toplevel, first) = drawn_window(&mut fixture, 100.0, 100.0);
        app.create_data_device().expect("a data device");
        at_least_seen(&mut app, toplevel);
        app.commit(toplevel).expect("a commit");
        let mut desktop = Self {
            fixture,
            app,
            windows: vec![(toplevel, first)],
            unmapped: Vec::new(),
            monitors,
            shares: Vec::new(),
            plugged: 0,
            held: None,
            drag: None,
            pressed: None,
            on: BTreeMap::new(),
            before: Vec::new(),
            pointer_on: MONITORS,
            pointer_at: Point::new(0.0, 0.0),
            hand_on: None,
            left: BTreeMap::new(),
            stray: None,
            last: None,
            agent: None,
            done: Vec::new(),
            _clock: clock,
        };
        for at in [(300.0, 200.0), (1500.0, 300.0)] {
            let tab = desktop.new_tab();
            desktop.map(tab);
            desktop.place(tab.1, at);
        }
        desktop
    }

    fn settle(&mut self) {
        self.fixture.settle(&mut [&mut self.app]).expect("settled");
    }

    fn new_tab(&mut self) -> (ClientToplevel, WindowId) {
        let ids = |fixture: &Fixture| -> BTreeSet<WindowId> {
            let windows = fixture.state().windows();
            windows.iter().map(|(id, _)| id).collect()
        };
        let known = ids(&self.fixture);
        let tab = self.app.create_toplevel_without_commit();
        let tab = tab.expect("a toplevel");
        self.settle();
        let new = ids(&self.fixture).difference(&known).next().copied();
        (tab, new.expect("its window"))
    }

    fn map(&mut self, tab: (ClientToplevel, WindowId)) {
        at_least_seen(&mut self.app, tab.0);
        self.app.commit(tab.0).expect("the first commit");
        self.settle();
        let buffer = self.app.ack_configure_and_attach(tab.0);
        buffer.expect("configured");
        self.settle();
        self.windows.push(tab);
    }

    /// The policy places a window by coordinates, which alone take none to a virtual output.
    fn place(&mut self, id: WindowId, at: (f64, f64)) {
        let to = Rect::new(Point::new(at.0, at.1), rect_of(&self.fixture, id).size());
        self.place_and(id, to.expect("a rect"), None);
    }

    /// The policy places a window, and has it in a size mode, both in one batch.
    fn place_and(&mut self, id: WindowId, to: Rect<f64, GlobalLogical>, mode: Option<WindowMode>) {
        let stays = self.on.get(&id).is_some_and(|&on| {
            let there = area(&self.fixture, on);
            there.intersects(&to) || there.contains_point(to.origin())
        });
        // One that took its own size in the user's hand stays in it.
        let in_hand = |grab: Grab| grab.id == id && !grab.own && !grab.waits;
        if self.carried().is_some_and(in_hand) {
            self.pressed.take_if(|on| *on == id);
        } else if !stays {
            self.sent(id, MONITORS);
        }
        self.put(id, Hand::Policy);
        let ops = [
            Some(WmOp::Place(id, to)),
            mode.map(|mode| WmOp::SetMode(id, mode)),
        ];
        let batch = ops.into_iter().flatten().map(Effect::Wm).collect();
        self.fixture.state_mut().apply_batch(batch);
    }

    /// Something else than the user's hand decides where window `id` goes from now on.
    fn put(&mut self, id: WindowId, by: Hand) {
        if let Some(left) = self.left.get_mut(&id) {
            left.at = None;
            if left.by != Hand::Policy {
                left.by = by;
            }
        }
    }

    /// The window that goes with the pointer: the user's, or the one the drag has along.
    fn carried(&self) -> Option<Grab> {
        match self.held? {
            Held::Move(grab) => Some(grab),
            Held::Drag(along) => along,
            Held::Resize(_) | Held::Nothing => None,
        }
    }

    fn side(&self, id: WindowId) -> Side {
        self.on.get(&id).copied()
    }

    /// Window `id` is on `side` from now on, or once its client answered.
    fn goes(&mut self, id: WindowId, side: Side, at_once: bool) {
        let was = self.side(id);
        match side {
            Some(on) => self.on.insert(id, on),
            None => self.on.remove(&id),
        };
        if at_once {
            self.before.retain(|before| before.0 != id);
        } else if was != side {
            self.before.push((id, was));
        }
    }

    /// The user or the policy sends window `id` to `side`: an earlier press has it no more.
    fn sent(&mut self, id: WindowId, side: Side) {
        if self.side(id) != side {
            self.goes(id, side, false);
            self.pressed.take_if(|on| *on == id);
        }
    }

    /// The user takes hold of window `id`, here.
    fn grab(&self, id: WindowId) -> Grab {
        let windows = self.fixture.state().windows();
        let own = windows.mode(id) == Some(WindowMode::Normal) && !windows.is_snapped(id);
        Grab {
            id,
            own,
            waits: !own,
            from: self.fixture.state().pointer_location(),
            gone: false,
        }
    }

    /// The pointer went, or has a window anew: what it has along is where it is.
    fn take_along(&mut self) {
        self.pointer_at = self.fixture.state().pointer_location();
        let Some(mut grab) = self.carried() else {
            return;
        };
        grab.gone |= far_enough(grab.from, self.pointer_at);
        if !grab.waits || grab.gone {
            self.goes(grab.id, self.pointer_on, !grab.waits);
        }
        let left = Left {
            seen: if grab.own { LET_GO } else { 0.0 },
            at: None,
            by: Hand::User,
        };
        self.left.insert(grab.id, left);
        self.carries(grab);
    }

    /// How the pointer has a window along is `grab` now.
    fn carries(&mut self, grab: Grab) {
        self.held = self.held.map(|held| match held {
            Held::Move(_) => Held::Move(grab),
            Held::Drag(_) => Held::Drag(Some(grab)),
            Held::Resize(_) | Held::Nothing => held,
        });
    }

    fn resizes(&self, id: WindowId) -> bool {
        matches!(self.held, Some(Held::Resize(of)) if of == id)
    }

    /// The user takes the pointer to `at` of `output`, and what it carries with it.
    fn point_at(&mut self, output: OutputId, at: (f64, f64)) {
        let there = |(_, id): &(VirtualId, OutputId)| *id == output;
        self.pointer_on = self.shares.iter().any(there).then_some(output);
        self.hand_on = None;
        self.fixture.inject(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(at.0, at.1),
            time_us: 1,
        });
        self.take_along();
    }

    /// While an agent works, the policy puts the pointer at `at` of a monitor, wherever the user's
    /// mouse had it. Whether it could.
    fn warp(&mut self, random: &mut Random, at: Point<f64, GlobalLogical>) -> bool {
        let (_, agents) = random.of(&self.windows).expect("one");
        let state = self.fixture.state_mut();
        if !state.agent_controls() {
            let peer = *(self.agent).get_or_insert_with(|| state.agent_connect(200).expect("one"));
            if state.agent_propose(peer, Scope::Window(agents)).is_err() {
                return false;
            }
        }
        state.warp_cursor(at);
        let there = state.pointer_desk() == Desk::Monitors && state.pointer_location() == at;
        if there {
            self.note(format!("the policy points at {at:?}"));
            self.hand_on.get_or_insert(self.pointer_on);
            (self.pointer_on, self.pointer_at) = (MONITORS, at);
        }
        there
    }

    /// The user moves the pointer by `by`, which leaves a virtual output over its left edge, if
    /// there is a monitor to go to. While an agent works, a mouse that has hold of nothing goes on
    /// from where the user had it.
    fn point_by(&mut self, by: (f64, f64)) {
        let from = self.fixture.state().pointer_location();
        let hand_on = match self.fixture.state().agent_controls() {
            true => self.hand_on.take().filter(|_| self.held.is_none()),
            false => None,
        };
        let leaves = |&on: &OutputId| from.x() + by.0 < area(&self.fixture, on).left();
        let stays = |on: &OutputId| self.monitors.is_empty() || !leaves(on);
        self.pointer_on = self.pointer_on.filter(stays);
        self.fixture.pointer_by(by.0, by.1);
        if let Some(on) = hand_on.flatten()
            && self.fixture.state().pointer_desk() == Desk::Virtual(on)
        {
            self.pointer_on = Some(on);
        }
        // There may be nowhere to go.
        if self.fixture.state().pointer_location() != from {
            self.take_along();
        }
    }

    /// The user presses on a window, if one shows; which.
    fn press(&mut self, random: &mut Random) -> Option<(ClientToplevel, WindowId)> {
        let (_, id) = self.some_window(random);
        let rect = rect_of(&self.fixture, id);
        let at = Point::new(rect.left() + GRIP, rect.top() + GRIP);
        let mut outputs = self.fixture.state().outputs.iter().map(|(id, _)| id);
        let on = outputs.find(|&on| area(&self.fixture, on).contains_point(at))?;
        drop(outputs);
        let corner = area(&self.fixture, on).origin();
        let may = self.monitors.contains(&on) && random.below(3) == 0;
        if !(may && self.warp(random, at)) {
            self.point_at(on, (at.x() - corner.x(), at.y() - corner.y()));
        }
        let hit = hit_at(&self.fixture, self.fixture.state().pointer_location())?;
        self.fixture.button(BTN_LEFT, true);
        self.settle();
        (self.pressed, self.last) = (Some(hit), Some(hit));
        (self.windows.iter().copied()).find(|&(_, id)| id == hit)
    }

    fn release(&mut self) {
        // Where an output was, the pointer is on none until it moves.
        let at = self.fixture.state().pointer_location();
        let mut outputs = self.fixture.state().outputs.iter().map(|(id, _)| id);
        let nowhere = !outputs.any(|on| area(&self.fixture, on).contains_point(at));
        drop(outputs);
        if nowhere && !self.monitors.is_empty() {
            self.point_by((0.0, 0.0));
        }
        let along = self.carried();
        if let Some(Held::Resize(id)) = self.held {
            // By its right and lower edges, which leaves its corner.
            let at = self.left.get(&id).and_then(|left| left.at);
            let (seen, by) = (0.0, Hand::Another);
            self.left.insert(id, Left { seen, at, by });
        }
        self.fixture.button(BTN_LEFT, false);
        self.settle();
        (self.held, self.drag) = (None, None);
        let Some(Grab { id, own, .. }) = along else {
            return;
        };
        if own && !self.grab(id).own {
            // It was snapped, where the pointer is.
            self.goes(id, self.pointer_on, false);
        } else if own
            && self.windows.iter().any(|&(_, w)| w == id)
            && let Some(mut left) = self.left.get(&id).copied()
            && left.by == Hand::User
        {
            // One that would hardly show comes into sight as it takes a size it waits for.
            let waits = self.fixture.state().held_place(id);
            let stays = waits.is_none_or(|to| self.shows(to, SEEN));
            left.at = stays.then(|| rect_of(&self.fixture, id).origin());
            self.left.insert(id, left);
        }
    }

    /// Whether an output shows at the `least` that much of `rect`.
    fn shows(&self, rect: Rect<f64, GlobalLogical>, least: f64) -> bool {
        let mut outputs = self.fixture.state().outputs.iter().map(|(id, _)| id);
        outputs.any(|on| shows_on(rect, area(&self.fixture, on), least))
    }

    /// A window, more often than not that of the last step.
    fn some_window(&mut self, random: &mut Random) -> (ClientToplevel, WindowId) {
        let last = self.last.filter(|_| random.below(2) == 0);
        let last = (self.windows.iter().copied()).find(|&(_, id)| Some(id) == last);
        let window = last.or_else(|| random.of(&self.windows)).expect("one");
        self.last = Some(window.1);
        window
    }

    /// The outputs changed, and what the user left on them may have moved, and so the pointer,
    /// with what it has along.
    fn outputs_changed(&mut self) {
        for id in self.left.keys().copied().collect::<Vec<_>>() {
            self.put(id, Hand::Another);
        }
        let at = self.fixture.state().pointer_location();
        if at != self.pointer_at {
            if let Some(mut grab) = self.carried() {
                let (x, y) = (at.x() - self.pointer_at.x(), at.y() - self.pointer_at.y());
                grab.from = Point::new(grab.from.x() + x, grab.from.y() + y);
                self.carries(grab);
            }
            self.take_along();
        }
        let tab = self.unmapped.last().map(|&(_, id)| id);
        if tab != self.carried().map(|grab| grab.id) {
            self.stray = tab;
        }
    }

    fn step(&mut self, random: &mut Random) {
        let what = random.below(24);
        self.done.push(format!("{what}:"));
        match what {
            0 if self.shares.len() < 2 => {
                let made = come(&mut self.fixture);
                self.note(format!("come {:?}", made.1));
                self.shares.push(made);
            }
            1 if !self.shares.is_empty() => {
                let (of, gone) = self.shares.remove(random.below(self.shares.len()));
                self.note(format!("go {gone:?}"));
                go(&mut self.fixture, of);
                self.share_went(gone);
            }
            // Under the pointer more often than not.
            2 | 3 if !self.monitors.is_empty() => {
                let under = self.fixture.state().pointer_output();
                let at = self.monitors.iter().position(|&id| Some(id) == under);
                let at = at.unwrap_or_else(|| random.below(self.monitors.len()));
                let gone = self.monitors.remove(at);
                self.note(format!("unplug {gone:?}"));
                assert!(self.fixture.state_mut().remove_output(gone));
                self.fixture.follow_virtual_outputs();
                self.outputs_changed();
            }
            4 | 5 if self.monitors.len() < 3 => self.plug(random),
            6 | 7 => {
                if let Some((_, on)) = random.of(&self.shares) {
                    let (_, id) = self.some_window(random);
                    self.send(id, on, Some(on));
                }
            }
            8 | 9 => {
                if let Some(on) = random.of(&self.monitors) {
                    let (_, id) = self.some_window(random);
                    self.send(id, on, MONITORS);
                }
            }
            10 | 11 => {
                let by = (random.within(600.0) - 300.0, random.within(400.0) - 200.0);
                self.note(format!("move by {by:?}"));
                self.point_by(by);
            }
            12 | 13 => {
                let mut outputs = self.monitors.clone();
                outputs.extend(self.shares.iter().map(|&(_, id)| id));
                if let Some(output) = random.of(&outputs) {
                    let at = (random.within(1200.0), random.within(700.0));
                    self.note(format!("point at {at:?} of {output:?}"));
                    self.point_at(output, at);
                }
            }
            14 | 15 if self.held.is_none() => self.take_hold(random),
            16 if self.held.is_none() && self.unmapped.is_empty() => self.start_drag(random),
            16 | 17 => self.attach(random),
            18 if self.held.is_some() => {
                self.note("release".into());
                self.release();
            }
            19 => {
                let (_, id) = self.some_window(random);
                let size = (100.0 + random.within(500.0), 80.0 + random.within(400.0));
                self.note(format!("resize {id:?} to {size:?}"));
                if self.fixture.state_mut().resize_window(id, size).is_ok() {
                    self.put(id, Hand::Another);
                }
                // One that only its size had reach into its virtual output leaves it.
                if self.side(id).is_some()
                    && self.fixture.state().desk_bound_for(id) == Desk::Monitors
                {
                    self.sent(id, MONITORS);
                }
            }
            // Not one the pointer has hold of: it would be left where it is, wherever the pointer
            // goes, on monitors alone too.
            20 => {
                let (_, id) = self.some_window(random);
                if self.carried().is_none_or(|grab| grab.id != id) {
                    let mode = random.of(&MODES).expect("one");
                    self.note(format!("{mode:?} {id:?}"));
                    let mode = Effect::Wm(WmOp::SetMode(id, mode));
                    self.fixture.state_mut().apply_batch(vec![mode]);
                    self.put(id, Hand::Another);
                }
            }
            21 => {
                let (_, id) = self.some_window(random);
                let outputs = self.fixture.state().outputs.iter();
                let outputs: Vec<_> = outputs.map(|(id, _)| id).collect();
                let on = random.of(&outputs);
                let corner = on.map_or(Point::new(0.0, 0.0), |on| area(&self.fixture, on).origin());
                let at = (
                    corner.x() + random.within(1000.0),
                    corner.y() + random.within(600.0),
                );
                let mode = random.of(&MODES).filter(|_| random.below(2) == 0);
                // As for a mode alone.
                let mode = mode.filter(|_| self.carried().is_none_or(|grab| grab.id != id));
                self.note(format!("place {id:?} at {at:?}, {mode:?}"));
                if mode.is_none() {
                    self.place(id, at);
                } else {
                    let size = (100.0 + random.within(500.0), 80.0 + random.within(400.0));
                    let size = Size::new(size.0, size.1).expect("a size");
                    let to = Rect::new(Point::new(at.0, at.1), size).expect("a rect");
                    self.place_and(id, to, mode);
                }
            }
            _ => {
                let answers = random.below(3) > 0;
                self.note(format!("answers: {answers}"));
                if answers {
                    self.answer();
                } else {
                    let state = self.fixture.state_mut();
                    let later = state.clock.now().checked_add(Duration::from_secs(1));
                    state.apply_due_batches(later.expect("a time"));
                }
                self.settle();
                self.answered();
            }
        }
        self.settle();
        self.let_go();
        // What the policy placed while the user has it in hand may come back to the hand.
        if let Some(grab) = self.carried().filter(|grab| !grab.waits || grab.gone)
            && self.fixture.state().pointer_desk() == self.fixture.state().desk_bound_for(grab.id)
        {
            self.goes(grab.id, self.pointer_on, false);
        }
    }

    /// A window that is not at a size of its own yet is let go where the outputs change.
    fn let_go(&mut self) {
        let taken = self.fixture.state().interactive.window();
        let lost = |grab: &Grab| grab.waits && taken != Some(grab.id);
        self.held = self.held.map(|held| match held {
            Held::Move(grab) if lost(&grab) => Held::Nothing,
            Held::Drag(Some(grab)) if lost(&grab) => Held::Drag(None),
            held => held,
        });
    }

    /// Nothing is waited for any more: each window is where it was to go.
    fn answered(&mut self) {
        self.before.clear();
        // One that was to take its own size first is in the user's hand.
        if let Some(grab) = self.carried().filter(|grab| grab.waits && grab.gone) {
            self.goes(grab.id, self.pointer_on, true);
            self.carries(Grab {
                waits: false,
                ..grab
            });
            let (seen, at, by) = (0.0, None, Hand::User);
            self.left.insert(grab.id, Left { seen, at, by });
        }
        self.left.retain(|_, left| left.by != Hand::Policy);
    }

    /// The virtual output `gone` went: what was there is on the monitors, and what was on its way
    /// there stays where it is.
    fn share_went(&mut self, gone: OutputId) {
        for (id, on) in self.on.clone() {
            if on == gone {
                let stays = self.before.iter().rfind(|before| before.0 == id);
                let stays = stays.and_then(|before| before.1);
                self.goes(id, stays.filter(|&on| on != gone), true);
            }
        }
        for (_, before) in &mut self.before {
            *before = before.filter(|&on| on != gone);
        }
        self.pointer_on = self.pointer_on.filter(|&on| on != gone);
        self.outputs_changed();
    }

    /// The user takes hold of a window to move or resize it.
    fn take_hold(&mut self, random: &mut Random) {
        let Some((_, id)) = self.press(random) else {
            return;
        };
        let resize = Interaction::Resize(ResizeEdges {
            right: true,
            bottom: true,
            ..ResizeEdges::default()
        });
        let how = [Interaction::Move, Interaction::Move, resize];
        let how = random.of(&how).expect("one");
        self.note(format!("{how:?} of {id:?}"));
        let grab = self.grab(id);
        let state = self.fixture.state_mut();
        if !state.begin_interactive(id, how, BTN_LEFT) {
            self.release();
        } else if how == Interaction::Move {
            // It goes where it was to go until the pointer does.
            self.held = Some(Held::Move(grab));
        } else {
            self.held = Some(Held::Resize(id));
        }
    }

    fn note(&mut self, what: String) {
        self.done.push(what);
    }

    /// The user sends window `id` to output `on`, of `side`.
    fn send(&mut self, id: WindowId, on: OutputId, side: Side) {
        self.note(format!("send {id:?} to {on:?}"));
        let state = self.fixture.state_mut();
        let name = state.outputs.get(on).expect("there").output.name();
        if state.send_window(id, None, Some(&name)).is_ok() {
            self.sent(id, side);
            // One that is on that very output keeps its place there.
            self.put(id, Hand::Another);
        }
    }

    /// A monitor comes beside the others, or anywhere where there is none.
    fn plug(&mut self, random: &mut Random) {
        let own = self.monitors.iter().map(|&id| area(&self.fixture, id));
        let right = own.clone().map(|area| area.right()).reduce(f64::max);
        let left = own.map(|area| area.left()).reduce(f64::min);
        let (width, height) = random
            .of(&[(1920, 1080), (1280, 720), (2560, 1440)])
            .expect("one");
        let x = match (left, right) {
            (Some(left), _) if random.below(2) == 0 => left as i32 - width,
            (_, Some(right)) => right as i32,
            _ => random.of(&[-1920, 0, 3000, 9000]).expect("one"),
        };
        let frame = OutputFrame::new(
            Point::new(x, 0),
            Size::new(width, height).expect("a size"),
            Scale120::ONE,
            Transform::Normal,
        );
        self.plugged += 1;
        let (name, head) = (
            format!("plugged-{}", self.plugged),
            HeadId(100 + self.plugged),
        );
        let id = (self.fixture).plug_output(&name, frame.expect("a frame"), head);
        self.fixture.follow_virtual_outputs();
        self.note(format!("plug {id:?} at {x}, {width}x{height}"));
        self.monitors.push(id);
        self.outputs_changed();
    }

    /// The user drags from a window, whose client may have a window go along.
    fn start_drag(&mut self, random: &mut Random) {
        let drag = self.app.prepare_toplevel_drag(MIME).expect("a drag");
        let Some((origin, id)) = self.press(random) else {
            return;
        };
        let started = self.app.start_drag(origin, MIME, b"a tab", false);
        started.expect("a request");
        self.settle();
        self.note(format!("drag from {id:?}"));
        (self.held, self.drag) = (Some(Held::Drag(None)), Some(drag));
    }

    /// The client attaches a tab it makes, or a window it has, to the drag; or shows a tab.
    fn attach(&mut self, random: &mut Random) {
        if let Some(tab) = self.unmapped.pop() {
            self.note(format!("show {:?}", tab.1));
            self.map(tab);
            if self.stray.take() == Some(tab.1)
                && self.fixture.state().windows().desk(tab.1) == Desk::Monitors
            {
                self.on.remove(&tab.1);
            }
            self.take_along();
            return;
        }
        // A drag takes one window along.
        let Some(drag) = self.drag.take() else {
            return;
        };
        let new = self.windows.len() < 6 && random.below(2) == 0;
        let (window, id) = if new {
            let tab = self.new_tab();
            self.note(format!("new tab {:?}", tab.1));
            self.unmapped.push(tab);
            tab
        } else {
            self.some_window(random)
        };
        self.note(format!("attach {id:?}"));
        // The user takes a new tab out where the pointer is, and the window pressed on along.
        // Any other goes only where it is already.
        let may = new || self.pressed == Some(id) || self.side(id) == self.pointer_on;
        let along = may.then(|| match self.grab(id) {
            grab if new => Grab {
                own: true,
                waits: false,
                ..grab
            },
            grab => grab,
        });
        let attached = self.app.attach_to_drag(&drag, window, OFFSET);
        attached.expect("a request");
        self.settle();
        self.held = Some(Held::Drag(along));
        self.take_along();
    }

    /// The client takes the sizes it was asked for.
    fn answer(&mut self) {
        self.settle();
        for &(toplevel, _) in &self.windows {
            let asked = self.app.last_configure(toplevel).expect("a configure");
            let (width, height) = match asked.size {
                (0, 0) => (300, 200),
                size => size,
            };
            let contents = ShmContents::Sparse {
                width,
                height,
                stride: width * 4,
            };
            let taken = self.app.ack_configure_and_attach_shm(toplevel, contents);
            assert!(matches!(taken, Ok(()) | Err(ClientError::NotConfigured)));
        }
    }

    /// What must hold after every step.
    fn check(&mut self) -> Result<(), String> {
        let outputs: Vec<OutputId> = self.fixture.state().outputs.iter().map(|o| o.0).collect();
        let shared = |on: OutputId| self.shares.iter().any(|&(_, id)| id == on);
        let sides: Vec<(OutputId, Side)> = (outputs.into_iter())
            .map(|on| (on, shared(on).then_some(on)))
            .collect();
        let mut drawn: Vec<(WindowId, OutputId, Side)> = Vec::new();
        for &(on, side) in &sides {
            let here = drawn_on(&mut self.fixture, on);
            drawn.extend(here.into_iter().map(|id| (id, on, side)));
            if self.fixture.state().shows_pointer(on) && self.pointer_on != side {
                return Err(format!("the pointer shows on {on:?}"));
            }
        }
        // One that left the side it was on before does not come back there. Without a monitor,
        // none shows there that is there.
        let dark = self.monitors.is_empty();
        (self.before).retain(|&(id, before)| {
            dark && before == MONITORS || drawn.iter().any(|d| d.0 == id && d.2 == before)
        });
        for &(_, id) in &self.windows {
            let told = self.fixture.state().window_outputs(id);
            let told = sides.iter().filter(|(on, _)| told.drawn_on.contains(on));
            let shows = drawn
                .iter()
                .filter(|d| d.0 == id)
                .map(|&(_, on, side)| (on, side));
            for (on, side) in shows.chain(told.copied()) {
                if side != self.side(id) && !self.before.contains(&(id, side)) {
                    return Err(format!("{id:?} is on {on:?}, not on {:?}", self.side(id)));
                }
            }
            let at = rect_of(&self.fixture, id).origin();
            if let Some(left) = self.left.get(&id).and_then(|left| left.at)
                && left != at
            {
                return Err(format!("{id:?} was left at {left:?} and is at {at:?}"));
            }
        }
        if self.monitors.is_empty() {
            return Ok(());
        }
        for &(_, id) in &self.windows {
            // The user has it in hand: it is seen once it is let go.
            if self.resizes(id) || self.carried().is_some_and(|grab| grab.id == id) {
                continue;
            }
            let least = self.left.get(&id).map_or(SEEN, |left| left.seen);
            let rect = rect_of(&self.fixture, id);
            let seen = (drawn.iter().filter(|d| d.0 == id))
                .any(|&(_, on, _)| shows_on(rect, area(&self.fixture, on), least));
            if !seen {
                return Err(format!("{id:?} at {rect:?} is on no output"));
            }
        }
        Ok(())
    }
}

/// Whether an output of `area` shows at the `least` that much of `rect`, each way.
fn shows_on(rect: Rect<f64, GlobalLogical>, area: Rect<f64, GlobalLogical>, least: f64) -> bool {
    rect.intersection(&area).is_some_and(|shared| {
        shared.width() >= rect.width().min(least) && shared.height() >= rect.height().min(least)
    })
}

#[test]
fn no_sequence_shows_what_was_not_shared_nor_loses_a_window() {
    let mut failed = Vec::new();
    for seed in 1..=SEQUENCES {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut desktop = Desktop::new();
        for step in 0..STEPS {
            desktop.step(&mut random);
            if let Err(why) = desktop.check() {
                let done = desktop.done.join(" ");
                failed.push(format!("seed {seed}, step {step}: {why}, after {done}"));
                break;
            }
        }
    }
    let first = failed.iter().take(12).cloned().collect::<Vec<_>>();
    assert!(
        failed.is_empty(),
        "{}: {}",
        failed.len(),
        first.join("\n\n")
    );
}
