// SPDX-License-Identifier: GPL-3.0-or-later
//! The idleness and the machine's sleep while they last, beside the reasons each monitor is off
//! for by itself ([`PowerHold`]): one that comes to show the desktop meanwhile, as another goes, is
//! as dark as that one was, until they end or it is asked on.

use std::collections::BTreeSet;

use super::OutputWishes;
use crate::app::power::{PowerAsk, PowerHold, Resting};
use crate::output::configure::{DesiredOutputs, Head, HeadIdentity, Power};

/// What lasts, each with the monitors that were let on since it began.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Rest {
    idle: Option<BTreeSet<HeadIdentity>>,
    asleep: Option<BTreeSet<HeadIdentity>>,
}

impl Rest {
    pub(super) fn lasts(&self) -> bool {
        self.idle.is_some() || self.asleep.is_some()
    }

    /// Why `monitor` is off for what lasts.
    pub(super) fn hold(&self, monitor: &HeadIdentity) -> PowerHold {
        let is_off =
            |let_on: &Option<BTreeSet<_>>| let_on.as_ref().is_some_and(|on| !on.contains(monitor));
        PowerHold::resting(Resting {
            idle: is_off(&self.idle),
            asleep: is_off(&self.asleep),
        })
    }

    /// `monitor` is `held` off from now on, for what lasts too or not.
    pub(super) fn follow(&mut self, monitor: &HeadIdentity, held: PowerHold) {
        let [idle, asleep] = [&mut self.idle, &mut self.asleep];
        for (let_on, end) in [(idle, PowerAsk::Wake), (asleep, PowerAsk::Resume)] {
            let Some(let_on) = let_on else { continue };
            if held.waits_for(end) {
                let_on.remove(monitor);
            } else {
                let_on.insert(monitor.clone());
            }
        }
    }

    /// Of the monitors that were let on, those that `stay` are so still.
    pub(super) fn retain(&mut self, stay: impl Fn(&HeadIdentity) -> bool) {
        for let_on in [&mut self.idle, &mut self.asleep].into_iter().flatten() {
            let_on.retain(&stay);
        }
    }
}

impl OutputWishes {
    /// What lasts by now is `resting`. If that changed, returns the ways back from what ended:
    /// until one is asked, those of `heads` stay off that are, as they are `shown`.
    pub(crate) fn follow_rest(
        &mut self,
        resting: Resting,
        heads: &[Head],
        shown: &DesiredOutputs,
    ) -> Option<Vec<PowerAsk>> {
        let rest = &self.kept_off.rest;
        let lasted = [rest.idle.is_some(), rest.asleep.is_some()];
        let lasts = [resting.idle, resting.asleep];
        if lasted == lasts {
            return None;
        }
        let is_off = |head: &&Head| {
            let output = shown.get(head.id).filter(|output| output.is_laid_out());
            output.is_some_and(|output| output.power == Power::Off)
        };
        let off = heads.iter().filter(is_off).map(|head| &head.identity);
        let off: Vec<_> = off.map(|m| (m.clone(), self.hold(m))).collect();
        let rest = &mut self.kept_off.rest;
        for (let_on, lasts) in [&mut rest.idle, &mut rest.asleep].into_iter().zip(lasts) {
            *let_on = lasts.then(|| let_on.take().unwrap_or_default());
        }
        for (monitor, held) in &off {
            self.kept_off.holds.insert(monitor.clone(), *held);
        }
        self.kept_off.holds.retain(|_, held| held.is_held());
        let ends = [PowerAsk::Wake, PowerAsk::Resume].into_iter().enumerate();
        let ended = ends.filter(|&(nth, _)| lasted[nth] && !lasts[nth]);
        Some(ended.map(|(_, end)| end).collect())
    }
}
