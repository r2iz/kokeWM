// SPDX-License-Identifier: GPL-3.0-or-later
//! The heads as `app::always_lit` looks at them and lights them: one of them shows the desktop as
//! long as one can, under a closed lid too (ADR-049). With `[outputs] panel_off_when_lid_closed`
//! the laptop's own panel goes off under it while another output shows the desktop, and comes
//! back once the lid opens, that output goes or is put off, or the setting does. Its windows go
//! and come as those of a monitor that is unplugged. Whether the laptop sleeps is logind's to
//! say.
//!
//! What is asked of a panel nobody sees is TESTed as if the lid were open, for KMS would say
//! nothing of it.

use koke_time::MonoTime;

use super::TtyApp;
use super::changes::DrivenColors;
use super::vrr::VrrAsks;
use crate::app::always_lit::{Desk, Lid, Retry};
use crate::app::output_change::OutputChangeError;
use crate::app::power::PowerAsk;
use crate::app::profiles::OutputWishes;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::{DesiredOutputs, Head, HeadId, HeadIdentity};
use crate::output::drm::ScanoutChain;

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// The heads follow the lid, and one of them shows the desktop. While the session is paused
    /// they are not the session's, and libinput tells of no lid: the last word stands until the
    /// activation, which takes the devices back with their switches first.
    pub(super) fn follow_lid(&mut self) {
        if !self.session.is_active() || self.stop.is_stopping() {
            return;
        }
        let lid = Lid {
            closed: self.input.is_lid_closed(),
            open: self.input.is_lid_open(),
            covers: (self.runtime.state().config().outputs).panel_off_when_lid_closed,
        };
        let mut light = std::mem::take(&mut self.light);
        if light.follow(self, lid) {
            self.runtime.state_mut().user_activity();
        }
        self.light = light;
        let deadline = self.retry.deadline();
        self.arm(|app| &mut app.light_timer, deadline);
    }

    /// The heads KMS refused are due: the iteration asks them again ([`Self::follow_lid`]).
    pub(super) fn on_light_timer(&mut self) {
        self.light_timer.fired();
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

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    Desk for TtyApp<C, K, V>
{
    fn now(&self) -> MonoTime {
        self.runtime.now()
    }

    fn heads(&self) -> &[Head] {
        self.configured.heads()
    }

    fn wishes(&self) -> &OutputWishes {
        &self.wishes
    }

    fn wishes_mut(&mut self) -> &mut OutputWishes {
        &mut self.wishes
    }

    fn follow_put_off(&mut self) -> bool {
        (self.wishes).follow_put_off(self.configured.heads(), &self.shown)
    }

    fn desired(&self) -> &DesiredOutputs {
        &self.desired
    }

    fn shown(&self) -> &DesiredOutputs {
        &self.shown
    }

    fn retry(&mut self) -> &mut Retry {
        &mut self.retry
    }

    fn wanted_now(&mut self) -> DesiredOutputs {
        for panel in self.wishes.covered(self.configured.heads()) {
            if let Some(identity) = self.identity_of(panel) {
                self.wishes.forget_auto_hdr(&identity);
            }
        }
        self.wanted(&self.wishes, &self.shown)
    }

    fn want_connected(&mut self) {
        self.want_connected_heads();
    }

    fn want_what_else_is_lit(&mut self) {
        Self::want_what_else_is_lit(self);
    }

    fn want_alone(&mut self, wishes: OutputWishes, lit: HeadId) {
        let last_lit = self.last_lit.clone();
        let monitor = self.identity_of(lit);
        if monitor.is_some_and(|monitor| self.wishes.is_refused(&monitor)) {
            // Its output does not come on: a modeset makes another, in the same mode too.
            self.shown.disable(lit);
        }
        if let Err(e) = self.want_asked(wishes, &[], &[lit]) {
            tracing::debug!(connector = %self.name_of(lit), %e, "it cannot be lit alone so");
        }
        self.last_lit = last_lit;
    }

    fn ask_on(&mut self, asks: &[(HeadIdentity, PowerAsk)]) {
        for (monitor, ask) in asks {
            let (connector, reason) = (&monitor.connector, ask.reason());
            tracing::info!(%connector, reason, "the output is let on");
        }
        self.power_and_answer(asks);
    }

    fn tries_by_itself(&self) -> bool {
        self.fd_retry.will_try(&self.desired, &self.shown)
    }
}
