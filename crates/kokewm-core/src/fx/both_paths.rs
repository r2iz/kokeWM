// SPDX-License-Identifier: GPL-3.0-or-later
//! fx's built-in look tests on both paths (J-6280): each runs once as the built-ins draw its
//! changes, and once with the C# default package (the wire fixture `effects-default`, as a
//! stage-4 policy declares it) standing for them, its changes' choices made as the app makes
//! them. A test's fx is a [`Driven`]: its changes (`show`, `hide`, `close`, `seed_crossfade`,
//! `slide`) take the test's built-in choices on the path the test runs on; everything else
//! is fx's own.
//!
//! [`on_both_paths!`] wraps tests: test `name` becomes `name::built_in` and
//! `name::declared`.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::ops::{Deref, DerefMut};

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::MonoTime;

use super::declared::{Kind, StartContext};
use super::{
    CrossfadeId, DeclaredChoice, EffectKind, Fx, GhostId, GroupSwitch, ImageAtRest, Motion,
    TransitionChoice, TransitionSpec, Trigger, slide_step,
};
use crate::input::OutputId;
use crate::wm::{Desk, WindowId};

/// How a test's changes are drawn.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Path {
    /// fx's built-ins.
    BuiltIn,
    /// The default package's effects standing for them.
    Declared,
}

thread_local! {
    static PATH: Cell<Path> = const { Cell::new(Path::BuiltIn) };
}

/// The path the test on this thread runs on.
pub(crate) fn path() -> Path {
    PATH.with(Cell::get)
}

/// Runs `test` on `path`.
pub(crate) fn run_on(path: Path, test: impl FnOnce()) {
    PATH.with(|p| p.set(path));
    test();
}

/// Each test it holds (`fn name() { … }`, with its attributes) runs on both paths, as
/// `name::built_in` and `name::declared`.
macro_rules! on_both_paths {
    ($($(#[$meta:meta])* fn $name:ident() $body:block)*) => {
        $(
            mod $name {
                #[allow(unused_imports)]
                use super::*;

                $(#[$meta])*
                fn built_in() {
                    $crate::fx::both_paths::run_on($crate::fx::both_paths::Path::BuiltIn, || $body);
                }

                $(#[$meta])*
                fn declared() {
                    $crate::fx::both_paths::run_on($crate::fx::both_paths::Path::Declared, || $body);
                }
            }
        )*
    };
}
pub(crate) use on_both_paths;

/// The output the declared path's changes start on, unless a test says (1920 × 1080 at the
/// origin).
fn output() -> Rect<f64, GlobalLogical> {
    Rect::new(
        Point::new(0.0, 0.0),
        Size::new(1920.0, 1080.0).expect("a size"),
    )
    .expect("a rect")
}

/// Where the declared path puts output `output` of `size`: each its own place, `10_000 (n − 1)`
/// px across (the declared slides tell outputs by their rectangles).
fn area_of(output: OutputId, size: Size<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
    let x = 10_000.0 * f64::from(output.0.saturating_sub(1));
    Rect::new(Point::new(x, 0.0), size).expect("an output")
}

/// fx, driven on the path the test runs on.
#[derive(Debug)]
pub(crate) struct Driven<G = ()> {
    fx: Fx<G>,
    /// The default effect standing for each built-in (the declared path only).
    ids: HashMap<EffectKind, u32>,
    /// Where the windows rest as their changes start.
    rest: Rect<f64, GlobalLogical>,
    /// The size of each output a switch slid on (the declared path).
    slid: BTreeMap<OutputId, Size<f64, GlobalLogical>>,
}

impl<G> Deref for Driven<G> {
    type Target = Fx<G>;

    fn deref(&self) -> &Fx<G> {
        &self.fx
    }
}

impl<G> DerefMut for Driven<G> {
    fn deref_mut(&mut self) -> &mut Fx<G> {
        &mut self.fx
    }
}

/// `fx` driven on the test's path (holding the default package on the declared one), its
/// windows resting at `rest` as their changes start.
pub(crate) fn driven<G>(mut fx: Fx<G>, rest: Rect<f64, GlobalLogical>) -> Driven<G> {
    let mut ids = HashMap::new();
    if path() == Path::Declared {
        for effect in crate::app::default_package::fx_effects() {
            ids.insert(effect.stands_for.expect("stands for a built-in"), effect.id);
            fx.declare_effect(effect);
        }
    }
    Driven {
        fx,
        ids,
        rest,
        slid: BTreeMap::new(),
    }
}

impl<G> Driven<G> {
    /// `fx` driven on the built-in path whatever the test's, to hold the other to.
    pub(crate) fn built_in(fx: Fx<G>, rest: Rect<f64, GlobalLogical>) -> Self {
        Self {
            fx,
            ids: HashMap::new(),
            rest,
            slid: BTreeMap::new(),
        }
    }

    /// `choice` on the test's path for a change of window `id` (resting at `rest`) of
    /// `trigger` (`kind`) toward shown or hidden: the default effect standing for its
    /// built-in, if one does, with the context the app gathers.
    fn on_path(
        &self,
        choice: &TransitionChoice,
        trigger: Trigger,
        kind: Kind,
        showing: bool,
        rest: Rect<f64, GlobalLogical>,
    ) -> TransitionChoice {
        let TransitionChoice::Animate(spec) = choice else {
            return choice.clone();
        };
        let standing = match path() {
            Path::BuiltIn => None,
            Path::Declared => crate::app::default_package::stands_in(trigger, spec),
        };
        let Some(effect) = standing.and_then(|kind| self.ids.get(&kind)) else {
            return choice.clone();
        };
        let mut context = StartContext::new(kind, showing, rest, output());
        context.target_hint = spec.squeeze_target();
        TransitionChoice::Declared(DeclaredChoice {
            effect: *effect,
            otherwise: Box::new(choice.clone()),
            timing: Some(spec.clone()),
            context: Some(Box::new(context)),
        })
    }

    /// [`Fx::show`] as an open.
    pub(crate) fn show(&mut self, id: WindowId, choice: &TransitionChoice, now: MonoTime) {
        let choice = self.on_path(choice, Trigger::Open, Kind::Open, true, self.rest);
        self.fx.show(id, &choice, now);
    }

    /// [`Fx::hide`] as a minimize.
    pub(crate) fn hide(&mut self, id: WindowId, choice: &TransitionChoice, now: MonoTime) {
        let choice = self.on_path(choice, Trigger::Minimize, Kind::Minimize, false, self.rest);
        self.fx.hide(id, &choice, now);
    }

    /// [`Fx::close`].
    pub(crate) fn close(
        &mut self,
        id: WindowId,
        frame: Rect<f64, GlobalLogical>,
        area: Rect<f64, GlobalLogical>,
        choice: &TransitionChoice,
        now: MonoTime,
    ) -> Option<GhostId> {
        self.close_on(Desk::Monitors, id, frame, area, choice, now)
    }

    /// [`Self::close`] of a window of `desk`.
    pub(crate) fn close_on(
        &mut self,
        desk: Desk,
        id: WindowId,
        frame: Rect<f64, GlobalLogical>,
        area: Rect<f64, GlobalLogical>,
        choice: &TransitionChoice,
        now: MonoTime,
    ) -> Option<GhostId> {
        let choice = self.on_path(choice, Trigger::Close, Kind::Close, false, frame);
        self.fx
            .close(id, desk, ImageAtRest::of(frame, area), &choice, now)
    }

    /// [`Fx::seed_crossfade`] of a size state.
    pub(crate) fn seed_crossfade(
        &mut self,
        id: WindowId,
        from: Rect<f64, GlobalLogical>,
        spec: &TransitionSpec,
        now: MonoTime,
    ) -> Option<CrossfadeId> {
        let built_in = TransitionChoice::Animate(spec.clone());
        match self.on_path(&built_in, Trigger::State, Kind::State, true, from) {
            TransitionChoice::Declared(choice) => {
                self.fx.seed_declared_crossfade(id, from, &choice, now)
            }
            _ => self.fx.seed_crossfade(id, from, spec, now),
        }
    }

    /// [`Fx::slide`]; on the declared path, the default slide on each window the switch hid
    /// or showed, as `app::windows::group_switch` starts it (on [`area_of`] the output).
    pub(crate) fn slide(&mut self, switch: GroupSwitch, spec: &TransitionSpec, now: MonoTime) {
        if path() == Path::BuiltIn || !self.ids.contains_key(&EffectKind::Slide) {
            self.fx.slide(switch, spec, now);
            return;
        }
        let area = area_of(switch.output, switch.size);
        let step = slide_step(switch.cells, switch.size, Some(spec));
        let built_in = TransitionChoice::Animate(spec.clone());
        let switching = |driven: &Self, showing: bool| {
            let rest = driven.rest;
            let mut choice = driven.on_path(
                &built_in,
                Trigger::GroupSwitch,
                Kind::GroupSwitch,
                showing,
                rest,
            );
            if let TransitionChoice::Declared(declared) = &mut choice
                && let Some(context) = declared.context.as_deref_mut()
            {
                context.output = area;
                context.switch = step;
            }
            choice
        };
        self.fx.end_slide(switch.output, now);
        for &id in &switch.hidden {
            let choice = switching(self, false);
            self.fx.hide(id, &choice, now);
        }
        for &id in &switch.shown {
            let choice = switching(self, true);
            self.fx.show(id, &choice, now);
        }
        for id in self.fx.declared_slides_left(area, now) {
            let choice = switching(self, false);
            self.fx.hide(id, &choice, now);
        }
        for &id in &switch.stays {
            self.fx.end_declared_switch(id, now);
        }
        self.slid.insert(switch.output, switch.size);
    }

    /// [`Fx::end_slide`]; on the declared path, the default slides on the output end too, as
    /// a switch that does not slide ends them (`app::windows::group_switch`).
    pub(crate) fn end_slide(&mut self, output: OutputId, now: MonoTime) {
        self.fx.end_slide(output, now);
        if let Some(&size) = self.slid.get(&output) {
            self.fx.end_declared_slides(area_of(output, size), now);
        }
    }

    /// [`Fx::output_gone`]; on the declared path, its windows leave the default slides on it,
    /// as the window manager moves them to another output (`Fx::detach_slide`).
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.fx.output_gone(output);
        if let (Some(&size), Some(now)) = (self.slid.get(&output), self.fx.sim.now()) {
            self.fx.end_declared_slides(area_of(output, size), now);
        }
    }

    /// When output `output`'s slide started (its last switch), if it slides from its latest
    /// change on: on the declared path, the latest default slide on it.
    pub(crate) fn slide_started(&self, output: OutputId) -> Option<MonoTime> {
        let Some(&size) = self.slid.get(&output).filter(|_| path() == Path::Declared) else {
            return self.fx.slide_started(output);
        };
        let area = area_of(output, size);
        self.fx
            .placed
            .values()
            .filter_map(|timeline| timeline.steps.back())
            .filter(|step| matches!(&step.motion, Motion::Declared(run) if run.output() == area))
            .map(|step| step.effective_at)
            .max()
    }
}
