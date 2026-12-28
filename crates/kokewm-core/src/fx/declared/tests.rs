// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the declared effects in fx (m7-plan 4.4, 4.11): Fresh and Carry, retarget with the
//! velocity, segments, Interaction (Held, release, Returning, cancel), the frame outputs'
//! checks, the reach, the CPU watch's stop and its ways back, and the per-window cut-off.
//! Programs are written with the tests' KIR1 writer ([`super::kir`]); the SDK's samples are
//! held to koke-ir and to the fx look through the app (`app::effects::declared`).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;
use koke_ui::animate::{Input, Precision, Transition};
use koke_ui::{Animation, BindingSource, InputComponent, SpringSpec, Stage};

use super::kir::Kir;
use super::start::Origin;
use super::*;
use crate::fx::{
    CpuMeter, DeclaredChoice, EffectKind, Fx, GhostLook, TransitionChoice, TransitionSpec,
    VisualState,
};
use crate::input::OutputId;
use crate::testkit::log_capture::capture;
use crate::wm::{Desk, WindowId};

mod turned_ghosts;

const OUT: OutputId = OutputId(1);
const STOPPED: &str = "the CPU watch stopped a declared effect for the session: its running \
                       effects end, new starts take its fallback, a default effect's built-in, \
                       or none (said once a stop)";

fn window(index: u32) -> WindowId {
    WindowId::from_parts(index, 0)
}

fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_millis(ms))
}

fn rest() -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(100.0, 50.0), Size::new(400.0, 300.0).unwrap()).unwrap()
}

fn output() -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(0.0, 0.0), Size::new(1920.0, 1080.0).unwrap()).unwrap()
}

fn timed(ms: u32, curve: Curve) -> Animation {
    Animation::Timed {
        duration_ms: ms,
        curve: Some(curve),
    }
}

/// A start program giving the constants `values` in order.
fn constants(values: &[f64]) -> ProgramParts {
    let mut kir = Kir::new(values.len() as u16, 0);
    let regs: Vec<u16> = values.iter().map(|v| kir.constant(*v)).collect();
    for (slot, r) in regs.into_iter().enumerate() {
        kir.store(slot as u16, r);
    }
    ProgramParts {
        code: kir.bytes("start"),
        inputs: Vec::new(),
    }
}

/// A frame program whose outputs are its inputs as they come.
fn passing(inputs: Vec<Source>) -> ProgramParts {
    let n = inputs.len() as u16;
    let mut kir = Kir::new(n, n);
    let regs: Vec<u16> = (0..n).map(|i| kir.input(i)).collect();
    for (slot, r) in regs.into_iter().enumerate() {
        kir.store(slot as u16, r);
    }
    ProgramParts {
        code: kir.bytes("frame"),
        inputs,
    }
}

fn value(
    channel: Channel,
    precision: Precision,
    from: usize,
    to: usize,
    motion: Motion,
) -> ValueParts {
    ValueParts {
        channel,
        precision,
        from,
        to,
        velocity: None,
        motion,
    }
}

const ALPHA: Channel = Channel::Look(LookChannel::Alpha);
const SCALE: Channel = Channel::Look(LookChannel::Scale);

/// An effect of one case whose values go from and to the start constants `ends` (pairs),
/// and whose frame gives `outputs` from the driven values in order.
fn effect(
    id: u32,
    kinds: &[Kind],
    ends: &[(f64, f64)],
    values: Vec<(Channel, Precision, Motion)>,
    outputs: Vec<Output>,
) -> DeclaredEffect {
    let flat: Vec<f64> = ends.iter().flat_map(|(a, b)| [*a, *b]).collect();
    let values: Vec<ValueParts> = values
        .into_iter()
        .enumerate()
        .map(|(i, (channel, precision, motion))| {
            value(channel, precision, 2 * i, 2 * i + 1, motion)
        })
        .collect();
    let inputs = (0..outputs.len()).map(Source::Driven).collect();
    DeclaredEffect::compile(
        id,
        1,
        EffectParts {
            kinds: kinds.to_vec(),
            atoms: Vec::new(),
            cases: vec![CaseParts {
                mask: 0,
                start: constants(&flat),
                values,
                frame: passing(inputs),
                outputs,
            }],
            reach: 0.0,
            fallback: None,
            bindings: Vec::new(),
            shader: None,
        },
    )
    .expect("the effect compiles")
}

/// A fade: alpha from `from` to `to` as `motion` has it.
fn fade(id: u32, kinds: &[Kind], from: f64, to: f64, motion: Motion) -> DeclaredEffect {
    effect(
        id,
        kinds,
        &[(from, to)],
        vec![(ALPHA, Precision::Fraction, motion)],
        vec![Output::Alpha],
    )
}

fn context(kind: Kind, showing: bool) -> StartContext {
    StartContext::new(kind, showing, rest(), output())
}

fn choice(effect: u32, kind: Kind, showing: bool) -> TransitionChoice {
    TransitionChoice::Declared(DeclaredChoice {
        effect,
        otherwise: Box::new(TransitionChoice::AtOnce),
        timing: None,
        context: Some(Box::new(context(kind, showing))),
    })
}

fn sample(fx: &mut Fx, id: WindowId, t: MonoTime) -> VisualState {
    fx.begin_frame(OUT, t);
    fx.sample(OUT, id, rest(), t)
}

fn quiet() -> Fx {
    let mut fx = Fx::new();
    fx.begin_frame(OUT, at_ms(0));
    fx
}

#[test]
fn a_fresh_effect_moves_its_channel_as_koke_ui_does_and_ends_at_the_identity() {
    let mut fx = quiet();
    let anim = timed(300, Curve::wf_circle());
    fx.declare_effect(fade(
        1,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(anim.clone()),
    ));
    let start = at_ms(10_000);
    fx.show(window(1), &choice(1, Kind::Open, true), start);
    let want = Transition::new(&anim, 0.0, 0.0, 1.0, start, Precision::Fraction);
    for ms in [0, 16, 100, 150, 299] {
        let t = at_ms(10_000 + ms);
        let visual = sample(&mut fx, window(1), t);
        assert_eq!(
            visual.alpha.to_bits(),
            want.sample(t).clamp(0.0, 1.0).to_bits(),
            "{ms}"
        );
        assert_eq!(visual.drawn, rest());
        assert!(fx.needs_frame(OUT));
    }
    let end = sample(&mut fx, window(1), at_ms(10_300));
    assert_eq!(end, VisualState::identity(rest()));
    assert!(end.is_identity());
    assert!(!fx.needs_frame(OUT));
}

#[test]
fn a_hide_runs_until_it_lands_and_the_window_vanishes_after() {
    let mut fx = quiet();
    fx.declare_effect(fade(
        1,
        &[Kind::Minimize],
        1.0,
        0.0,
        Motion::Animation(timed(200, Curve::Linear)),
    ));
    fx.hide(window(1), &choice(1, Kind::Minimize, false), at_ms(10_000));
    assert!(fx.vanishing(window(1), at_ms(10_100)));
    let half = sample(&mut fx, window(1), at_ms(10_100));
    assert_eq!(half.alpha, 0.5);
    assert!(!fx.vanishing(window(1), at_ms(10_200)));
}

#[test]
fn an_interruption_carries_its_channel_and_starts_the_others_fresh() {
    let mut fx = quiet();
    let open = timed(400, Curve::wf_circle());
    let close = timed(300, Curve::Linear);
    fx.declare_effect(fade(
        1,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(open.clone()),
    ));
    fx.declare_effect(effect(
        2,
        &[Kind::Minimize],
        &[(1.0, 0.0), (1.0, 0.5), (1.0, 0.0)],
        vec![
            (ALPHA, Precision::Fraction, Motion::Animation(close.clone())),
            (SCALE, Precision::Scale, Motion::Animation(close.clone())),
            // A look channel in another unit: not the same channel's value.
            (
                Channel::User(1),
                Precision::Px,
                Motion::Animation(close.clone()),
            ),
        ],
        vec![Output::Alpha, Output::Rotation, Output::Crossfade],
    ));
    let start = at_ms(10_000);
    fx.show(window(1), &choice(1, Kind::Open, true), start);
    let opening = Transition::new(&open, 0.0, 0.0, 1.0, start, Precision::Fraction);
    let cut = at_ms(10_150);
    fx.hide(window(1), &choice(2, Kind::Minimize, false), cut);
    let carried = Transition::carry(
        &close,
        opening.sample(cut),
        opening.velocity(cut),
        0.0,
        cut,
        Precision::Fraction,
    );
    let fresh = Transition::new(&close, 1.0, 0.0, 0.5, cut, Precision::Scale);
    for ms in [150, 160, 250, 449] {
        let t = at_ms(10_000 + ms);
        let visual = sample(&mut fx, window(1), t);
        assert_eq!(
            visual.alpha.to_bits(),
            carried.sample(t).clamp(0.0, 1.0).to_bits(),
            "{ms}"
        );
        assert_eq!(visual.rotation.to_bits(), fresh.sample(t).to_bits(), "{ms}");
    }
}

#[test]
fn a_spring_retargeted_mid_flight_keeps_its_velocity() {
    let mut fx = quiet();
    let spring = Animation::Spring(SpringSpec::SMOOTH);
    fx.declare_effect(fade(
        1,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(spring.clone()),
    ));
    fx.declare_effect(fade(
        2,
        &[Kind::Minimize],
        1.0,
        0.0,
        Motion::Animation(spring.clone()),
    ));
    let start = at_ms(10_000);
    fx.show(window(1), &choice(1, Kind::Open, true), start);
    let first = Transition::new(&spring, 0.0, 0.0, 1.0, start, Precision::Fraction);
    let cut = at_ms(10_120);
    assert!(first.velocity(cut) > 0.0);
    fx.hide(window(1), &choice(2, Kind::Minimize, false), cut);
    let mut second = first.clone();
    second.retarget(&spring, 0.0, cut, Precision::Fraction);
    for ms in [120, 130, 200, 400] {
        let t = at_ms(10_000 + ms);
        let visual = sample(&mut fx, window(1), t);
        assert_eq!(
            visual.alpha.to_bits(),
            second.sample(t).clamp(0.0, 1.0).to_bits(),
            "{ms}"
        );
    }
}

#[test]
fn a_built_in_transition_carries_into_a_declared_one_and_back() {
    let mut fx = quiet();
    let close = timed(300, Curve::Linear);
    fx.declare_effect(fade(
        2,
        &[Kind::Minimize],
        1.0,
        0.0,
        Motion::Animation(close.clone()),
    ));
    let built_in = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Fade,
        duration: Duration::from_millis(400),
        curve: Curve::Linear,
        params: None,
    });
    let start = at_ms(10_000);
    fx.show(window(1), &built_in, start);
    let cut = at_ms(10_100);
    fx.hide(window(1), &choice(2, Kind::Minimize, false), cut);
    let fading = koke_anim::Anim::new(0.0, 1.0, start, Duration::from_millis(400), Curve::Linear);
    let carried = Transition::carry(
        &close,
        fading.sample(cut),
        fading.velocity(cut),
        0.0,
        cut,
        Precision::Fraction,
    );
    let t = at_ms(10_150);
    assert_eq!(
        sample(&mut fx, window(1), t).alpha.to_bits(),
        carried.sample(t).to_bits()
    );
    // A built-in show from here goes on from the declared fade's alpha.
    fx.show(window(1), &built_in, t);
    let back = sample(&mut fx, window(1), t);
    assert!((back.alpha - carried.sample(t)).abs() < 1e-12, "{back:?}");
}

#[test]
fn segments_play_in_order_and_an_interruption_heads_for_the_last_target() {
    let mut fx = quiet();
    let segments = vec![
        SegmentParts {
            delay: Duration::ZERO,
            duration: Duration::from_millis(100),
            to: 1,
            curve: Curve::Linear,
        },
        SegmentParts {
            delay: Duration::from_millis(50),
            duration: Duration::from_millis(100),
            to: 2,
            curve: Curve::Linear,
        },
    ];
    let mut kir = Kir::new(3, 0);
    let regs = [0.0, 0.5, 1.0].map(|v| kir.constant(v));
    for (slot, r) in regs.into_iter().enumerate() {
        kir.store(slot as u16, r);
    }
    let parts = |kind: Kind, segments: Vec<SegmentParts>| EffectParts {
        kinds: vec![kind],
        atoms: Vec::new(),
        cases: vec![CaseParts {
            mask: 0,
            start: ProgramParts {
                code: kir.bytes("start"),
                inputs: Vec::new(),
            },
            values: vec![value(
                ALPHA,
                Precision::Fraction,
                0,
                2,
                Motion::Segments(segments),
            )],
            frame: passing(vec![Source::Driven(0)]),
            outputs: vec![Output::Alpha],
        }],
        reach: 0.0,
        fallback: None,
        bindings: Vec::new(),
        shader: None,
    };
    fx.declare_effect(DeclaredEffect::compile(1, 1, parts(Kind::Open, segments.clone())).unwrap());
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    for (ms, want) in [
        (0, 0.0),
        (50, 0.25),
        (100, 0.5),
        (125, 0.5),
        (150, 0.5),
        (200, 0.75),
    ] {
        let visual = sample(&mut fx, window(1), at_ms(10_000 + ms));
        assert_eq!(visual.alpha, want, "{ms}");
    }
    assert!(sample(&mut fx, window(1), at_ms(10_250)).is_identity());
    // Shown again while it plays: the same channel goes on to the last target.
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(20_000));
    let cut = at_ms(20_050);
    let playing = sample(&mut fx, window(1), cut).alpha;
    assert_eq!(playing, 0.25);
    fx.show(window(1), &choice(1, Kind::Open, true), cut);
    let first = koke_anim::Anim::new(
        0.0,
        0.5,
        at_ms(20_000),
        Duration::from_millis(100),
        Curve::Linear,
    );
    let last = timed(100, Curve::Linear);
    let want = Transition::carry(
        &last,
        first.sample(cut),
        first.velocity(cut),
        1.0,
        cut,
        Precision::Fraction,
    );
    let t = at_ms(20_100);
    assert_eq!(
        sample(&mut fx, window(1), t).alpha.to_bits(),
        want.sample(t).to_bits()
    );
    assert!(sample(&mut fx, window(1), at_ms(20_150)).is_identity());
}

/// A continuing effect: user channel 1 bound to the drag's X through a map (100 px is 1),
/// resting at 0; the frame gives the channel as the rotation and the reading as the crossfade.
pub(crate) fn continuing(spring: Animation) -> DeclaredEffect {
    let parts = EffectParts {
        kinds: vec![Kind::Move],
        atoms: Vec::new(),
        cases: vec![CaseParts {
            mask: 0,
            start: constants(&[0.0, 0.0]),
            values: vec![value(
                Channel::User(1),
                Precision::Fraction,
                0,
                1,
                Motion::Animation(spring),
            )],
            frame: passing(vec![
                Source::Driven(0),
                Source::Frame(FrameSymbol::DragVelocityX),
            ]),
            outputs: vec![Output::Rotation, Output::Crossfade],
        }],
        reach: 0.0,
        fallback: None,
        bindings: vec![BindingParts {
            channel: Channel::User(1),
            source: BindingSource::WindowDrag,
            component: InputComponent::X,
            stages: vec![Stage::Map {
                in0: 0.0,
                in1: 100.0,
                out0: 0.0,
                out1: 1.0,
            }],
        }],
        shader: None,
    };
    DeclaredEffect::compile(5, 1, parts).unwrap()
}

#[test]
fn a_held_channel_follows_the_interaction_and_returns_with_its_velocity() {
    let mut fx = quiet();
    let spring = Animation::Spring(SpringSpec::SMOOTH);
    fx.declare_effect(continuing(spring.clone()));
    let id = window(1);
    fx.show(id, &choice(5, Kind::Move, true), at_ms(10_000));
    let input = Input {
        offset: [50.0, 7.0],
        velocity: [200.0, 0.0],
        angle: None,
    };
    fx.hold_effect(id, BindingSource::WindowDrag, input, at_ms(10_010));
    // Held: the reading's value (its mapped rate clamped as a crossfade), the spring still,
    // and no end while held (the values all landed long ago).
    for ms in (10..12_000).step_by(100) {
        let visual = sample(&mut fx, id, at_ms(10_000 + ms));
        assert_eq!(visual.rotation, 0.5, "{ms}");
        assert_eq!(visual.crossfade, Some(1.0), "{ms}");
        assert!(fx.needs_frame(OUT));
    }
    // Another source holds nothing.
    fx.hold_effect(
        id,
        BindingSource::WindowResize,
        Input::default(),
        at_ms(22_000),
    );
    assert_eq!(sample(&mut fx, id, at_ms(22_000)).rotation, 0.5);
    let released = at_ms(22_010);
    fx.release_effect(id, BindingSource::WindowDrag, false, released);
    let back = Transition::new(&spring, 0.5, 2.0, 0.0, released, Precision::Fraction);
    let mut t = released;
    while !back.is_done(t) {
        let visual = sample(&mut fx, id, t);
        assert_eq!(visual.rotation.to_bits(), back.sample(t).to_bits());
        assert!(fx.needs_frame(OUT));
        t = t.checked_add(Duration::from_millis(16)).unwrap();
    }
    assert!(sample(&mut fx, id, t).is_identity(), "done once returned");
    assert!(!fx.needs_frame(OUT));
}

#[test]
fn a_cancel_returns_still() {
    let mut fx = quiet();
    let spring = Animation::Spring(SpringSpec::SMOOTH);
    fx.declare_effect(continuing(spring.clone()));
    let id = window(1);
    fx.show(id, &choice(5, Kind::Move, true), at_ms(10_000));
    let input = Input {
        offset: [80.0, 0.0],
        velocity: [900.0, 0.0],
        angle: None,
    };
    fx.hold_effect(id, BindingSource::WindowDrag, input, at_ms(10_010));
    let cancelled = at_ms(10_100);
    fx.release_effect(id, BindingSource::WindowDrag, true, cancelled);
    let back = Transition::new(&spring, 0.8, 0.0, 0.0, cancelled, Precision::Fraction);
    let t = at_ms(10_150);
    assert_eq!(
        sample(&mut fx, id, t).rotation.to_bits(),
        back.sample(t).to_bits()
    );
}

/// An effect whose frame gives `outputs` from constant start values `values` (passed on).
fn constant_look(id: u32, values: &[f64], outputs: Vec<Output>, reach: f64) -> DeclaredEffect {
    let n = values.len();
    let mut start: Vec<f64> = vec![0.0, 1.0];
    start.extend(values);
    let inputs = (0..n).map(|i| Source::StartOutput(2 + i)).collect();
    DeclaredEffect::compile(
        id,
        1,
        EffectParts {
            kinds: vec![Kind::Open],
            atoms: Vec::new(),
            cases: vec![CaseParts {
                mask: 0,
                start: constants(&start),
                values: vec![value(
                    ALPHA,
                    Precision::Fraction,
                    0,
                    1,
                    Motion::Animation(timed(200, Curve::Linear)),
                )],
                frame: passing(inputs),
                outputs,
            }],
            reach,
            fallback: None,
            bindings: Vec::new(),
            shader: None,
        },
    )
    .unwrap()
}

const EDGES: [Output; 4] = [
    Output::DrawnLeft,
    Output::DrawnTop,
    Output::DrawnRight,
    Output::DrawnBottom,
];

#[test]
fn a_frame_output_that_is_not_finite_puts_the_window_back_at_once() {
    for (values, outputs) in [
        (vec![f64::NAN], vec![Output::Alpha]),
        (vec![f64::INFINITY], vec![Output::Rotation]),
        (vec![100.0, 50.0, 500.0, f64::NEG_INFINITY], EDGES.to_vec()),
        // Right before left, bottom above top.
        (vec![500.0, 50.0, 100.0, 350.0], EDGES.to_vec()),
        (vec![100.0, 350.0, 500.0, 50.0], EDGES.to_vec()),
    ] {
        let mut fx = quiet();
        fx.declare_effect(constant_look(1, &values, outputs, 0.0));
        fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
        let visual = sample(&mut fx, window(1), at_ms(10_050));
        assert_eq!(visual, VisualState::identity(rest()), "{values:?}");
        assert!(!fx.needs_frame(OUT), "{values:?}: it ended");
        assert!(sample(&mut fx, window(1), at_ms(10_100)).is_identity());
    }
}

#[test]
fn a_start_that_faults_runs_at_once() {
    let mut fx = quiet();
    fx.declare_effect(fade(
        1,
        &[Kind::Open],
        f64::INFINITY,
        1.0,
        Motion::Animation(timed(200, Curve::Linear)),
    ));
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    assert!(sample(&mut fx, window(1), at_ms(10_050)).is_identity());
    assert!(!fx.needs_frame(OUT));
}

#[test]
fn the_drawn_rectangle_stays_in_the_hull_grown_by_the_reach() {
    let mut fx = quiet();
    // Far out on every side; the rest is (100, 50)–(500, 350).
    fx.declare_effect(constant_look(
        1,
        &[-900.0, -900.0, 4000.0, 4000.0],
        EDGES.to_vec(),
        10.0,
    ));
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    let visual = sample(&mut fx, window(1), at_ms(10_050));
    assert_eq!(
        visual.drawn,
        Rect::from_edges(90.0, 40.0, 510.0, 360.0).unwrap()
    );
    // The origin far to the left is in the hull.
    let mut context = context(Kind::Open, true);
    context.origin = Some(Origin {
        at: Point::new(-200.0, 600.0),
        velocity: [0.0, 0.0],
    });
    let mut chosen = choice(1, Kind::Open, true);
    if let TransitionChoice::Declared(declared) = &mut chosen {
        declared.context = Some(Box::new(context));
    }
    fx.show(window(2), &chosen, at_ms(10_000));
    fx.begin_frame(OUT, at_ms(10_060));
    let far = fx.sample(OUT, window(2), rest(), at_ms(10_060));
    assert_eq!(
        far.drawn,
        Rect::from_edges(-210.0, 40.0, 510.0, 610.0).unwrap()
    );
    // Within the hull, as given.
    fx.declare_effect(constant_look(
        3,
        &[120.0, 60.0, 480.5, 340.25],
        EDGES.to_vec(),
        0.0,
    ));
    fx.show(window(3), &choice(3, Kind::Open, true), at_ms(10_000));
    fx.begin_frame(OUT, at_ms(10_070));
    let inside = fx.sample(OUT, window(3), rest(), at_ms(10_070));
    assert_eq!(
        inside.drawn,
        Rect::from_edges(120.0, 60.0, 480.5, 340.25).unwrap()
    );
}

#[test]
fn the_outputs_compose_with_the_windows_own_looks() {
    let mut fx = quiet();
    fx.declare_effect(constant_look(
        1,
        &[0.5, 0.25, 0.75, 0.4],
        vec![
            Output::Alpha,
            Output::Rotation,
            Output::Squeeze,
            Output::Crossfade,
        ],
        0.0,
    ));
    fx.set_opacity(window(1), 0.5);
    fx.set_rotation(window(1), 0.5);
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    let visual = sample(&mut fx, window(1), at_ms(10_050));
    assert_eq!(visual.alpha, 0.25);
    assert_eq!(visual.rotation, 0.75);
    let squeeze = visual.squeeze.expect("a squeeze");
    assert_eq!(squeeze.t, 0.75);
    assert_eq!(squeeze.into, context(Kind::Open, true).target());
    assert_eq!(visual.crossfade, Some(0.4));
}

#[test]
fn a_transition_naming_an_effect_fx_does_not_have_takes_what_it_says_otherwise() {
    let mut fx = quiet();
    let built_in = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Fade,
        duration: Duration::from_millis(200),
        curve: Curve::Linear,
        params: None,
    });
    let mut chosen = choice(9, Kind::Open, true);
    if let TransitionChoice::Declared(declared) = &mut chosen {
        *declared.otherwise = built_in.clone();
    }
    fx.show(window(1), &chosen, at_ms(10_000));
    assert_eq!(sample(&mut fx, window(1), at_ms(10_100)).alpha, 0.5);
    // Of another kind: the same.
    fx.declare_effect(fade(
        9,
        &[Kind::Close],
        0.0,
        1.0,
        Motion::Animation(timed(200, Curve::Linear)),
    ));
    fx.show(window(2), &chosen, at_ms(10_100));
    fx.begin_frame(OUT, at_ms(10_200));
    assert_eq!(fx.sample(OUT, window(2), rest(), at_ms(10_200)).alpha, 0.5);
}

/// A CPU meter whose every reading is `step` past the one before.
#[derive(Debug)]
struct Ticking {
    now: Cell<Duration>,
    step: Duration,
}

impl CpuMeter for Ticking {
    fn taken(&self) -> Duration {
        let now = self.now.get() + self.step;
        self.now.set(now);
        now
    }
}

fn ticking(us: u64) -> Rc<Ticking> {
    Rc::new(Ticking {
        now: Cell::new(Duration::ZERO),
        step: Duration::from_micros(us),
    })
}

#[test]
fn the_cpu_watch_stops_a_heavy_effect_once_and_a_new_revision_or_a_reset_brings_it_back() {
    let mut fx = quiet();
    fx.set_cpu_meter(ticking(60));
    let slow = || {
        let mut e = fade(
            1,
            &[Kind::Open],
            0.0,
            1.0,
            Motion::Animation(timed(5000, Curve::Linear)),
        );
        e.fallback = Some(2);
        e
    };
    fx.declare_effect(slow());
    fx.declare_effect(fade(
        2,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(timed(1000, Curve::Linear)),
    ));
    let ((), log) = capture(|| {
        fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
        for i in 1..=40 {
            sample(&mut fx, window(1), at_ms(10_000 + i * 7));
        }
    });
    assert_eq!(log.lines(STOPPED).len(), 1, "{log:?}");
    let stop = fx.cpu_watch().stops();
    assert_eq!(stop.len(), 1);
    assert_eq!(
        (stop[0].declaration.id, stop[0].declaration.revision),
        (1, 1)
    );
    // Its run ended at its end look.
    assert!(sample(&mut fx, window(1), at_ms(10_500)).is_identity());
    assert!(!fx.needs_frame(OUT));
    // A new start takes its fallback (alpha over 1 s, not 5).
    fx.show(window(2), &choice(1, Kind::Open, true), at_ms(11_000));
    fx.begin_frame(OUT, at_ms(11_200));
    let alpha = fx.sample(OUT, window(2), rest(), at_ms(11_200)).alpha;
    assert!((alpha - 0.2).abs() < 1e-9, "{alpha}");
    // A new revision of the same ID runs again.
    let mut next = slow();
    next.revision = 2;
    fx.declare_effect(next);
    fx.show(window(3), &choice(1, Kind::Open, true), at_ms(12_000));
    fx.begin_frame(OUT, at_ms(12_200));
    let alpha = fx.sample(OUT, window(3), rest(), at_ms(12_200)).alpha;
    assert!((alpha - 0.04).abs() < 1e-9, "{alpha}");
    // The reset brings the first revision's stop back too (and its window).
    fx.reset_cpu_watch();
    assert!(fx.cpu_watch().stops().is_empty());
}

#[test]
fn without_a_fallback_a_stopped_effect_starts_at_once() {
    let mut fx = quiet();
    fx.set_cpu_meter(ticking(900));
    fx.declare_effect(fade(
        1,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(timed(5000, Curve::Linear)),
    ));
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    sample(&mut fx, window(1), at_ms(10_007));
    sample(&mut fx, window(1), at_ms(10_014));
    assert_eq!(
        fx.cpu_watch().stops().len(),
        1,
        "one evaluation over the line"
    );
    fx.show(window(2), &choice(1, Kind::Open, true), at_ms(10_020));
    assert!(sample(&mut fx, window(2), at_ms(10_100)).is_identity());
}

#[test]
fn past_the_share_a_window_draws_its_latest_look_and_never_two_frames_running() {
    let mut fx = quiet();
    // Each evaluation takes 30 µs: two fit the 50 µs share, the third does not.
    fx.set_cpu_meter(ticking(30));
    fx.declare_effect(fade(
        1,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(timed(10_000, Curve::Linear)),
    ));
    let ids = [window(1), window(2), window(3)];
    for id in ids {
        fx.show(id, &choice(1, Kind::Open, true), at_ms(10_000));
    }
    let frame = |fx: &mut Fx, ms: u64| -> Vec<f64> {
        let t = at_ms(10_000 + ms);
        fx.begin_frame(OUT, t);
        ids.iter()
            .map(|id| fx.sample(OUT, *id, rest(), t).alpha)
            .collect()
    };
    // The first frame evaluates every window (none has a look yet).
    let first = frame(&mut fx, 100);
    assert!(first[0] > 0.0 && first == [first[0]; 3], "{first:?}");
    // The third is past the share: its latest look.
    let second = frame(&mut fx, 200);
    assert!(second[0] > first[0], "{second:?}");
    assert_eq!(second, [second[0], second[0], first[0]]);
    // It waited a frame: it evaluates now whatever the share.
    let third = frame(&mut fx, 300);
    assert!(third[0] > second[0] && third == [third[0]; 3], "{third:?}");
    assert!(fx.needs_frame(OUT));
}

/// m7-plan 4.4 (E2-sem): a hide whose frame program breaks leaves the window where a hide
/// at once does (not seen) on the very frame it breaks, never its full look for a frame.
#[test]
fn a_hide_that_breaks_is_not_seen_on_the_frame_it_breaks() {
    let mut fx = quiet();
    let mut breaking = constant_look(1, &[f64::NAN], vec![Output::Rotation], 0.0);
    breaking.kinds = vec![Kind::Minimize];
    fx.declare_effect(breaking);
    let id = window(1);
    fx.hide(id, &choice(1, Kind::Minimize, false), at_ms(10_000));
    let t = at_ms(10_050);
    fx.begin_frame(OUT, t);
    if fx.vanishing(id, t) {
        let visual = fx.sample(OUT, id, rest(), t);
        assert_eq!(visual.alpha, 0.0, "{visual:?}");
    }
    assert!(!fx.vanishing(id, at_ms(10_066)));
}

/// m7-plan 4.4 (E2-sem): a change after an effect that broke goes on from where the window
/// is, at its rest: a declared effect starts its channels Fresh, a built-in one from the
/// identity, not from the broken effect's values.
#[test]
fn a_change_after_a_broken_effect_starts_from_the_rest() {
    let built_in = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Fade,
        duration: Duration::from_millis(200),
        curve: Curve::Linear,
        params: None,
    });
    for (index, hide) in [(1, choice(2, Kind::Minimize, false)), (2, built_in)] {
        let mut fx = quiet();
        fx.declare_effect(constant_look(1, &[f64::NAN], vec![Output::Rotation], 0.0));
        fx.declare_effect(fade(
            2,
            &[Kind::Minimize],
            1.0,
            0.0,
            Motion::Animation(timed(200, Curve::Linear)),
        ));
        let id = window(index);
        fx.show(id, &choice(1, Kind::Open, true), at_ms(10_000));
        assert!(
            sample(&mut fx, id, at_ms(10_050)).is_identity(),
            "{index}: broke"
        );
        fx.hide(id, &hide, at_ms(10_050));
        let visual = sample(&mut fx, id, at_ms(10_100));
        assert_eq!(visual.alpha, 0.75, "{index}: {visual:?}");
    }
}

/// m7-plan 4.11 (E2-watch): the outputs pick the windows they draw (`Fx::drawn_bounds`) with
/// the declared effect's look too. That evaluation takes the main thread's time like the
/// frame's: the CPU watch counts it, even on an output that does not draw the window.
#[test]
fn an_evaluation_that_picks_the_outputs_is_counted_by_the_cpu_watch() {
    let mut fx = quiet();
    fx.set_cpu_meter(ticking(60));
    fx.declare_effect(fade(
        1,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(timed(5000, Curve::Linear)),
    ));
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    for i in 1..=40 {
        let t = at_ms(10_000 + i * 7);
        fx.begin_frame(OUT, t);
        // The output picks the window out: it draws it nowhere.
        fx.drawn_bounds(window(1), rest(), &[rest()], t);
    }
    assert_eq!(fx.cpu_watch().stops().len(), 1);
}

/// A window whose left edge goes from 100 to 400 over 10 s.
fn narrowing(id: u32) -> DeclaredEffect {
    effect(
        id,
        &[Kind::Open],
        &[(100.0, 400.0)],
        vec![(
            Channel::User(1),
            Precision::Px,
            Motion::Animation(timed(10_000, Curve::Linear)),
        )],
        vec![Output::DrawnLeft],
    )
}

/// m7-plan 4.11 (E2-watch): a window past the frame's share is picked by the look it draws
/// (its latest), and the share holds for the evaluations that pick the outputs: the frame
/// draws each window once evaluated.
#[test]
fn past_the_share_the_outputs_pick_a_window_by_the_look_it_draws() {
    let mut fx = quiet();
    fx.set_cpu_meter(ticking(30));
    fx.declare_effect(narrowing(1));
    let ids = [window(1), window(2), window(3)];
    for id in ids {
        fx.show(id, &choice(1, Kind::Open, true), at_ms(10_000));
    }
    for ms in [100, 200, 300] {
        let t = at_ms(10_000 + ms);
        fx.begin_frame(OUT, t);
        // As the app draws a frame: every window picked, then the picked ones drawn.
        let picked: Vec<Vec<Rect<f64, GlobalLogical>>> = ids
            .iter()
            .map(|id| fx.drawn_bounds(*id, rest(), &[rest()], t))
            .collect();
        for (id, picked) in ids.iter().zip(picked) {
            let drawn = fx.sample(OUT, *id, rest(), t).drawn;
            assert_eq!(picked.len(), 1);
            let p = picked[0];
            assert!(
                (p.left() - drawn.left()).abs() < 1e-9 && (p.right() - drawn.right()).abs() < 1e-9,
                "{ms} ms, {id:?}: picked {p:?}, drawn {drawn:?}"
            );
        }
    }
}

/// J-6180: sixty windows of a cheap effect (1 µs an evaluation) keep the frame's cut-off
/// engaged, and the CPU watch does not stop the effect for it; one window of a heavy one
/// (60 µs) still is stopped, and so are five of them.
#[test]
fn many_windows_of_a_cheap_effect_are_not_stopped_while_a_heavy_one_still_is() {
    let run = |us: u64, windows: u32| -> usize {
        let mut fx = quiet();
        fx.set_cpu_meter(ticking(us));
        fx.declare_effect(fade(
            1,
            &[Kind::Open],
            0.0,
            1.0,
            Motion::Animation(timed(10_000, Curve::Linear)),
        ));
        for i in 0..windows {
            fx.show(window(i), &choice(1, Kind::Open, true), at_ms(10_000));
        }
        for frame in 1..=200 {
            let t = at_ms(10_000 + frame * 7);
            fx.begin_frame(OUT, t);
            for i in 0..windows {
                fx.sample(OUT, window(i), rest(), t);
            }
        }
        fx.cpu_watch().stops().len()
    };
    assert_eq!(run(1, 60), 0, "cheap windows are cut off, not stopped");
    assert_eq!(run(60, 1), 1, "one heavy window");
    assert_eq!(run(60, 5), 1, "five heavy windows");
}

/// J-6255: whether the CPU watch stops an effect does not fall as its windows grow: one stopped
/// at some number of windows is stopped at every larger number, whatever an evaluation takes;
/// a cheap one is stopped at none (J-6180), one over the share at every one.
#[test]
fn an_effect_stopped_at_some_number_of_windows_is_stopped_at_every_larger_one() {
    let stopped = |us: u64, windows: u32| -> bool {
        let mut fx = quiet();
        fx.set_cpu_meter(ticking(us));
        fx.declare_effect(fade(
            1,
            &[Kind::Open],
            0.0,
            1.0,
            Motion::Animation(timed(10_000, Curve::Linear)),
        ));
        for i in 0..windows {
            fx.show(window(i), &choice(1, Kind::Open, true), at_ms(10_000));
        }
        for frame in 1..=200 {
            let t = at_ms(10_000 + frame * 7);
            fx.begin_frame(OUT, t);
            for i in 0..windows {
                fx.sample(OUT, window(i), rest(), t);
            }
        }
        !fx.cpu_watch().stops().is_empty()
    };
    let counts = [1, 2, 3, 4, 5, 6, 8, 10, 13, 17, 26, 40, 60];
    for us in [1, 2, 3, 5, 6, 7, 9, 13, 17, 20, 25, 30, 40, 49, 51, 60] {
        let at: Vec<bool> = counts.iter().map(|&n| stopped(us, n)).collect();
        let first = at.iter().position(|&s| s);
        assert!(
            first.is_none_or(|first| at[first..].iter().all(|&s| s)),
            "{us} µs a window: stopped at {:?}",
            counts.iter().zip(&at).collect::<Vec<_>>()
        );
    }
    assert!(!stopped(1, 60), "cheap windows are not stopped");
    assert!(stopped(60, 1), "one evaluation over the share");
}

/// J-6180 for the ghosts (E4's PARITY:the default zap of 200 windows closed at once was
/// stopped for the session): sixty ghosts of a cheap close effect (1 µs an evaluation) past the
/// frame's share draw their latest looks (none waits two frames running) and the CPU watch
/// does not stop the effect for them; one ghost of a heavy one (60 µs) still is stopped.
#[test]
fn many_ghosts_of_a_cheap_close_are_not_stopped_while_a_heavy_one_still_is() {
    let run = |us: u64, ghosts: u32| -> (usize, usize) {
        let mut fx = quiet();
        fx.set_cpu_meter(ticking(us));
        fx.declare_effect(fade(
            1,
            &[Kind::Close],
            1.0,
            0.0,
            Motion::Animation(timed(10_000, Curve::Linear)),
        ));
        for i in 0..ghosts {
            fx.show(window(i), &TransitionChoice::AtOnce, at_ms(10_000));
            let ghost = fx
                .close(
                    window(i),
                    Desk::Monitors,
                    rest(),
                    rest(),
                    &choice(1, Kind::Close, false),
                    at_ms(10_000),
                )
                .expect("a ghost");
            fx.give_ghost_image(ghost, Some(()));
        }
        let mut fewest = usize::MAX;
        for frame in 1..=200 {
            let t = at_ms(10_000 + frame * 7);
            fx.begin_frame(OUT, t);
            fewest = fewest.min(fx.ghosts(OUT, Desk::Monitors, &output(), t).len());
        }
        (fx.cpu_watch().stops().len(), fewest)
    };
    assert_eq!(
        run(1, 60),
        (0, 60),
        "cheap ghosts are cut off, drawn, not stopped"
    );
    assert_eq!(run(60, 1).0, 1, "one heavy ghost");
}

/// J-6173 (the orchestrator's choice (b)): a window that moves or resizes while its declared
/// effect runs is followed as the built-ins follow it: the frame's edges are mapped from the
/// rest the effect started at to the rest it has now, its bounds alike, and it ends at its
/// new rest with no jump.
#[test]
fn a_window_resized_mid_effect_is_followed_to_its_new_rest() {
    let moved = Rect::from_edges(300.0, 200.0, 1100.0, 800.0).unwrap();
    let mut fx = quiet();
    // Edges at the start's rest, (100, 50)–(500, 350): the window as it rests.
    fx.declare_effect(constant_look(
        1,
        &[100.0, 50.0, 500.0, 350.0],
        EDGES.to_vec(),
        0.0,
    ));
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    assert_eq!(sample(&mut fx, window(1), at_ms(10_050)).drawn, rest());
    for ms in [60, 100, 150, 199] {
        fx.begin_frame(OUT, at_ms(10_000 + ms));
        let visual = fx.sample(OUT, window(1), moved, at_ms(10_000 + ms));
        assert_eq!(visual.drawn, moved, "{ms}: drawn at the new rest");
        assert!(fx.needs_frame(OUT), "{ms}: still under way");
    }
    fx.begin_frame(OUT, at_ms(10_250));
    let end = fx.sample(OUT, window(1), moved, at_ms(10_250));
    assert_eq!(end, VisualState::identity(moved), "ends at the new rest");
    // Edges inside the start's rest keep their place in it; the bounds follow too.
    let mut fx = quiet();
    fx.declare_effect(constant_look(
        2,
        &[120.0, 60.0, 480.0, 340.0],
        EDGES.to_vec(),
        0.0,
    ));
    fx.declare_effect(constant_look(
        3,
        &[-900.0, -900.0, 4000.0, 4000.0],
        EDGES.to_vec(),
        10.0,
    ));
    fx.show(window(2), &choice(2, Kind::Open, true), at_ms(10_000));
    fx.show(window(3), &choice(3, Kind::Open, true), at_ms(10_000));
    fx.begin_frame(OUT, at_ms(10_050));
    let inside = fx.sample(OUT, window(2), moved, at_ms(10_050));
    assert_eq!(
        inside.drawn,
        Rect::from_edges(340.0, 220.0, 1060.0, 780.0).unwrap()
    );
    let far = fx.sample(OUT, window(3), moved, at_ms(10_050));
    assert_eq!(
        far.drawn,
        Rect::from_edges(280.0, 180.0, 1120.0, 820.0).unwrap(),
        "the hull grown by the reach, mapped"
    );
}

/// The ghost of window 1 closed at `now` as `chosen` says (resting at `rest()`), its image
/// given; `None` if it closed at once.
fn ghost(fx: &mut Fx, chosen: &TransitionChoice, now: MonoTime) -> Option<crate::fx::GhostId> {
    let ghost = fx.close(window(1), Desk::Monitors, rest(), rest(), chosen, now)?;
    fx.give_ghost_image(ghost, Some(()));
    Some(ghost)
}

/// The ghosts the frame for `t` draws, as (drawn, alpha).
fn ghosts_at(fx: &mut Fx, t: MonoTime) -> Vec<(Rect<f64, GlobalLogical>, f64)> {
    fx.begin_frame(OUT, t);
    fx.ghosts(OUT, Desk::Monitors, &output(), t)
        .iter()
        .map(|g| (g.drawn, g.alpha))
        .collect()
}

/// J-6195 (m7-plan 4.4's closing commit): a close whose choice names a declared effect of the
/// kind runs it on the ghost, from the window's look, until its values land; the ghost ends
/// then. A new declaration of its ID, or its forget (a hot reload, a GiveUp), changes nothing
/// of a ghost under way: it holds what the commit started.
#[test]
fn a_declared_close_runs_on_the_ghost_through_a_hot_reload() {
    let mut fx = quiet();
    let linear = |ms| Motion::Animation(timed(ms, Curve::Linear));
    fx.declare_effect(fade(1, &[Kind::Close], 1.0, 0.0, linear(200)));
    ghost(&mut fx, &choice(1, Kind::Close, false), at_ms(10_000)).expect("a ghost");
    let mut next = fade(1, &[Kind::Close], 1.0, 0.0, linear(2000));
    next.revision = 2;
    fx.declare_effect(next);
    let drawn = ghosts_at(&mut fx, at_ms(10_100));
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(drawn[0].0, rest());
    assert!((drawn[0].1 - 0.5).abs() < 1e-9, "{drawn:?}");
    fx.forget_effect(1);
    let drawn = ghosts_at(&mut fx, at_ms(10_150));
    assert!((drawn[0].1 - 0.25).abs() < 1e-9, "{drawn:?}");
    assert!(fx.needs_frame(OUT));
    assert!(ghosts_at(&mut fx, at_ms(10_200)).is_empty(), "landed");
    assert!(
        !fx.needs_frame(OUT),
        "the frame that erased it was the last"
    );
}

/// How the frame for `t` draws each ghost beyond moving, scaling and fading it.
fn ghost_looks(fx: &mut Fx, t: MonoTime) -> Vec<Option<GhostLook>> {
    fx.begin_frame(OUT, t);
    let drawn = fx.ghosts(OUT, Desk::Monitors, &output(), t);
    drawn.into_iter().map(|ghost| ghost.look).collect()
}

/// A close effect of `outputs`, each of a constant value.
fn closing(id: u32, values: &[f64], outputs: Vec<Output>) -> DeclaredEffect {
    let mut effect = constant_look(id, values, outputs, 0.0);
    effect.kinds = vec![Kind::Close];
    effect
}

/// The user's decision of 2026-12-26: a policy's own close effect that squeezes, turns or
/// shades hands the ghost that look whole, at the ghost's alpha, with what its image covers at
/// rest (its shadow reaches past the frame); one that moves, scales and fades alone hands none,
/// and the ghost is drawn over its place as before.
#[test]
fn a_policys_own_close_effect_bends_turns_and_shades_its_ghost() {
    let mut fx = quiet();
    let covers = Rect::from_edges(90.0, 45.0, 512.0, 365.0).expect("a rectangle");
    let mut shaded = closing(4, &[0.5], vec![Output::Alpha]);
    shaded.shader = Some(ShaderParts {
        key: [7; 32],
        params: vec![1.5],
        second: None,
    });
    let mut reads_behind = closing(5, &[0.5], vec![Output::Alpha]);
    reads_behind.shader = Some(ShaderParts {
        key: [8; 32],
        params: Vec::new(),
        second: Some(crate::fx::ShaderSecond::Backdrop),
    });
    fx.declare_effect(closing(
        1,
        &[0.5, 0.25],
        vec![Output::Alpha, Output::Squeeze],
    ));
    fx.declare_effect(closing(
        2,
        &[0.5, 0.3],
        vec![Output::Alpha, Output::Rotation],
    ));
    fx.declare_effect(closing(
        3,
        &[0.5, 120.0],
        vec![Output::Alpha, Output::DrawnLeft],
    ));
    fx.declare_effect(shaded);
    fx.declare_effect(reads_behind);
    // Whether it bends its ghost, and whether the ghost's glasses need masks.
    let mut look_of = |effect: u32, bends: bool, masked: bool| {
        fx.end_ghosts();
        let chosen = choice(effect, Kind::Close, false);
        let ghost = fx.close(
            window(1),
            Desk::Monitors,
            rest(),
            covers,
            &chosen,
            at_ms(10_000),
        );
        let ghost = ghost.expect("a ghost");
        fx.give_ghost_image(ghost, Some(()));
        assert_eq!(fx.bends_ghosts(effect), bends, "effect {effect}");
        assert_eq!(fx.ghost_is_masked(ghost), masked, "the ghost of {effect}");
        let mut looks = ghost_looks(&mut fx, at_ms(10_050));
        assert_eq!(looks.len(), 1, "the ghost of {effect}");
        looks.pop().expect("the ghost")
    };
    let squeezed = look_of(1, true, true).expect("squeezed");
    assert_eq!(squeezed.area, covers);
    assert_eq!(squeezed.visual.rest, rest());
    assert!((squeezed.visual.alpha - 0.5).abs() < 1e-9, "{squeezed:?}");
    assert_eq!(squeezed.visual.squeeze.map(|s| s.t), Some(0.25));
    let turned = look_of(2, false, false).expect("turned");
    assert_eq!(turned.visual.rotation, 0.3);
    assert_eq!(look_of(3, false, false), None, "moved and faded alone");
    let shaded = look_of(4, false, true).expect("shaded");
    assert_eq!(shaded.visual.shader.map(|s| s.key), Some([7; 32]));
    // Nothing is behind a mask to read.
    assert!(look_of(5, false, false).is_some());
}

/// A ghost's look as a frame draws it: a shader without a pipeline is left out, and a mesh's
/// while nothing squeezes the ghost (a squeeze of 0, or none), so that the ghost is drawn as
/// one that only moves, its glasses' blur with it.
#[test]
fn a_ghosts_look_leaves_out_a_shader_its_frame_does_not_draw() {
    use crate::fx::{ShaderDrawn, ShaderLook, Squeeze, VisualState};
    let look = |vertex: Option<koke_render::UserVertex>, squeezed: bool| {
        let drawn = vertex.map(|vertex| ShaderDrawn {
            pipeline: koke_render::UserDrawKey {
                shader: [7; 32],
                vertex,
            },
            values: koke_render::ops::UserValues::packed(&[], &[], vertex).expect("no value"),
        });
        let mut visual = VisualState::identity(rest());
        visual.shader = Some(ShaderLook {
            key: [7; 32],
            effect: 1,
            values: Vec::new(),
            time: 0.0,
            second: None,
            drawn,
        });
        visual.squeeze = squeezed.then(|| Squeeze {
            t: 0.5,
            into: rest(),
        });
        let area = rest();
        GhostLook { visual, area }.resolved()
    };
    use koke_render::UserVertex::{Mesh, Plane};
    assert_eq!(look(None, false), None, "no pipeline");
    assert_eq!(look(Some(Mesh), false), None, "a mesh's on no mesh");
    let shader = |look: Option<GhostLook>| look.expect("a look").visual.shader.is_some();
    assert!(shader(look(Some(Mesh), true)));
    assert!(shader(look(Some(Plane), false)));
    assert!(!shader(look(None, true)), "squeezed without it");
}

/// The default package's close effects declare every output to go on from an interrupted look
/// (J-6170): their ghosts are only moved, scaled and faded, as the built-ins' they stand for.
#[test]
fn the_default_packages_close_effects_never_bend_their_ghost() {
    let mut fx = quiet();
    let bend = closing(1, &[0.5, 0.25], vec![Output::Alpha, Output::Squeeze]);
    fx.declare_effect(bend.standing_for(EffectKind::Zap));
    let ghost = ghost(&mut fx, &choice(1, Kind::Close, false), at_ms(10_000));
    let ghost = ghost.expect("a ghost");
    assert!(!fx.bends_ghosts(1) && !fx.ghost_is_masked(ghost));
    assert_eq!(ghost_looks(&mut fx, at_ms(10_050)), [None]);
}

/// A ghost squeezed into a target on another output than its window's shows there too: what
/// its mesh reaches picks the outputs that draw it, not its place alone.
#[test]
fn a_ghost_squeezed_onto_another_output_is_drawn_there() {
    let mut fx = quiet();
    fx.declare_effect(closing(
        1,
        &[1.0, 0.25],
        vec![Output::Alpha, Output::Squeeze],
    ));
    fx.declare_effect(closing(2, &[1.0], vec![Output::Alpha]));
    let away = Rect::from_edges(2500.0, 50.0, 2900.0, 350.0).expect("a rectangle");
    for (effect, drawn) in [(1, 1), (2, 0)] {
        fx.end_ghosts();
        let chosen = choice(effect, Kind::Close, false);
        let ghost = fx.close(
            window(1),
            Desk::Monitors,
            away,
            away,
            &chosen,
            at_ms(10_000),
        );
        fx.give_ghost_image(ghost.expect("a ghost"), Some(()));
        assert_eq!(ghost_looks(&mut fx, at_ms(10_050)).len(), drawn, "{effect}");
    }
}

/// A ghost that turns as it is squeezed is drawn on every output its mesh crosses on the way:
/// its rows leave the window's place and the target's alike, as far as the turn takes them.
#[test]
fn a_ghost_squeezed_as_it_turns_is_drawn_on_the_output_it_crosses() {
    let rect = |l, t, r, b| Rect::from_edges(l, t, r, b).expect("a rectangle");
    let (left, right) = (
        rect(0.0, 0.0, 600.0, 1600.0),
        rect(600.0, 0.0, 1200.0, 1600.0),
    );
    let window_rest = rect(250.0, 100.0, 350.0, 200.0);
    let mut fx = quiet();
    fx.declare_effect(closing(
        1,
        &[1.0, 0.25, std::f64::consts::FRAC_PI_4],
        vec![Output::Alpha, Output::Squeeze, Output::Rotation],
    ));
    let mut chosen = choice(1, Kind::Close, false);
    let TransitionChoice::Declared(declared) = &mut chosen else {
        unreachable!("a declared choice");
    };
    let context = StartContext::new(Kind::Close, false, window_rest, left);
    declared.context = Some(Box::new(context));
    let ghost = fx.close(
        window(1),
        Desk::Monitors,
        window_rest,
        window_rest,
        &chosen,
        at_ms(10_000),
    );
    fx.give_ghost_image(ghost.expect("a ghost"), Some(()));
    let t = at_ms(10_050);
    fx.begin_frame(OUT, t);
    let look = fx
        .ghosts(OUT, Desk::Monitors, &left, t)
        .pop()
        .expect("a ghost")
        .look;
    let squeeze = look.expect("its look").visual.squeeze.expect("a squeeze");
    assert_eq!((squeeze.into.left(), squeeze.into.top()), (300.0, 1600.0));
    assert_eq!(
        fx.ghosts(OutputId(2), Desk::Monitors, &right, t).len(),
        1,
        "it crosses it"
    );
}

/// m7-plan 4.9 (F's hot reload scenarios): an open whose choice names a declared effect runs
/// the revision fx had as it started until its values land; a new declaration of its ID, or
/// its forget (a saving hot reload, a GiveUp), changes nothing of the opening under way. The
/// next open runs the new revision.
#[test]
fn a_declared_open_runs_on_its_revision_through_a_hot_reload() {
    use crate::fx::Started;

    let mut fx = quiet();
    let linear = |ms| Motion::Animation(timed(ms, Curve::Linear));
    fx.declare_effect(fade(1, &[Kind::Open], 0.0, 1.0, linear(200)));
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    let mut next = fade(1, &[Kind::Open], 0.0, 1.0, linear(2000));
    next.revision = 2;
    fx.declare_effect(next);
    assert_eq!(
        fx.started(window(1)),
        Started::Declared {
            effect: 1,
            revision: 1
        }
    );
    let alpha = sample(&mut fx, window(1), at_ms(10_100)).alpha;
    assert!((alpha - 0.5).abs() < 1e-9, "{alpha}");

    fx.show(window(2), &choice(1, Kind::Open, true), at_ms(10_100));
    assert_eq!(
        fx.started(window(2)),
        Started::Declared {
            effect: 1,
            revision: 2
        }
    );

    fx.forget_effect(1);
    let alpha = sample(&mut fx, window(1), at_ms(10_150)).alpha;
    assert!(
        (alpha - 0.75).abs() < 1e-9,
        "forgotten, it goes on: {alpha}"
    );
    let alpha = fx.sample(OUT, window(2), rest(), at_ms(10_150)).alpha;
    assert!((alpha - 0.025).abs() < 1e-9, "the new revision: {alpha}");
    assert_eq!(
        sample(&mut fx, window(1), at_ms(10_200)),
        VisualState::identity(rest()),
        "landed"
    );
}

/// A close that names a declared effect fx does not have (or not of the close's kind) takes
/// the built-in effect frozen beside it; a declaration the CPU watch stopped ends its ghost.
#[test]
fn a_declared_close_falls_back_to_its_frozen_built_in_and_a_stop_ends_its_ghost() {
    let mut fx = quiet();
    fx.declare_effect(fade(
        2,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(timed(200, Curve::Linear)),
    ));
    let built_in = TransitionChoice::Animate(TransitionSpec {
        effect: crate::fx::EffectKind::Fade,
        duration: Duration::from_millis(400),
        curve: Curve::Linear,
        params: None,
    });
    for named in [9, 2] {
        let mut chosen = choice(named, Kind::Close, false);
        if let TransitionChoice::Declared(declared) = &mut chosen {
            *declared.otherwise = built_in.clone();
        }
        let mut fx = quiet();
        fx.declare_effect(fade(
            2,
            &[Kind::Open],
            0.0,
            1.0,
            Motion::Animation(timed(200, Curve::Linear)),
        ));
        ghost(&mut fx, &chosen, at_ms(10_000)).expect("the built-in's ghost");
        let drawn = ghosts_at(&mut fx, at_ms(10_100));
        assert!((drawn[0].1 - 0.75).abs() < 1e-9, "{named}: {drawn:?}");
    }
    fx.set_cpu_meter(ticking(900));
    fx.declare_effect(fade(
        3,
        &[Kind::Close],
        1.0,
        0.0,
        Motion::Animation(timed(5000, Curve::Linear)),
    ));
    ghost(&mut fx, &choice(3, Kind::Close, false), at_ms(10_000)).expect("a ghost");
    ghosts_at(&mut fx, at_ms(10_007));
    ghosts_at(&mut fx, at_ms(10_014));
    assert_eq!(
        fx.cpu_watch().stops().len(),
        1,
        "one evaluation over the line"
    );
    assert!(
        ghosts_at(&mut fx, at_ms(10_021)).is_empty(),
        "its ghost ended"
    );
}

/// A declared state effect: one value from 0 to 1 over `ms` linearly, the window drawn from
/// its old rectangle (`OLD_*`) to its rest (`REST_*`) as the value goes, which is the mix.
fn state_effect(id: u32, ms: u32) -> DeclaredEffect {
    use super::start::StartSymbol as S;
    let mut start = Kir::new(10, 8);
    let (zero, one) = (start.constant(0.0), start.constant(1.0));
    let inputs: Vec<u16> = (0..8).map(|i| start.input(i)).collect();
    for (slot, register) in [zero, one].into_iter().chain(inputs).enumerate() {
        start.store(slot as u16, register);
    }
    let mut frame = Kir::new(5, 9);
    let p = frame.input(0);
    let old: Vec<u16> = (1..=4).map(|i| frame.input(i)).collect();
    let new: Vec<u16> = (5..=8).map(|i| frame.input(i)).collect();
    let edges: Vec<u16> = old
        .iter()
        .zip(&new)
        .map(|(&o, &n)| {
            let d = frame.sub(n, o);
            let k = frame.mul(d, p);
            frame.add(o, k)
        })
        .collect();
    for (slot, register) in edges.into_iter().chain([p]).enumerate() {
        frame.store(slot as u16, register);
    }
    let symbols = [
        S::OldLeft,
        S::OldTop,
        S::OldRight,
        S::OldBottom,
        S::RestLeft,
        S::RestTop,
        S::RestRight,
        S::RestBottom,
    ];
    DeclaredEffect::compile(
        id,
        1,
        EffectParts {
            kinds: vec![Kind::State],
            atoms: Vec::new(),
            cases: vec![CaseParts {
                mask: 0,
                start: ProgramParts {
                    code: start.bytes("start"),
                    inputs: symbols.into_iter().map(Source::Start).collect(),
                },
                values: vec![value(
                    Channel::User(1),
                    Precision::Fraction,
                    0,
                    1,
                    Motion::Animation(timed(ms, Curve::Linear)),
                )],
                frame: ProgramParts {
                    code: frame.bytes("frame"),
                    inputs: std::iter::once(Source::Driven(0))
                        .chain((2..=9).map(Source::StartOutput))
                        .collect(),
                },
                outputs: vec![
                    Output::DrawnLeft,
                    Output::DrawnTop,
                    Output::DrawnRight,
                    Output::DrawnBottom,
                    Output::Crossfade,
                ],
            }],
            reach: 0.0,
            fallback: None,
            bindings: Vec::new(),
            shader: None,
        },
    )
    .expect("the state effect compiles")
}

/// m7-plan 4.4's STATE through crossfade's seam (E4): a size state's change that names a
/// declared state effect waits for the window's transaction as grid's crossfade does, then
/// runs the effect from the old rectangle to the new rest, which gives the mix, the old
/// contents' image kept while it runs; it ends at the new rest. One fx does not have runs
/// the built-in crossfade the choice says without it.
#[test]
fn a_declared_state_effect_runs_through_the_crossfade_seam() {
    let new = Rect::from_edges(0.0, 0.0, 960.0, 1080.0).unwrap();
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let crossfade = |ms| {
        TransitionChoice::Animate(TransitionSpec {
            effect: EffectKind::Crossfade,
            duration: Duration::from_millis(ms),
            curve: Curve::Linear,
            params: None,
        })
    };
    for (named, ms) in [(6, 300), (9, 600)] {
        let mut fx = quiet();
        fx.declare_effect(state_effect(6, 300));
        let TransitionChoice::Declared(mut declared) = choice(named, Kind::State, true) else {
            unreachable!("a declared choice");
        };
        *declared.otherwise = crossfade(600);
        let id = fx
            .seed_declared_crossfade(window(1), rest(), &declared, at_ms(10_000))
            .expect("seeded");
        fx.give_crossfade_image(id, Some(()));
        assert!(
            sample(&mut fx, window(1), at_ms(10_016)).is_identity(),
            "waits"
        );
        fx.start_crossfade(window(1), new, at_ms(10_040));
        let t = at_ms(10_040 + 150);
        fx.begin_frame(OUT, t);
        let half = fx.sample(OUT, window(1), new, t);
        let k = 150.0 / ms as f64;
        assert_eq!(half.crossfade, Some(k), "{named}: {half:?}");
        let r = rest();
        for (got, want) in [
            (half.drawn.left(), lerp(r.left(), new.left(), k)),
            (half.drawn.top(), lerp(r.top(), new.top(), k)),
            (half.drawn.right(), lerp(r.right(), new.right(), k)),
            (half.drawn.bottom(), lerp(r.bottom(), new.bottom(), k)),
        ] {
            assert!((got - want).abs() < 1e-9, "{named}: {half:?}");
        }
        assert!(
            fx.crossfade_image(window(1)).is_some(),
            "{named}: the old contents"
        );
        let end = at_ms(10_040 + ms + 20);
        fx.begin_frame(OUT, end);
        assert_eq!(
            fx.sample(OUT, window(1), new, end),
            VisualState::identity(new)
        );
        for later in (ms + 40..ms + 600).step_by(16) {
            fx.begin_frame(OUT, at_ms(10_040 + later));
        }
        assert!(fx.crossfade_image(window(1)).is_none(), "{named}: let go");
    }
}

/// A declared state effect ends as grid's crossfade does when the window goes elsewhere at
/// once (a snap, a change kokeWM makes on its own: with its transaction), when the user takes
/// it in hand (at once, under the pointer), when its image goes, and when a built-in
/// crossfade takes its place (it does not come back once that one ended).
#[test]
fn a_declared_state_effect_ends_where_grids_crossfade_would() {
    let new = Rect::from_edges(0.0, 0.0, 960.0, 1080.0).unwrap();
    let snapped = Rect::from_edges(960.0, 0.0, 1920.0, 1080.0).unwrap();
    let under_way = || {
        let mut fx = quiet();
        fx.declare_effect(state_effect(6, 300));
        let TransitionChoice::Declared(declared) = choice(6, Kind::State, true) else {
            unreachable!("a declared choice");
        };
        let id = fx
            .seed_declared_crossfade(window(1), rest(), &declared, at_ms(10_000))
            .expect("seeded");
        fx.give_crossfade_image(id, Some(()));
        fx.start_crossfade(window(1), new, at_ms(10_040));
        let t = at_ms(10_100);
        fx.begin_frame(OUT, t);
        assert_ne!(fx.sample(OUT, window(1), new, t).drawn, new, "under way");
        fx
    };
    let at_rest = |fx: &mut Fx, rest: Rect<f64, GlobalLogical>, ms: u64| {
        let t = at_ms(ms);
        fx.begin_frame(OUT, t);
        fx.sample(OUT, window(1), rest, t)
    };

    let mut fx = under_way();
    fx.place_at_once(window(1), at_ms(10_120));
    fx.start_crossfade(window(1), snapped, at_ms(10_130));
    assert_eq!(
        at_rest(&mut fx, snapped, 10_150),
        VisualState::identity(snapped),
        "a snap goes at once"
    );

    let mut fx = under_way();
    fx.end_crossfade(window(1), at_ms(10_120));
    assert_eq!(
        at_rest(&mut fx, new, 10_150),
        VisualState::identity(new),
        "the user's grab"
    );

    // The image goes (a lock, a device loss; a dropped copy): at its rest at once, as grid's
    // crossfade ends then (E4's parity).
    let mut fx = under_way();
    fx.end_images();
    assert_eq!(
        at_rest(&mut fx, new, 10_150),
        VisualState::identity(new),
        "the lock or the loss"
    );
    let mut fx = under_way();
    fx.lose_images(|_| true);
    assert_eq!(
        at_rest(&mut fx, new, 10_150),
        VisualState::identity(new),
        "a dropped copy"
    );

    let mut fx = under_way();
    let spec = TransitionSpec {
        effect: EffectKind::Crossfade,
        duration: Duration::from_millis(100),
        curve: Curve::Linear,
        params: None,
    };
    let id = fx
        .seed_crossfade(window(1), new, &spec, at_ms(10_120))
        .expect("seeded");
    fx.give_crossfade_image(id, Some(()));
    fx.start_crossfade(window(1), rest(), at_ms(10_130));
    assert_eq!(
        at_rest(&mut fx, rest(), 10_260),
        VisualState::identity(rest()),
        "the built-in crossfade ended"
    );
}

/// CX4-2: a window past the frame's share whose rest moved since its latest look is drawn
/// at its rest now, not one frame at the old one: a kept look of another rest is no look to
/// keep (it evaluates whatever the share), and the outputs pick it by the same look.
#[test]
fn past_the_share_a_window_moved_since_its_latest_look_is_drawn_at_its_rest_now() {
    let moved = Rect::from_edges(300.0, 200.0, 1100.0, 800.0).unwrap();
    let mut fx = quiet();
    // Each evaluation takes 60 µs: the first window's alone is past the 50 µs share.
    fx.set_cpu_meter(ticking(60));
    fx.declare_effect(narrowing(1));
    let (heavy, moving) = (window(1), window(2));
    for id in [heavy, moving] {
        fx.show(id, &choice(1, Kind::Open, true), at_ms(10_000));
    }
    // The first frame evaluates both (neither has a look yet).
    fx.begin_frame(OUT, at_ms(10_100));
    fx.sample(OUT, heavy, rest(), at_ms(10_100));
    assert_eq!(fx.sample(OUT, moving, rest(), at_ms(10_100)).rest, rest());
    // The next frame: the heavy one takes the share, the other moved meanwhile.
    let t = at_ms(10_200);
    fx.begin_frame(OUT, t);
    fx.sample(OUT, heavy, rest(), t);
    let picked = fx.drawn_bounds(moving, moved, &[moved], t);
    let visual = fx.sample(OUT, moving, moved, t);
    assert_eq!(visual.rest, moved, "{visual:?}");
    assert_eq!(visual.drawn.right(), moved.right(), "{visual:?}");
    assert_eq!(visual.drawn.bottom(), moved.bottom(), "{visual:?}");
    assert!(visual.drawn.left() > moved.left(), "{visual:?}");
    assert_eq!(picked.len(), 1);
    let p = picked[0];
    assert!(
        (p.left() - visual.drawn.left()).abs() < 1e-9
            && (p.right() - visual.drawn.right()).abs() < 1e-9
            && (p.top() - visual.drawn.top()).abs() < 1e-9,
        "picked {p:?}, drawn {:?}",
        visual.drawn
    );
}

/// CX4-4: `kokectl effects reset` (or a reload) right after an evaluation over the line, but
/// before the next frame hands that frame's costs to the CPU watch, does not stop the
/// declaration again: the reset forgets the costs not yet handed over too.
#[test]
fn a_reset_forgets_the_costs_not_yet_handed_to_the_cpu_watch() {
    let mut fx = quiet();
    fx.set_cpu_meter(ticking(900));
    fx.declare_effect(fade(
        1,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(timed(5000, Curve::Linear)),
    ));
    // Its start alone takes 900 µs, over the whole loop's line.
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    fx.reset_cpu_watch();
    fx.begin_frame(OUT, at_ms(10_007));
    assert!(
        fx.cpu_watch().stops().is_empty(),
        "{:?}",
        fx.cpu_watch().stops()
    );
    assert!(fx.cpu_watch().windows().is_empty());
}

/// AU-1: a default package's effect the CPU watch stopped, with no fallback of its own, starts
/// as the built-in it stands for (what the rules chose without it, as for an effect fx cannot
/// run), not at once; a user's effect stopped so starts at once.
#[test]
fn a_stopped_default_effect_starts_as_the_built_in_it_stands_for() {
    let built_in = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Fade,
        duration: Duration::from_millis(200),
        curve: Curve::Linear,
        params: None,
    });
    for (default, alpha) in [(true, 0.5), (false, 1.0)] {
        let mut fx = quiet();
        fx.set_cpu_meter(ticking(900));
        let effect = fade(
            1,
            &[Kind::Open],
            0.0,
            1.0,
            Motion::Animation(timed(5000, Curve::Linear)),
        );
        fx.declare_effect(if default {
            effect.standing_for(EffectKind::Fade)
        } else {
            effect
        });
        let mut chosen = choice(1, Kind::Open, true);
        if let TransitionChoice::Declared(declared) = &mut chosen {
            *declared.otherwise = built_in.clone();
        }
        fx.show(window(1), &chosen, at_ms(10_000));
        sample(&mut fx, window(1), at_ms(10_007));
        sample(&mut fx, window(1), at_ms(10_014));
        assert_eq!(fx.cpu_watch().stops().len(), 1, "{default}: stopped");
        // The app asks it before it gives a change a declared choice (a group switch: before
        // the wall): a stopped default effect's change is the built-in's.
        assert_eq!(fx.runs_declared(1, Kind::Open), !default);
        fx.show(window(2), &chosen, at_ms(10_100));
        let visual = sample(&mut fx, window(2), at_ms(10_200));
        assert_eq!(visual.alpha, alpha, "{default}: {visual:?}");
    }
}

/// A11: a start whose context says the effect's user shader cannot draw (`shaders_off`)
/// starts its fallback (alpha over 1 s, not 5) for the whole run; with no fallback, or one
/// whose shader cannot draw either, the change is at once (a default effect too: never the
/// built-in it stands for). An empty `shaders_off` starts the effect itself.
#[test]
fn a_start_whose_shader_cannot_draw_runs_its_fallback_or_none() {
    let shaded = |id: u32, fallback: Option<u32>| {
        let mut e = fade(
            id,
            &[Kind::Open],
            0.0,
            1.0,
            Motion::Animation(timed(5000, Curve::Linear)),
        );
        e.fallback = fallback;
        e.shader = Some(ShaderParts {
            key: [9; 32],
            params: Vec::new(),
            second: None,
        });
        e
    };
    let off = |effect: u32, ids: &[u32]| {
        let mut chosen = choice(effect, Kind::Open, true);
        if let TransitionChoice::Declared(declared) = &mut chosen {
            let context = declared.context.as_deref_mut().expect("a context");
            context.shaders_off = ids.iter().copied().collect();
        }
        chosen
    };
    let mut fx = quiet();
    fx.declare_effect(shaded(1, Some(2)));
    fx.declare_effect(fade(
        2,
        &[Kind::Open],
        0.0,
        1.0,
        Motion::Animation(timed(1000, Curve::Linear)),
    ));
    fx.show(window(1), &off(1, &[1]), at_ms(10_000));
    fx.show(window(2), &off(1, &[]), at_ms(10_000));
    for ms in [100, 200, 300] {
        let t = at_ms(10_000 + ms);
        fx.begin_frame(OUT, t);
        let fallback = fx.sample(OUT, window(1), rest(), t).alpha;
        let shaded = fx.sample(OUT, window(2), rest(), t).alpha;
        let ms = ms as f64;
        assert!(
            (fallback - ms / 1000.0).abs() < 1e-9,
            "the fallback: {fallback}"
        );
        assert!((shaded - ms / 5000.0).abs() < 1e-9, "the effect: {shaded}");
    }
    assert_eq!(
        fx.running_shader_keys(),
        [(1, [9; 32])].into(),
        "the effect's"
    );
    assert!(fx.starts_declared(1, Kind::Open, &[1].into()));

    for (fallback, ids) in [(None, &[1][..]), (Some(3), &[1, 3][..])] {
        let mut fx = quiet();
        fx.declare_effect(shaded(1, fallback).standing_for(EffectKind::Fade));
        fx.declare_effect(shaded(3, None));
        let mut chosen = off(1, ids);
        if let TransitionChoice::Declared(declared) = &mut chosen {
            *declared.otherwise = TransitionChoice::Animate(TransitionSpec {
                effect: EffectKind::Fade,
                duration: Duration::from_millis(200),
                curve: Curve::Linear,
                params: None,
            });
        }
        fx.show(window(1), &chosen, at_ms(10_000));
        assert!(
            sample(&mut fx, window(1), at_ms(10_100)).is_identity(),
            "{fallback:?}: at once"
        );
        assert!(!fx.starts_declared(1, Kind::Open, &ids.iter().copied().collect()));
        assert!(fx.runs_declared(1, Kind::Open), "{fallback:?}");
    }
}
