// SPDX-License-Identifier: GPL-3.0-or-later
//! How opaque the ring around an agent's hotspot is: whole while a button is held, then it
//! fades. A press is never shown late, and a fade ends at once when its pointer goes on.

use std::collections::BTreeMap;

use koke_time::MonoTime;
use koke_ui::animate::{Precision, Transition, Values};

use super::motion::Ease;
use crate::input::OutputId;

pub(super) const WHOLE: u8 = u8::MAX;

type Fade = Transition<Values<1>>;

#[derive(Debug, Default)]
pub(super) struct Rings {
    /// By grant.
    fades: BTreeMap<u64, Fade>,
    /// What each output's latest scene drew. It outlives an interrupted fade, since that
    /// scene still needs another to be cleared.
    drawn: BTreeMap<OutputId, Vec<Fade>>,
}

impl Rings {
    /// `grant`'s button was let go at `now`.
    pub(super) fn release(&mut self, grant: u64, ease: &Ease, now: MonoTime) {
        self.fades.retain(|_, fade| !fade.is_done(now));
        let [whole, gone, still] = [1., 0., 0.].map(|v| Values([v]));
        let animation = ease.animation();
        let fade = Transition::new(&animation, whole, still, gone, now, Precision::Fraction);
        self.fades.insert(grant, fade);
    }

    pub(super) fn interrupt(&mut self, grant: u64) {
        self.fades.remove(&grant);
    }

    pub(super) fn interrupt_all(&mut self) {
        self.fades.clear();
    }

    /// Another scene of output `id` begins, with no ring yet.
    pub(super) fn begin(&mut self, id: OutputId) {
        self.drawn.remove(&id);
    }

    /// The opacity of `grant`'s ring in output `id`'s scene for `target`, which draws it.
    pub(super) fn draw(&mut self, id: OutputId, grant: u64, held: bool, target: MonoTime) -> u8 {
        if held {
            return WHOLE;
        }
        let Some(fade) = self.fades.get(&grant).filter(|f| !f.is_done(target)) else {
            return 0;
        };
        self.drawn.entry(id).or_default().push(fade.clone());
        let Values([part]) = fade.sample(target);
        (part.clamp(0., 1.) * f64::from(WHOLE)).round() as u8
    }

    /// Whether output `id`'s latest scene, drawn for `t`, had a ring that still fades.
    pub(super) fn moves(&self, id: OutputId, t: MonoTime) -> bool {
        (self.drawn.get(&id)).is_some_and(|fades| fades.iter().any(|f| !f.is_done(t)))
    }

    pub(super) fn retain(&mut self, live: impl Fn(OutputId) -> bool) {
        self.drawn.retain(|&id, _| live(id));
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests;
