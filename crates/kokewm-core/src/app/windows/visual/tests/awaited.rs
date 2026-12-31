// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: while a change may draw its window off where it rests, every output draws on for it until
//! its end, whether it shows it or not: the output with the taskbar a window is minimized into,
//! say. A change that leaves its window where it rests has the outputs that draw it alone do so
//! (ADR-027 decision 7).

use super::*;
use crate::app::overview::product_tests::product;
use crate::fx::{CpuMeter, Started, Trigger};

/// How long the changes take.
const LONG: u64 = 300;
/// A place on the left output, which reaches to x = 1280, and one on the right.
const LEFT: (f64, f64) = (300.0, 200.0);
const RIGHT: (f64, f64) = (1700.0, 200.0);

/// No evaluation takes time: what a busy machine takes over an effect is not looked at here.
#[derive(Debug)]
struct Untimed;

impl CpuMeter for Untimed {
    fn taken(&self) -> Duration {
        Duration::ZERO
    }
}

/// A change by `effect` over [`LONG`], a squeeze going into a taskbar's button below `taskbar`.
fn change(effect: EffectKind, taskbar: (f64, f64)) -> TransitionSpec {
    let button = koke_geom::Size::new(100.0, 30.0).expect("a size");
    let into = Rect::new(Point::new(taskbar.0, 760.0), button).expect("a rect");
    let squeezes = effect == EffectKind::Squeezimize;
    TransitionSpec {
        effect,
        params: squeezes.then_some(EffectParams::Squeezimize { target: Some(into) }),
        ..fade(LONG)
    }
}

/// When a frame is for (ms after its change), and how far it draws the window squeezed (`None`:
/// not at all).
type Frame = (u64, Option<f64>);

/// A desktop of two outputs whose windows open and are minimized by the same change.
struct Desktop {
    declared: bool,
    fixture: Fixture,
    pin: Pin,
    start: MonoTime,
}

impl Desktop {
    /// The default package's effects run the changes if `declared`, else the built-ins.
    fn new(declared: bool, spec: TransitionSpec) -> Self {
        let start = now();
        let pin = Pin::at(start);
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        fixture.bypass_trial_markers();
        if declared {
            product(&mut fixture);
        }
        let state = fixture.state_mut();
        state.fx_mut().set_cpu_meter(std::rc::Rc::new(Untimed));
        let mut desktop = Self {
            declared,
            fixture,
            pin,
            start,
        };
        desktop.animate_by(spec);
        desktop
    }

    fn animate_by(&mut self, spec: TransitionSpec) {
        let mut defaults = TransitionDefaults::AT_ONCE;
        defaults.set(Trigger::Open, Some(spec.clone()));
        defaults.set(Trigger::Minimize, Some(spec));
        self.fixture.state_mut().set_transition_defaults(defaults);
    }

    /// The window that `client` maps at `rest`, once its opening is over.
    fn window(&mut self, client: &mut TestClient, rest: (f64, f64)) -> WindowId {
        self.fixture.map_toplevel(client).expect("a toplevel");
        let [id] = windows(&self.fixture)[..] else {
            panic!("one window");
        };
        let size = self
            .fixture
            .state()
            .windows()
            .rect(id)
            .expect("placed")
            .size();
        let rest = Rect::new(Point::new(rest.0, rest.1), size).expect("a rect");
        let state = self.fixture.state_mut();
        state.apply_effect(Effect::Wm(WmOp::Place(id, rest)));
        self.fixture.roundtrip(client).expect("a roundtrip");
        self.frames_from(0);
        id
    }

    /// Window `id` is minimized or restored `at` ms after the start: the frames of each output.
    fn minimize(&mut self, id: WindowId, on: bool, at: u64) -> [Vec<Frame>; 2] {
        self.change_at(id, on, at);
        self.frames_from(at)
    }

    fn change_at(&mut self, id: WindowId, on: bool, at: u64) {
        self.pin.set(after(self.start, Duration::from_millis(at)));
        let state = self.fixture.state_mut();
        state.apply_effect(Effect::Wm(WmOp::SetMinimized(id, on)));
        self.assert_animated(id);
    }

    /// Window `id`'s latest change runs by what the desktop is for.
    fn assert_animated(&self, id: WindowId) {
        let started = self.fixture.state().fx().started(id);
        let as_told = match started {
            Started::AtOnce => false,
            Started::BuiltIn => !self.declared,
            Started::Declared { .. } => self.declared,
        };
        assert!(as_told, "declared {}: {started:?}", self.declared);
    }

    /// The frames of the left output and of the right, 16 ms apart, after the change of `at`: the
    /// first, which the change asked every output for, and then those that each asks for itself.
    fn frames_from(&mut self, at: u64) -> [Vec<Frame>; 2] {
        let outputs = self.fixture.output_ids();
        let asked = self.fixture.state_mut().take_redraw();
        assert!(
            outputs
                .iter()
                .all(|&output| asked.damage_of(output).is_some())
        );
        let mut asks = [true, true];
        let mut frames = [Vec::new(), Vec::new()];
        for ms in (16..3 * LONG).step_by(16) {
            for (n, &output) in outputs.iter().enumerate() {
                if !asks[n] {
                    continue;
                }
                let target = after(self.start, Duration::from_millis(at + ms));
                let (scene, again) = draw(&mut self.fixture, output, target);
                let squeezed = |window: &crate::elements::scene::SceneWindow| {
                    let squeeze = window.visual.as_ref().and_then(|v| v.squeeze);
                    squeeze.map_or(0.0, |squeeze| squeeze.t)
                };
                frames[n].push((ms, scene.windows.first().map(squeezed)));
                asks[n] = again;
            }
        }
        assert_eq!(asks, [false, false], "nothing moves any more");
        frames
    }
}

/// Each frame of a change until the first past its end.
fn all_along() -> Vec<u64> {
    (16..LONG + 16).step_by(16).collect()
}

fn times(frames: &[Frame]) -> Vec<u64> {
    frames.iter().map(|&(ms, _)| ms).collect()
}

/// How far the last two frames draw the window squeezed: the last on its way, and the first past
/// its end.
fn ending(frames: &[Frame]) -> [Option<f64>; 2] {
    let [.., (_, before), (_, end)] = frames else {
        panic!("two frames: {frames:?}");
    };
    [*before, *end]
}

/// A window that rests on one output, its changes squeezing it into a taskbar on the other and out
/// of it: either way, by the built-ins and by the default package's effects.
fn across_the_outputs(check: impl Fn(&str, &mut Desktop, WindowId, [usize; 2])) {
    for declared in [false, true] {
        for (rest, taskbar, sides) in [(LEFT, RIGHT, [0, 1]), (RIGHT, LEFT, [1, 0])] {
            let mut desktop = Desktop::new(declared, change(EffectKind::Squeezimize, taskbar));
            let mut client = desktop.fixture.connect().expect("a client");
            let id = desktop.window(&mut client, rest);
            let what = format!("declared {declared}, rests at {rest:?}");
            check(&what, &mut desktop, id, sides);
        }
    }
}

/// A window is minimized into a taskbar on the other output: that output draws it on its way in,
/// though its first frames show none of it, and both draw until it is over, and no more.
#[test]
fn a_window_minimized_into_another_outputs_taskbar_comes_to_it() {
    across_the_outputs(|what, desktop, id, [rests, taskbar]| {
        let frames = desktop.minimize(id, true, 2000);

        for frames in &frames {
            assert_eq!(times(frames), all_along(), "{what}: {frames:?}");
            assert_eq!(ending(frames)[1], None, "{what}: gone: {frames:?}");
        }
        let [rests, taskbar] = [&frames[rests], &frames[taskbar]];
        assert!(rests[0].1.is_some_and(|t| t < 0.1), "{what}: {rests:?}");
        assert_eq!(taskbar[0].1, None, "{what}: not there yet: {taskbar:?}");
        let last = ending(taskbar)[0];
        assert!(last.is_some_and(|t| t > 0.9), "{what}: in: {taskbar:?}");
    });
}

/// It is restored out of that taskbar: the taskbar's output draws it on its way out and without
/// it at the end, the one it rests on draws it in place, and neither draws on.
#[test]
fn a_window_restored_out_of_another_outputs_taskbar_leaves_it() {
    across_the_outputs(|what, desktop, id, [rests, taskbar]| {
        desktop.minimize(id, true, 2000);
        let frames = desktop.minimize(id, false, 4000);

        for frames in &frames {
            assert_eq!(times(frames), all_along(), "{what}: {frames:?}");
        }
        let [rests, taskbar] = [&frames[rests], &frames[taskbar]];
        let first = taskbar[0].1;
        assert!(first.is_some_and(|t| t > 0.9), "{what}: out: {taskbar:?}");
        assert_eq!(ending(taskbar)[1], None, "{what}: left: {taskbar:?}");
        assert_eq!(ending(rests)[1], Some(0.0), "{what}: back: {rests:?}");
    });
}

/// A window opens out of a place on the other output: that output draws it until it is over.
#[test]
fn a_window_that_opens_out_of_another_output_is_drawn_there() {
    for declared in [false, true] {
        let mut desktop = Desktop::new(declared, change(EffectKind::Squeezimize, RIGHT));
        let mut client = desktop.fixture.connect().expect("a client");
        desktop.fixture.map_toplevel(&mut client).expect("mapped");
        desktop.assert_animated(windows(&desktop.fixture)[0]);
        let [left, right] = desktop.frames_from(0);

        for frames in [&left, &right] {
            assert_eq!(
                times(frames),
                all_along(),
                "declared {declared}: {frames:?}"
            );
        }
        assert!(right[0].1.is_some_and(|t| t > 0.9), "comes: {right:?}");
        assert_eq!(ending(&right)[1], None, "{right:?}");
        assert_eq!(
            ending(&left)[1],
            Some(0.0),
            "it rests on the left: {left:?}"
        );
    }
}

/// A window restored by a fade halfway into the other output's taskbar goes back out of it: that
/// output draws until it is over as well.
#[test]
fn a_fade_that_goes_on_from_a_squeeze_has_every_output_draw() {
    for declared in [false, true] {
        let mut desktop = Desktop::new(declared, change(EffectKind::Squeezimize, RIGHT));
        let mut client = desktop.fixture.connect().expect("a client");
        let id = desktop.window(&mut client, LEFT);
        desktop.change_at(id, true, 2000);
        let target = after(desktop.start, Duration::from_millis(2150));
        for output in desktop.fixture.output_ids() {
            draw(&mut desktop.fixture, output, target);
        }
        desktop.animate_by(fade(LONG));
        let [left, right] = desktop.minimize(id, false, 2150);

        for frames in [&left, &right] {
            assert_eq!(
                times(frames),
                all_along(),
                "declared {declared}: {frames:?}"
            );
        }
        assert_eq!(ending(&right)[1], None, "{right:?}");
        assert_eq!(ending(&left)[1], Some(0.0), "{left:?}");
    }
}

/// A fade, a zoom and a zap leave the window where it rests: the output beside draws the frame
/// the change asked every output for, and asks for none itself.
#[test]
fn a_change_that_leaves_its_window_in_place_asks_the_output_beside_for_no_frame() {
    for declared in [false, true] {
        for effect in [EffectKind::Fade, EffectKind::Zoom, EffectKind::Zap] {
            let mut desktop = Desktop::new(declared, change(effect, RIGHT));
            let mut client = desktop.fixture.connect().expect("a client");
            let id = desktop.window(&mut client, LEFT);
            for (minimized, at) in [(true, 2000), (false, 4000)] {
                let [left, right] = desktop.minimize(id, minimized, at);

                let what = format!("{effect:?}, declared {declared}, minimized {minimized}");
                assert_eq!(times(&left), all_along(), "{what}: {left:?}");
                assert_eq!(right, [(16, None)], "{what}");
            }
        }
    }
}
