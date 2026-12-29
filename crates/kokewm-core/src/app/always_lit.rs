// SPDX-License-Identifier: GPL-3.0-or-later
//! One head shows the desktop as long as one can, unless the user put them all off (ADR-049):
//! whatever happened, [`LidAndLight::follow`] looks at what the heads show then, and lights one if
//! none does. It is the only place that decides so. What it looks at and lights is a [`Desk`]: the
//! TTY's heads, or a test's.
//!
//! In this order, until one shows it: a panel that a closed lid covered for the head that did; what
//! is wanted of the heads and not shown, as far as KMS goes; a head that is off, the laptop's panel
//! first. One that is off for the idleness or a sleep will show it once that ends, which will do
//! but for a lid that was just opened.
//!
//! The dark that is left is a state of its own, whatever led to it. The heads KMS refused are asked
//! again as [`Retry`] has it. If it refuses them again, one of them is lit alone, in any mode it
//! takes ([`OutputWishes::resorts`]), made anew if KMS did not power it on. That one stays so until
//! something changes that KMS may go by: then all are tried as they are wanted, and it only if the
//! desk is dark so.

use std::collections::BTreeSet;

use koke_time::MonoTime;

use crate::app::power::PowerAsk;
use crate::app::profiles::{KeptOff, OutputWishes, Resort, Sight};
use crate::output::configure::{DesiredOutputs, Head, HeadId, HeadIdentity};

#[cfg(test)]
pub(crate) mod desk;
mod retry;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod walk;

pub(crate) use retry::Retry;

/// The heads, what is wanted of them, and the ways to light one.
pub(crate) trait Desk {
    fn now(&self) -> MonoTime;
    fn heads(&self) -> &[Head];
    fn wishes(&self) -> &OutputWishes;
    fn wishes_mut(&mut self) -> &mut OutputWishes;
    /// [`OutputWishes::follow_put_off`], as the heads are now.
    fn follow_put_off(&mut self) -> bool;
    /// What the app wants of the heads.
    fn desired(&self) -> &DesiredOutputs;
    fn shown(&self) -> &DesiredOutputs;
    /// When the heads KMS refused are asked again. Whatever has it refuse one says so there.
    fn retry(&mut self) -> &mut Retry;
    /// What the wishes ask of the heads by now.
    fn wanted_now(&mut self) -> DesiredOutputs;
    /// Wants what the wishes ask by now, and configures the heads for it. One that KMS refuses
    /// stays off, or is lit in another way if none shows the desktop
    /// ([`OutputWishes::may_be_lit_otherwise`]).
    fn want_connected(&mut self);
    /// Wants what the wishes ask by now, and configures the heads for it but for those KMS refused
    /// before. If it refuses another one, all stay as they are.
    fn want_what_else_is_lit(&mut self);
    /// Wants `wishes`, and configures the heads for them, `lit` though KMS refused it before: one
    /// it does not power on is made anew. If it refuses one, all stay as they are.
    fn want_alone(&mut self, wishes: OutputWishes, lit: HeadId);
    /// Asks monitors on.
    fn ask_on(&mut self, asks: &[(HeadIdentity, PowerAsk)]);
    /// Whether the heads that are not lit are tried again anyway, as what kept them off passes.
    fn tries_by_itself(&self) -> bool;
}

/// The lid as the backend sees it, and what the configuration has it do.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Lid {
    pub(crate) closed: bool,
    /// It is known to be open, not only not known to be closed.
    pub(crate) open: bool,
    /// Closed, it turns the panel off (`[outputs] panel_off_when_lid_closed`).
    pub(crate) covers: bool,
}

/// How many last resorts are tried in one iteration of the loop: each may be a modeset, and a
/// monitor may offer dozens of modes.
const RESORTS_AT_ONCE: usize = 6;

/// The lid and the heads as they were followed last.
#[derive(Clone, Debug, Default)]
pub(crate) struct LidAndLight {
    closed: bool,
    followed: Option<Followed>,
}

/// All there is to decide by, but for what [`Retry`] is told.
#[derive(Clone, Debug, PartialEq)]
struct Followed {
    desired: DesiredOutputs,
    shown: DesiredOutputs,
    kept_off: KeptOff,
}

impl LidAndLight {
    /// `desk` follows `lid`, and has a head show the desktop. Whether the lid was opened over a
    /// panel it covered: the user is there.
    pub(crate) fn follow(&mut self, desk: &mut impl Desk, lid: Lid) -> bool {
        let opened = std::mem::replace(&mut self.closed, lid.closed) && lid.open && lid.covers;
        let uncovers = opened && !desk.wishes().covered(desk.heads()).is_empty();
        let covers = lid.covers && lid.closed;
        if desk.wishes_mut().cover_panels(covers) {
            tracing::info!(covers, "the lid covers the laptop's panel");
            desk.retry().anew();
        }
        if std::mem::take(&mut desk.retry().is_called) && !desk.retry().is_owed && waits(desk) {
            desk.retry().is_owed = true;
            desk.retry().tried.clear();
        }
        let now = desk.now();
        let retry = desk.retry();
        let (is_new, may_ask) = (std::mem::take(&mut retry.is_new), retry.may_ask(now));
        if !opened && !is_new && !(retry.is_owed && may_ask) && self.is_as_followed(desk) {
            return false;
        }
        let they_may_be_on = opened && desk.wishes_mut().forget_put_off();
        let sight = desk.wishes().sight(desk.heads(), desk.shown());
        let tries_anew = is_new || sight == Sight::Dark && may_ask;
        let resort = tries_anew.then(|| desk.wishes_mut().forget_resort());
        let resort = resort.flatten();
        if resort.is_some() {
            desk.want_connected();
        }
        configure(desk, they_may_be_on);
        let mut light = Light {
            desk,
            at_once: opened,
            may_ask,
            asked: BTreeSet::new(),
        };
        light.follow(resort, sight == Sight::Shown);
        self.followed = Some(Followed {
            desired: desk.desired().clone(),
            shown: desk.shown().clone(),
            kept_off: desk.wishes().kept_off().clone(),
        });
        uncovers
    }

    /// Whether nothing changed that the light depends on. Asked in each iteration of the loop: it
    /// only compares.
    fn is_as_followed(&self, desk: &impl Desk) -> bool {
        self.followed.as_ref().is_some_and(|followed| {
            followed.desired == *desk.desired()
                && followed.shown == *desk.shown()
                && followed.kept_off == *desk.wishes().kept_off()
        })
    }
}

/// Whether an input is to have the heads KMS refused asked again.
fn waits(desk: &impl Desk) -> bool {
    let sight = desk.wishes().sight(desk.heads(), desk.shown());
    sight == Sight::Dark || !refused_ways_back(desk).is_empty()
}

fn refused_ways_back(desk: &impl Desk) -> Vec<(HeadIdentity, PowerAsk)> {
    (desk.wishes()).refused_ways_back(desk.heads(), desk.desired(), desk.shown())
}

/// One look at what a desk shows, and at what KMS refused it.
struct Light<'a, D> {
    desk: &'a mut D,
    /// A head is to show the desktop now, not only once the idleness or the sleep ends.
    at_once: bool,
    /// The heads KMS refused may be asked again.
    may_ask: bool,
    /// Those it was asked to power on: it is not again.
    asked: BTreeSet<HeadIdentity>,
}

impl<D: Desk> Light<'_, D> {
    /// Lets on again what KMS refused to, and lights a head if none shows the desktop. `resort`
    /// was the last until now, and may have been lit so.
    fn follow(&mut self, resort: Option<Resort>, was_lit: bool) {
        let was_refused = self.desk.retry().refused_at.is_some();
        if self.may_ask {
            self.desk.retry().is_owed = false;
            let ways_back = refused_ways_back(self.desk);
            if !ways_back.is_empty() {
                self.desk.ask_on(&ways_back);
                // Another reason may keep one off that KMS was not asked for then.
                let refused = refused_ways_back(self.desk).into_iter();
                self.asked.extend(refused.map(|(monitor, _)| monitor));
                configure(self.desk, false);
            }
        }
        self.light_as_wanted();
        let went_dark = resort.is_some() && was_lit && self.sight() != Sight::Shown;
        if (went_dark || !self.is_there()) && !self.desk.tries_by_itself() {
            self.light_alone(was_refused, resort);
        }
        if self.is_there() {
            self.desk.retry().tried.clear();
        }
    }

    fn sight(&self) -> Sight {
        (self.desk.wishes()).sight(self.desk.heads(), self.desk.shown())
    }

    /// Whether the desktop is there to see, or will be in time.
    fn is_there(&self) -> bool {
        match self.sight() {
            Sight::Shown => true,
            Sight::Returns => !self.at_once,
            Sight::Dark => false,
        }
    }

    /// Lights a head as it is wanted. A refused one may be off once KMS drives it, and one that is
    /// off may be refused: they are tried until nothing comes of it, each let on once.
    fn light_as_wanted(&mut self) {
        for _ in 0..=self.desk.heads().len() {
            if self.is_there() {
                return;
            }
            let desk = &mut *self.desk;
            let before = (desk.shown().clone(), desk.wishes().kept_off().clone());
            if self.may_ask && !desk.tries_by_itself() && lacks_a_desktop(desk) {
                desk.want_connected();
                configure(desk, false);
            }
            for monitor in (self.desk.wishes()).may_be_let_on(self.desk.heads(), self.desk.shown())
            {
                if self.is_there() {
                    return;
                }
                let waits = !self.may_ask && self.desk.wishes().is_refused(&monitor);
                if !waits && self.asked.insert(monitor.clone()) {
                    self.desk.ask_on(&[(monitor, PowerAsk::AlwaysLit)]);
                    configure(self.desk, false);
                }
            }
            if (self.desk.shown(), self.desk.wishes().kept_off()) == (&before.0, &before.1) {
                return;
            }
        }
    }

    /// Lights one of the heads alone, as none can be lit as wanted: the one of `resort`, or once
    /// KMS refused them before (`was_refused`), for what passes is over by the next time.
    fn light_alone(&mut self, was_refused: bool, resort: Option<Resort>) {
        // Only what was lit until now is to be on then.
        let rests = self.is_there();
        let desk = &mut *self.desk;
        let unlit = (desk.wishes()).unlit(desk.heads(), desk.desired(), desk.shown());
        let mut resorts = desk.wishes().resorts(desk.heads(), &unlit);
        let is_first_try = !was_refused && !resorts.is_empty();
        if !self.may_ask {
            desk.retry().is_owed |= !resorts.is_empty();
            return;
        }
        let tried = &desk.retry().tried;
        resorts.retain(|resort| !tried.iter().flatten().any(|tried| tried == resort));
        resorts.sort_by_key(|way| resort.as_ref() != Some(way));
        let at_once = if was_refused && !rests {
            RESORTS_AT_ONCE
        } else {
            usize::from(resort.is_some() && resorts.first() == resort.as_ref())
        };
        let before = desk.wishes().clone();
        let later = resorts.split_off(at_once.min(resorts.len()));
        for resort in resorts {
            let desk = &mut *self.desk;
            let mut heads = desk.heads().iter();
            let Some(lit) = heads.find(|head| head.identity == resort.monitor) else {
                continue;
            };
            let lit = lit.id;
            desk.retry().tried.push(Some(resort.clone()));
            desk.want_alone(before.lit_alone(resort.clone()), lit);
            configure(desk, false);
            if self.sight() == Sight::Shown {
                let connector = &resort.monitor.connector;
                let mode = resort.mode;
                tracing::warn!(%connector, ?mode, "no output can be lit as wanted: this one is lit alone");
                return;
            }
        }
        let desk = &mut *self.desk;
        if desk.wishes_mut().forget_resort().is_some() {
            *desk.wishes_mut() = before;
            desk.want_connected();
            configure(desk, false);
        }
        // However long that took, the loop goes on before the next ones.
        let now = desk.now();
        desk.retry().refused(now);
        desk.retry().is_owed = !rests && (is_first_try || !later.is_empty());
    }
}

/// Whether a head of `desk` is wanted to show the desktop and does not, on or off, though it may:
/// KMS refused to drive it, or to have it show something else than it does.
fn lacks_a_desktop(desk: &impl Desk) -> bool {
    let (heads, desired, shown) = (desk.heads(), desk.desired(), desk.shown());
    let unlit = desk.wishes().unlit(heads, desired, shown);
    let is_laid_out = |outputs: &DesiredOutputs, head: &Head| {
        (outputs.get(head.id)).is_some_and(|output| output.is_laid_out())
    };
    heads.iter().any(|head| {
        is_laid_out(desired, head)
            && !is_laid_out(shown, head)
            && (desk.wishes()).may_be_lit_otherwise(heads, unlit.clone(), &head.identity)
    })
}

/// Configures `desk` until that is what is wanted: a head that is refused then may bring a panel
/// back, or a mirror, which may be refused in its turn. `they_may_be_on` again that were all put
/// off, and may be so in the course of it.
fn configure(desk: &mut impl Desk, mut they_may_be_on: bool) {
    let settles = (0..=2 * desk.heads().len()).any(|_| {
        let changed = configure_what_is_wanted_now(desk, they_may_be_on);
        they_may_be_on = desk.follow_put_off();
        !changed && !they_may_be_on
    });
    if !settles {
        tracing::warn!("the outputs did not settle");
    }
}

/// Configures the heads of `desk` if something else is wanted of them by now: for a panel the lid
/// covers or not, a head that could not be lit, or as `they_may_be_on` again that were all put
/// off. Whether it did.
fn configure_what_is_wanted_now(desk: &mut impl Desk, they_may_be_on: bool) -> bool {
    let unlit = (desk.wishes()).unlit(desk.heads(), desk.desired(), desk.shown());
    let unlit_changed = desk.wishes_mut().cannot_light(unlit);
    let wanted = desk.wanted_now();
    if panels_are_to_change(desk.heads(), &wanted, desk.desired(), desk.shown()) {
        desk.want_connected();
        return true;
    }
    if (unlit_changed || they_may_be_on) && wanted != *desk.desired() {
        desk.want_what_else_is_lit();
    }
    unlit_changed
}

/// Whether a panel of `heads` is to go on or off by what is `wanted` of them now, other than was
/// `desired` so far, or than is still `shown`.
fn panels_are_to_change(
    heads: &[Head],
    wanted: &DesiredOutputs,
    desired: &DesiredOutputs,
    shown: &DesiredOutputs,
) -> bool {
    let mut panels = heads.iter().filter(|head| head.identity.is_built_in());
    panels.any(|panel| {
        let on = |outputs: &DesiredOutputs| outputs.enabled(panel.id).is_some();
        on(wanted) != on(desired) || (on(shown) && !on(wanted))
    })
}
