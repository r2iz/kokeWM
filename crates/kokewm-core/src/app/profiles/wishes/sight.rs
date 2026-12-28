// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether a head shows the desktop, and which ones may if none does: of what the heads show, why
//! they are off, and what the user asked. Being wanted on counts for nothing: KMS may refuse it.

use std::collections::BTreeSet;

use super::OutputWishes;
use crate::app::power::PowerAsk::{self, ExternalOff};
use crate::app::profiles::resolve;
use crate::output::configure::{
    DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity, Power, Shows,
};

/// What there is of the desktop to see.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sight {
    /// A head shows it.
    Shown,
    /// None does, and one will once the idleness or the sleep it is off for ends.
    Returns,
    /// None does, or will by itself.
    Dark,
}

/// Someone put off all the heads that showed the desktop.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct PutOff {
    /// The enabled ones then: those that showed it, their mirrors, a panel under the lid, and any
    /// that could not be lit.
    heads: BTreeSet<HeadIdentity>,
    /// Those of them that showed it, and were put off.
    off: BTreeSet<HeadIdentity>,
    /// It was asked of all at once: nothing is to show the desktop. Otherwise each was put off by
    /// its name, and one that was not may show it: KMS refused it then.
    at_once: bool,
}

impl OutputWishes {
    /// What there is to see of the desktop on `heads`, which show `shown`.
    pub(crate) fn sight(&self, heads: &[Head], shown: &DesiredOutputs) -> Sight {
        let mut sight = if self.kept_off.rest.lasts() {
            Sight::Returns
        } else {
            Sight::Dark
        };
        for head in heads {
            match laid_out(shown, head.id).map(|output| output.power) {
                Some(Power::On) => return Sight::Shown,
                Some(Power::Off) if self.hold(&head.identity).ends_by_itself() => {
                    sight = Sight::Returns;
                }
                _ => {}
            }
        }
        sight
    }

    /// These wishes after `asks`, each of a monitor's power, in order: the reasons each of
    /// `heads`, which show `shown`, is held off after them ([`Self::powered`]). If they put off
    /// all that show the desktop, those stay off. Nothing else is lit for it either if they
    /// `may_be_of_all` heads at once: whoever asks puts off each that there is, or cannot say so.
    /// So do their mirrors, which nobody asks anything, once the closed lid has them show it.
    /// One that is put off by its name leaves the light to the panel under a closed lid, whatever
    /// was asked of that before: nobody sees that it is off for more than the lid.
    pub(crate) fn asked(
        &self,
        asks: &[(HeadIdentity, PowerAsk)],
        heads: &[Head],
        shown: &DesiredOutputs,
        may_be_of_all: bool,
    ) -> Self {
        if !asks.iter().any(|(_, ask)| ask.is_from_outside()) {
            return self.powered_many(asks, heads, shown);
        }
        let is_named = |monitor: &_| asks.contains(&(HeadIdentity::clone(monitor), ExternalOff));
        let mut panels = self.under_the_lid(heads, shown);
        panels.retain(|panel| !is_named(panel));
        let lights_the_panel = !may_be_of_all && !panels.is_empty();
        let only_puts_off = asks.iter().all(|(_, ask)| *ask == ExternalOff);
        let all_off = self.all_put_off(heads).filter(|all| all.at_once);
        if all_off.is_some() && only_puts_off && !may_be_of_all && !lights_the_panel {
            // They are all off as they were.
            return self.powered_many(asks, heads, shown);
        }
        let before = self.put_off_one_by_one(heads, shown);
        let mut asked = before.powered_many(asks, heads, shown);
        // Those that show it, on or off, and those that whoever asks takes to show it: a panel under
        // the lid, or one that could not be lit. Not a mirror, which goes with its source.
        let shows_it =
            |head: &&Head| laid_out(shown, head.id).is_some() || is_named(&head.identity);
        let desktops = heads.iter().filter(shows_it).map(|head| &head.identity);
        let (off, others): (BTreeSet<_>, BTreeSet<_>) = desktops
            .cloned()
            .partition(|monitor| asked.hold(monitor).is_from_outside());
        let puts_off = asks.iter().any(|(_, ask)| *ask == ExternalOff);
        let are_all_off = others.iter().all(|m| asked.hold(m).is_refused());
        if !puts_off || off.is_empty() || !are_all_off {
            return asked;
        }
        if lights_the_panel {
            // Dark all the same as long as the idleness or a sleep lasts.
            let light = |asked: Self, panel| {
                let held = asked.hold(panel).asked(PowerAsk::AlwaysLit);
                asked.with_hold(panel, held.and(asked.kept_off.rest.hold(panel)))
            };
            return panels.iter().fold(asked, light);
        }
        let shown_by = |monitor: &HeadIdentity| {
            let mut heads = heads.iter().filter(|head| head.identity == *monitor);
            heads.any(|head| laid_out(shown, head.id).is_some())
        };
        let off = || off.into_iter().filter(shown_by).collect();
        asked.kept_off.put_off = Some(PutOff {
            heads: asked.enabled(heads),
            // Asked again, it puts off none that showed it.
            off: all_off.map_or_else(off, |all| all.off.clone()),
            at_once: may_be_of_all,
        });
        asked
    }

    /// These wishes once someone asks anew something of `heads`, which show `shown`: if all were
    /// put off at once, each that is off is put off by itself from now on, a mirror as well.
    fn put_off_one_by_one(&self, heads: &[Head], shown: &DesiredOutputs) -> Self {
        let mut wishes = self.clone();
        let Some(put_off) = wishes.kept_off.put_off.take().filter(|all| all.at_once) else {
            return wishes;
        };
        let is_off = |o: &DesiredOutput| o.power == Power::Off;
        let off = (heads.iter()).filter(|head| shown.enabled(head.id).is_some_and(is_off));
        let off = off.map(|head| &head.identity);
        off.filter(|monitor| put_off.heads.contains(monitor))
            .fold(wishes, |wishes, monitor| {
                wishes.powered(monitor, ExternalOff)
            })
    }

    /// The panels of `heads`, which show `shown`, that are off for nothing but the closed lid, or
    /// were as it closed.
    fn under_the_lid(&self, heads: &[Head], shown: &DesiredOutputs) -> BTreeSet<HeadIdentity> {
        let open = self.would_show(heads).into_iter();
        let is_covered = |monitor: &HeadIdentity| {
            let mut heads = heads.iter().filter(|head| head.identity == *monitor);
            let is_dark = heads.any(|head| laid_out(shown, head.id).is_none());
            self.kept_off.covers_panels && monitor.is_built_in() && is_dark
        };
        open.filter(is_covered).collect()
    }

    /// The user opened the lid, to see something: whatever was put off before may be lit. Whether
    /// something was.
    pub(crate) fn forget_put_off(&mut self) -> bool {
        self.kept_off.put_off.take().is_some()
    }

    /// The `heads` show `shown` for now: if one shows the desktop, or they are others than those
    /// someone put all off, that is over for good. Whether it is over by that.
    pub(crate) fn follow_put_off(&mut self, heads: &[Head], shown: &DesiredOutputs) -> bool {
        if !self.kept_off.covers_panels && !self.has_a_resort() {
            self.let_on_the_lit_mirrors(heads, shown);
        }
        if self.sight(heads, shown) == Sight::Shown || self.all_put_off(heads).is_none() {
            return self.forget_put_off();
        }
        let enabled = self.enabled(heads);
        if let Some(put_off) = &mut self.kept_off.put_off {
            // One that goes is another one once it comes back. A mirror that comes is off as its
            // source is.
            put_off.heads.retain(|monitor| enabled.contains(monitor));
            let is_mirror = |head: &&Head| {
                (shown.enabled(head.id)).is_some_and(|o| matches!(o.shows, Shows::Mirror(_)))
            };
            let mirrors = heads.iter().filter(is_mirror);
            put_off
                .heads
                .extend(mirrors.map(|head| head.identity.clone()));
        }
        false
    }

    /// A mirror whose source is on is put off no more itself, should it show the desktop again:
    /// it is on with it, or cannot be lit. Not under a closed lid: it may mirror a panel that is on
    /// for no other reason than that the mirror was put off.
    fn let_on_the_lit_mirrors(&mut self, heads: &[Head], shown: &DesiredOutputs) {
        let is_on = |id| (shown.enabled(id)).is_some_and(|output| output.power == Power::On);
        for head in heads {
            if let Some(Shows::Mirror(source)) = shown.enabled(head.id).map(|output| output.shows)
                && is_on(source)
                && self.hold(&head.identity).is_from_outside()
            {
                *self = self.powered(&head.identity, PowerAsk::AlwaysLit);
            }
        }
    }

    /// How all of `heads` were put off that would show the desktop, until one of those that did
    /// is no longer enabled, or another one comes that can be lit.
    fn all_put_off(&self, heads: &[Head]) -> Option<&PutOff> {
        let put_off = self.kept_off.put_off.as_ref()?;
        let is_no_other = |m: &HeadIdentity| {
            let stays_off = self.is_unlit(heads, m) || self.hold(m).is_from_outside();
            put_off.heads.contains(m) || stays_off
        };
        let are_the_same = self.would_show(heads).iter().all(is_no_other);
        (are_the_same && put_off.off.is_subset(&self.enabled(heads))).then_some(put_off)
    }

    /// Those of `heads` that KMS does not light, though they are `desired` on: they are not
    /// driven, as `shown` says, or it refused to power them on. There is nothing on them to mirror.
    pub(crate) fn unlit(
        &self,
        heads: &[Head],
        desired: &DesiredOutputs,
        shown: &DesiredOutputs,
    ) -> BTreeSet<HeadId> {
        let stays_off = |head: &&Head| self.hold(&head.identity).is_refused();
        let stay_off = heads.iter().filter(stays_off).map(|head| head.id);
        desired.unlit_in(shown).chain(stay_off).collect()
    }

    /// Those of `heads` that KMS refused to power on once the idleness or the sleep they were off
    /// for ended, each with the ask that lets it on: one that waits for it still, and a mirror,
    /// which holds no reason itself, that is `desired` on and `shown` off.
    pub(crate) fn refused_ways_back(
        &self,
        heads: &[Head],
        desired: &DesiredOutputs,
        shown: &DesiredOutputs,
    ) -> Vec<(HeadIdentity, PowerAsk)> {
        let mut asks = Vec::new();
        for head in heads {
            let monitor = &head.identity;
            let Some(output) = shown.enabled(head.id).filter(|o| o.power == Power::Off) else {
                continue;
            };
            let (held, rests) = (self.hold(monitor), self.kept_off.rest.hold(monitor));
            let is_on = |output: &DesiredOutput| output.power == Power::On;
            let goes_with_another = matches!(output.shows, Shows::Mirror(_))
                && desired.enabled(head.id).is_some_and(is_on);
            for end in [PowerAsk::Resume, PowerAsk::Wake] {
                let is_over = held.waits_for(end) && !rests.waits_for(end);
                if held.is_refused() && is_over || goes_with_another && end == PowerAsk::Wake {
                    asks.push((monitor.clone(), end));
                }
            }
        }
        asks
    }

    /// Whether KMS refused to power `monitor` on as it was asked last.
    pub(crate) fn is_refused(&self, monitor: &HeadIdentity) -> bool {
        self.hold(monitor).is_refused()
    }

    /// Whether `monitor` is one of `heads` that is wanted on and could not be lit ([`Self::unlit`]).
    fn is_unlit(&self, heads: &[Head], monitor: &HeadIdentity) -> bool {
        let mut heads = heads.iter().filter(|head| head.identity == *monitor);
        heads.any(|head| self.kept_off.unlit.contains(&head.id))
    }

    /// What the session asks of its monitors: `asked`, and the ways back from what ended. The
    /// idleness ends for every monitor at once, and so does a sleep, wherever a monitor is by then:
    /// one that waits for it would stay dark for a reason nobody undoes. Those KMS refused to let
    /// on are left out, unless someone asks for one: they are asked again as nothing else is
    /// (`app::always_lit`).
    pub(crate) fn asks_of_the_session(
        &self,
        asked: Vec<(HeadIdentity, PowerAsk)>,
        ended: &[PowerAsk],
    ) -> Vec<(HeadIdentity, PowerAsk)> {
        let ends = [PowerAsk::Resume, PowerAsk::Wake].into_iter();
        let ends = ends.filter(|end| ended.contains(end));
        let mut asks: Vec<_> = ends
            .flat_map(|end| self.waiting_for(end).map(move |m| (m.clone(), end)))
            .collect();
        for ask in asked {
            if !asks.contains(&ask) {
                asks.push(ask);
            }
        }
        let wanted_on = asks.iter().filter(|(_, ask)| *ask == PowerAsk::ExplicitOn);
        let wanted_on: BTreeSet<_> = wanted_on.map(|(monitor, _)| monitor.clone()).collect();
        asks.retain(|(monitor, ask)| {
            !ask.is_way_back() || !self.is_refused(monitor) || wanted_on.contains(monitor)
        });
        asks
    }

    /// The monitors that are off though nothing may hold them themselves, if all of `heads` were
    /// put off at once: nothing is to show the desktop.
    pub(super) fn put_off_with_all(&self, heads: &[Head]) -> Option<&BTreeSet<HeadIdentity>> {
        let put_off = self.all_put_off(heads)?;
        put_off.at_once.then_some(&put_off.heads)
    }

    /// Whether the `monitor` KMS refused may be lit in another way than wanted, as none of `heads`
    /// shows the desktop, and the `unlit` ones cannot be lit: not if it stays off with all others.
    pub(crate) fn may_be_lit_otherwise(
        &self,
        heads: &[Head],
        unlit: BTreeSet<HeadId>,
        monitor: &HeadIdentity,
    ) -> bool {
        let mut now = self.clone();
        now.cannot_light(unlit);
        !now.stays_put_off(heads, monitor)
    }

    /// Whether `monitor` is one of those that stay off, as all of `heads` were put off.
    fn stays_put_off(&self, heads: &[Head], monitor: &HeadIdentity) -> bool {
        self.all_put_off(heads).is_some_and(|put_off| {
            let was_there = put_off.heads.contains(monitor);
            (put_off.at_once && was_there) || self.hold(monitor).is_from_outside()
        })
    }

    /// Of `heads`, which show `shown`, those that would show the desktop if they were on, the
    /// laptop's panel first. Not those that are off as the user put them all off, nor one the sleep
    /// holds off.
    pub(crate) fn may_be_let_on(
        &self,
        heads: &[Head],
        shown: &DesiredOutputs,
    ) -> Vec<HeadIdentity> {
        let is_off = |head: &&Head| laid_out(shown, head.id).is_some_and(|o| o.power == Power::Off);
        let off = heads.iter().filter(is_off).map(|head| &head.identity);
        let off = off.filter(|monitor| {
            !self.hold(monitor).is_for_sleep() && !self.stays_put_off(heads, monitor)
        });
        let mut off: Vec<_> = off.cloned().collect();
        off.sort_by_key(|monitor| !monitor.is_built_in());
        off
    }

    /// The monitors of `heads` that would show the desktop, with the lid open or with the panels
    /// it covers off, whether they can be lit or not.
    fn would_show(&self, heads: &[Head]) -> BTreeSet<HeadIdentity> {
        let overrides = self.overrides();
        let open = resolve(heads, &self.saved, &overrides);
        let beside = self.beside_the_panels(heads, &overrides);
        let would = |head: &&Head| {
            [&open, &beside]
                .iter()
                .any(|o| laid_out(o, head.id).is_some())
        };
        let would = heads.iter().filter(would);
        would.map(|head| head.identity.clone()).collect()
    }

    /// The monitors of `heads` that are to be driven with the lid open, whether they can be or not.
    fn enabled(&self, heads: &[Head]) -> BTreeSet<HeadIdentity> {
        let open = resolve(heads, &self.saved, &self.overrides());
        let enabled = heads.iter().filter(|head| open.enabled(head.id).is_some());
        enabled.map(|head| head.identity.clone()).collect()
    }
}

fn laid_out(outputs: &DesiredOutputs, head: HeadId) -> Option<&DesiredOutput> {
    outputs.get(head).filter(|output| output.is_laid_out())
}
