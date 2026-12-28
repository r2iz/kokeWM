// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes of the outputs while the TTY session runs (m2-plan 3.23, 3.24, 3.26, O2b, O3,
//! O8; design 6.8): a change of one monitor's settings ([`OutputChange`], which kokectl asks
//! for: its scale, its HDR; `--save` writes it into `outputs.toml`), a change of monitors' power
//! ([`PowerChange`], kokectl's too), and a reload of `outputs.toml` with the configuration,
//! under which the runtime changes stay. kokectl's requests reach them through the IPC's
//! [`IpcTarget`], which also restarts the supervised services.
//!
//! All make new wishes, and the heads are configured for what the app then wants through
//! the one path of the outputs (`output_config::configure`, under the rules of
//! `config.toml`'s `[outputs]`): only what changed is carried out (a scale or a position
//! alone never touches KMS, a power alone is a power step, an HDR alone a color step, which
//! the head's HDR driver switches over the next frames), and a head KMS refused stays off
//! (an activation tries it again). When the rules or KMS refuse, the wishes and the heads
//! stay as they were; a power or a color the backend refuses is not wanted either (HDR KMS
//! refuses as a head is made in a new mode leaves that mode in SDR, or, where the mode was
//! HDR's own, m5b-plan H1a, the mode SDR asks: the plan is undone whole), and neither is HDR
//! a head's driver went back from (a switch that rolled back after kokectl's answer). What
//! the app wants asks HDR in a mode the rules allow ([`TtyApp::wanted`]). When the
//! layout changed, each head's output takes its new frame ([`TtyApp::lay_out_heads`]): a
//! new scene, its render state invalidated, then the state follows the outputs all at once
//! (the windows with their outputs, the surfaces told their scales, the layer surfaces
//! arranged, the cursor's images trimmed).

use koke_geom::OutputFrame;
use koke_timing::{ClockEvent, FrameClock as _};

use super::TtyApp;
use super::arbitration::Configuring;
use super::hdr::HdrDriver;
use super::outputs::configuration::OnRefusedTest;
use super::power::HeadPower;
use super::vrr::VrrAsks;
use crate::app::control::{BackendControl as _, ControlError};
use crate::app::entry::LaunchErrorKind;
use crate::app::ipc::IpcTarget;
use crate::app::output_change::{
    MirrorChange, OutputChange, OutputChangeError, OutputSet, PowerChange, RefusedOutputStep,
    ShownMirror,
};
use crate::app::output_config::{
    self, ConfigureOutputsError, Configured, HdrModePlan, RefusedStep, Step, configure,
};
use crate::app::power::PowerAsk;
use crate::app::profiles::OutputWishes;
use crate::app::services::RestartError;
use crate::app::stop::Stop;
use crate::app::supervisor::ServiceId;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::lease::LeaseKms as _;
use crate::backend::tty::seat::VtSwitch;
use crate::output::InvalidateReason;
use crate::output::configure::{
    ConfigureError, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity,
    PlanError, Power, Shows,
};
use crate::output::drm::ScanoutChain;

/// The log line of an HDR mode plan undone: KMS refused its color after its modeset, and its
/// head goes back to SDR in the mode SDR asks (m5b-plan H1a).
pub(crate) const HDR_PLAN_UNDONE: &str =
    "the HDR color was refused after the head's modeset; the head goes back to SDR";

/// Reconcile a settled switch even when the monitor has no identity for saved wishes.
pub(super) fn color_after_switch(
    driver: &HdrDriver,
    shown: DesiredColor,
    wishes: &OutputWishes,
    identity: Option<&HeadIdentity>,
) -> Option<DesiredColor> {
    if driver.held() {
        return None;
    }
    let restoring = identity.and_then(|id| wishes.restoring_from(id));
    let actual = if *driver.desired().color() == koke_color::OutputColor::Sdr {
        match driver.desired().depth() {
            crate::output::drm::ScanoutDepth::Bits10 => DesiredColor::Sdr10,
            crate::output::drm::ScanoutDepth::Bits8 => DesiredColor::Sdr,
        }
    } else {
        driver
            .hdr_to_keep()
            .or_else(|| restoring.map(DesiredColor::Hdr))?
    };
    (restoring.is_some() || actual != shown).then_some(actual)
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// Changes the monitor of `change.output` (a connected head) as `change` says, and saves
    /// its runtime changes when asked (not when the backend refused a step of the change).
    /// Refused while the session is paused.
    pub(crate) fn change_output(&mut self, change: &OutputChange) -> Result<(), OutputChangeError> {
        if !self.session.is_active() {
            return Err(OutputChangeError::Paused);
        }
        let identity = self.monitor_of(&change.output)?;
        self.follow_driven_colors();
        let wishes = self.wishes.changed(&identity, change.settings);
        let refused = self.want_changed(wishes)?;
        if !refused.is_empty() {
            return Err(OutputChangeError::StepsRefused(refused));
        }
        tracing::info!(output = %change.output, save = change.save, "the output changed");
        if change.save {
            self.wishes
                .save(&identity, self.configured.heads())
                .map_err(OutputChangeError::NotSaved)?;
        }
        Ok(())
    }

    /// A device loss whose rebuild is pending (the loss came in this iteration, the rebuild
    /// waits for the top of the next) is rebuilt before the heads are configured, so that a
    /// configuration prepares and draws its first frames with the new device (m5a-plan 4.9,
    /// m5a-tables 5.3 (5) 準備の前), not with the lost one, whose first frames fail and roll
    /// the heads back; every head is drawn again. Unlike the rebuild at the top of an
    /// iteration, the content is not told and the VRR not paced here: the presenter's VRR
    /// outlives the rebuild (ADR-021 decision 6) and each flip paces it.
    pub(super) fn rebuild_before_configuring(&mut self) {
        if !self.rebuild_after_loss() {
            return;
        }
        let now = self.runtime.now();
        for head in self.heads.ids() {
            let Some(h) = self.heads.get_mut(head) else {
                continue;
            };
            h.damage_since = Some(h.damage_since.map_or(now, |old| old.min(now)));
            let decision = h.clock.handle(ClockEvent::Damage, now);
            self.apply(head, decision);
        }
    }

    /// Powers the monitors of `change.outputs` on or off (m2-plan 3.26): one connected head,
    /// or every one there is ([`all_outputs`]). What the app
    /// wants of them outlives a pause and the other changes, and the heads get it through the
    /// one path of the outputs (a power step, `BackendControl::set_power`). A power the backend refuses is not wanted: those
    /// heads stay as they were, and the next change asks nothing of their power. Refused
    /// while the session is paused.
    pub(crate) fn power_outputs(&mut self, change: &PowerChange) -> Result<(), OutputChangeError> {
        if !self.session.is_active() {
            return Err(OutputChangeError::Paused);
        }
        let monitors = match &change.outputs {
            OutputSet::All => {
                let wanted = self.wanted(&self.wishes.without_resort(), &self.shown);
                let outputs = [&self.shown, &wanted];
                all_outputs(self.configured.heads(), outputs, change.power)
            }
            OutputSet::One(name) => vec![self.monitor_with_own_power(name)?],
        };
        if change.power == Power::On {
            self.retry.anew();
            if monitors.is_empty() {
                self.wishes.forget_put_off();
            }
        }
        let asks = self.runtime.state().explicit_asks(change.power);
        let monitors: Vec<_> = monitors
            .iter()
            .flat_map(|monitor| asks.iter().map(|&ask| (monitor.clone(), ask)))
            .collect();
        let refused = self
            .power_monitors(&monitors, change.outputs == OutputSet::All)
            .map_err(|e| self.refusal(e))?;
        if !refused.is_empty() {
            return Err(OutputChangeError::StepsRefused(refused));
        }
        tracing::info!(outputs = ?change.outputs, power = ?change.power, "the outputs' power changed");
        Ok(())
    }

    /// Wants each monitor of `asks` powered as its asks say, in order (`OutputWishes::powered`:
    /// the reasons it is held off after them), and configures the heads for it (after
    /// taking the colors their drivers show): a power step each, `BackendControl::set_power`.
    /// Returns the steps the backend refused, which are not wanted (see [`Self::want`]; a
    /// monitor's refused power by the last on asked of it, [`OutputWishes::kept_power`]).
    /// kokectl's `power_outputs` (asks in so many words), and the state's asks (the DPMS
    /// timeout, input, logind's sleep, output-power clients; `carry_out_power`). Asks that
    /// `may_be_of_all` outputs, not of the monitors they name, may leave none on
    /// ([`OutputWishes::asked`]).
    pub(super) fn power_monitors(
        &mut self,
        asks: &[(HeadIdentity, PowerAsk)],
        may_be_of_all: bool,
    ) -> Result<Vec<RefusedOutputStep>, ConfigureOutputsError> {
        self.follow_driven_colors();
        let heads = self.configured.heads();
        let wishes = (self.wishes).asked(asks, heads, &self.shown, may_be_of_all);
        let configured = self.want_asked(wishes, asks, &[]);
        if configured.is_err() {
            self.unwish_failed_ons(asks);
        }
        configured
    }

    /// The configuration for `asks` failed as a whole: the heads they were to let on are off still,
    /// as if each had been refused by itself.
    fn unwish_failed_ons(&mut self, asks: &[(HeadIdentity, PowerAsk)]) {
        self.retry.refused(self.runtime.now());
        for head in self.configured.heads() {
            let is_asked_on = |(m, ask): &(HeadIdentity, PowerAsk)| {
                *m == head.identity && ask.power() == Power::On
            };
            if let Some(shown) = self.shown.enabled(head.id)
                && shown.power == Power::Off
                && asks.iter().any(is_asked_on)
            {
                let asked = Some((&self.wishes, asks));
                self.wishes = (self.wishes).power_refused(&head.identity, shown, asked);
            }
        }
    }

    /// Why a change was not carried out, for kokectl: a refusal of the rules names the
    /// output it is about.
    pub(super) fn refusal(&self, error: ConfigureOutputsError) -> OutputChangeError {
        match error {
            ConfigureOutputsError::Rules(error) => {
                let PlanError::HdrRefresh { head, .. } = error;
                OutputChangeError::Rules {
                    output: self.name_of(head),
                    error,
                }
            }
            error => OutputChangeError::Refused(error),
        }
    }

    /// The connector name of `head`.
    pub(super) fn name_of(&self, head: HeadId) -> String {
        self.identity_of(head)
            .map_or_else(|| format!("{head:?}"), |identity| identity.connector)
    }

    /// Configures the heads from what they show to `target` through the one path of the
    /// outputs (`output_config::configure`), under the rules of the configuration
    /// (m2-plan 3.24: `[outputs]` of `config.toml`, as it is now), the app wanting `desired`
    /// of the heads while it runs (each head's start and adoption read it; it goes with
    /// `target`, CP-M6-0 P2-01); `on_refused` says what a configuration KMS refuses as a whole
    /// leads to (`arbitration`). A color KMS refused as a
    /// head was made is that head's refused color step, and is forgotten after. When KMS
    /// refused a head on the way, the heads are shown as the configuration's rollback drove
    /// them ([`Self::show_heads_as_driven`]; those it could not drive again, `RollbackFailed`,
    /// off), so that the next configuration asks for what they lack.
    pub(super) fn configure_heads(
        &mut self,
        target: &DesiredOutputs,
        desired: &DesiredOutputs,
        on_refused: OnRefusedTest,
    ) -> Result<Configured, ConfigureOutputsError> {
        let vrr = VrrAsks::default();
        let configured =
            self.configure_heads_keeping_refused_colors(target, desired, &vrr, on_refused);
        self.forget_refused_colors();
        configured
    }

    /// [`Self::configure_heads`], asking `vrr` of the heads it lights where that is not as
    /// asked now (an output-management change's candidate, or its put-back: `heads_change`),
    /// and keeping the colors KMS refused as heads were made: after KMS refused a head on the
    /// way, those of the heads the rollback made anew answer the color steps of the caller's
    /// put-back (`heads_change`), whose configuration forgets them; the caller forgets them
    /// otherwise ([`Self::forget_refused_colors`]).
    pub(super) fn configure_heads_keeping_refused_colors(
        &mut self,
        target: &DesiredOutputs,
        desired: &DesiredOutputs,
        vrr: &VrrAsks,
        on_refused: OnRefusedTest,
    ) -> Result<Configured, ConfigureOutputsError> {
        let configured = self.configure_heads_once(target, desired, vrr, on_refused);
        if let Err(error) = &configured {
            self.follow_heads_left_off(error);
        }
        configured
    }

    /// [`Self::configure_heads_keeping_refused_colors`], for `configure_wanted`: that goes on
    /// without a head that cannot be lit for now, and follows all such heads at its end.
    pub(super) fn configure_heads_once(
        &mut self,
        target: &DesiredOutputs,
        desired: &DesiredOutputs,
        vrr: &VrrAsks,
        on_refused: OnRefusedTest,
    ) -> Result<Configured, ConfigureOutputsError> {
        let shown = self.shown.clone();
        let rules = output_config::rules(&self.runtime.state().config().outputs);
        let mut backend = Configuring {
            app: self,
            desired,
            vrr,
            on_refused,
        };
        let configured = configure(&shown, target, &rules, &mut backend);
        if let Ok(configured) = &configured
            && !self.wishes.has_a_resort()
        {
            self.last_lit
                .lit(self.configured.heads(), &configured.shown);
        }
        if let Err(ConfigureOutputsError::Modes(ControlError::Configure(refused))) = &configured {
            match refused {
                ConfigureError::RollbackFailed { off, .. } => {
                    for &head in off {
                        if let Some(mut output) = self.shown.get(head).copied() {
                            output.enabled = false;
                            self.shown.set(head, output);
                        }
                    }
                    self.show_heads_as_driven();
                }
                ConfigureError::Refused { .. } | ConfigureError::NotYet { .. } => {
                    self.show_heads_as_driven();
                }
                _ => {}
            }
        }
        configured
    }

    /// Forgets the colors KMS refused as heads were made: a later color step asks their HDR
    /// drivers again.
    pub(super) fn forget_refused_colors(&mut self) {
        for (_, h) in self.heads.iter_mut() {
            h.forget_refused_color();
        }
    }

    /// Shows each driven head's power and color as it is driven, after a configuration's
    /// rollback drove heads again in the modes they had: a head made anew is on (a modeset
    /// makes a head on), and shows SDR where KMS refused the color the app wanted of it then
    /// (its start color fell back). Its mode, position, scale and transform are those shown,
    /// which the rollback read.
    fn show_heads_as_driven(&mut self) {
        for (head, h) in self.heads.iter() {
            let Some(mut output) = self.shown.get(head).copied() else {
                continue;
            };
            output.power = match h.power {
                HeadPower::On => Power::On,
                HeadPower::TurningOff | HeadPower::Off => Power::Off,
            };
            if h.color_refused() {
                output.color = DesiredColor::Sdr;
            }
            self.shown.set(head, output);
        }
    }

    /// Takes as shown what the heads' HDR drivers show (m2-plan O8): a head whose switch to
    /// HDR rolled back (after kokectl's answer), or whose activation fell back to SDR, shows
    /// SDR, and keeps it ([`OutputWishes::kept_color`]), so that the next change starts from
    /// what it shows (and asking for HDR again switches it). A switch still running is left
    /// to end: its driver takes the new color only then.
    pub(super) fn follow_driven_colors(&mut self) {
        let DrivenColors {
            wishes,
            desired,
            shown,
        } = self.colors_as_driven();
        self.wishes = wishes;
        self.desired = desired;
        self.shown = shown;
    }

    /// A head's driver fell back to SDR from the HDR the app wants of it (an activation or a
    /// resume could not show it; CP-M5b-2 I4-02): once the session is active and no switch
    /// runs, the app takes SDR as shown and no longer wants HDR of it
    /// ([`Self::follow_driven_colors`]), and the heads are configured for what it wants then,
    /// without a kokectl request: the mode SDR asks (143.998 Hz, not HDR's 60 Hz).
    pub(super) fn follow_sdr_fallbacks(&mut self) {
        let switching = self.heads.iter().any(|(_, h)| h.hdr.held());
        if !self.sdr_fallbacks || !self.session.is_active() || self.stop.is_stopping() || switching
        {
            return;
        }
        self.sdr_fallbacks = false;
        self.follow_driven_colors();
        if let Err(e) = self.want(self.wishes.clone()) {
            tracing::warn!(%e, "the heads that fell back to SDR stay as they are");
        }
    }

    /// The settled color after a fallback or automatic restoration. Only a color switch
    /// can roll back asynchronously. A modeset makes a new head and settles in configure.
    fn color_to_keep(&self, head: HeadId) -> Option<DesiredColor> {
        color_after_switch(
            &self.heads.get(head)?.hdr,
            self.shown.get(head)?.color,
            &self.wishes,
            self.identity_of(head).as_ref(),
        )
    }

    /// What the app would want and show once it took the colors the heads' HDR drivers show
    /// ([`Self::follow_driven_colors`]), without taking them: `kokectl output test` tests
    /// from there, as a change would (cp-m5a-4-review G2-3).
    pub(super) fn colors_as_driven(&self) -> DrivenColors {
        let mut driven = DrivenColors {
            wishes: self.wishes.clone(),
            desired: self.desired.clone(),
            shown: self.shown.clone(),
        };
        let mut kept = false;
        for (head, _) in self.heads.iter() {
            let Some(mut shown) = driven.shown.get(head).copied() else {
                continue;
            };
            let Some(color) = self.color_to_keep(head) else {
                continue;
            };
            shown.color = color;
            driven.shown.set(head, shown);
            if let Some(identity) = self.identity_of(head) {
                driven.wishes = driven.wishes.kept_color(&identity, color);
                kept = true;
            }
        }
        if kept {
            driven.desired = self.wanted(&driven.wishes, &driven.shown);
        }
        driven
    }

    /// What the app wants of the connected heads for `wishes`, the heads showing `shown`: HDR
    /// in a mode the rules of `config.toml` allow (m5b-plan H1a: `output_config::hdr_modes`;
    /// the mode asked for SDR stays what `hdr off` goes back to).
    pub(super) fn wanted(&self, wishes: &OutputWishes, shown: &DesiredOutputs) -> DesiredOutputs {
        let heads = self.configured.heads();
        let rules = output_config::rules(&self.runtime.state().config().outputs);
        output_config::hdr_modes(&wishes.desired(heads), shown, heads, &rules)
    }

    /// The monitor of `head`, if it is connected.
    pub(super) fn identity_of(&self, head: HeadId) -> Option<HeadIdentity> {
        self.configured
            .heads()
            .iter()
            .find(|h| h.id == head)
            .map(|h| h.identity.clone())
    }

    /// The monitor of the connected head named `output`.
    pub(super) fn monitor_of(&self, output: &str) -> Result<HeadIdentity, OutputChangeError> {
        self.configured
            .heads()
            .iter()
            .find(|head| head.identity.connector == output)
            .map(|head| head.identity.clone())
            .ok_or_else(|| OutputChangeError::UnknownOutput(output.to_owned()))
    }

    /// The monitor of the connected head named `output`, whose power is its own: a mirror's
    /// follows its source's.
    fn monitor_with_own_power(&self, output: &str) -> Result<HeadIdentity, OutputChangeError> {
        let monitor = self.monitor_of(output)?;
        let heads = self.configured.heads().iter();
        let shown = heads
            .filter(|head| head.identity == monitor)
            .find_map(|head| self.shown.get(head.id));
        match shown.filter(|o| o.enabled).map(|o| o.shows) {
            Some(Shows::Mirror(source)) => Err(OutputChangeError::MirrorPower {
                output: output.to_owned(),
                mirrored: self.name_of(source),
            }),
            _ => Ok(monitor),
        }
    }

    /// Reads `outputs.toml` again (a reload of the configuration) and configures the heads
    /// for what it asks now, under the runtime changes; the files it corrects their colors with
    /// are read again too. A file that cannot be read, or that asks for what the heads cannot
    /// be driven as, leaves the outputs as they are (a WARN); while the session is paused, the
    /// activation configures the heads. One no CRTC was left for while a lease has one is read
    /// again as a lease ends (`serve_leases`).
    pub(super) fn reload_outputs(&mut self) {
        self.auto_hdr.reset_timers();
        self.corrections.read_again();
        for (_, h) in self.heads.iter_mut() {
            h.output.scene_mut().forget_refused_correction();
        }
        self.reload_waits_for_lease = false;
        let wishes = match self.wishes.reloaded() {
            Ok(Some(wishes)) => wishes,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(%e, "outputs.toml is not reloaded; the outputs stay as they are");
                return;
            }
        };
        if !self.session.is_active() {
            self.desired = self.wanted(&wishes, &self.shown);
            self.wishes = wishes;
            return;
        }
        match self.want_changed(wishes) {
            Ok(_refused) => tracing::info!("outputs.toml reloaded"),
            Err(e) => {
                self.reload_waits_for_lease = !self.kms.leased_crtcs().is_empty()
                    && matches!(
                        e,
                        OutputChangeError::Refused(ConfigureOutputsError::Modes(
                            ControlError::Configure(ConfigureError::NoCrtc(_))
                        ))
                    );
                tracing::warn!(
                    %e,
                    again_after_the_lease = self.reload_waits_for_lease,
                    "the outputs cannot be driven as outputs.toml asks; they stay as they are"
                );
            }
        }
    }

    /// Makes `wishes` what the app wants, and configures the heads for it (what the app
    /// wants then is what the configuration reads). The heads the app wants and KMS refused
    /// stay off. On a refusal, the wishes and what the app wants stay as they were (a head
    /// the refusal turned off is shown off; one its rollback drove again is shown on, and SDR
    /// where its color was refused then, and the next change asks for the power and the color
    /// the app wants of it: kokectl's change does not put them back itself, unlike an
    /// output-management one, `heads_change`). A change of a monitor's VRR mode carries the
    /// VRR its head's policy would want then into the TEST and the head's first modeset, as an
    /// output-management change does (`vrr_asks_of`; J-4050). Returns the color and power
    /// steps the backend refused (see [`Self::unwish_refused`]).
    pub(super) fn want(
        &mut self,
        wishes: OutputWishes,
    ) -> Result<Vec<RefusedOutputStep>, ConfigureOutputsError> {
        self.want_asked(wishes, &[], &[])
    }

    /// [`Self::want`] of `wishes` the user changed (kokectl, `outputs.toml`): what they ask of a
    /// panel under the closed lid is TESTed first ([`Self::test_covered`]), and the heads KMS
    /// refused are tried again as they are wanted now if nothing would show the desktop
    /// otherwise.
    pub(super) fn want_changed(
        &mut self,
        wishes: OutputWishes,
    ) -> Result<Vec<RefusedOutputStep>, OutputChangeError> {
        let driven = self.colors_as_driven();
        let vrr = self.vrr_asks_of(&wishes);
        self.test_covered(&driven, &wishes, &vrr)?;
        let retried = self.refused_but_needed(&driven, &wishes);
        let before = self.desired.clone();
        let refused = (self.want_asked(wishes, &[], &retried)).map_err(|e| self.refusal(e))?;
        if self.desired != before {
            self.retry.anew();
        }
        Ok(refused)
    }

    /// [`refused_but_needed`] for `wishes`, the app wanting and the heads showing what `driven`
    /// says.
    pub(super) fn refused_but_needed(
        &self,
        driven: &DrivenColors,
        wishes: &OutputWishes,
    ) -> Vec<HeadId> {
        let desired = self.wanted(wishes, &driven.shown);
        let heads = self.configured.heads();
        refused_but_needed(heads, &desired, &driven.desired, &driven.shown)
    }

    /// [`Self::want`] of `wishes`, which `asks` (each monitor's power asks, in order) made of
    /// the wishes now: a monitor's power the backend refused is unwished by the last on
    /// asked of it ([`Self::unwish_refused_asks`]), and no head's power waits for a mode the
    /// app wants and KMS refused, or was busy for ([`DesiredOutputs::power_alone`]). The heads
    /// of `retried` are tried again if KMS refused them.
    pub(super) fn want_asked(
        &mut self,
        wishes: OutputWishes,
        asks: &[(HeadIdentity, PowerAsk)],
        retried: &[HeadId],
    ) -> Result<Vec<RefusedOutputStep>, ConfigureOutputsError> {
        let power_alone = !asks.is_empty();
        let desired = if power_alone {
            let desired = self.wanted(&wishes, &self.shown);
            let heads = self.configured.heads();
            let powered = wishes.wanted_powered(&self.wishes, heads, desired, &self.desired);
            powered.power_alone(&self.desired)
        } else {
            self.wanted(&wishes, &self.shown)
        };
        let heads = self.configured.heads();
        let mut target = refused_kept_off(heads, &desired, &self.desired, &self.shown, retried);
        if power_alone {
            target = target.power_alone(&self.shown);
        }
        let vrr = self.vrr_asks_of(&wishes);
        let configured = self.configure_heads_keeping_refused_colors(
            &target,
            &desired,
            &vrr,
            OnRefusedTest::Refuse,
        );
        self.forget_refused_colors();
        if configured.is_err() {
            self.power_off_again();
        }
        let configured = configured?;
        self.shown = configured.shown;
        let before = std::mem::replace(&mut self.wishes, wishes);
        self.desired = desired;
        let refused = self.unwish_refused_asks(configured.refused, Some((&before, asks)));
        if configured.relayout {
            self.lay_out_heads();
        }
        self.finish_hdr_plans(&configured.unfinished);
        Ok(refused)
    }

    /// The rollback of a configuration KMS refused drives heads anew, on: those that are to be off go
    /// off again.
    fn power_off_again(&mut self) {
        let mut target = self.shown.clone();
        for head in self.configured.heads() {
            if let (Some(wanted), Some(shown)) =
                (self.desired.enabled(head.id), self.shown.enabled(head.id))
                && wanted.power == Power::Off
            {
                target.set(head.id, shown.powered(Power::Off));
            }
        }
        if target == self.shown {
            return;
        }
        let desired = self.desired.clone();
        match self.configure_heads(&target, &desired, OnRefusedTest::Refuse) {
            Ok(configured) => {
                self.shown = configured.shown;
                self.unwish_refused(configured.refused);
            }
            Err(e) => tracing::warn!(%e, "the outputs that KMS lit again stay on"),
        }
    }

    /// `refused`, the steps the backend refused, by the names of their outputs. The power or
    /// the color a head refused is no longer wanted (what the head shows is, and a color is
    /// kept: [`OutputWishes::kept_color`]), so that no later change asks for it again:
    /// asking for it again tries it again (m2-plan O8: HDR refused after a mode change leaves
    /// the new mode in SDR).
    pub(super) fn unwish_refused(&mut self, refused: Vec<RefusedStep>) -> Vec<RefusedOutputStep> {
        self.unwish_refused_asks(refused, None)
    }

    /// [`Self::unwish_refused`] of a configuration that carried out `asked`'s power asks
    /// (each monitor's, in order) made of its wishes: a monitor's refused power is unwished
    /// by the last on asked of it and the wishes before (`OutputWishes::kept_power`; CP-M6-3
    /// G1-1: a refused wake leaves it the input's to ask again).
    fn unwish_refused_asks(
        &mut self,
        refused: Vec<RefusedStep>,
        asked: Option<(&OutputWishes, &[(HeadIdentity, PowerAsk)])>,
    ) -> Vec<RefusedOutputStep> {
        let heads = self.configured.heads();
        let wished = self.wishes.clone();
        let mut named = Vec::new();
        let mut unwished = false;
        for RefusedStep { head, step, error } in refused {
            let identity = heads.iter().find(|h| h.id == head).map(|h| &h.identity);
            if let (Some(identity), Some(shown)) = (identity, self.shown.get(head)) {
                self.wishes = match step {
                    Step::Power(_) => {
                        self.retry.refused(self.runtime.now());
                        self.wishes.power_refused(identity, shown, asked)
                    }
                    Step::Color(_) => self.wishes.kept_color(identity, shown.color),
                };
                unwished = true;
            }
            let output = identity.map_or_else(|| format!("{head:?}"), |i| i.connector.clone());
            named.push(RefusedOutputStep {
                output,
                step,
                error,
            });
        }
        if unwished {
            // Nobody asked KMS yet for a panel that a refused monitor leaves the light to.
            let wanted = self.wanted(&self.wishes, &self.shown);
            let before = asked.map_or(&wished, |(before, _)| before);
            self.desired = (self.wishes).wanted_powered(before, heads, wanted, &self.desired);
        }
        named
    }

    /// The HDR mode plans whose color KMS refused after their modeset (`unfinished`) are
    /// undone whole (m5b-plan H1a): their color is no longer wanted ([`Self::unwish_refused`]),
    /// so the app wants their heads in SDR again, in the mode SDR asks (the one the plan left,
    /// unless the change asked for the new mode itself), and the heads are configured for it.
    /// A head that cannot be brought back stays as it is, with a WARN.
    pub(super) fn finish_hdr_plans(&mut self, unfinished: &[HdrModePlan]) {
        if unfinished.is_empty() {
            return;
        }
        for plan in unfinished {
            let (mode, _) = plan.before;
            tracing::warn!(
                connector = %self.name_of(plan.head),
                from_refresh_mhz = plan.mode.refresh_mhz,
                to_refresh_mhz = mode.refresh_mhz,
                "{HDR_PLAN_UNDONE}"
            );
        }
        let desired = self.desired.clone();
        let target = refused_kept_off(
            self.configured.heads(),
            &desired,
            &desired,
            &self.shown,
            &[],
        );
        match self.configure_heads(&target, &desired, OnRefusedTest::Refuse) {
            Ok(configured) => {
                self.shown = configured.shown;
                let _ = self.unwish_refused(configured.refused);
                if configured.relayout {
                    self.lay_out_heads();
                }
            }
            Err(e) => tracing::warn!(%e, "the heads of an undone HDR plan stay as they are"),
        }
    }

    /// The power off of `head` that KMS refused at its flip (`turn_off_at_flip`, after the
    /// configuration took it) is no longer wanted, as a power step the backend refused at
    /// once is not ([`Self::unwish_refused`]): the head shows on, and no later change asks
    /// for its power off again.
    pub(super) fn unwish_power_off(&mut self, head: HeadId) {
        if let Some(mut shown) = self.shown.get(head).copied() {
            shown.power = Power::On;
            self.shown.set(head, shown);
        }
        let Some(identity) = self.identity_of(head) else {
            return;
        };
        self.wishes = self.wishes.kept_power(&identity, Power::On, None);
        // Nor is it off with all others.
        (self.wishes).follow_put_off(self.configured.heads(), &self.shown);
        self.desired = self.wanted(&self.wishes, &self.shown);
    }

    /// Shows each driven head's output in the frame of what the head shows (its position,
    /// scale and transform): an output whose frame changed gets a new scene and its render
    /// state is invalidated, then the state follows the outputs that changed, all at once.
    pub(super) fn lay_out_heads(&mut self) {
        self.lay_out_mirrors();
        let mut changed = Vec::new();
        for (head, h) in self.heads.iter_mut() {
            let Some(was) = self.runtime.state().output_frame(h.id) else {
                continue;
            };
            let Some(wanted) = self.shown.get(head).filter(|o| o.enabled) else {
                continue;
            };
            let frame = match wanted.frame() {
                Ok(frame) => frame,
                Err(e) => {
                    tracing::warn!(connector = %h.name, %e, "the head's output cannot be shown as wanted");
                    continue;
                }
            };
            if frame == was {
                continue;
            }
            let scene = match self
                .runtime
                .renderer_mut()
                .create_output_scene(frame.mode_size())
            {
                Ok(scene) => scene,
                Err(e) => {
                    tracing::error!(%e, "cannot create the output scene");
                    self.stop
                        .stop(Stop::Fatal(LaunchErrorKind::Renderer(e).into()));
                    return;
                }
            };
            h.output.reconfigure(frame, scene, relayout(&was, &frame));
            tracing::info!(
                connector = %h.name,
                x = frame.origin().x(),
                y = frame.origin().y(),
                scale = frame.scale().as_f64(),
                "the head's output is laid out again"
            );
            changed.push((h.id, frame));
        }
        self.runtime.state_mut().outputs_changed(&changed);
    }
}

/// kokectl's requests that act: the heads' monitors change through the one path of the
/// outputs, and the supervised services restart.
impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    IpcTarget for TtyApp<C, K, V>
{
    fn change_output(&mut self, change: &OutputChange) -> Result<(), OutputChangeError> {
        Self::change_output(self, change)
    }

    fn power_outputs(&mut self, change: &PowerChange) -> Result<(), OutputChangeError> {
        Self::power_outputs(self, change)
    }

    fn mirror_output(&mut self, change: &MirrorChange) -> Result<(), OutputChangeError> {
        self.change_mirror(change)
    }

    fn mirrors(&self) -> Vec<ShownMirror> {
        let name = |head| self.name_of(head);
        let heads = self.configured.heads().iter();
        heads
            .filter_map(|head| {
                let shown = self.shown.get(head.id).filter(|o| o.enabled)?;
                let source = match shown.shows {
                    Shows::Desktop => return None,
                    Shows::Mirror(source) => Some(name(source)),
                    Shows::Black => None,
                };
                Some(ShownMirror {
                    identity: head.identity.clone(),
                    mode: shown.mode,
                    transform: shown.transform,
                    color: self.output_color(head.id),
                    source,
                })
            })
            .collect()
    }

    fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
        let handle = self.handle.clone();
        self.runtime
            .restart_service(&handle, |app| &mut app.runtime, svc)
    }

    /// What the head shows, as the next change takes it ([`Self::follow_driven_colors`]): HDR
    /// its driver went back from (or an activation fell back from) is SDR.
    fn output_color(&self, head: HeadId) -> DesiredColor {
        let Some(shown) = self.shown.get(head) else {
            return DesiredColor::Sdr;
        };
        self.heads
            .get(head)
            .and_then(|h| h.hdr.hdr_to_keep())
            .or_else(|| self.color_to_keep(head))
            .unwrap_or(shown.color)
    }

    fn end_session(&mut self) -> bool {
        self.request_exit();
        true
    }

    fn allow_gpu_lost(&self) -> bool {
        self.debug_allow_gpu_lost
    }

    fn unchecked_client_formats(&self) -> Vec<smithay::backend::allocator::Format> {
        self.runtime.unchecked_client_formats()
    }

    fn inject_gpu_lost(&mut self) {
        self.runtime.renderer_mut().gpu().mark_lost();
        self.on_device_lost(super::super::recovery::LostCause::Injected);
    }

    fn input_devices(&self, most: usize) -> crate::app::input::report::DeviceReports {
        self.device_reports(most)
    }

    fn vrr_status(&self, head: HeadId) -> Option<crate::app::vrr::VrrReport> {
        self.vrr_report(head)
    }

    fn vrr_diagnostics(
        &self,
    ) -> Vec<(
        crate::input::OutputId,
        koke_ipc::reply::OutputVrrDiagnostics,
    )> {
        self.vrr_diagnostics()
    }

    fn test_outputs(
        &mut self,
        changes: &[OutputChange],
    ) -> Result<crate::app::output_change::TestedOutputs, OutputChangeError> {
        Self::test_outputs(self, changes)
    }

    fn recent_frames(
        &mut self,
    ) -> Vec<(
        crate::input::OutputId,
        Vec<crate::app::frame_times::RecentFrame>,
    )> {
        let runtime = &self.runtime;
        self.heads
            .ids()
            .into_iter()
            .filter_map(|head| {
                let h = self.heads.get_mut(head)?;
                h.recent.settle(|point| runtime.frame_times(point));
                Some((h.id, h.recent.frames().copied().collect()))
            })
            .collect()
    }

    fn frame_counts(
        &self,
    ) -> Vec<(
        crate::input::OutputId,
        crate::app::frame_counts::FrameCounts,
    )> {
        self.heads
            .iter()
            .map(|(_, h)| (h.id, h.counts.clone()))
            .collect()
    }
}

/// What the app wants and shows once it took the colors the heads' HDR drivers show
/// ([`TtyApp::colors_as_driven`]): its wishes, what it wants of the heads, what they show.
pub(super) struct DrivenColors {
    pub(super) wishes: OutputWishes,
    pub(super) desired: DesiredOutputs,
    pub(super) shown: DesiredOutputs,
}

/// `desired` of `heads`, but with the heads that `wanted` (what the app wanted so far)
/// enables and `shown` does not (KMS refused them) kept off: a change of the outputs does
/// not try them again, unless it names them in `retried` (an output-management client that
/// enables such a head asks for it again: J-3815).
pub(in crate::app) fn refused_kept_off(
    heads: &[Head],
    desired: &DesiredOutputs,
    wanted: &DesiredOutputs,
    shown: &DesiredOutputs,
    retried: &[HeadId],
) -> DesiredOutputs {
    let mut target = desired.clone();
    for head in heads.iter().filter(|head| !retried.contains(&head.id)) {
        let enabled = |outputs: &DesiredOutputs| outputs.get(head.id).is_some_and(|o| o.enabled);
        if enabled(wanted)
            && !enabled(shown)
            && let Some(&output) = desired.get(head.id)
        {
            let off = DesiredOutput {
                enabled: false,
                ..output
            };
            target.set(head.id, off);
        }
    }
    target
}

/// The heads KMS refused, `wanted` so far and not `shown`, if none but them would show the desktop
/// with `desired` of `heads`.
pub(in crate::app) fn refused_but_needed(
    heads: &[Head],
    desired: &DesiredOutputs,
    wanted: &DesiredOutputs,
    shown: &DesiredOutputs,
) -> Vec<HeadId> {
    if refused_kept_off(heads, desired, wanted, shown, &[]).has_a_desktop() {
        return Vec::new();
    }
    wanted.unlit_in(shown).collect()
}

/// The monitors of `heads` that `power` is asked of when it is of all outputs: those `shown`, but
/// for a mirror, which is powered as its source is; and on as well those that are `wanted` and not
/// driven, a mirror too, which may be off by its name.
pub(in crate::app) fn all_outputs(
    heads: &[Head],
    [shown, wanted]: [&DesiredOutputs; 2],
    power: Power,
) -> Vec<HeadIdentity> {
    let is_one = |head: &&Head| match shown.enabled(head.id) {
        Some(output) => !matches!(output.shows, Shows::Mirror(_)),
        None => power == Power::On && wanted.enabled(head.id).is_some(),
    };
    let monitors = heads.iter().filter(is_one);
    monitors.map(|head| head.identity.clone()).collect()
}

/// Why an output's render state is invalidated when its frame goes from `was` to `now`.
fn relayout(was: &OutputFrame, now: &OutputFrame) -> InvalidateReason {
    if was.scale() != now.scale() {
        InvalidateReason::ScaleChanged
    } else if was.mode_size() != now.mode_size() || was.transform() != now.transform() {
        InvalidateReason::Resized
    } else {
        InvalidateReason::Moved
    }
}
