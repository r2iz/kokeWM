// SPDX-License-Identifier: GPL-3.0-or-later
//! The record of the windows each output's frames drew, fed by the state's own hooks: the
//! scene an attempt builds, its redraw, and the words of its frames.

use std::collections::BTreeSet;

use koke_geom::{Point, Rect};
use koke_time::MonoTime;

use crate::app::clock::pinned::Pin;
use crate::app::frame_loop::{Asks, FRAME_60, FrameLoop};
use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// A fixture with two outputs, the loop and the clock pinned, and a time that moves a frame
/// per turn.
struct World {
    fixture: Fixture,
    client: TestClient,
    frame_loop: FrameLoop,
    pin: Pin,
    now: MonoTime,
}

impl World {
    fn new() -> Self {
        let now = MonoTime::from_since_origin(std::time::Duration::from_secs(1000));
        let pin = Pin::at(now);
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let client = fixture.connect().expect("a client");
        Self {
            fixture,
            client,
            frame_loop: FrameLoop::new(Asks::Routed),
            pin,
            now,
        }
    }

    /// A few turns, a frame of time apart.
    fn turns(&mut self, n: usize) {
        for _ in 0..n {
            self.now = self.now.checked_add(FRAME_60).expect("a time");
            self.pin.set(self.now);
            self.frame_loop
                .turn(&mut self.fixture, &mut [&mut self.client], self.now);
        }
    }

    /// Moves window `id` to `(x, y)` at its size, as a policy's place command does (at its
    /// size, the move needs no configure).
    fn place(&mut self, id: WindowId, x: f64, y: f64) {
        let size = self
            .fixture
            .state()
            .windows()
            .rect(id)
            .expect("placed")
            .size();
        let at = Rect::new(Point::new(x, y), size).expect("a rect");
        self.fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, at)));
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    fn outputs(&self) -> [OutputId; 2] {
        let ids = self.fixture.output_ids();
        [ids[0], ids[1]]
    }

    fn screen(&self, id: OutputId) -> Option<BTreeSet<WindowId>> {
        self.fixture.state().drawn_roots.screen(id).cloned()
    }

    fn waiting(&self, id: OutputId) -> Option<BTreeSet<WindowId>> {
        self.fixture.state().drawn_roots.waiting(id)
    }
}

#[test]
fn the_windows_an_outputs_frames_drew_follow_its_frames() {
    let mut world = World::new();
    let [a, b] = world.outputs();
    world
        .fixture
        .map_toplevel(&mut world.client)
        .expect("a mapped toplevel");
    let w = world
        .fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("a window");
    world.place(w, 100.0, 100.0);
    world.turns(2);
    assert_eq!(world.screen(a), Some(BTreeSet::from([w])), "on A");
    assert_eq!(world.screen(b), Some(BTreeSet::new()), "not on B");

    world.place(w, 1250.0, 100.0);
    world.turns(1);
    assert_eq!(world.screen(a), Some(BTreeSet::from([w])));
    assert_eq!(
        world.screen(b),
        Some(BTreeSet::from([w])),
        "across the seam"
    );

    world.frame_loop.hold(b);
    world.place(w, 100.0, 100.0);
    world.turns(1);
    assert_eq!(
        world.waiting(b),
        Some(BTreeSet::new()),
        "B's frame without it"
    );
    assert_eq!(
        world.screen(b),
        Some(BTreeSet::from([w])),
        "B still shows it"
    );
    world
        .frame_loop
        .show_held(world.fixture.state_mut(), b, world.now);
    assert_eq!(world.screen(b), Some(BTreeSet::new()), "shown");

    world.frame_loop.hold(b);
    world.place(w, 1250.0, 100.0);
    world.turns(1);
    assert_eq!(world.waiting(b), Some(BTreeSet::from([w])));
    world.frame_loop.discard_held(world.fixture.state_mut(), b);
    assert_eq!(world.screen(b), None, "a frame that never showed");
    world.turns(1);
    assert_eq!(world.screen(b), Some(BTreeSet::from([w])), "drawn again");

    let mut locker = world.fixture.connect().expect("a locker");
    locker.lock_session().expect("a lock");
    world.fixture.roundtrip(&mut locker).expect("a roundtrip");
    world.fixture.state_mut().redraw_scene();
    world.turns(2);
    assert_eq!(
        (world.screen(a), world.screen(b)),
        (Some(BTreeSet::new()), Some(BTreeSet::new())),
        "the lock draws no window"
    );
    locker.unlock_session().expect("an unlock");
    world.fixture.roundtrip(&mut locker).expect("a roundtrip");
    world.fixture.state_mut().redraw_scene();
    world.turns(2);
    assert_eq!(world.screen(a), Some(BTreeSet::from([w])), "unlocked");

    world.fixture.bypass_trial_markers();
    world.fixture.state_mut().switch(false);
    let (_, on) = world
        .fixture
        .state()
        .overview_shown()
        .expect("the switcher");
    world.turns(2);
    assert_eq!(world.screen(on), None, "a mode draws any window");
}
