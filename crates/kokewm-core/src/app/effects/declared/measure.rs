// SPDX-License-Identifier: GPL-3.0-or-later
//! E4's release measurement (not a gate; m7-plan 4.11's effects share of 50 µs a frame): the
//! six default effects, as the C# default package declares them, through `Fx::sample` on the
//! main thread's CPU clock with 1, 20 and 50 windows changing at once (a burst), at 60 Hz:
//! each frame's CPU time for all the windows' looks, the share's own sum (what the CPU watch
//! counts), and whether the watch stopped a default effect. Run in release, alone, under
//! `scripts/capped.sh --mem 4G --timeout 1800`:
//! `cargo test --release -p kokewm-core --lib -- --ignored --exact
//! app::effects::declared::measure::the_default_package_in_bursts --nocapture`. A short run of
//! the same scenario (no thresholds) runs in any build, so that the gates keep it working.

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;

use super::{compile, metered_fx};
use crate::app::ui::ui_clock::{CpuTime as _, ThreadCpu};
use crate::fx::declared::{Kind, StartContext};
use crate::fx::{DeclaredChoice, EffectKind, EffectParams, Fx, TransitionChoice, TransitionSpec};
use crate::input::OutputId;
use crate::wm::WindowId;

const OUT: OutputId = OutputId(1);
const FRAME: Duration = Duration::from_nanos(16_666_667);
/// The frames a burst may take to land: 10 s, far past the longest default effect's 500 ms.
const LANDING: usize = 600;

/// How much of the scenario a run takes.
#[derive(Debug, Clone, Copy)]
struct Plan {
    /// The bursts of each effect and window count.
    rounds: usize,
    /// The window counts.
    windows: &'static [u32],
}

impl Plan {
    /// The short run that runs in any build.
    const SHORT: Self = Self {
        rounds: 1,
        windows: &[1, 4],
    };
    /// The release measurement's.
    const MEASURED: Self = Self {
        rounds: 20,
        windows: &[1, 20, 50],
    };
}

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_millis(ms))
}

fn output() -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(0.0, 0.0), Size::new(1920.0, 1080.0).unwrap()).unwrap()
}

/// Window `i`'s rest: a cascade of 400x300 windows.
fn rest(i: u32) -> Rect<f64, GlobalLogical> {
    let step = f64::from(i % 20) * 32.0;
    Rect::new(Point::new(step, step), Size::new(400.0, 300.0).unwrap()).unwrap()
}

fn spec(effect: EffectKind) -> TransitionSpec {
    let (ms, curve) = match effect {
        EffectKind::Zoom => (400, Curve::wf_circle()),
        EffectKind::Zap => (250, Curve::wf_linear()),
        EffectKind::Squeezimize => (500, Curve::wf_sigmoid()),
        _ => (300, Curve::wf_circle()),
    };
    TransitionSpec {
        effect,
        duration: Duration::from_millis(ms),
        curve,
        params: match effect {
            EffectKind::Squeezimize => Some(EffectParams::Squeezimize {
                target: Some(
                    Rect::new(Point::new(960.0, 1080.0), Size::new(0.0, 0.0).unwrap()).unwrap(),
                ),
            }),
            EffectKind::Slide => Some(EffectParams::Slide { gap_px: 20 }),
            _ => None,
        },
    }
}

/// One burst: `windows` windows change at once by the default effect standing for `effect`,
/// and the frames until they land; each frame's CPU time for all their looks (µs).
fn burst(
    fx: &mut Fx,
    ids: &std::collections::HashMap<EffectKind, u32>,
    effect: EffectKind,
    windows: u32,
    start: MonoTime,
) -> (Vec<f64>, MonoTime) {
    let spec = spec(effect);
    let (kind, showing) = match effect {
        EffectKind::Squeezimize => (Kind::Minimize, false),
        EffectKind::Slide => (Kind::GroupSwitch, true),
        EffectKind::Crossfade => (Kind::State, true),
        _ => (Kind::Open, true),
    };
    let choice = |rest_of: Rect<f64, GlobalLogical>| {
        let mut context = StartContext::new(kind, showing, rest_of, output());
        context.target_hint = spec.squeeze_target();
        if effect == EffectKind::Slide {
            context.switch = crate::fx::slide_step((1, 0), output().size(), Some(&spec));
        }
        DeclaredChoice {
            effect: ids[&effect],
            otherwise: Box::new(TransitionChoice::Animate(spec.clone())),
            timing: Some(spec.clone()),
            context: Some(Box::new(context)),
        }
    };
    for i in 0..windows {
        let id = WindowId::from_parts(i, 0);
        let declared = choice(rest(i));
        match effect {
            EffectKind::Crossfade => {
                let seeded = fx
                    .seed_declared_crossfade(id, rest(i), &declared, start)
                    .expect("seeded");
                fx.give_crossfade_image(seeded, Some(()));
                let to =
                    Rect::new(Point::new(0.0, 0.0), Size::new(960.0, 1080.0).unwrap()).unwrap();
                fx.start_crossfade(id, to, start);
            }
            _ if showing => fx.show(id, &TransitionChoice::Declared(declared), start),
            _ => fx.hide(id, &TransitionChoice::Declared(declared), start),
        }
    }
    assert!(
        fx.declared_runs() == windows as usize || !fx.cpu_watch().stops().is_empty(),
        "{effect:?}: the default package's effect runs, not the built-in it stands for"
    );
    let mut frames = Vec::new();
    let mut t = start;
    loop {
        t = t.checked_add(FRAME).expect("a time");
        fx.begin_frame(OUT, t);
        let before = ThreadCpu.taken();
        for i in 0..windows {
            let id = WindowId::from_parts(i, 0);
            let r = match effect {
                EffectKind::Crossfade => {
                    Rect::new(Point::new(0.0, 0.0), Size::new(960.0, 1080.0).unwrap()).unwrap()
                }
                _ => rest(i),
            };
            std::hint::black_box(fx.sample(OUT, id, r, t));
        }
        frames.push(ThreadCpu.taken().saturating_sub(before).as_secs_f64() * 1e6);
        if !fx.needs_frame(OUT) {
            break;
        }
        assert!(frames.len() < LANDING, "{effect:?}: the burst lands");
    }
    for i in 0..windows {
        fx.forget(WindowId::from_parts(i, 0));
    }
    (frames, t)
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

/// The default package's six effects in `plan`'s bursts, each frame's CPU time printed; the fx
/// they ran on.
fn bursts(plan: Plan) -> Fx {
    let mut fx: Fx = metered_fx();
    let mut ids = std::collections::HashMap::new();
    for declare in super::default_package::declarations() {
        let built_in = declare
            .stands_for
            .and_then(super::super::stand_in::built_in)
            .expect("a default effect");
        let effect = compile(declare.id, 1, declare.body.as_ref().expect("a body")).expect("taken");
        ids.insert(built_in, declare.id.0);
        fx.declare_effect(effect.standing_for(built_in));
    }
    fx.begin_frame(OUT, at(0));
    let mut now = at(1_000);
    println!("effect windows frames median_us p95_us max_us per_window_median_us share_us");
    for effect in [
        EffectKind::Zoom,
        EffectKind::Zap,
        EffectKind::Squeezimize,
        EffectKind::Fade,
        EffectKind::Slide,
        EffectKind::Crossfade,
    ] {
        for &windows in plan.windows {
            let mut all = Vec::new();
            for _ in 0..plan.rounds {
                let (frames, end) = burst(&mut fx, &ids, effect, windows, now);
                all.extend(frames);
                now = end.checked_add(Duration::from_secs(2)).expect("a time");
            }
            all.sort_by(f64::total_cmp);
            let median = quantile(&all, 0.5);
            println!(
                "{effect:?} {windows} {} {median:.1} {:.1} {:.1} {:.2} 50",
                all.len(),
                quantile(&all, 0.95),
                all[all.len() - 1],
                median / f64::from(windows),
            );
        }
    }
    fx
}

#[test]
#[ignore = "E4's release measurement: run alone in release under scripts/capped.sh --mem 4G"]
fn the_default_package_in_bursts() {
    let fx = bursts(Plan::MEASURED);
    let stops = fx.cpu_watch().stops();
    println!("stops {}", stops.len());
    assert!(stops.is_empty(), "the CPU watch stopped {stops:?}");
}

/// In any build: each default effect's bursts run to their landing (no thresholds; the release
/// run measures).
#[test]
fn the_default_package_in_bursts_in_a_short_run() {
    bursts(Plan::SHORT);
}
