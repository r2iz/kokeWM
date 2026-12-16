// SPDX-License-Identifier: GPL-3.0-or-later
//! An open mode's driven values (m7-plan 4.6; CX2-8: J-5496's model, as expo's per-cell
//! lights today): kokeWM holds each value and its velocity and retargets it when its target
//! changes; the items' values are kept by their stable IDs.
//!
//! | Rule | |
//! |---|---|
//! | Fresh | a value with no state yet rests at its first finite target |
//! | retarget | a finite target other than the one it heads for: koke-ui's `Transition::retarget` from the value and velocity at that time |
//! | not finite | a target that is not finite leaves the value heading where it was (a Fresh one waits, reading 0) |
//! | between frames | [`Driven::retarget`] (an input's time, J-6964) moves only a value that has a state: a Fresh one waits for its first frame, so a mode starts its values where its first frame finds them (Alt+Tab opens on its step, not a slide to it) |
//! | items | each item's values go with its ID; an item no longer in the source drops its values, and one that comes back starts Fresh |

use std::collections::BTreeMap;

use koke_time::MonoTime;
use koke_ui::Animation;
use koke_ui::animate::{Precision, Transition};

use super::mode::ItemId;

/// One driven value: none until its first finite target.
#[derive(Clone, Debug, Default)]
pub(crate) struct Driven(Option<Transition<f64>>);

impl Driven {
    /// Heads for `target` (when finite) as `animation` has it from `t`, and gives its value at
    /// `t`.
    pub(crate) fn drive(
        &mut self,
        target: f64,
        animation: &Animation,
        precision: Precision,
        t: MonoTime,
    ) -> f64 {
        if target.is_finite() {
            match &mut self.0 {
                None => self.0 = Some(Transition::still(target)),
                Some(transition) if transition.target().to_bits() != target.to_bits() => {
                    transition.retarget(animation, target, t, precision);
                }
                Some(_) => {}
            }
        }
        self.value(t)
    }

    /// Heads for `target` (when finite) as `animation` has it from `t`, if it has a state;
    /// a Fresh one is left to its first frame (the module's table).
    pub(crate) fn retarget(
        &mut self,
        target: f64,
        animation: &Animation,
        precision: Precision,
        t: MonoTime,
    ) {
        if let Some(transition) = &mut self.0
            && target.is_finite()
            && transition.target().to_bits() != target.to_bits()
        {
            transition.retarget(animation, target, t, precision);
        }
    }

    /// Its value at `t` (0 before its first target).
    pub(crate) fn value(&self, t: MonoTime) -> f64 {
        self.0
            .as_ref()
            .map_or(0.0, |transition| transition.sample(t))
    }

    /// Whether it rests at simulation time `sim_now`.
    pub(crate) fn is_done(&self, sim_now: MonoTime) -> bool {
        self.0.as_ref().is_none_or(|t| t.is_done(sim_now))
    }
}

/// An open mode's driven values: its own, and each item's by its stable ID.
#[derive(Clone, Debug, Default)]
pub(crate) struct DrivenValues {
    pub(crate) mode: Vec<Driven>,
    items: BTreeMap<ItemId, Vec<Driven>>,
}

impl DrivenValues {
    /// Values for `mode` mode values (each item's come as items do).
    pub(crate) fn new(mode: usize) -> Self {
        Self {
            mode: vec![Driven::default(); mode],
            items: BTreeMap::new(),
        }
    }

    /// Item `id`'s values (`count` of them), Fresh if it has none.
    pub(crate) fn item(&mut self, id: ItemId, count: usize) -> &mut [Driven] {
        let values = self.items.entry(id).or_default();
        values.resize_with(count, Driven::default);
        values
    }

    /// Only the items of `present` keep their values.
    pub(crate) fn keep(&mut self, present: &[ItemId]) {
        self.items.retain(|id, _| present.contains(id));
    }

    /// Whether every value rests at simulation time `sim_now`.
    pub(crate) fn is_done(&self, sim_now: MonoTime) -> bool {
        self.mode.iter().all(|v| v.is_done(sim_now))
            && self.items.values().flatten().all(|v| v.is_done(sim_now))
    }
}
