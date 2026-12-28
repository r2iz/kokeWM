// SPDX-License-Identifier: GPL-3.0-or-later
//! The last resort of a desk that stays dark with every monitor as it is wanted
//! (`app::always_lit`): one of them lit alone, the others not driven. That leaves it all the
//! device can do, whatever another one takes of it: a CRTC, the bandwidth, the desktop itself, by
//! being what it mirrors. It is no wish of anyone's, and lies over the wishes until they are tried
//! again as they are.

use std::collections::BTreeSet;

use super::super::{ModeSpec, OutputSettings, Overrides, resolve};
use super::OutputWishes;
use crate::app::power::PowerAsk;
use crate::output::configure::{
    DesiredColor, DesiredOutputs, Head, HeadId, HeadIdentity, Mode, Power,
};

/// A monitor that is to be lit alone.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Resort {
    pub(crate) monitor: HeadIdentity,
    /// The mode it is to show SDR in; as it is wanted otherwise.
    pub(crate) mode: Option<Mode>,
}

impl OutputWishes {
    /// The ways to light one of `heads` alone that is wanted to show the desktop, the best first:
    /// each as it is wanted, the laptop's panel first, then in its other modes, in the order it
    /// offers them. Not one that is to stay off (`unlit` are those that cannot be lit).
    pub(crate) fn resorts(&self, heads: &[Head], unlit: &BTreeSet<HeadId>) -> Vec<Resort> {
        let desired = self.without_resort().desired(heads);
        let is_laid_out =
            |head: &&Head| (desired.enabled(head.id)).is_some_and(|output| output.is_laid_out());
        let mut lights: Vec<&Head> = heads.iter().filter(is_laid_out).collect();
        lights.sort_by_key(|head| !head.identity.is_built_in());
        let alone = |head: &Head, mode| Resort {
            monitor: head.identity.clone(),
            mode,
        };
        lights.retain(|head| {
            let lit = self.lit_alone(alone(head, None)).desired(heads);
            (lit.enabled(head.id)).is_some_and(|output| output.power == Power::On)
                && self.may_be_lit_otherwise(heads, unlit.clone(), &head.identity)
        });
        let mut resorts: Vec<_> = lights.iter().map(|head| alone(head, None)).collect();
        for head in lights {
            let wanted = desired.get(head.id).copied();
            let is_wanted = |mode: &&Mode| {
                wanted.is_some_and(|o| o.mode == **mode && o.color == DesiredColor::Sdr)
            };
            let others = head.modes.iter().filter(|mode| !is_wanted(mode));
            resorts.extend(others.map(|mode| alone(head, Some(*mode))));
        }
        resorts
    }

    /// These wishes with `resort` over them, and its monitor on, unless the machine sleeps.
    pub(crate) fn lit_alone(&self, resort: Resort) -> Self {
        let monitor = &resort.monitor;
        let mut alone = self.powered(monitor, PowerAsk::AlwaysLit);
        if !(self.kept_off.rest.hold(monitor)).is_for_sleep() {
            alone = alone.powered(monitor, PowerAsk::Resume);
        }
        alone.kept_off.resort = Some(resort);
        alone
    }

    /// The heads are wanted as wished again. The last resort that was over the wishes, if any.
    pub(crate) fn forget_resort(&mut self) -> Option<Resort> {
        self.kept_off.resort.take()
    }

    /// Whether a monitor is lit alone.
    pub(crate) fn has_a_resort(&self) -> bool {
        self.kept_off.resort.is_some()
    }

    /// What the last resort has `heads` do, if one is over the wishes and its monitor is there.
    pub(super) fn alone(&self, heads: &[Head], overrides: &Overrides) -> Option<DesiredOutputs> {
        let resort = self.kept_off.resort.as_ref()?;
        let lit = heads.iter().find(|head| head.identity == resort.monitor)?;
        let mut alone = overrides.clone();
        if let Some(mode) = resort.mode {
            let in_sdr = OutputSettings {
                mode: Some(ModeSpec::of(mode)),
                hdr: Some(false),
                sdr_10bit: Some(false),
                ..OutputSettings::default()
            };
            alone.change(&resort.monitor, in_sdr);
        }
        let others = heads.iter().map(|head| head.id).filter(|id| *id != lit.id);
        alone.covered = others.collect();
        Some(resolve(heads, &self.saved, &alone))
    }
}
