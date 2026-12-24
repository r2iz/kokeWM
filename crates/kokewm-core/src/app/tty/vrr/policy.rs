// SPDX-License-Identifier: GPL-3.0-or-later
//! The VRR policy of the TTY heads (m5a-plan V3): at the end of each loop iteration, and when
//! a head's debounce is due (`vrr_timer`), each driven head is asked the value its output's
//! policy wants (`app::vrr`: the state's facts of its output, with what only this backend
//! knows: the session's activity, the head's power and its color switch; its monitor's mode
//! from the outputs' wishes; and whether its monitor switches VRR only with a modeset, which
//! runs it as `always`), and told what drives its pacing at a variable refresh (`VrrDrive`:
//! whether its content requests VRR, m5a-tables 4.2, and whether it runs as `always`; with the
//! configuration's `[vrr] cursor_max_interval_ms`, m5a-plan V4, J-2037). The log tells each
//! step (m5a-s9 3.3: `vrr requested`, `vrr exit` with its reason, `vrr cooldown` for an entry
//! the cooldown holds back), and `kokectl output status` what each head runs as
//! ([`TtyApp::vrr_report`]). An output-management change, or kokectl's, that changes a
//! monitor's VRR mode asks of its head the value its policy would want then, worked out on a
//! copy of the policy ([`TtyApp::vrr_asks_of`]: CP-M6-2 E1-3, J-4050).

use std::collections::BTreeMap;
use std::time::Duration;

use koke_time::MonoTime;

use super::super::TtyApp;
use super::super::vrr_pacing::VrrDrive;
use super::{HeadVrr, VrrAsks, VrrCapability, VrrToggle, on_off};
use crate::app::profiles::OutputWishes;
use crate::app::vrr::{
    OutputVrrPolicy, VrrFacts, VrrPolicyStep, VrrReason, VrrReport, content_ask, mode_ask,
};
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::HeadId;
use crate::output::drm::ScanoutChain;
use crate::output::vrr::{VrrAsk, VrrMode};

/// Each head's VRR policy, by head (kept while the head is driven), and the configuration's
/// cursor wait the heads were told last.
#[derive(Debug, Default)]
pub(crate) struct HeadPolicies {
    policies: BTreeMap<HeadId, OutputVrrPolicy>,
    /// `[vrr] cursor_max_interval_ms` as the heads were last told it (`None` before).
    cursor_max: Option<Option<Duration>>,
}

impl HeadPolicies {
    /// When the earliest head's policy is due again.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.policies
            .values()
            .filter_map(OutputVrrPolicy::deadline)
            .min()
    }
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// Steps each driven head's VRR policy at the time now and asks each head the value it
    /// wants (see the module documentation); then arms the timer at the next debounce.
    pub(in crate::app::tty) fn follow_vrr_policy(&mut self) {
        if self.stop.is_stopping() {
            return;
        }
        let now = self.runtime.now();
        let cursor_max = self.runtime.state().config().vrr.cursor_max_interval;
        if self.vrr_policies.cursor_max != Some(cursor_max) {
            self.vrr_policies.cursor_max = Some(cursor_max);
            self.set_cursor_max_interval(cursor_max);
        }
        let heads = self.heads.ids();
        self.vrr_policies
            .policies
            .retain(|head, _| heads.contains(head));
        for head in heads {
            let Some((wanted, drive)) = self.vrr_step(head, now) else {
                continue;
            };
            self.set_head_vrr(head, wanted);
            self.set_head_vrr_drive(head, drive);
        }
        let deadline = self.vrr_policies.deadline();
        self.arm(|app| &mut app.vrr_timer, deadline);
    }

    /// A head's debounce is due: `after_iteration` steps the policies.
    pub(in crate::app::tty) fn on_vrr_timer(&mut self) {
        self.vrr_timer.fired();
    }

    /// Steps `head`'s policy at `now` and logs the step; returns the value it wants and what
    /// drives the head's pacing, `None` for a head that is not driven.
    fn vrr_step(&mut self, head: HeadId, now: MonoTime) -> Option<(bool, VrrDrive)> {
        let identity = &self
            .configured
            .heads()
            .iter()
            .find(|h| h.id == head)?
            .identity;
        let settings = self.wishes.vrr_pacing(identity);
        let h = self.heads.get(head)?;
        let mirrors = h.mirror.is_some();
        let mode = self.wishes.vrr_mode(identity);
        let state = self.runtime.state();
        let async_active = h.immediate_due(state, now);
        self.configure_head_vrr_pacing(head, settings, state.config().vrr.pacing, async_active);
        let (ask, drive) = self.vrr_ask(head, mode)?;
        let name = &self.heads.get(head)?.name;
        let capable = self
            .heads
            .vrr(head)
            .is_some_and(|v| v.capability().is_capable());
        let policy = self.vrr_policies.policies.entry(head).or_default();
        let step = policy.follow(ask, now);
        let wanted = policy.wanted();
        if capable && !mirrors {
            log_step(name, step);
        } else if step != VrrPolicyStep::Held {
            tracing::debug!(output = %name, ?step, "vrr step of a head that cannot vary its refresh");
        }
        Some((wanted, drive))
    }

    /// What `head`'s policy is asked now, its monitor in VRR mode `mode` (the state's facts of
    /// its output with the session's activity, the head's power and its color switch; its
    /// monitor switching VRR only with a modeset runs it as `always`), and what drives its
    /// pacing; `None` for a head that is not driven.
    fn vrr_ask(&self, head: HeadId, mode: VrrMode) -> Option<((VrrAsk, VrrReason), VrrDrive)> {
        let h = self.heads.get(head)?;
        // A mirror is asked what an output without windows is, for when it ends (ADR-041): the
        // head runs at a fixed refresh until then (`HeadVrr::mirrors_at_adoption`).
        let mut facts = match &h.mirror {
            Some(_) => VrrFacts::default(),
            None => self.runtime.state().vrr_facts(h.id),
        };
        facts.inactive |= !self.session.is_active();
        facts.stopped |= !self.head_on(head);
        facts.color_switch = h.hdr.switching();
        let pinned = self
            .heads
            .vrr(head)
            .is_some_and(|v| v.toggle() == VrrToggle::NeedsModeset);
        let can_toggle_without_modeset = self
            .heads
            .vrr(head)
            .is_some_and(|v| v.toggle() == VrrToggle::WithoutModeset);
        let flicker_hold = !pinned
            && self.heads.pacing(head).is_some_and(|p| {
                p.controller()
                    .suppress_vrr(h.clock.grid(), can_toggle_without_modeset)
            });
        let drive = VrrDrive {
            content_requests: content_ask(&facts).0 == VrrAsk::Enter && !flicker_hold,
            always: (mode == VrrMode::Always || pinned) && !flicker_hold,
        };
        let ask = if flicker_hold {
            (VrrAsk::Forbidden, VrrReason::FlickerHold)
        } else {
            mode_ask(mode, pinned, &facts)
        };
        Some((ask, drive))
    }

    /// What a configuration for `wishes` asks of the VRR of the driven heads whose monitors'
    /// VRR modes it changes (CP-M6-2 E1-3): the value each head's policy would want once it
    /// followed the new mode at the time now (a copy of it is stepped; nothing changes), and
    /// the value asked of the head now.
    pub(in crate::app::tty) fn vrr_asks_of(&self, wishes: &OutputWishes) -> VrrAsks {
        let now = self.runtime.now();
        let mut asks = VrrAsks::default();
        for head in self.heads.ids() {
            let Some(identity) = self.identity_of(head) else {
                continue;
            };
            let mode = wishes.vrr_mode(&identity);
            if mode == self.wishes.vrr_mode(&identity) {
                continue;
            }
            let Some((ask, _)) = self.vrr_ask(head, mode) else {
                continue;
            };
            let mut policy = self
                .vrr_policies
                .policies
                .get(&head)
                .copied()
                .unwrap_or_default();
            let _step = policy.follow(ask, now);
            let before = self.heads.vrr(head).is_some_and(HeadVrr::asked);
            asks.ask(head, before, policy.wanted());
        }
        asks
    }

    /// What `kokectl output status` tells of `head`'s VRR; `None` for a head the app does not
    /// know.
    pub(in crate::app::tty) fn vrr_report(&self, head: HeadId) -> Option<VrrReport> {
        let identity = self.identity_of(head)?;
        let vrr = self.heads.vrr(head);
        let capability = vrr.map_or(VrrCapability::NotCapable, HeadVrr::capability);
        let (unsupported, range) = match capability {
            VrrCapability::Capable { range, .. } => (None, Some(range.to_string())),
            VrrCapability::NotCapable => (Some("not vrr_capable".to_owned()), None),
            VrrCapability::NoRange(None) => (
                Some("vrr_capable, but its EDID states no VRR range".to_owned()),
                None,
            ),
            VrrCapability::NoRange(Some(e)) => (Some(e.to_string()), None),
        };
        let wanted = vrr.is_some_and(HeadVrr::wanted);
        Some(VrrReport {
            mode: self.wishes.vrr_mode(&identity),
            unsupported,
            range,
            wanted,
            applied: self
                .heads
                .get(head)
                .and_then(|h| h.output.presenter().vrr().applied),
            engaged: self
                .vrr_policies
                .policies
                .get(&head)
                .and_then(OutputVrrPolicy::engaged)
                .filter(|_| wanted),
            needs_modeset: vrr.is_some_and(|v| v.toggle() == VrrToggle::NeedsModeset),
        })
    }
}

/// Logs a step of the policy of the head on connector `name` (m5a-s9 3.3).
pub(super) fn log_step(name: &str, step: VrrPolicyStep) {
    match step {
        VrrPolicyStep::Entered(reason) => tracing::info!(
            output = %name,
            value = %on_off(true),
            reason = %reason.name(),
            "vrr requested"
        ),
        VrrPolicyStep::Exited(reason) => {
            tracing::info!(
                output = %name,
                value = %on_off(false),
                reason = %reason.name(),
                "vrr requested"
            );
            tracing::info!(
                output = %name,
                reason = %reason.exit_name(),
                ask = %reason.name(),
                "vrr exit"
            );
        }
        VrrPolicyStep::Waits { reason, until } => {
            tracing::info!(
                output = %name,
                reason = %reason.name(),
                until_ns = u64::try_from(until.since_origin().as_nanos()).unwrap_or(u64::MAX),
                "vrr cooldown"
            );
        }
        VrrPolicyStep::Held => {}
    }
}
