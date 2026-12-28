// SPDX-License-Identifier: GPL-3.0-or-later
//! What a virtual output shows (ADR-051) after any sequence of what the user, the policy, the
//! clients and the outputs do: after every step, only the windows that the user put on it, and
//! the pointer only where the user took it there; and no window is out of sight of every output
//! while there is a monitor.
//!
//! What the user did is kept here, and not read back from the window manager's desks.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_time::Clock as _;

use super::VirtualId;
use super::belonging_tests::{drawn_on, drawn_window, hit_at};
use super::desk_tests::{area, come, go, rect_of};
use crate::app::policy::bridge::Effect;
use crate::input::{InputEvent, OutputId};
use crate::output::configure::HeadId;
use crate::testkit::client::{
    ClientError, ClientToplevel, ClientToplevelDrag, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::WindowId;
use crate::wm::interactive::{Interaction, ResizeEdges};
use crate::wm::ops::{WindowMode, WmOp};

const SEQUENCES: u64 = 300;
const STEPS: usize = 60;
const MIME: &str = "application/x-tab";
/// How much of a window shows at the least, each way, unless the user left it so.
const SEEN: f64 = 32.0;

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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Held {
    /// By the user's own move or resize of this window.
    Window(WindowId),
    /// By the client's drag.
    Drag,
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
    /// The client's drag, while it has no window along, and the window it is from.
    drag: Option<(ClientToplevelDrag, WindowId)>,
    /// The virtual output that the user put a window on last, if that is still there.
    put_on: BTreeMap<WindowId, OutputId>,
    /// Those the user has taken off that since, which may show there until their clients answer.
    leaving: BTreeSet<WindowId>,
    /// The virtual output that the user took the pointer to.
    pointer_on: Option<OutputId>,
    /// The windows that the user left where they are by hand.
    by_hand: BTreeSet<WindowId>,
    done: Vec<String>,
}

impl Desktop {
    fn new() -> Self {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let monitors = fixture.output_ids();
        let (mut app, toplevel, first) = drawn_window(&mut fixture, 100.0, 100.0);
        app.create_data_device().expect("a data device");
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
            put_on: BTreeMap::new(),
            leaving: BTreeSet::new(),
            pointer_on: None,
            by_hand: BTreeSet::new(),
            done: Vec::new(),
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
        self.app.commit(tab.0).expect("the first commit");
        self.settle();
        let buffer = self.app.ack_configure_and_attach(tab.0);
        buffer.expect("configured");
        self.settle();
        self.windows.push(tab);
    }

    fn place(&mut self, id: WindowId, at: (f64, f64)) {
        let rect = Rect::new(Point::new(at.0, at.1), rect_of(&self.fixture, id).size());
        let place = Effect::Wm(WmOp::Place(id, rect.expect("a rect")));
        self.fixture.state_mut().apply_batch(vec![place]);
        if self.carried() != Some(id) {
            self.by_hand.remove(&id);
        }
    }

    /// The window that goes with the pointer: the user's, or the one the drag carries, or is to
    /// once it shows.
    fn carried(&self) -> Option<WindowId> {
        match self.held? {
            // A send or the policy's place may have ended the move.
            Held::Window(id) => self.fixture.state().interactive.holds(id).then_some(id),
            Held::Drag => {
                let carried = self.fixture.state().interactive.carried();
                carried.or_else(|| self.unmapped.last().map(|tab| tab.1))
            }
        }
    }

    /// The user has window `id` on the virtual output `on`, or on the monitors.
    fn put(&mut self, id: WindowId, on: Option<OutputId>) {
        if let Some(on) = on {
            self.put_on.insert(id, on);
            self.leaving.remove(&id);
        } else {
            self.leaving.insert(id);
        }
    }

    /// The user takes the pointer to `at` of `output`, and what it carries with it.
    fn point_at(&mut self, output: OutputId, at: (f64, f64)) {
        let there = |(_, id): &(VirtualId, OutputId)| *id == output;
        self.pointer_on = self.shares.iter().any(there).then_some(output);
        if let Some(id) = self.carried() {
            self.took_along(id);
        }
        self.fixture.inject(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(at.0, at.1),
            time_us: 1,
        });
    }

    /// The user's pointer has window `id` with it where it is.
    fn took_along(&mut self, id: WindowId) {
        self.put(id, self.pointer_on);
        self.by_hand.insert(id);
    }

    /// The user presses on a window, if one shows; which.
    fn press(&mut self, random: &mut Random) -> Option<(ClientToplevel, WindowId)> {
        let (_, id) = random.of(&self.windows)?;
        let rect = rect_of(&self.fixture, id);
        let at = Point::new(rect.left() + 20.0, rect.top() + 20.0);
        let mut outputs = self.fixture.state().outputs.iter().map(|(id, _)| id);
        let on = outputs.find(|&on| area(&self.fixture, on).contains_point(at))?;
        drop(outputs);
        let corner = area(&self.fixture, on).origin();
        self.point_at(on, (at.x() - corner.x(), at.y() - corner.y()));
        let hit = hit_at(&self.fixture, self.fixture.state().pointer_location())?;
        self.fixture.button(BTN_LEFT, true);
        self.settle();
        (self.windows.iter().copied()).find(|&(_, id)| id == hit)
    }

    fn release(&mut self) {
        self.fixture.button(BTN_LEFT, false);
        self.settle();
        (self.held, self.drag) = (None, None);
    }

    fn step(&mut self, random: &mut Random) {
        let what = random.below(21);
        self.done.push(format!("{what}:"));
        match what {
            0 if self.shares.len() < 2 => {
                let made = come(&mut self.fixture);
                self.note(format!("come {:?}", made.1));
                self.shares.push(made);
            }
            1 | 2 if !self.shares.is_empty() => {
                let (of, gone) = self.shares.remove(random.below(self.shares.len()));
                self.note(format!("go {gone:?}"));
                go(&mut self.fixture, of);
                self.put_on.retain(|_, on| *on != gone);
                self.pointer_on = self.pointer_on.filter(|&on| on != gone);
            }
            // Under the pointer more often than not.
            3 if !self.monitors.is_empty() => {
                let under = self.fixture.state().pointer_output();
                let at = self.monitors.iter().position(|&id| Some(id) == under);
                let at = at.unwrap_or_else(|| random.below(self.monitors.len()));
                let gone = self.monitors.remove(at);
                self.note(format!("unplug {gone:?}"));
                assert!(self.fixture.state_mut().remove_output(gone));
                self.fixture.follow_virtual_outputs();
            }
            4 | 5 if self.monitors.len() < 3 => self.plug(random),
            6 | 7 => {
                let window = random.of(&self.windows);
                if let (Some((_, id)), Some((_, on))) = (window, random.of(&self.shares)) {
                    self.note(format!("send {id:?} to {on:?}"));
                    if self.send(id, on) {
                        self.put(id, Some(on));
                    }
                }
            }
            8 => {
                let window = random.of(&self.windows);
                if let (Some((_, id)), Some(on)) = (window, random.of(&self.monitors)) {
                    self.note(format!("send {id:?} back to {on:?}"));
                    if self.send(id, on) {
                        self.put(id, None);
                    }
                }
            }
            9 | 10 => {
                let by = (random.within(600.0) - 300.0, random.within(400.0) - 200.0);
                self.note(format!("move by {by:?}"));
                if let Some(id) = self.carried() {
                    self.took_along(id);
                }
                self.fixture.pointer_by(by.0, by.1);
            }
            11 | 12 => {
                let mut outputs = self.monitors.clone();
                outputs.extend(self.shares.iter().map(|&(_, id)| id));
                if let Some(output) = random.of(&outputs) {
                    let at = (random.within(1200.0), random.within(700.0));
                    self.note(format!("point at {at:?} of {output:?}"));
                    self.point_at(output, at);
                }
            }
            13 if self.held.is_none() => {
                if let Some((_, id)) = self.press(random) {
                    let resize = Interaction::Resize(ResizeEdges {
                        right: true,
                        bottom: true,
                        ..ResizeEdges::default()
                    });
                    let how = [Interaction::Move, Interaction::Move, resize];
                    let how = random.of(&how).expect("one");
                    self.note(format!("{how:?} of {id:?}"));
                    let state = self.fixture.state_mut();
                    if state.begin_interactive(id, how, BTN_LEFT) {
                        self.held = Some(Held::Window(id));
                        self.by_hand.insert(id);
                    } else {
                        self.release();
                    }
                }
            }
            14 if self.held.is_none() => self.start_drag(random),
            15 => self.attach(random),
            16 if self.held.is_some() => {
                self.note("release".into());
                if let Some(id) = self.carried() {
                    self.took_along(id);
                }
                self.release();
            }
            17 => {
                if let Some((_, id)) = random.of(&self.windows) {
                    let size = (100.0 + random.within(500.0), 80.0 + random.within(400.0));
                    self.note(format!("resize {id:?} to {size:?}"));
                    let _refused = self.fixture.state_mut().resize_window(id, size);
                }
            }
            // Not one the pointer has hold of: it would be left where it is, wherever the pointer
            // goes, on monitors alone too.
            18 => {
                if let Some((_, id)) = random.of(&self.windows)
                    && self.carried() != Some(id)
                {
                    let modes = [
                        WindowMode::Normal,
                        WindowMode::Maximized,
                        WindowMode::Fullscreen,
                    ];
                    let mode = random.of(&modes).expect("one");
                    self.note(format!("{mode:?} {id:?}"));
                    let mode = Effect::Wm(WmOp::SetMode(id, mode));
                    self.fixture.state_mut().apply_batch(vec![mode]);
                }
            }
            19 => {
                if let Some((_, id)) = random.of(&self.windows) {
                    let outputs = self.fixture.state().outputs.iter();
                    let outputs: Vec<_> = outputs.map(|(id, _)| id).collect();
                    let on = random.of(&outputs);
                    let corner =
                        on.map_or(Point::new(0.0, 0.0), |on| area(&self.fixture, on).origin());
                    let at = (
                        corner.x() + random.within(1000.0),
                        corner.y() + random.within(600.0),
                    );
                    self.note(format!("place {id:?} at {at:?}"));
                    self.place(id, at);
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
            }
        }
        self.settle();
    }

    fn note(&mut self, what: String) {
        self.done.push(what);
    }

    /// The user sends a window; whether it goes.
    fn send(&mut self, id: WindowId, on: OutputId) -> bool {
        let state = self.fixture.state_mut();
        let name = state.outputs.get(on).expect("there").output.name();
        let goes = state.send_window(id, None, Some(&name)).is_ok();
        if goes {
            self.by_hand.remove(&id);
        }
        goes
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
    }

    /// The user drags from a window, whose client may move a window along.
    fn start_drag(&mut self, random: &mut Random) {
        let drag = self.app.prepare_toplevel_drag(MIME).expect("a drag");
        let Some((origin, id)) = self.press(random) else {
            return;
        };
        let started = self.app.start_drag(origin, MIME, b"a tab", false);
        started.expect("a request");
        self.settle();
        self.note(format!("drag from {id:?}"));
        (self.held, self.drag) = (Some(Held::Drag), Some((drag, id)));
    }

    /// The client attaches a tab it makes, or a window it has, to the drag; or shows a tab.
    fn attach(&mut self, random: &mut Random) {
        if let Some(tab) = self.unmapped.pop() {
            self.note(format!("show {:?}", tab.1));
            self.map(tab);
            return;
        }
        // A drag takes one window along.
        let Some((drag, from)) = self.drag.take() else {
            return;
        };
        let (window, id) = if self.windows.len() < 6 && random.below(2) == 0 {
            let tab = self.new_tab();
            self.note(format!("new tab {:?}", tab.1));
            // The user takes it out where the pointer is.
            self.took_along(tab.1);
            self.unmapped.push(tab);
            tab
        } else {
            random.of(&self.windows).expect("one")
        };
        self.note(format!("attach {id:?}"));
        self.by_hand.insert(id);
        if id == from {
            // The user has it in hand since the press, and took the pointer where it is.
            self.took_along(id);
        }
        let attached = self.app.attach_to_drag(&drag, window, (20, 8));
        attached.expect("a request");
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
        for id in std::mem::take(&mut self.leaving) {
            let on = self.put_on.get(&id).copied();
            if on.is_some_and(|on| drawn_on(&mut self.fixture, on).contains(&id)) {
                self.leaving.insert(id);
            } else {
                self.put_on.remove(&id);
            }
        }
        for (_, on) in self.shares.clone() {
            for id in drawn_on(&mut self.fixture, on) {
                if self.put_on.get(&id) != Some(&on) {
                    return Err(format!("{id:?} is drawn on {on:?}"));
                }
            }
            for &(_, id) in &self.windows {
                let told = self.fixture.state().window_outputs(id);
                if told.drawn_on.contains(&on) && self.put_on.get(&id) != Some(&on) {
                    return Err(format!("{id:?} is told of {on:?}"));
                }
            }
            if self.fixture.state().shows_pointer(on) && self.pointer_on != Some(on) {
                return Err(format!("the pointer shows on {on:?}"));
            }
        }
        if self.monitors.is_empty() {
            return Ok(());
        }
        let outputs: Vec<OutputId> = self.fixture.state().outputs.iter().map(|o| o.0).collect();
        let mut seen: BTreeMap<WindowId, Rect<f64, GlobalLogical>> = BTreeMap::new();
        for on in outputs {
            let area = area(&self.fixture, on);
            for id in drawn_on(&mut self.fixture, on) {
                let shared = rect_of(&self.fixture, id).intersection(&area);
                let Some(shared) = shared else { continue };
                let most = seen.entry(id).or_insert(shared);
                if shared.width() * shared.height() > most.width() * most.height() {
                    *most = shared;
                }
            }
        }
        for &(_, id) in &self.windows {
            // The user has it in hand: it is seen once it is let go.
            if self.carried() == Some(id) {
                continue;
            }
            let least = if self.by_hand.contains(&id) {
                1.0
            } else {
                SEEN
            };
            let rect = rect_of(&self.fixture, id);
            let enough = |shared: &Rect<f64, GlobalLogical>| {
                shared.width() >= rect.width().min(least)
                    && shared.height() >= rect.height().min(least)
            };
            if !seen.get(&id).is_some_and(enough) {
                return Err(format!("{id:?} at {rect:?} is on no output"));
            }
        }
        Ok(())
    }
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
