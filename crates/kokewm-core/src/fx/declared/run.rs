// SPDX-License-Identifier: GPL-3.0-or-later
//! A declared effect running on one window: its case, its start outputs, its driven values
//! and its bindings; and its look at a frame's target time.

use std::rc::Rc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Rect};
use koke_ir::{Fault, Solver};
use koke_time::MonoTime;
use koke_ui::animate::{Input, Precision, Reading};
use koke_ui::{Animation, BindingSource, InputComponent};
use thiserror::Error;

use super::channel::{Driven, Segment, Taken};
use super::program::{
    Channel, ConfigTable, DeclaredEffect, FrameSymbol, Kind, LookChannel, Motion, Output, Source,
};
use super::start::StartContext;
use crate::fx::EffectKind;
use crate::fx::look::{ShaderLook, Squeeze, VisualState};

/// Why a declared effect did not start.
#[derive(Clone, Debug, PartialEq, Error)]
pub(crate) enum StartError {
    /// No case for the atoms that hold (the compile checked the table: not seen).
    #[error("no case for the atoms {0:#x}")]
    NoCase(u32),
    /// The start program faulted (a driven value's place not finite).
    #[error("the start program: {0}")]
    Start(Fault),
}

/// A window's look at a time, as its running effect gives it.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "most evaluations give a look: boxing it would only add an allocation a frame"
)]
pub(crate) enum Evaluated {
    /// In motion: this look.
    Look(VisualState),
    /// Every value landed and none is held: the identity (hidden, after a hide).
    Done,
    /// The frame program faulted, or gave edges or values the window cannot be drawn with:
    /// the window is back at its rest at once.
    Broken,
}

/// One declared effect running on one window.
#[derive(Debug)]
pub(crate) struct Run {
    effect: Rc<DeclaredEffect>,
    case: usize,
    started: MonoTime,
    start_outputs: Vec<f64>,
    /// The config.toml values the frame program reads, by its inputs' places (NaN at the
    /// others).
    frame_config: Vec<f64>,
    channels: Vec<Driven>,
    /// The case's value each of the effect's bindings drives.
    bound: Vec<Option<usize>>,
    /// The window's rest when it started: the frame program's edges are of it.
    rest: Rect<f64, GlobalLogical>,
    /// Its rest before a state change (`OLD_*`; the rest itself otherwise).
    old: Rect<f64, GlobalLogical>,
    /// The hull of the rectangles kokeWM holds for the effect, grown by its reach.
    bounds: Rect<f64, GlobalLogical>,
    /// Where a squeeze goes.
    target: Rect<f64, GlobalLogical>,
    /// Whether it took a squeeze over from what it interrupted.
    goes_on_squeezed: bool,
    /// The trigger it started on, and its window's output then.
    kind: Kind,
    output: Rect<f64, GlobalLogical>,
    /// Whether it shows its window, and a group switch's step it started with.
    showing: bool,
    switch: [f64; 2],
    broken: bool,
    /// The look the latest evaluation gave, for a frame that skips the evaluation.
    last: Option<Evaluated>,
}

impl Run {
    /// Starts `effect` from `context` at `now`: the case of the atoms that hold, its start
    /// program once, and its driven values, each Carried from what `taken` gives for its
    /// channel and precision (the transition it interrupts), else Fresh. `squeezed_into`: what
    /// that transition is squeezing the window into, where a squeeze that is Carried goes on to:
    /// its own target goes before it, but as the window closes, which is drawn on from where it
    /// was.
    pub(crate) fn start(
        effect: Rc<DeclaredEffect>,
        context: &StartContext,
        config: &ConfigTable,
        taken: impl Fn(Channel, Precision) -> Option<Taken>,
        squeezed_into: Option<Rect<f64, GlobalLogical>>,
        now: MonoTime,
        solver: &mut Solver,
    ) -> Result<Run, StartError> {
        let holds = effect
            .atoms
            .iter()
            .enumerate()
            .filter(|(_, atom)| context.holds(**atom))
            .fold(0u32, |mask, (i, _)| mask | 1 << i);
        let at = effect.table.case(holds).ok_or(StartError::NoCase(holds))?;
        let case = &effect.cases[at];
        let inputs: Vec<f64> = case
            .start_inputs
            .iter()
            .map(|source| match source {
                Source::Start(symbol) => context.read(*symbol),
                Source::Config(path) => config.number(path),
                // The compile let no other in.
                _ => f64::NAN,
            })
            .collect();
        let mut outs = case.start.new_state();
        solver
            .run(&case.start, case.start_entry, &mut outs, &inputs)
            .map_err(StartError::Start)?;
        let channels = case
            .values
            .iter()
            .map(|v| {
                let (from, velocity, carry) = match taken(v.channel, v.precision) {
                    Some(taken) => (taken.value, taken.velocity, true),
                    None => (outs[v.from], v.velocity.map_or(0.0, |i| outs[i]), false),
                };
                let to = outs[v.to];
                let animated = |animation: &Animation| {
                    Driven::animated(animation, from, velocity, to, now, v.precision, carry)
                };
                match &v.motion {
                    Motion::Animation(animation) => animated(animation),
                    Motion::FromConfig(path) => animated(&config.animation(path)),
                    // The trigger's timing is one segment of its own duration, which may be
                    // longer than koke-ui's timed motion (config.toml's go to 10 s).
                    Motion::FromTrigger(fallback) => match &context.timing {
                        Some(timing) => Driven::segments(
                            &[Segment {
                                delay: Duration::ZERO,
                                duration: timing.duration,
                                to,
                                curve: timing.curve.clone(),
                            }],
                            from,
                            velocity,
                            now,
                            v.precision,
                            carry,
                        ),
                        None => animated(fallback),
                    },
                    Motion::Segments(segments) => {
                        let segments: Vec<Segment> = segments
                            .iter()
                            .map(|s| Segment {
                                delay: s.delay,
                                duration: s.duration,
                                to: outs[s.to],
                                curve: s.curve.clone(),
                            })
                            .collect();
                        Driven::segments(&segments, from, velocity, now, v.precision, carry)
                    }
                }
            })
            .collect();
        let squeeze = (case.values.iter())
            .find(|v| v.channel == Channel::Look(LookChannel::Squeeze))
            .and_then(|v| taken(v.channel, v.precision))
            .filter(|squeeze| squeeze.value != 0.0 || squeeze.velocity != 0.0);
        let squeezed_into = squeezed_into.filter(|_| squeeze.is_some());
        let frame_config = case
            .frame_inputs
            .iter()
            .map(|source| match source {
                Source::Config(path) => config.number(path),
                _ => f64::NAN,
            })
            .collect();
        let bound = effect
            .bindings
            .iter()
            .map(|b| case.values.iter().position(|v| v.channel == b.channel))
            .collect();
        let hull = context.hull();
        let reach = effect.reach;
        let bounds = Rect::from_edges(
            hull.left() - reach,
            hull.top() - reach,
            hull.right() + reach,
            hull.bottom() + reach,
        )
        .unwrap_or(hull);
        Ok(Run {
            case: at,
            started: now,
            start_outputs: outs,
            frame_config,
            channels,
            bound,
            rest: context.rest,
            old: context.old.unwrap_or(context.rest),
            bounds,
            target: match context.kind {
                Kind::Close => squeezed_into,
                _ => squeezed_into.filter(|_| context.target_hint.is_none()),
            }
            .unwrap_or_else(|| context.target()),
            goes_on_squeezed: squeezed_into.is_some(),
            kind: context.kind,
            output: context.output,
            showing: context.showing,
            switch: context.switch,
            broken: false,
            last: None,
            effect,
        })
    }

    /// The declaration it runs.
    pub(crate) fn effect(&self) -> &Rc<DeclaredEffect> {
        &self.effect
    }

    /// Where a squeeze in it goes.
    pub(crate) fn target(&self) -> Rect<f64, GlobalLogical> {
        self.target
    }

    /// Whether it took a squeeze over from the transition it interrupted.
    pub(crate) fn goes_on_squeezed(&self) -> bool {
        self.goes_on_squeezed
    }

    /// Whether it gives where its window is drawn: the edges, a turn or a squeeze.
    fn places(&self) -> bool {
        self.effect.cases[self.case].outputs.iter().any(|output| {
            use Output::*;
            match output {
                DrawnLeft | DrawnTop | DrawnRight | DrawnBottom | Rotation | Squeeze => true,
                Alpha | Crossfade | ShaderParam => false,
            }
        })
    }

    /// Whether it leaves its window (a close's ghost) where it rests, faded or scaled about its
    /// middle there and no more, as is told ahead: by what a policy's own effect declares. The
    /// default package's declare every output (J-6170), and move it by a squeeze alone: one they
    /// go on with, or squeezimize's own, which a ghost is not drawn in.
    pub(crate) fn stays(&self) -> bool {
        match self.effect.stands_for {
            None => !self.places(),
            Some(EffectKind::Squeezimize) if self.kind != Kind::Close => false,
            Some(_) => !self.goes_on_squeezed,
        }
    }

    /// The trigger it started on.
    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    /// Its window's rest when it started (its `REST_*`).
    pub(crate) fn rest(&self) -> Rect<f64, GlobalLogical> {
        self.rest
    }

    /// Its window's rest before a state change (its `OLD_*`).
    pub(crate) fn old(&self) -> Rect<f64, GlobalLogical> {
        self.old
    }

    /// Its window's output when it started.
    pub(crate) fn output(&self) -> Rect<f64, GlobalLogical> {
        self.output
    }

    /// When it started.
    pub(crate) fn started(&self) -> MonoTime {
        self.started
    }

    /// Whether it shows its window (else hides it).
    pub(crate) fn showing(&self) -> bool {
        self.showing
    }

    /// The group switch's step it started with (`SWITCH_DX`, `SWITCH_DY`).
    pub(crate) fn switch(&self) -> [f64; 2] {
        self.switch
    }

    /// Whether it rests at simulation time `sim_now`: every value landed and no binding
    /// holds (a held one never ends).
    pub(crate) fn is_done(&self, sim_now: MonoTime) -> bool {
        self.broken || self.channels.iter().all(|c| c.is_done(sim_now))
    }

    /// The window's look at `t`, its frame resting at `rest`.
    pub(crate) fn evaluate(
        &self,
        rest: Rect<f64, GlobalLogical>,
        t: MonoTime,
        solver: &mut Solver,
    ) -> Evaluated {
        if self.broken {
            return Evaluated::Broken;
        }
        if self.is_done(t) {
            return Evaluated::Done;
        }
        let driven: Vec<f64> = self.channels.iter().map(|c| c.sample(t)).collect();
        self.look(rest, &driven, t, solver)
    }

    /// The look the frame program gives for the driven values `driven` at `t`: its outputs
    /// checked (finite; right ≥ left, bottom ≥ top) and its edges clamped to the bounds.
    fn look(
        &self,
        rest: Rect<f64, GlobalLogical>,
        driven: &[f64],
        t: MonoTime,
        solver: &mut Solver,
    ) -> Evaluated {
        let case = &self.effect.cases[self.case];
        let since = t.saturating_duration_since(self.started).as_secs_f64();
        let (x, y) = (
            self.reading(InputComponent::X, t),
            self.reading(InputComponent::Y, t),
        );
        let inputs: Vec<f64> = case
            .frame_inputs
            .iter()
            .zip(&self.frame_config)
            .map(|(source, config)| match source {
                Source::Frame(FrameSymbol::Time) => since,
                Source::Frame(FrameSymbol::DragX) => x.value,
                Source::Frame(FrameSymbol::DragY) => y.value,
                Source::Frame(FrameSymbol::DragVelocityX) => x.rate,
                Source::Frame(FrameSymbol::DragVelocityY) => y.rate,
                Source::Driven(i) => driven.get(*i).copied().unwrap_or(f64::NAN),
                Source::StartOutput(i) => self.start_outputs[*i],
                Source::Config(_) => *config,
                Source::Start(_) => f64::NAN,
            })
            .collect();
        let mut outs = case.frame.new_state();
        if solver
            .run(&case.frame, case.frame_entry, &mut outs, &inputs)
            .is_err()
        {
            return Evaluated::Broken;
        }
        let mut visual = VisualState::identity(rest);
        let follow = Follow::between(self.rest, rest);
        let mut edges = [rest.left(), rest.top(), rest.right(), rest.bottom()];
        let mut animated = Vec::new();
        for (output, value) in case.outputs.iter().zip(&outs) {
            let value = *value;
            if !value.is_finite() {
                return Evaluated::Broken;
            }
            match output {
                Output::DrawnLeft => edges[0] = follow.x(value),
                Output::DrawnTop => edges[1] = follow.y(value),
                Output::DrawnRight => edges[2] = follow.x(value),
                Output::DrawnBottom => edges[3] = follow.y(value),
                Output::Alpha => visual.alpha = value.clamp(0.0, 1.0),
                Output::Rotation => visual.rotation = value,
                Output::Squeeze if value != 0.0 => {
                    visual.squeeze = Some(Squeeze {
                        into: self.target,
                        t: value.clamp(0.0, 1.0),
                    });
                }
                Output::Squeeze => {}
                Output::Crossfade => visual.crossfade = Some(value.clamp(0.0, 1.0)),
                Output::ShaderParam => animated.push(value as f32),
            }
        }
        visual.shader = self.effect.shader.as_ref().map(|shader| ShaderLook {
            key: shader.key,
            effect: self.effect.id,
            values: shader.params.iter().copied().chain(animated).collect(),
            time: since as f32,
            second: shader.second,
            drawn: None,
        });
        let [left, top, right, bottom] = edges;
        if right < left || bottom < top {
            return Evaluated::Broken;
        }
        let b = follow.rect(self.bounds);
        let within = |v: f64, lo: f64, hi: f64| v.max(lo).min(hi);
        match Rect::from_edges(
            within(left, b.left(), b.right()),
            within(top, b.top(), b.bottom()),
            within(right, b.left(), b.right()),
            within(bottom, b.top(), b.bottom()),
        ) {
            Ok(drawn) => visual.drawn = drawn,
            Err(_) => return Evaluated::Broken,
        }
        Evaluated::Look(visual)
    }

    /// The reading of the first binding of `component`: its channel's value and rate (none:
    /// zero).
    fn reading(&self, component: InputComponent, t: MonoTime) -> Reading {
        self.effect
            .bindings
            .iter()
            .zip(&self.bound)
            .find(|(binding, _)| binding.component == component)
            .and_then(|(_, at)| *at)
            .map_or(Reading::default(), |i| Reading {
                value: self.channels[i].sample(t),
                rate: self.channels[i].velocity(t),
            })
    }

    /// The case it runs, by its place in the declaration.
    #[cfg(test)]
    pub(crate) fn case(&self) -> usize {
        self.case
    }

    /// What its start program gave.
    #[cfg(test)]
    pub(crate) fn start_outputs(&self) -> &[f64] {
        &self.start_outputs
    }

    /// The look its frame program gives for the driven values `driven` at `t` (the tests'
    /// grid of values).
    #[cfg(test)]
    pub(crate) fn evaluate_with(
        &self,
        rest: Rect<f64, GlobalLogical>,
        driven: &[f64],
        t: MonoTime,
        solver: &mut Solver,
    ) -> Evaluated {
        self.look(rest, driven, t, solver)
    }

    /// Whether an evaluation broke it: the window is back at its rest at once, and a change
    /// after it goes on from there, not from its values.
    pub(crate) fn is_broken(&self) -> bool {
        self.broken
    }

    /// The latest evaluation's look, if any (`None` before the first).
    pub(crate) fn last(&self) -> Option<&Evaluated> {
        self.last.as_ref()
    }

    /// Keeps `evaluated` as the latest look; a broken one breaks the run for good.
    pub(crate) fn keep(&mut self, evaluated: Evaluated) {
        self.broken |= evaluated == Evaluated::Broken;
        self.last = Some(evaluated);
    }

    /// Where its value of `channel` with `precision` was at `t`, for an effect that takes
    /// it over.
    pub(crate) fn taken(
        &self,
        channel: Channel,
        precision: Precision,
        t: MonoTime,
    ) -> Option<Taken> {
        let values = &self.effect.cases[self.case].values;
        let i = values
            .iter()
            .position(|v| v.channel == channel && v.precision == precision)?;
        Some(self.channels[i].taken(t))
    }

    /// Its look channel `look` at `t`, whatever its precision, for a built-in transition
    /// that takes it over.
    pub(crate) fn look_channel(&self, look: LookChannel, t: MonoTime) -> Option<Taken> {
        let values = &self.effect.cases[self.case].values;
        let i = values
            .iter()
            .position(|v| v.channel == Channel::Look(look))?;
        Some(self.channels[i].taken(t))
    }

    /// The interaction `source` is at `input`: each binding of it holds its channel at its
    /// reading. Whether one did.
    pub(crate) fn hold(&mut self, source: BindingSource, input: Input) -> bool {
        let effect = Rc::clone(&self.effect);
        let mut held = false;
        for (binding, at) in effect.bindings.iter().zip(&self.bound) {
            let Some(i) = *at else {
                continue;
            };
            if binding.source != source {
                continue;
            }
            let reading = binding
                .component
                .read(source, input, [0.0, 0.0])
                .through(&binding.stages);
            self.channels[i].hold(reading);
            held = true;
        }
        held
    }

    /// The interaction `source` let go at `t` (`cancel`: a lock, the VT left, the grab
    /// taken, the window gone: still): each channel it held returns to its rest value.
    pub(crate) fn release(&mut self, source: BindingSource, t: MonoTime, cancel: bool) {
        let effect = Rc::clone(&self.effect);
        for (binding, at) in effect.bindings.iter().zip(&self.bound) {
            if let Some(i) = *at
                && binding.source == source
            {
                self.channels[i].release(t, cancel);
            }
        }
    }
}

/// How a window that moved or resized while its effect runs is followed (J-6173): the frame
/// program's edges are of the rest the effect started at, `from`, and are drawn as that rest
/// maps to the rest the window has now, `to` (scaled and moved alike), as the built-in looks
/// follow it. The same rest maps each value to itself.
#[derive(Copy, Clone, Debug)]
struct Follow {
    from: Rect<f64, GlobalLogical>,
    to: Rect<f64, GlobalLogical>,
    scale: [f64; 2],
}

impl Follow {
    fn between(from: Rect<f64, GlobalLogical>, to: Rect<f64, GlobalLogical>) -> Self {
        let ratio = |to: f64, from: f64| if from > 0.0 { to / from } else { 1.0 };
        Self {
            from,
            to,
            scale: [
                ratio(to.width(), from.width()),
                ratio(to.height(), from.height()),
            ],
        }
    }

    fn x(&self, x: f64) -> f64 {
        if self.from == self.to {
            return x;
        }
        self.to.left() + (x - self.from.left()) * self.scale[0]
    }

    fn y(&self, y: f64) -> f64 {
        if self.from == self.to {
            return y;
        }
        self.to.top() + (y - self.from.top()) * self.scale[1]
    }

    fn rect(&self, rect: Rect<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
        Rect::from_edges(
            self.x(rect.left()),
            self.y(rect.top()),
            self.x(rect.right()),
            self.y(rect.bottom()),
        )
        .unwrap_or(rect)
    }
}
