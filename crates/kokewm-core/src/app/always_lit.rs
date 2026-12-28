// SPDX-License-Identifier: GPL-3.0-or-later
//! One head shows the desktop as long as one can, unless the user put them all off (ADR-049):
//! whatever happened, [`LidAndLight::follow`] looks at what the heads show then, and lights one if
//! none does. It is the only place that decides so. What it looks at and lights is a [`Desk`]: the
//! TTY's heads, or a test's.
//!
//! In this order, until one shows it: a panel that a closed lid covered for the head that did; a
//! head KMS refused, as far as it goes; a head that is off, the laptop's panel first. One that is
//! off for the idleness or a sleep will show it once that ends, which will do but for a lid that
//! was just opened.

use std::collections::BTreeSet;
use std::time::Duration;

use koke_time::MonoTime;

use crate::app::profiles::{KeptOff, OutputWishes, Sight};
use crate::output::configure::{DesiredOutputs, Head, HeadIdentity};

#[cfg(test)]
pub(crate) mod desk;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod walk;

/// The heads, what is wanted of them, and the ways to light one.
pub(crate) trait Desk {
    fn heads(&self) -> &[Head];
    fn wishes(&self) -> &OutputWishes;
    fn wishes_mut(&mut self) -> &mut OutputWishes;
    /// [`OutputWishes::follow_put_off`], as the heads are now.
    fn follow_put_off(&mut self) -> bool;
    /// What the app wants of the heads.
    fn desired(&self) -> &DesiredOutputs;
    fn shown(&self) -> &DesiredOutputs;
    /// Configures the heads if something else is wanted of them by now: for a panel the lid covers
    /// or not, a head that could not be lit, or as `they_may_be_on` again that were all put off.
    /// Whether it did.
    fn configure_what_is_wanted_now(&mut self, they_may_be_on: bool) -> bool;
    /// Lights the heads KMS refused as they are wanted, or one of them in another way
    /// ([`OutputWishes::may_be_lit_otherwise`]).
    fn light_refused(&mut self);
    /// Asks `monitor` on (`PowerAsk::AlwaysLit`).
    fn let_on(&mut self, monitor: &HeadIdentity);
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

/// How long an input leaves alone the heads KMS did not light at the last one: each look at them
/// may ask it again, and inputs come by the thousand.
const BETWEEN_INPUTS: Duration = Duration::from_secs(1);

/// The lid and the heads as they were followed last.
#[derive(Clone, Debug, Default)]
pub(crate) struct LidAndLight {
    closed: bool,
    /// It covered panels that would be on otherwise.
    hid_panels: bool,
    followed: Option<Followed>,
    /// When an input last had it look again, if nothing shows the desktop since.
    looked_at_input: Option<MonoTime>,
}

/// All there is to decide by, but for the heads that are connected ([`LidAndLight::look_again`]).
#[derive(Clone, Debug, PartialEq)]
struct Followed {
    desired: DesiredOutputs,
    shown: DesiredOutputs,
    kept_off: KeptOff,
}

impl LidAndLight {
    /// Other heads are connected, or KMS may take now what it refused before: the session is back,
    /// or the end of a sleep asked heads on.
    pub(crate) fn look_again(&mut self) {
        self.followed = None;
    }

    /// An input asked heads on at `now`: [`Self::look_again`], unless one did just before.
    pub(crate) fn look_again_at_input(&mut self, now: MonoTime) {
        let looked = self.looked_at_input;
        if looked.is_none_or(|at| now.saturating_duration_since(at) >= BETWEEN_INPUTS) {
            self.looked_at_input = Some(now);
            self.look_again();
        }
    }

    /// `desk` follows `lid`, and has a head show the desktop. Whether the lid was opened over a
    /// panel it covered: the user is there.
    pub(crate) fn follow(&mut self, desk: &mut impl Desk, lid: Lid) -> bool {
        let opened = std::mem::replace(&mut self.closed, lid.closed) && lid.open && lid.covers;
        let covers = lid.covers && lid.closed;
        if desk.wishes_mut().cover_panels(covers) {
            tracing::info!(covers, "the lid covers the laptop's panel");
        }
        if !opened && self.is_as_followed(desk) {
            return false;
        }
        let they_may_be_on = opened && desk.wishes_mut().forget_put_off();
        configure(desk, they_may_be_on);
        light_one(desk, opened);
        if desk.wishes().sight(desk.heads(), desk.shown()) == Sight::Shown {
            self.looked_at_input = None;
        }
        self.followed = Some(Followed {
            desired: desk.desired().clone(),
            shown: desk.shown().clone(),
            kept_off: desk.wishes().kept_off().clone(),
        });
        let hides = !desk.wishes().covered(desk.heads()).is_empty();
        std::mem::replace(&mut self.hid_panels, hides) && opened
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

/// Lights a head of `desk` if none shows the desktop, `at_once` or once the idleness or the sleep
/// ends. A refused one may be off once KMS drives it, and one that is off may be refused: they are
/// tried until nothing comes of it.
fn light_one(desk: &mut impl Desk, at_once: bool) {
    for _ in 0..=desk.heads().len() {
        if shows(desk, at_once) {
            return;
        }
        let before = (desk.shown().clone(), desk.wishes().kept_off().clone());
        light_refused(desk);
        for monitor in desk.wishes().may_be_let_on(desk.heads(), desk.shown()) {
            if shows(desk, at_once) {
                return;
            }
            desk.let_on(&monitor);
            configure(desk, false);
        }
        if (desk.shown(), desk.wishes().kept_off()) == (&before.0, &before.1) {
            return;
        }
    }
}

/// Has KMS light a head it refused in another way, if none shows the desktop or will.
fn light_refused(desk: &mut impl Desk) {
    if desk.wishes().sight(desk.heads(), desk.shown()) != Sight::Dark {
        return;
    }
    let unlit = (desk.wishes()).unlit(desk.heads(), desk.desired(), desk.shown());
    let refused: BTreeSet<_> = desk.desired().unlit_in(desk.shown()).collect();
    let mut refused = (desk.heads().iter()).filter(|head| refused.contains(&head.id));
    let may_be_lit = refused.any(|head| {
        (desk.wishes()).may_be_lit_otherwise(desk.heads(), unlit.clone(), &head.identity)
    });
    if may_be_lit {
        desk.light_refused();
        configure(desk, false);
    }
}

fn shows(desk: &impl Desk, at_once: bool) -> bool {
    match desk.wishes().sight(desk.heads(), desk.shown()) {
        Sight::Shown => true,
        Sight::Returns => !at_once,
        Sight::Dark => false,
    }
}

/// Configures `desk` until that is what is wanted: a head that is refused then may bring a panel
/// back, or a mirror, which may be refused in its turn. `they_may_be_on` again that were all put
/// off, and may be so in the course of it.
fn configure(desk: &mut impl Desk, mut they_may_be_on: bool) {
    let settles = (0..=2 * desk.heads().len()).any(|_| {
        let changed = desk.configure_what_is_wanted_now(they_may_be_on);
        they_may_be_on = desk.follow_put_off();
        !changed && !they_may_be_on
    });
    if !settles {
        tracing::warn!("the outputs did not settle");
    }
}

/// Whether a panel of `heads` is to go on or off by what is `wanted` of them now, other than was
/// `desired` so far, or than is still `shown`.
pub(crate) fn panels_are_to_change(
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
