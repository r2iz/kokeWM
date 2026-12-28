// SPDX-License-Identifier: GPL-3.0-or-later
//! The visual parity gate of the effects (m7-plan 7's table, CX1-12; E4): the C# default
//! package as a stage-4 connection sends it (the wire fixture `effects-default`, made from
//! `Koke.Policy.Defaults`: `super::default_package`), compiled as the app takes it and run by fx through the declared
//! path, gives the `VisualState` fx's built-in looks give, on a grid (every 1/240 s tick and
//! times off it, five rests, four curves) and through the interruptions: an open interrupted
//! by a close at 30/120/270 ms, a fade interrupted by a zoom, a squeeze interrupted by a zoom,
//! a minimize interrupted by a restore (and that by a minimize: the velocity carried), an interaction's hold, release and
//! cancel, a group switch back during a slide and on during one, a crossfade during a
//! crossfade, and a resize mid-effect.
//!
//! The tolerance (m7-plan 7: J-5378, J-5393): the continuous values (the drawn edges, alpha,
//! rotation, the squeeze's progress and target, the crossfade's mix) within 1e-9 logical px
//! or alpha; the identity, `needs_frame`, whether a window is drawn while hidden, and whether
//! a squeeze or a crossfade is drawn, the same. Each test prints the largest difference of
//! each channel (`--nocapture`); a difference beyond the tolerance names its scenario.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use koke_anim::{CubicBezier, Curve};
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;
use koke_ui::BindingSource;
use koke_ui::animate::Input;

use super::compile;
use crate::fx::declared::{Kind, StartContext};
use crate::fx::{
    CrossfadeId, DeclaredChoice, EffectKind, EffectParams, Fx, GroupSwitch, ImageAtRest,
    TransitionChoice, TransitionSpec, VisualState, slide_step,
};
use crate::input::OutputId;
use crate::wm::{Desk, WindowId};

const OUT: OutputId = OutputId(1);
/// The gate's tolerance on the continuous values.
const TOLERANCE: f64 = 1e-9;
/// A frame of 240 Hz.
const TICK: Duration = Duration::from_nanos(4_166_667);

/// fx with the default package declared, and the ID of the effect standing for each built-in.
fn declared_fx<G>() -> (Fx<G>, HashMap<EffectKind, u32>) {
    let mut fx = quiet();
    let mut ids = HashMap::new();
    for declare in super::default_package::declarations() {
        let stands_for = declare
            .stands_for
            .and_then(super::super::stand_in::built_in)
            .expect("a default effect stands for a built-in");
        let body = declare.body.as_ref().expect("a body");
        let effect = compile(declare.id, 1, body).expect("fx takes it");
        ids.insert(stands_for, declare.id.0);
        fx.declare_effect(effect.standing_for(stands_for));
    }
    assert_eq!(ids.len(), 6, "six effects");
    (fx, ids)
}

fn quiet<G>() -> Fx<G> {
    let mut fx = Fx::new();
    fx.begin_frame(OUT, at_ms(0));
    fx
}

fn window(index: u32) -> WindowId {
    WindowId::from_parts(index, 0)
}

fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_millis(ms))
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
}

fn output() -> Rect<f64, GlobalLogical> {
    rect(0.0, 0.0, 1920.0, 1080.0)
}

/// The five rests of the grid: small, odd, large, off the output's origin, fractional.
fn rests() -> [Rect<f64, GlobalLogical>; 5] {
    [
        rect(100.0, 50.0, 400.0, 300.0),
        rect(7.0, 13.0, 201.0, 149.0),
        rect(0.0, 0.0, 1920.0, 1080.0),
        rect(1500.0, 900.0, 300.0, 120.0),
        rect(33.25, 71.5, 640.75, 480.125),
    ]
}

/// The four curves of the grid: Wayfire's three and an ease.
fn curves() -> [Curve; 4] {
    [
        Curve::wf_linear(),
        Curve::wf_circle(),
        Curve::wf_sigmoid(),
        Curve::CubicBezier(CubicBezier::new(0.25, 0.1, 0.25, 1.0).expect("a curve")),
    ]
}

/// The bottom middle of the output: where a squeezimize without a taskbar goes.
fn bottom_middle() -> Rect<f64, GlobalLogical> {
    rect(960.0, 1080.0, 0.0, 0.0)
}

fn spec(effect: EffectKind, ms: u64, curve: Curve) -> TransitionSpec {
    let params = match effect {
        EffectKind::Squeezimize => Some(EffectParams::Squeezimize {
            target: Some(bottom_middle()),
        }),
        EffectKind::Slide => Some(EffectParams::Slide { gap_px: 20 }),
        _ => None,
    };
    TransitionSpec {
        effect,
        duration: Duration::from_millis(ms),
        curve,
        params,
    }
}

/// The choice of the default effect standing for `spec`'s on a change of `kind`, as the app
/// gathers it (`State::with_start_context`): the built-in what the rules chose without it.
fn declared(
    ids: &HashMap<EffectKind, u32>,
    spec: &TransitionSpec,
    kind: Kind,
    showing: bool,
    rest: Rect<f64, GlobalLogical>,
) -> TransitionChoice {
    let mut context = StartContext::new(kind, showing, rest, output());
    context.target_hint = spec.squeeze_target();
    TransitionChoice::Declared(DeclaredChoice {
        effect: ids[&spec.effect],
        otherwise: Box::new(TransitionChoice::Animate(spec.clone())),
        timing: Some(spec.clone()),
        context: Some(Box::new(context)),
    })
}

/// The largest difference seen of each channel, and the samples compared.
#[derive(Default)]
struct Gate {
    worst: BTreeMap<&'static str, f64>,
    inexact: usize,
    samples: usize,
}

/// A look's continuous values by channel.
fn channels(v: &VisualState) -> Vec<(&'static str, f64)> {
    let mut values = vec![
        ("drawn.left", v.drawn.left()),
        ("drawn.top", v.drawn.top()),
        ("drawn.right", v.drawn.right()),
        ("drawn.bottom", v.drawn.bottom()),
        ("alpha", v.alpha),
        ("rotation", v.rotation),
    ];
    if let Some(squeeze) = v.squeeze {
        values.extend([
            ("squeeze.t", squeeze.t),
            ("squeeze.into.left", squeeze.into.left()),
            ("squeeze.into.top", squeeze.into.top()),
            ("squeeze.into.right", squeeze.into.right()),
            ("squeeze.into.bottom", squeeze.into.bottom()),
        ]);
    }
    if let Some(mix) = v.crossfade {
        values.push(("crossfade", mix));
    }
    values
}

impl Gate {
    fn values(&mut self, what: &str, built: &[(&'static str, f64)], got: &[(&'static str, f64)]) {
        assert_eq!(
            built.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            got.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            "{what}: the same channels drawn"
        );
        self.samples += 1;
        let mut exact = true;
        for (&(name, b), &(_, d)) in built.iter().zip(got) {
            if b.to_bits() == d.to_bits() {
                continue;
            }
            exact = false;
            let diff = (b - d).abs();
            let worst = self.worst.entry(name).or_insert(0.0);
            *worst = worst.max(diff);
            assert!(
                diff <= TOLERANCE,
                "{what}: {name} built-in {b} declared {d} (differ by {diff:e})"
            );
        }
        if !exact {
            self.inexact += 1;
        }
    }

    fn looks(&mut self, what: &str, built: &VisualState, got: &VisualState) {
        assert_eq!(built.rest, got.rest, "{what}: the rest");
        assert_eq!(
            built.is_identity(),
            got.is_identity(),
            "{what}: the identity\nbuilt-in {built:?}\ndeclared {got:?}"
        );
        assert_eq!(built.mesh.is_none(), got.mesh.is_none(), "{what}: a mesh");
        self.values(what, &channels(built), &channels(got));
    }

    fn report(&self, test: &str) {
        eprintln!(
            "parity {test}: {} samples, {} not bit for bit; largest differences {:?}",
            self.samples, self.inexact, self.worst
        );
    }
}

/// The two fx side by side: the built-in looks and the default package's; the windows the
/// window manager hides (drawn only while they vanish). `G`: the old contents' images.
struct Pair<G = ()> {
    built: Fx<G>,
    declared: Fx<G>,
    ids: HashMap<EffectKind, u32>,
    hidden: BTreeSet<WindowId>,
}

impl Pair {
    fn new() -> Self {
        Self::with_images()
    }
}

impl<G> Pair<G> {
    fn with_images() -> Self {
        let (declared, ids) = declared_fx();
        Self {
            built: quiet(),
            declared,
            ids,
            hidden: BTreeSet::new(),
        }
    }

    fn show(
        &mut self,
        id: WindowId,
        spec: &TransitionSpec,
        kind: Kind,
        rest: Rect<f64, GlobalLogical>,
        t: MonoTime,
    ) {
        self.hidden.remove(&id);
        self.built
            .show(id, &TransitionChoice::Animate(spec.clone()), t);
        let choice = declared(&self.ids, spec, kind, true, rest);
        self.declared.show(id, &choice, t);
    }

    fn hide(
        &mut self,
        id: WindowId,
        spec: &TransitionSpec,
        kind: Kind,
        rest: Rect<f64, GlobalLogical>,
        t: MonoTime,
    ) {
        self.hidden.insert(id);
        self.built
            .hide(id, &TransitionChoice::Animate(spec.clone()), t);
        let choice = declared(&self.ids, spec, kind, false, rest);
        self.declared.hide(id, &choice, t);
    }

    /// Both frames at `t`, compared: each window at its rest, and whether the output needs
    /// another frame and a hidden window is still drawn.
    fn frame(
        &mut self,
        gate: &mut Gate,
        what: &str,
        windows: &[(WindowId, Rect<f64, GlobalLogical>)],
        t: MonoTime,
    ) {
        self.built.begin_frame(OUT, t);
        self.declared.begin_frame(OUT, t);
        for &(id, rest) in windows {
            let what = format!("{what} {id:?} at {t:?}");
            let built = self.built.sample(OUT, id, rest, t);
            let got = self.declared.sample(OUT, id, rest, t);
            if self.hidden.contains(&id) {
                let vanishing = self.built.vanishing(id, t);
                assert_eq!(
                    vanishing,
                    self.declared.vanishing(id, t),
                    "{what}: drawn while hidden"
                );
                if !vanishing {
                    continue;
                }
            }
            gate.looks(&what, &built, &got);
        }
        assert_eq!(
            self.built.needs_frame(OUT),
            self.declared.needs_frame(OUT),
            "{what} at {t:?}: needs a frame"
        );
    }

    /// The frames from `from` to `to`, every 240 Hz tick and one off it after each.
    fn frames(
        &mut self,
        gate: &mut Gate,
        what: &str,
        windows: &[(WindowId, Rect<f64, GlobalLogical>)],
        from: MonoTime,
        to: MonoTime,
    ) {
        let mut t = from;
        while t <= to {
            self.frame(gate, what, windows, t);
            let off = after(t, Duration::from_nanos(1_234_567));
            self.frame(gate, what, windows, off);
            t = after(t, TICK);
        }
    }
}

/// The triggers each effect draws a window's own look on (open, restore toward shown;
/// minimize toward hidden), as the built-in transitions do.
fn grid_changes() -> Vec<(EffectKind, Kind, bool)> {
    let mut changes = Vec::new();
    for effect in [
        EffectKind::Zoom,
        EffectKind::Zap,
        EffectKind::Fade,
        EffectKind::Squeezimize,
    ] {
        changes.push((effect, Kind::Open, true));
        changes.push((effect, Kind::Restore, true));
        changes.push((effect, Kind::Minimize, false));
    }
    changes
}

/// The grid: each effect of a window's own look on each of its triggers, from the start to
/// past its end, at five rests and four curves.
#[test]
fn the_default_package_draws_the_built_in_looks_on_the_grid() {
    let mut gate = Gate::default();
    for (effect, kind, showing) in grid_changes() {
        for rest in rests() {
            for curve in curves() {
                let spec = spec(effect, 300, curve);
                let mut pair = Pair::new();
                let id = window(1);
                let start = at_ms(10_000);
                let what = format!("{effect:?} {kind:?} {rest:?} {:?}", spec.curve);
                pair.frame(
                    &mut gate,
                    &what,
                    &[(id, rest)],
                    after(start, Duration::from_millis(1)),
                );
                if showing {
                    pair.show(id, &spec, kind, rest, start);
                } else {
                    pair.hide(id, &spec, kind, rest, start);
                }
                pair.frames(&mut gate, &what, &[(id, rest)], start, at_ms(10_400));
            }
        }
    }
    gate.report("grid");
}

/// The longer durations config.toml allows run as their own segment (10 s).
#[test]
fn a_long_duration_draws_the_built_in_look() {
    let mut gate = Gate::default();
    for effect in [EffectKind::Zoom, EffectKind::Squeezimize] {
        let spec = spec(effect, 2_000, Curve::wf_circle());
        let mut pair = Pair::new();
        let rest = rests()[0];
        pair.show(window(1), &spec, Kind::Open, rest, at_ms(10_000));
        pair.frames(
            &mut gate,
            "long",
            &[(window(1), rest)],
            at_ms(10_000),
            at_ms(12_100),
        );
    }
    gate.report("long");
}

/// The ghost of a window that closes: as it opens, interrupted at 30, 120 and 270 ms, and
/// from rest, for each effect of a close.
#[test]
fn a_close_draws_the_built_in_ghost_from_rest_and_mid_open() {
    let mut gate = Gate::default();
    let rest = rests()[4];
    for close in [EffectKind::Zap, EffectKind::Zoom, EffectKind::Fade] {
        for at in [None, Some(30), Some(120), Some(270)] {
            let mut pair = Pair::new();
            let id = window(1);
            let open = spec(EffectKind::Zoom, 400, Curve::wf_circle());
            let closing = spec(close, 250, Curve::wf_linear());
            let start = at_ms(10_000);
            let closed = match at {
                Some(ms) => {
                    pair.show(id, &open, Kind::Open, rest, start);
                    pair.frames(&mut gate, "open", &[(id, rest)], start, at_ms(10_000 + ms));
                    at_ms(10_000 + ms)
                }
                None => start,
            };
            let built = pair.built.close(
                id,
                Desk::Monitors,
                ImageAtRest::of(rest, rest),
                &TransitionChoice::Animate(closing.clone()),
                closed,
            );
            let choice = declared(&pair.ids, &closing, Kind::Close, false, rest);
            let got = pair.declared.close(
                id,
                Desk::Monitors,
                ImageAtRest::of(rest, rest),
                &choice,
                closed,
            );
            let (Some(built), Some(got)) = (built, got) else {
                panic!("{close:?} {at:?}: both close on a ghost");
            };
            pair.built.give_ghost_image(built, Some(()));
            pair.declared.give_ghost_image(got, Some(()));
            let mut t = closed;
            while t <= after(closed, Duration::from_millis(400)) {
                let what = format!("{close:?} after open {at:?} at {t:?}");
                pair.built.begin_frame(OUT, t);
                pair.declared.begin_frame(OUT, t);
                let ghosts = |fx: &mut Fx| -> Vec<Vec<(&'static str, f64)>> {
                    fx.ghosts(OUT, Desk::Monitors, &output(), t, true)
                        .iter()
                        .map(|g| {
                            vec![
                                ("drawn.left", g.drawn.left()),
                                ("drawn.top", g.drawn.top()),
                                ("drawn.right", g.drawn.right()),
                                ("drawn.bottom", g.drawn.bottom()),
                                ("alpha", g.alpha),
                            ]
                        })
                        .collect()
                };
                let (b, d) = (ghosts(&mut pair.built), ghosts(&mut pair.declared));
                assert_eq!(b.len(), d.len(), "{what}: the ghosts drawn");
                for (b, d) in b.iter().zip(&d) {
                    gate.values(&what, b, d);
                }
                assert_eq!(
                    pair.built.needs_frame(OUT),
                    pair.declared.needs_frame(OUT),
                    "{what}: needs a frame"
                );
                t = after(t, TICK);
            }
        }
    }
    gate.report("close");
}

/// The interruptions of a window's own look: another effect (a fade interrupted by a zoom),
/// back the other way (a minimize interrupted by a restore, at 30/120/270 ms), and again
/// with the velocity carried (minimize, restore, minimize).
#[test]
fn an_interrupted_effect_goes_on_as_the_built_in_does() {
    let mut gate = Gate::default();
    let rest = rests()[0];
    let id = window(1);
    for at in [30, 120, 270] {
        let mut pair = Pair::new();
        let fade = spec(EffectKind::Fade, 300, Curve::wf_circle());
        let zoom = spec(EffectKind::Zoom, 400, Curve::wf_circle());
        pair.show(id, &fade, Kind::Open, rest, at_ms(10_000));
        pair.frames(
            &mut gate,
            "fade",
            &[(id, rest)],
            at_ms(10_000),
            at_ms(10_000 + at),
        );
        pair.show(id, &zoom, Kind::Restore, rest, at_ms(10_000 + at));
        pair.frames(
            &mut gate,
            "fade, zoom",
            &[(id, rest)],
            at_ms(10_000 + at),
            at_ms(10_800),
        );

        // A squeeze interrupted by another effect: the zoom undoes it out of the same target.
        let mut pair = Pair::new();
        let squeeze = spec(EffectKind::Squeezimize, 500, Curve::wf_sigmoid());
        pair.hide(id, &squeeze, Kind::Minimize, rest, at_ms(10_000));
        pair.frames(
            &mut gate,
            "squeeze",
            &[(id, rest)],
            at_ms(10_000),
            at_ms(10_000 + at),
        );
        pair.show(id, &zoom, Kind::Restore, rest, at_ms(10_000 + at));
        pair.frames(
            &mut gate,
            "squeeze, zoom",
            &[(id, rest)],
            at_ms(10_000 + at),
            at_ms(10_900),
        );

        for effect in [EffectKind::Squeezimize, EffectKind::Zoom, EffectKind::Zap] {
            let mut pair = Pair::new();
            let what = format!("{effect:?} at {at}");
            let curve = Curve::wf_sigmoid();
            let s = spec(effect, 500, curve);
            pair.hide(id, &s, Kind::Minimize, rest, at_ms(10_000));
            pair.frames(
                &mut gate,
                &what,
                &[(id, rest)],
                at_ms(10_000),
                at_ms(10_000 + at),
            );
            pair.show(id, &s, Kind::Restore, rest, at_ms(10_000 + at));
            let again = 10_000 + at + at / 2;
            pair.frames(
                &mut gate,
                &what,
                &[(id, rest)],
                at_ms(10_000 + at),
                at_ms(again),
            );
            pair.hide(id, &s, Kind::Minimize, rest, at_ms(again));
            pair.frames(&mut gate, &what, &[(id, rest)], at_ms(again), at_ms(11_200));
        }
    }
    gate.report("interrupted");
}

/// An interaction's hold, release and cancel on a window under a default effect: the
/// default package binds no channel, so its look goes on as the built-in's does.
#[test]
fn a_hold_release_and_cancel_leave_the_built_in_look() {
    let mut gate = Gate::default();
    let rest = rests()[1];
    let id = window(1);
    for cancel in [false, true] {
        let mut pair = Pair::new();
        let zoom = spec(EffectKind::Zoom, 400, Curve::wf_circle());
        pair.show(id, &zoom, Kind::Open, rest, at_ms(10_000));
        pair.frames(
            &mut gate,
            "open",
            &[(id, rest)],
            at_ms(10_000),
            at_ms(10_100),
        );
        let input = Input {
            offset: [40.0, 12.0],
            velocity: [900.0, -300.0],
            angle: None,
        };
        pair.declared
            .hold_effect(id, BindingSource::WindowDrag, input, at_ms(10_100));
        pair.frames(
            &mut gate,
            "held",
            &[(id, rest)],
            at_ms(10_100),
            at_ms(10_200),
        );
        pair.declared
            .release_effect(id, BindingSource::WindowDrag, cancel, at_ms(10_200));
        pair.frames(
            &mut gate,
            "let go",
            &[(id, rest)],
            at_ms(10_200),
            at_ms(10_600),
        );
    }
    gate.report("hold");
}

/// A window resized and moved mid-effect is followed to its new rest (J-6173), as the
/// built-in look is drawn about the rest it has. Not a zap: its line stays 2 logical px high
/// at any size, which the frame program computed of the rest it started at, so the mapped
/// line grows with the resize (J-6256's kind: a known difference, J-6277); nor a squeeze,
/// whose target stays (J-6256).
#[test]
fn a_window_resized_mid_effect_draws_the_built_in_look() {
    let mut gate = Gate::default();
    let id = window(1);
    for (effect, kind, showing) in [
        (EffectKind::Zoom, Kind::Open, true),
        (EffectKind::Fade, Kind::Minimize, false),
        (EffectKind::Zoom, Kind::Minimize, false),
        (EffectKind::Fade, Kind::Restore, true),
    ] {
        let mut pair = Pair::new();
        let s = spec(effect, 400, Curve::wf_circle());
        let (before, resized) = (rests()[0], rect(180.0, 20.0, 600.0, 450.5));
        if showing {
            pair.show(id, &s, kind, before, at_ms(10_000));
        } else {
            pair.hide(id, &s, kind, before, at_ms(10_000));
        }
        let what = format!("{effect:?} {kind:?}");
        pair.frames(
            &mut gate,
            &what,
            &[(id, before)],
            at_ms(10_000),
            at_ms(10_150),
        );
        pair.frames(
            &mut gate,
            &what,
            &[(id, resized)],
            at_ms(10_150),
            at_ms(10_500),
        );
    }
    gate.report("resize");
}

/// The windows of a group switch on the slide's wall: hidden and shown, then a switch back
/// during the slide, and one on to a third group (its windows new to the slide) during it;
/// every window compared, the one the first switch hid and the second left on the wall too.
#[test]
fn a_group_switch_slides_as_the_built_in_wall_does() {
    let mut gate = Gate::default();
    let (a, b, c) = (window(1), window(2), window(3));
    let (ra, rb, rc) = (rests()[0], rests()[4], rests()[3]);
    let all = [(a, ra), (b, rb), (c, rc)];
    for (second, ms) in [((-1, 0), 120), ((1, 0), 120), ((-1, 0), 30), ((0, 1), 200)] {
        let mut pair = Pair::new();
        let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
        // a's group to b's, then (`second`) back to a's, or on to c's.
        switch_both(
            &mut pair,
            &all,
            &slide,
            (1, 0),
            vec![a],
            vec![b],
            at_ms(10_000),
        );
        let what = format!("switch then {second:?} at {ms}");
        pair.frames(
            &mut gate,
            &what,
            &all[..2],
            at_ms(10_000),
            at_ms(10_000 + ms),
        );
        let t = at_ms(10_000 + ms);
        if second == (-1, 0) {
            switch_both(&mut pair, &all, &slide, second, vec![b], vec![a], t);
        } else {
            switch_both(&mut pair, &all, &slide, second, vec![b], vec![c], t);
        }
        pair.frames(&mut gate, &what, &all, t, at_ms(10_700));
    }
    gate.report("slide");
}

/// grid's crossfade from the old rectangle to the new rest, and a crossfade during one
/// (it starts again from where the window is drawn, its mix going on from where it is).
#[test]
fn a_state_change_crossfades_as_the_built_in_does() {
    let mut gate = Gate::default();
    let id = window(1);
    let (old, new, third) = (
        rests()[0],
        rect(0.0, 0.0, 960.0, 1080.0),
        rect(960.0, 0.0, 960.0, 540.0),
    );
    for again in [None, Some(60), Some(150)] {
        for curve in curves() {
            let mut pair = Pair::new();
            let s = spec(EffectKind::Crossfade, 300, curve);
            let choice = declared(&pair.ids, &s, Kind::State, true, old);
            let TransitionChoice::Declared(choice) = choice else {
                unreachable!("a declared choice");
            };
            let seeded = at_ms(10_000);
            let b = pair
                .built
                .seed_crossfade(id, old, &s, seeded)
                .expect("seeded");
            let d = pair
                .declared
                .seed_declared_crossfade(id, old, &choice, seeded)
                .expect("seeded");
            pair.built.give_crossfade_image(b, Some(()));
            pair.declared.give_crossfade_image(d, Some(()));
            pair.frames(&mut gate, "seeded", &[(id, old)], seeded, at_ms(10_030));
            pair.built.start_crossfade(id, new, at_ms(10_040));
            pair.declared.start_crossfade(id, new, at_ms(10_040));
            let Some(ms) = again else {
                pair.frames(
                    &mut gate,
                    "crossfade",
                    &[(id, new)],
                    at_ms(10_040),
                    at_ms(10_500),
                );
                continue;
            };
            let t = at_ms(10_040 + ms);
            pair.frames(&mut gate, "crossfade", &[(id, new)], at_ms(10_040), t);
            let choice = declared(&pair.ids, &s, Kind::State, true, new);
            let TransitionChoice::Declared(choice) = choice else {
                unreachable!("a declared choice");
            };
            let b = pair.built.seed_crossfade(id, new, &s, t).expect("seeded");
            let d = pair
                .declared
                .seed_declared_crossfade(id, new, &choice, t)
                .expect("seeded");
            pair.built.give_crossfade_image(b, Some(()));
            pair.declared.give_crossfade_image(d, Some(()));
            let placed = after(t, Duration::from_millis(5));
            pair.built.start_crossfade(id, third, placed);
            pair.declared.start_crossfade(id, third, placed);
            let what = format!("a crossfade during one at {ms}");
            pair.frames(&mut gate, &what, &[(id, third)], placed, at_ms(10_900));
        }
    }
    gate.report("crossfade");
}

/// Both sides seed a crossfade of window `id` from `old` at `seeded`, without its image.
fn seed_both<G>(
    pair: &mut Pair<G>,
    id: WindowId,
    old: Rect<f64, GlobalLogical>,
    s: &TransitionSpec,
    seeded: MonoTime,
) -> (CrossfadeId, CrossfadeId) {
    let TransitionChoice::Declared(choice) = declared(&pair.ids, s, Kind::State, true, old) else {
        unreachable!("a declared choice");
    };
    let b = pair
        .built
        .seed_crossfade(id, old, s, seeded)
        .expect("seeded");
    let d = pair
        .declared
        .seed_declared_crossfade(id, old, &choice, seeded)
        .expect("seeded");
    (b, d)
}

/// When the old contents' images of a crossfade and of the one during it come.
#[derive(Clone, Copy, Debug)]
enum Images {
    /// The first before its start; the second only after the second start (a commit before
    /// the copy's submission, or a second command that needs no configure).
    SecondLate,
    /// The first before its start; the second could not be made, after the second start.
    SecondFailed,
    /// The first had not come at the second start (it comes after it); the second came
    /// before it.
    FirstMissing,
}

/// M8 R C4-1: a crossfade during one goes on with the image it went on from, as the built-in
/// does, however the images come (`images`): the image and its name go on together.
fn goes_on_with_the_image(images: Images) {
    let mut gate = Gate::default();
    let id = window(1);
    let (old, new, third) = (
        rests()[0],
        rect(0.0, 0.0, 960.0, 1080.0),
        rect(960.0, 0.0, 960.0, 540.0),
    );
    let mut pair = Pair::<u32>::with_images();
    let s = spec(EffectKind::Crossfade, 300, Curve::wf_circle());
    let (b1, d1) = seed_both(&mut pair, id, old, &s, at_ms(10_000));
    if !matches!(images, Images::FirstMissing) {
        pair.built.give_crossfade_image(b1, Some(1));
        pair.declared.give_crossfade_image(d1, Some(1));
    }
    pair.built.start_crossfade(id, new, at_ms(10_005));
    pair.declared.start_crossfade(id, new, at_ms(10_005));
    let t = at_ms(10_100);
    let what = format!("{images:?}: the first crossfade");
    pair.frames(&mut gate, &what, &[(id, new)], at_ms(10_005), t);
    let (b2, d2) = seed_both(&mut pair, id, new, &s, t);
    if matches!(images, Images::FirstMissing) {
        pair.built.give_crossfade_image(b2, Some(2));
        pair.declared.give_crossfade_image(d2, Some(2));
    }
    let placed = after(t, Duration::from_millis(5));
    pair.built.start_crossfade(id, third, placed);
    pair.declared.start_crossfade(id, third, placed);
    let (late, kept) = match images {
        Images::SecondLate => ([(b2, Some(2)), (d2, Some(2))], 1),
        Images::SecondFailed => ([(b2, None), (d2, None)], 1),
        Images::FirstMissing => ([(b1, Some(1)), (d1, Some(1))], 2),
    };
    let [(b, built_late), (d, declared_late)] = late;
    pair.built.give_crossfade_image(b, built_late);
    pair.declared.give_crossfade_image(d, declared_late);
    assert_eq!(
        pair.built.crossfade_image(id),
        Some(&kept),
        "{images:?}: the built-in goes on with this image"
    );
    assert_eq!(
        pair.declared.crossfade_image(id),
        Some(&kept),
        "{images:?}: the declared effect goes on with the built-in's image"
    );
    let what = format!("{images:?}: the crossfade during one");
    pair.frames(&mut gate, &what, &[(id, third)], placed, at_ms(10_900));
    gate.report(&format!("{images:?}: the images of a crossfade during one"));
}

/// [`goes_on_with_the_image`] when the second seed's image comes after the second start.
#[test]
fn a_crossfade_during_one_keeps_its_image_when_the_second_comes_late() {
    goes_on_with_the_image(Images::SecondLate);
}

/// [`goes_on_with_the_image`] when the second seed's image could not be made.
#[test]
fn a_crossfade_during_one_keeps_its_image_when_the_second_could_not_be_made() {
    goes_on_with_the_image(Images::SecondFailed);
}

/// [`goes_on_with_the_image`] when the first had no image yet at the second start.
#[test]
fn a_crossfade_during_one_without_an_image_goes_on_with_the_second_s() {
    goes_on_with_the_image(Images::FirstMissing);
}

/// M8 R C4-1: a declared state effect whose old contents' image could not be made after its
/// start ends at once, as grid's crossfade does then (E4's parity).
#[test]
fn a_state_effect_whose_image_could_not_be_made_ends_as_the_built_in_crossfade_does() {
    let mut gate = Gate::default();
    let id = window(1);
    let (old, new) = (rests()[0], rect(0.0, 0.0, 960.0, 1080.0));
    let mut pair = Pair::<u32>::with_images();
    let s = spec(EffectKind::Crossfade, 300, Curve::wf_circle());
    let (b, d) = seed_both(&mut pair, id, old, &s, at_ms(10_000));
    pair.built.start_crossfade(id, new, at_ms(10_005));
    pair.declared.start_crossfade(id, new, at_ms(10_005));
    pair.frames(
        &mut gate,
        "crossfade",
        &[(id, new)],
        at_ms(10_005),
        at_ms(10_050),
    );
    pair.built.give_crossfade_image(b, None);
    pair.declared.give_crossfade_image(d, None);
    pair.frames(
        &mut gate,
        "without its image",
        &[(id, new)],
        at_ms(10_051),
        at_ms(10_500),
    );
    gate.report("a state effect without its image");
}

// The verifier's scenarios (PARITY's verification, J-6305–J-6314).

/// Both sides switch output `OUT`'s group at `now`: the built-in wall, and the default slide on
/// each window the switch hid or showed, as `app::windows::group_switch` starts them.
fn switch_both(
    pair: &mut Pair,
    all: &[(WindowId, Rect<f64, GlobalLogical>)],
    slide: &TransitionSpec,
    cells: (i64, i64),
    hidden: Vec<WindowId>,
    shown: Vec<WindowId>,
    now: MonoTime,
) {
    switch_taking_along(pair, all, slide, cells, (hidden, shown, Vec::new()), now);
}

/// [`switch_both`], with the windows the switch takes along (`stays`).
fn switch_taking_along(
    pair: &mut Pair,
    all: &[(WindowId, Rect<f64, GlobalLogical>)],
    slide: &TransitionSpec,
    cells: (i64, i64),
    (hidden, shown, stays): (Vec<WindowId>, Vec<WindowId>, Vec<WindowId>),
    now: MonoTime,
) {
    let size = output().size();
    let rest_of = |id: WindowId| all.iter().find(|(w, _)| *w == id).expect("a window").1;
    pair.built.slide(
        GroupSwitch {
            output: OUT,
            cells,
            size,
            hidden: hidden.clone(),
            shown: shown.clone(),
            stays: stays.clone(),
        },
        slide,
        now,
    );
    let step = slide_step(cells, size, Some(slide));
    pair.declared.end_slide(OUT, now);
    for &id in &hidden {
        pair.hidden.insert(id);
    }
    for id in &shown {
        pair.hidden.remove(id);
    }
    for (id, showing) in hidden
        .iter()
        .map(|&id| (id, false))
        .chain(shown.iter().map(|&id| (id, true)))
    {
        let mut choice = declared(&pair.ids, slide, Kind::GroupSwitch, showing, rest_of(id));
        if let TransitionChoice::Declared(d) = &mut choice {
            d.context.as_deref_mut().expect("a context").switch = step;
        }
        if showing {
            pair.declared.show(id, &choice, now);
        } else {
            pair.declared.hide(id, &choice, now);
        }
    }
    for id in pair.declared.declared_slides_left(output(), now) {
        let mut choice = declared(&pair.ids, slide, Kind::GroupSwitch, false, rest_of(id));
        if let TransitionChoice::Declared(d) = &mut choice {
            d.context.as_deref_mut().expect("a context").switch = step;
        }
        pair.declared.hide(id, &choice, now);
    }
    for id in stays {
        pair.declared.end_declared_switch(id, now);
    }
}

/// V1: two switches in quick succession (a's group to b's, on to c's): window a, which the
/// first hid, is still on the wall (the built-in moves it on with the view); the gate's slide
/// test leaves it out of the comparison after the second switch.
#[test]
fn verify_a_window_the_first_switch_hid_slides_on_with_the_second() {
    let mut gate = Gate::default();
    let (a, b, c) = (window(1), window(2), window(3));
    let full = rect(0.0, 0.0, 1920.0, 1080.0);
    let all = [(a, full), (b, rests()[4]), (c, rests()[3])];
    let mut pair = Pair::new();
    let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
    switch_both(
        &mut pair,
        &all,
        &slide,
        (1, 0),
        vec![a],
        vec![b],
        at_ms(10_000),
    );
    pair.frames(&mut gate, "first", &all[..2], at_ms(10_000), at_ms(10_120));
    switch_both(
        &mut pair,
        &all,
        &slide,
        (1, 0),
        vec![b],
        vec![c],
        at_ms(10_120),
    );
    pair.frames(&mut gate, "second", &all, at_ms(10_120), at_ms(10_800));
    gate.report("verify leftover");
}

/// V2: three switches in quick succession: the third goes on from the view of the second, not
/// of the first (whose hidden window's run has not landed).
#[test]
fn verify_a_third_switch_goes_on_from_the_seconds_view() {
    let mut gate = Gate::default();
    let (a, b, c, d) = (window(1), window(2), window(3), window(4));
    let all = [
        (a, rests()[0]),
        (b, rests()[4]),
        (c, rests()[3]),
        (d, rests()[1]),
    ];
    let mut pair = Pair::new();
    let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
    switch_both(
        &mut pair,
        &all,
        &slide,
        (1, 0),
        vec![a],
        vec![b],
        at_ms(10_000),
    );
    pair.frames(&mut gate, "first", &all[1..2], at_ms(10_000), at_ms(10_060));
    switch_both(
        &mut pair,
        &all,
        &slide,
        (1, 0),
        vec![b],
        vec![c],
        at_ms(10_060),
    );
    pair.frames(
        &mut gate,
        "second",
        &all[2..3],
        at_ms(10_060),
        at_ms(10_120),
    );
    switch_both(
        &mut pair,
        &all,
        &slide,
        (1, 0),
        vec![c],
        vec![d],
        at_ms(10_120),
    );
    pair.frames(&mut gate, "third", &all[2..], at_ms(10_120), at_ms(10_800));
    gate.report("verify third");
}

/// V3: a squeezimize into a taskbar's rectangle (not a point), as each change and
/// interrupted the other way.
#[test]
fn verify_a_squeeze_into_a_taskbar_rectangle() {
    let mut gate = Gate::default();
    let bar = rect(800.0, 1040.0, 160.0, 40.0);
    let squeeze = TransitionSpec {
        params: Some(EffectParams::Squeezimize { target: Some(bar) }),
        ..spec(EffectKind::Squeezimize, 500, Curve::wf_sigmoid())
    };
    for rest in rests() {
        for (kind, showing) in [
            (Kind::Open, true),
            (Kind::Restore, true),
            (Kind::Minimize, false),
        ] {
            let mut pair = Pair::new();
            let id = window(1);
            let what = format!("taskbar {kind:?} {rest:?}");
            if showing {
                pair.show(id, &squeeze, kind, rest, at_ms(10_000));
            } else {
                pair.hide(id, &squeeze, kind, rest, at_ms(10_000));
            }
            pair.frames(
                &mut gate,
                &what,
                &[(id, rest)],
                at_ms(10_000),
                at_ms(10_200),
            );
            if showing {
                pair.hide(id, &squeeze, Kind::Minimize, rest, at_ms(10_200));
            } else {
                pair.show(id, &squeeze, Kind::Restore, rest, at_ms(10_200));
            }
            pair.frames(
                &mut gate,
                &what,
                &[(id, rest)],
                at_ms(10_200),
                at_ms(10_900),
            );
        }
    }
    gate.report("verify taskbar");
}

/// V4: a group switch that fades (config.toml's group switch = fade): the built-in fades the
/// windows out and in; the default fade on the group switch, and a fade switch back during one.
#[test]
fn verify_a_group_switch_that_fades() {
    let mut gate = Gate::default();
    let (a, b) = (window(1), window(2));
    let all = [(a, rests()[0]), (b, rests()[4])];
    let fade = spec(EffectKind::Fade, 300, Curve::wf_circle());
    let mut pair = Pair::new();
    pair.built.end_slide(OUT, at_ms(10_000));
    pair.declared.end_slide(OUT, at_ms(10_000));
    pair.hide(a, &fade, Kind::GroupSwitch, all[0].1, at_ms(10_000));
    pair.show(b, &fade, Kind::GroupSwitch, all[1].1, at_ms(10_000));
    pair.frames(&mut gate, "fade", &all, at_ms(10_000), at_ms(10_100));
    pair.hide(b, &fade, Kind::GroupSwitch, all[1].1, at_ms(10_100));
    pair.show(a, &fade, Kind::GroupSwitch, all[0].1, at_ms(10_100));
    pair.frames(&mut gate, "fade back", &all, at_ms(10_100), at_ms(10_700));
    gate.report("verify fade switch");
}

/// The ghosts both sides draw at `t`, compared.
fn ghosts_both(pair: &mut Pair, gate: &mut Gate, what: &str, t: MonoTime) {
    pair.built.begin_frame(OUT, t);
    pair.declared.begin_frame(OUT, t);
    let ghosts = |fx: &mut Fx| -> Vec<Vec<(&'static str, f64)>> {
        fx.ghosts(OUT, Desk::Monitors, &output(), t, true)
            .iter()
            .map(|g| {
                vec![
                    ("drawn.left", g.drawn.left()),
                    ("drawn.top", g.drawn.top()),
                    ("drawn.right", g.drawn.right()),
                    ("drawn.bottom", g.drawn.bottom()),
                    ("alpha", g.alpha),
                ]
            })
            .collect()
    };
    let (b, d) = (ghosts(&mut pair.built), ghosts(&mut pair.declared));
    assert_eq!(b.len(), d.len(), "{what} at {t:?}: the ghosts drawn");
    for (b, d) in b.iter().zip(&d) {
        gate.values(&format!("{what} at {t:?}"), b, d);
    }
}

/// Both sides seed and start a crossfade of window `id` from `old` to `new`.
fn crossfade_both(
    pair: &mut Pair,
    id: WindowId,
    old: Rect<f64, GlobalLogical>,
    new: Rect<f64, GlobalLogical>,
    s: &TransitionSpec,
    seeded: MonoTime,
    placed: MonoTime,
) {
    let TransitionChoice::Declared(choice) = declared(&pair.ids, s, Kind::State, true, old) else {
        unreachable!("a declared choice");
    };
    let b = pair
        .built
        .seed_crossfade(id, old, s, seeded)
        .expect("seeded");
    let d = pair
        .declared
        .seed_declared_crossfade(id, old, &choice, seeded)
        .expect("seeded");
    pair.built.give_crossfade_image(b, Some(()));
    pair.declared.give_crossfade_image(d, Some(()));
    pair.built.start_crossfade(id, new, placed);
    pair.declared.start_crossfade(id, new, placed);
}

/// V5: a window that closes during its crossfade (m7-plan 7: "crossfade の途中の…閉じ"): its
/// ghost starts where the crossfade drew it.
#[test]
fn verify_a_close_during_a_crossfade() {
    let mut gate = Gate::default();
    let id = window(1);
    let (old, new) = (rests()[0], rect(0.0, 0.0, 960.0, 1080.0));
    for close in [EffectKind::Zap, EffectKind::Zoom, EffectKind::Fade] {
        let mut pair = Pair::new();
        let s = spec(EffectKind::Crossfade, 300, Curve::wf_circle());
        crossfade_both(&mut pair, id, old, new, &s, at_ms(10_000), at_ms(10_010));
        pair.frames(
            &mut gate,
            "crossfade",
            &[(id, new)],
            at_ms(10_010),
            at_ms(10_120),
        );
        let closing = spec(close, 250, Curve::wf_linear());
        let t = at_ms(10_120);
        let built = pair.built.close(
            id,
            Desk::Monitors,
            ImageAtRest::of(new, new),
            &TransitionChoice::Animate(closing.clone()),
            t,
        );
        let choice = declared(&pair.ids, &closing, Kind::Close, false, new);
        let got = pair
            .declared
            .close(id, Desk::Monitors, ImageAtRest::of(new, new), &choice, t);
        let (Some(built), Some(got)) = (built, got) else {
            panic!("{close:?}: both close on a ghost");
        };
        pair.built.give_ghost_image(built, Some(()));
        pair.declared.give_ghost_image(got, Some(()));
        let mut at = t;
        while at <= at_ms(10_500) {
            ghosts_both(
                &mut pair,
                &mut gate,
                &format!("{close:?} mid-crossfade"),
                at,
            );
            at = after(at, TICK);
        }
    }
    gate.report("verify close mid-crossfade");
}

/// V6: a window whose size state changes while it opens (an open zoom, then a maximize at
/// 100 ms): the built-in's zoom goes on beside grid's crossfade, and so does the declared one
/// beside the default crossfade (J-6307).
#[test]
fn verify_a_state_change_while_the_window_opens() {
    let mut gate = Gate::default();
    let id = window(1);
    let (old, new) = (rests()[0], rect(0.0, 0.0, 1920.0, 1080.0));
    for open in [EffectKind::Zoom, EffectKind::Fade] {
        let mut pair = Pair::new();
        let o = spec(open, 400, Curve::wf_circle());
        pair.show(id, &o, Kind::Open, old, at_ms(10_000));
        pair.frames(
            &mut gate,
            "open",
            &[(id, old)],
            at_ms(10_000),
            at_ms(10_100),
        );
        let s = spec(EffectKind::Crossfade, 300, Curve::wf_circle());
        crossfade_both(&mut pair, id, old, new, &s, at_ms(10_100), at_ms(10_105));
        let what = format!("{open:?} then a state change");
        pair.frames(&mut gate, &what, &[(id, new)], at_ms(10_105), at_ms(10_700));
    }
    gate.report("verify state mid-open");
}

/// V7: a window minimized during its crossfade (a maximize, then a minimize at 100 ms): the
/// crossfade goes on beside the minimize's effect to its end, on both sides (J-6307).
#[test]
fn verify_a_minimize_during_a_crossfade() {
    let mut gate = Gate::default();
    let id = window(1);
    let (old, new) = (rests()[0], rect(0.0, 0.0, 1920.0, 1080.0));
    for minimize in [EffectKind::Zoom, EffectKind::Fade] {
        let mut pair = Pair::new();
        let s = spec(EffectKind::Crossfade, 300, Curve::wf_circle());
        crossfade_both(&mut pair, id, old, new, &s, at_ms(10_000), at_ms(10_005));
        pair.frames(
            &mut gate,
            "crossfade",
            &[(id, new)],
            at_ms(10_005),
            at_ms(10_105),
        );
        let m = spec(minimize, 300, Curve::wf_circle());
        pair.hide(id, &m, Kind::Minimize, new, at_ms(10_105));
        let what = format!("crossfade then {minimize:?} minimize");
        pair.frames(&mut gate, &what, &[(id, new)], at_ms(10_105), at_ms(10_700));
    }
    gate.report("verify minimize mid-crossfade");
}

/// V10 (J-6307): a group switch during a crossfade (a maximize, then a switch at 100 ms that
/// hides the window, and one back at 200 ms that shows it): the crossfade goes on beside the
/// slides to its end, as grid's goes on beside the wall.
#[test]
fn verify_a_group_switch_during_a_crossfade() {
    let mut gate = Gate::default();
    let (a, b) = (window(1), window(2));
    let (old, new) = (rests()[0], rect(0.0, 0.0, 1920.0, 1080.0));
    let all = [(a, new), (b, rests()[4])];
    for ms in [30, 100, 250] {
        let mut pair = Pair::new();
        let s = spec(EffectKind::Crossfade, 300, Curve::wf_circle());
        crossfade_both(&mut pair, a, old, new, &s, at_ms(10_000), at_ms(10_005));
        let what = format!("crossfade then a switch at {ms}");
        let t = at_ms(10_005 + ms);
        pair.frames(&mut gate, &what, &all[..1], at_ms(10_005), t);
        let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
        switch_both(&mut pair, &all, &slide, (1, 0), vec![a], vec![b], t);
        pair.frames(
            &mut gate,
            &what,
            &all,
            t,
            after(t, Duration::from_millis(100)),
        );
        let back = after(t, Duration::from_millis(100));
        switch_both(&mut pair, &all, &slide, (-1, 0), vec![b], vec![a], back);
        pair.frames(&mut gate, &what, &all, back, at_ms(10_900));
    }
    gate.report("verify switch mid-crossfade");
}

/// V11 (J-6307): a window whose size state changes while its group slides in (a switch, then
/// a maximize at 100 ms), and one minimized while it slides in: the slide goes on beside the
/// crossfade and the minimize's effect, as the built-in wall does.
#[test]
fn verify_a_state_change_and_a_minimize_during_a_slide() {
    let mut gate = Gate::default();
    let (a, b) = (window(1), window(2));
    let (old, new) = (rests()[0], rect(0.0, 0.0, 1920.0, 1080.0));
    for minimize in [false, true] {
        let mut pair = Pair::new();
        let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
        let all = [(a, old), (b, rests()[4])];
        switch_both(
            &mut pair,
            &all,
            &slide,
            (1, 0),
            vec![b],
            vec![a],
            at_ms(10_000),
        );
        pair.frames(&mut gate, "slide", &all, at_ms(10_000), at_ms(10_100));
        let t = at_ms(10_100);
        let what = if minimize {
            let m = spec(EffectKind::Zoom, 300, Curve::wf_circle());
            pair.hide(a, &m, Kind::Minimize, old, t);
            "a minimize mid-slide"
        } else {
            let s = spec(EffectKind::Crossfade, 300, Curve::wf_circle());
            crossfade_both(&mut pair, a, old, new, &s, t, t);
            "a state change mid-slide"
        };
        let rest = if minimize { old } else { new };
        pair.frames(&mut gate, what, &[(a, rest), all[1]], t, at_ms(10_700));
    }
    gate.report("verify state and minimize mid-slide");
}

/// V8: a zoom whose rule names its size to grow from (ZoomParams' from_scale).
#[test]
fn verify_a_zoom_from_a_named_scale() {
    let mut gate = Gate::default();
    let zoom = TransitionSpec {
        params: Some(EffectParams::Zoom { from_scale: 0.5 }),
        ..spec(EffectKind::Zoom, 400, Curve::wf_circle())
    };
    for (kind, showing) in [(Kind::Open, true), (Kind::Minimize, false)] {
        let mut pair = Pair::new();
        let (id, rest) = (window(1), rests()[1]);
        if showing {
            pair.show(id, &zoom, kind, rest, at_ms(10_000));
        } else {
            pair.hide(id, &zoom, kind, rest, at_ms(10_000));
        }
        pair.frames(
            &mut gate,
            "from 0.5",
            &[(id, rest)],
            at_ms(10_000),
            at_ms(10_500),
        );
    }
    gate.report("verify from_scale");
}

/// V9: the user takes a window in hand during its crossfade (its crossfade ends at once).
#[test]
fn verify_a_grab_during_a_crossfade() {
    let mut gate = Gate::default();
    let id = window(1);
    let (old, new) = (rests()[0], rect(0.0, 0.0, 960.0, 1080.0));
    let mut pair = Pair::new();
    let s = spec(EffectKind::Crossfade, 300, Curve::wf_circle());
    crossfade_both(&mut pair, id, old, new, &s, at_ms(10_000), at_ms(10_005));
    pair.frames(
        &mut gate,
        "crossfade",
        &[(id, new)],
        at_ms(10_005),
        at_ms(10_100),
    );
    pair.built.end_crossfade(id, at_ms(10_100));
    pair.declared.end_crossfade(id, at_ms(10_100));
    let moved = rect(40.0, 30.0, 960.0, 1080.0);
    pair.frames(
        &mut gate,
        "grabbed",
        &[(id, moved)],
        at_ms(10_100),
        at_ms(10_500),
    );
    gate.report("verify grab mid-crossfade");
}

/// V10: a window the second switch takes along (it moves to the group shown now) while the
/// first's slide brings it in: drawn where it is from then on, as the built-in wall leaves it.
#[test]
fn verify_a_window_taken_along_during_a_slide() {
    let mut gate = Gate::default();
    let (a, b, c) = (window(1), window(2), window(3));
    let all = [(a, rests()[0]), (b, rests()[4]), (c, rests()[3])];
    let mut pair = Pair::new();
    let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
    switch_both(
        &mut pair,
        &all,
        &slide,
        (1, 0),
        vec![a],
        vec![b],
        at_ms(10_000),
    );
    pair.frames(&mut gate, "first", &all[..2], at_ms(10_000), at_ms(10_100));
    switch_taking_along(
        &mut pair,
        &all,
        &slide,
        (1, 0),
        (Vec::new(), vec![c], vec![b]),
        at_ms(10_100),
    );
    pair.frames(&mut gate, "taken along", &all, at_ms(10_100), at_ms(10_700));
    gate.report("verify taken along");
}

/// V11: a window that closes during a group switch's slide (the one the switch showed): its
/// ghost starts where the slide drew it, as the built-in wall leaves it.
#[test]
fn verify_a_close_during_a_slide() {
    let mut gate = Gate::default();
    let (a, b) = (window(1), window(2));
    let all = [(a, rests()[0]), (b, rests()[4])];
    for close in [EffectKind::Zap, EffectKind::Zoom, EffectKind::Fade] {
        let mut pair = Pair::new();
        let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
        switch_both(
            &mut pair,
            &all,
            &slide,
            (1, 0),
            vec![a],
            vec![b],
            at_ms(10_000),
        );
        pair.frames(&mut gate, "slide", &all, at_ms(10_000), at_ms(10_100));
        let closing = spec(close, 250, Curve::wf_linear());
        let (t, rest) = (at_ms(10_100), all[1].1);
        let built = pair.built.close(
            b,
            Desk::Monitors,
            ImageAtRest::of(rest, rest),
            &TransitionChoice::Animate(closing.clone()),
            t,
        );
        let choice = declared(&pair.ids, &closing, Kind::Close, false, rest);
        let got = pair
            .declared
            .close(b, Desk::Monitors, ImageAtRest::of(rest, rest), &choice, t);
        let (Some(built), Some(got)) = (built, got) else {
            panic!("{close:?}: both close on a ghost");
        };
        pair.built.give_ghost_image(built, Some(()));
        pair.declared.give_ghost_image(got, Some(()));
        let mut at = t;
        while at <= at_ms(10_500) {
            ghosts_both(&mut pair, &mut gate, &format!("{close:?} mid-slide"), at);
            at = after(at, TICK);
        }
    }
    gate.report("verify close mid-slide");
}

/// Both sides switch output `OUT`'s group at `now` by a fade (a rule's or a command's choice
/// during a slide): the built-in ends its wall and fades (`app::windows::group_switch`'s
/// branch without a declared effect), the declared side runs the default fade on each window
/// the switch hid or showed, and on those an earlier slide left on the wall (its declared
/// branch).
fn fade_switch_both(
    pair: &mut Pair,
    all: &[(WindowId, Rect<f64, GlobalLogical>)],
    fade: &TransitionSpec,
    hidden: Vec<WindowId>,
    shown: Vec<WindowId>,
    now: MonoTime,
) {
    let rest_of = |id: WindowId| all.iter().find(|(w, _)| *w == id).expect("a window").1;
    pair.built.end_slide(OUT, now);
    pair.declared.end_slide(OUT, now);
    for id in hidden {
        pair.hide(id, fade, Kind::GroupSwitch, rest_of(id), now);
    }
    for id in shown {
        pair.show(id, fade, Kind::GroupSwitch, rest_of(id), now);
    }
    for id in pair.declared.declared_slides_left(output(), now) {
        let choice = declared(&pair.ids, fade, Kind::GroupSwitch, false, rest_of(id));
        pair.declared.hide(id, &choice, now);
    }
}

/// V12 (CP-M7-2's FX verification): a switch that fades during a slide (a rule or a command
/// says fade): the built-in ends the wall at once, so the windows fade where they rest and
/// a window the slide left on the wall is drawn no more; the default slides end so too.
#[test]
fn verify_a_switch_that_fades_during_a_slide() {
    let mut gate = Gate::default();
    let (a, b, c) = (window(1), window(2), window(3));
    let all = [(a, rests()[0]), (b, rests()[4]), (c, rests()[3])];
    let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
    let fade = spec(EffectKind::Fade, 300, Curve::wf_circle());
    for (back, ms) in [(true, 100), (false, 100), (true, 30), (false, 200)] {
        let mut pair = Pair::new();
        switch_both(
            &mut pair,
            &all,
            &slide,
            (1, 0),
            vec![a],
            vec![b],
            at_ms(10_000),
        );
        let what = format!("slide then a fade (back {back}) at {ms}");
        let t = at_ms(10_000 + ms);
        pair.frames(&mut gate, &what, &all[..2], at_ms(10_000), t);
        if back {
            fade_switch_both(&mut pair, &all, &fade, vec![b], vec![a], t);
        } else {
            fade_switch_both(&mut pair, &all, &fade, vec![b], vec![c], t);
        }
        pair.frames(&mut gate, &what, &all, t, at_ms(10_800));
    }
    gate.report("verify fade mid-slide");
}

/// V12b: as V12, from a group with no windows to another (a's group to an empty one by a
/// slide, then on by a fade): window a, which the slide left on the wall, is drawn no more.
#[test]
fn verify_a_switch_that_fades_between_empty_groups_during_a_slide() {
    let mut gate = Gate::default();
    let a = window(1);
    let all = [(a, rests()[0])];
    let slide = spec(EffectKind::Slide, 300, Curve::wf_circle());
    let fade = spec(EffectKind::Fade, 300, Curve::wf_circle());
    let mut pair = Pair::new();
    switch_both(
        &mut pair,
        &all,
        &slide,
        (1, 0),
        vec![a],
        Vec::new(),
        at_ms(10_000),
    );
    let t = at_ms(10_100);
    pair.frames(&mut gate, "slide out", &all, at_ms(10_000), t);
    fade_switch_both(&mut pair, &all, &fade, Vec::new(), Vec::new(), t);
    pair.frames(&mut gate, "fade on", &all, t, at_ms(10_800));
    gate.report("verify fade between empty groups mid-slide");
}
