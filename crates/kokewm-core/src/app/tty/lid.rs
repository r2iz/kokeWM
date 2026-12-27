// SPDX-License-Identifier: GPL-3.0-or-later
//! What a closed lid does to the laptop's own panel (ADR-049): with `[outputs]
//! panel_off_when_lid_closed` it goes off while another output shows the desktop, and comes
//! back once the lid opens, that output goes or is put off, or the setting does. Its windows go
//! and come as those of a monitor that is unplugged. Whether the laptop sleeps is logind's to
//! say.
//!
//! Opening the lid, or unplugging the other outputs, always lights something: a panel that was
//! put off itself is asked on if it is all there is, and what is asked of one nobody sees is
//! TESTed as if the lid were open, for KMS would say nothing of it.

use super::TtyApp;
use super::changes::DrivenColors;
use super::vrr::VrrAsks;
use crate::app::output_change::OutputChangeError;
use crate::app::power::PowerAsk;
use crate::app::profiles::OutputWishes;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::{DesiredOutput, DesiredOutputs, HeadId, Power};
use crate::output::drm::ScanoutChain;

/// The lid as the heads followed it last.
#[derive(Debug, Default)]
pub(super) struct Lid {
    closed: bool,
    /// It covered panels that would be on otherwise.
    hid_panels: bool,
    /// What the app wanted of the heads then, while it covers the panels.
    followed: Option<DesiredOutputs>,
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// The heads follow the lid, and which outputs show the desktop under it. While the session
    /// is paused they are not the session's, and libinput tells of no lid: the last word stands
    /// until the activation, which takes the devices back with their switches first.
    pub(super) fn follow_lid(&mut self) {
        if !self.session.is_active() || self.stop.is_stopping() {
            return;
        }
        let asked = (self.runtime.state().config().outputs).panel_off_when_lid_closed;
        let closed = self.input.is_lid_closed();
        let opened = std::mem::replace(&mut self.lid.closed, closed) && self.input.is_lid_open();
        let covers = asked && closed;
        let turned = self.wishes.cover_panels(covers);
        if turned {
            tracing::info!(covers, "the lid covers the laptop's panel");
        }
        let wants_else = covers && self.lid.followed.as_ref() != Some(&self.desired);
        if !(turned || opened || wants_else) {
            return;
        }
        for panel in self.wishes.covered(self.configured.heads()) {
            if let Some(identity) = self.identity_of(panel) {
                self.wishes.forget_auto_hdr(&identity);
            }
        }
        if self.panels_are_to_change() || (asked && opened && self.is_a_panel_missed()) {
            self.want_connected_heads();
        }
        let hides = !self.wishes.covered(self.configured.heads()).is_empty();
        let hid = std::mem::replace(&mut self.lid.hid_panels, hides);
        if opened && hid {
            self.runtime.state_mut().user_activity();
        }
        if asked && (opened || (hid && !hides)) {
            self.light_the_panels_if_all_is_dark();
        }
        self.lid.followed = covers.then(|| self.desired.clone());
    }

    /// Whether the lid turns a panel on or off that the app wants otherwise so far, or that is
    /// still shown.
    fn panels_are_to_change(&self) -> bool {
        let now = self.wanted(&self.wishes, &self.shown);
        self.panels().any(|panel| {
            let on = |outputs: &DesiredOutputs| outputs.enabled(panel).is_some();
            on(&now) != on(&self.desired) || (on(&self.shown) && !on(&now))
        })
    }

    /// Whether a panel is wanted that is not lit, and nothing else shows the desktop.
    fn is_a_panel_missed(&self) -> bool {
        let is_unlit =
            |panel| self.desired.enabled(panel).is_some() && self.shown.enabled(panel).is_none();
        !self.is_desktop_shown() && self.panels().any(is_unlit)
    }

    fn panels(&self) -> impl Iterator<Item = HeadId> {
        let heads = self.configured.heads().iter();
        (heads.filter(|head| head.identity.is_built_in())).map(|head| head.id)
    }

    /// The panels were put off, and so is all else.
    fn light_the_panels_if_all_is_dark(&mut self) {
        let is_on = |output: &DesiredOutput| output.is_laid_out() && output.power == Power::On;
        let mut heads = self.configured.heads().iter();
        if heads.any(|head| self.desired.get(head.id).is_some_and(is_on)) {
            return;
        }
        let asks: Vec<_> = (self.panels())
            .filter(|&panel| (self.desired.get(panel)).is_some_and(DesiredOutput::is_laid_out))
            .filter_map(|panel| Some((self.identity_of(panel)?, PowerAsk::ExplicitOn)))
            .collect();
        if asks.is_empty() {
            return;
        }
        if let Err(e) = self.power_monitors(&asks, true) {
            tracing::warn!(%e, "the laptop's panel cannot be powered on");
        }
    }

    /// What is wanted of the heads once their power is as `wishes` ask, which differ from the
    /// wishes now in nothing else. The panels a lid covers or not for it wait: a refused modeset
    /// of theirs would refuse the power too. [`Self::follow_lid`] looks at them after it.
    pub(super) fn wanted_powered(&self, wishes: &OutputWishes) -> DesiredOutputs {
        let desired = self.wanted(wishes, &self.shown);
        let heads = self.configured.heads();
        if wishes.covered(heads) == self.wishes.covered(heads) {
            return desired;
        }
        let mut powered = self.desired.clone();
        for head in heads {
            if let (Some(&was), Some(now)) = (self.desired.get(head.id), desired.get(head.id)) {
                powered.set(head.id, was.powered(now.power));
            }
        }
        powered
    }

    /// TESTs what `wishes` ask of the panels the lid covers that `driven` does not ask yet, as
    /// if the lid were open: a change of what nobody sees is refused if it could not be shown.
    pub(super) fn test_covered(
        &mut self,
        driven: &DrivenColors,
        wishes: &OutputWishes,
        vrr: &VrrAsks,
    ) -> Result<(), OutputChangeError> {
        let covered = wishes.covered(self.configured.heads());
        if covered.is_empty() {
            return Ok(());
        }
        let wishes = wishes.uncovered();
        let [before, after] =
            [&driven.wishes.uncovered(), &wishes].map(|wishes| self.wanted(wishes, &driven.shown));
        let asks_anew = covered.iter().any(|&panel| {
            let (before, after) = (before.enabled(panel), after.enabled(panel));
            let shown_alike = before.zip(after).is_some_and(|(before, after)| {
                after.is_driven_as(before) && after.color == before.color
            });
            !shown_alike
        });
        if !asks_anew {
            return Ok(());
        }
        self.test_wishes(driven, &wishes, &[], vrr).map(drop)
    }
}
