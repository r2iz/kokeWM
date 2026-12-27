// SPDX-License-Identifier: GPL-3.0-or-later
//! The arbitration of the TTY's outputs (m5a-plan 3 の 22, X2; ADR-019 decision 3 and its
//! M5a addendum): a configuration's KMS steps are TESTed on the whole device before any
//! head is turned off (`TtyConfiguration::arbitrate`), each head lit as its adoption will
//! start it (its color, depth and VRR: [`DrivenHeads::start_of`]).
//!
//! What a refused TEST leads to depends on who asked: a change asked for while kokeWM runs
//! (kokectl, a reload of `outputs.toml`) is answered with the refusal, and nothing changes;
//! the start, a hotplug, an activation and the put-back of an output-management change
//! configure with [`OnRefusedTest::HeadByHead`], which WARNs and drives the heads one at a
//! time as before M5a (a head KMS refuses then stays off, and the others light). Each
//! configuration is carried out for what the app wants of the heads while it runs
//! ([`Configuring`]: what each head starts as, and its adoption, read it), which the caller
//! names with the configuration's target (CP-M6-0 P2-01: an output-management change and its
//! put-back each with their own), and with the VRR it asks of the heads it lights where that
//! is not what the VRR policy asks of them now ([`VrrAsks`]: an output-management change's
//! candidate, which its TEST and the heads' first modesets carry, and its put-back the VRR
//! from before; CP-M6-2 E1-3; and kokectl's change, J-4050). `kokectl output test` TESTs the configuration the app
//! wants now, with the changes it names, as a change would configure it (the heads KMS
//! refused kept off), every head it enables lit anew from its mode, without applying it
//! ([`TtyApp::test_outputs`], and an output-management `test` through the same
//! [`TtyApp::test_wishes`]); HDR the change asks of a head that cannot show it is refused
//! first, as the change's color step is.
//!
//! The configuration's turn is synchronous (ADR-030 decision 16): the loop reads no input
//! while it runs, and each applied turn tells how long it held the loop (an INFO with
//! `held_us`; m6-plan 5 章の W7: a p99 above 250 ms asks for the asynchronous turn).
//!
//! [`DrivenHeads::start_of`]: super::heads::DrivenHeads::start_of

use std::collections::BTreeMap;

use koke_timing::GenerationChange;

use super::TtyApp;
use super::changes::{DrivenColors, refused_kept_off};
use super::color::ColorChoiceError;
use super::heads::{Adoption, AppKms};
use super::kms_order::Admission;
use super::outputs::configuration::{
    CandidateConfig, HeadStart, NotPrepared, OnRefusedTest, PrepareError,
};
use super::vrr::VrrAsks;
use crate::app::control::{BackendControl, ConfigureMode, ControlError};
use crate::app::effects::OutputGlasses;
use crate::app::output_change::{OutputChange, OutputChangeError, TestedOutput, TestedOutputs};
use crate::app::output_config::{self, ConfigureOutputsError};
use crate::app::profiles::OutputWishes;
use crate::app::runtime::Runtime;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::device_test::TestError;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::input::OutputId;
use crate::output::configure::{
    ConfigureError, DesiredColor, DesiredOutputs, HeadId, KmsStep, Mode, OutputConfigurator as _,
    Power, plan,
};
use crate::output::drm::ScanoutChain;

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// Checks `kms` against the heads without touching KMS (`ConfigureMode::Test`), or
    /// carries it out (`Apply`) in the device's configuration turn (m5a-plan 4.11): TESTed
    /// first, then the heads turned off let their outputs go, and each head turned on gets
    /// its output (its color written, its first frame committed) at the position, scale and
    /// transform the app wants of it (`desired`, which also tells how each head starts), with
    /// the VRR `vrr` asks of the heads it lights; `on_refused` says what a refused TEST leads
    /// to. A head
    /// KMS refuses on the way brings the heads back as they were. The first frames go to the
    /// pacing. While the device is inactive there is no turn and no TEST: the chains answer
    /// that it is, as before M5a.
    pub(super) fn configure_outputs_with(
        &mut self,
        mode: ConfigureMode,
        kms: &[KmsStep],
        desired: &DesiredOutputs,
        vrr: &VrrAsks,
        on_refused: OnRefusedTest,
    ) -> Result<(), ControlError> {
        self.rebuild_before_configuring();
        let starts = self.starts(kms, desired, vrr);
        let mut device = AppKms {
            kms: &mut *self.kms,
            make: &mut self.make_chain,
        };
        let now = self.runtime.now();
        let (debug, since_start) = (&mut self.debug, now.saturating_duration_since(self.started));
        // A head's first frame has no target of its clock yet: it is drawn for now.
        let mut scene = |runtime: &mut Runtime, id: OutputId, glasses: &dyn OutputGlasses| {
            super::output_scene(runtime, debug, id, glasses, since_start, now)
        };
        let mut adoption = Adoption {
            heads: &mut self.heads,
            runtime: &mut self.runtime,
            desired,
            shown: &self.shown,
            vrr,
            rolling_back: false,
            scene: &mut scene,
        };
        let turn = self.kms_order.configure_now(self.kms_order.generation()) == Admission::Run;
        let done = match mode {
            ConfigureMode::Test => self
                .configured
                .configurator(&mut device, &mut adoption)
                .test(kms),
            ConfigureMode::Apply if turn => {
                let candidate = CandidateConfig {
                    kms: kms.to_vec(),
                    starts,
                };
                self.configured
                    .configuration(&mut device, &mut adoption, &mut self.kms_order)
                    .arbitrate(&candidate, on_refused)
            }
            ConfigureMode::Apply => self
                .configured
                .configurator(&mut device, &mut adoption)
                .apply(kms),
        };
        self.pace_first_frames();
        // The chains let go flip no more; an apply changed the device unless its TEST was
        // refused (a rollback makes chains anew), and its generation goes on.
        for crtc in self.heads.take_released_crtcs() {
            self.kms_order.flip_done(crtc);
        }
        if turn {
            let refused = matches!(done, Err(ConfigureError::TestRefused { .. }));
            self.kms_order
                .configured(mode == ConfigureMode::Apply && !refused);
            if mode == ConfigureMode::Apply {
                // From before the turn began: `now`, which its first frames are drawn for.
                let held = self.runtime.now().saturating_duration_since(now);
                let held_us = u64::try_from(held.as_micros()).unwrap_or(u64::MAX);
                tracing::info!(held_us, refused, "the configuration turn held the loop");
            }
            self.run_kms_order();
        }
        for refused in self.heads.take_refused_frames() {
            if let Some(point) = refused.hold_point(self.runtime.last_submitted()) {
                self.hold_until(point, refused.client_buffers);
            }
        }
        // The heads' frames may be seen otherwise now: the plans made before go (not after a
        // refused TEST, which changed nothing).
        if mode == ConfigureMode::Apply && !matches!(done, Err(ConfigureError::TestRefused { .. }))
        {
            for (_, h) in self.heads.iter_mut() {
                h.starts.change(GenerationChange::Configuration);
            }
            self.arm_starts();
        }
        done.map_err(ControlError::from)
    }

    /// How each head `kms` enables starts, the app wanting what `desired` says of it and the
    /// configuration asking VRR as `vrr` says.
    fn starts(
        &self,
        kms: &[KmsStep],
        desired: &DesiredOutputs,
        vrr: &VrrAsks,
    ) -> BTreeMap<HeadId, HeadStart> {
        kms.iter()
            .filter_map(|step| match *step {
                KmsStep::Enable { head, mode } => Some((head, mode)),
                KmsStep::Disable(_) => None,
            })
            .map(|(head, mode)| {
                let color = desired.get(head).map_or(DesiredColor::Sdr, |o| o.color);
                // A mirror runs at a fixed refresh (ADR-041).
                let asked = match desired.get(head) {
                    Some(output) if !output.is_laid_out() => Some(false),
                    _ => vrr.of(head, false),
                };
                (
                    head,
                    self.heads.start_of(head, color, mode.refresh_mhz, asked),
                )
            })
            .collect()
    }

    /// TESTs the configuration the app wants now with `changes` (`kokectl output test`,
    /// m5a-plan X2), as a change would configure it (from the colors the heads' HDR drivers
    /// show, without taking them: `colors_as_driven`; the heads KMS refused kept off): the
    /// rules first (as a change would be refused), and HDR its color steps ask of a head
    /// whose sink cannot show it (as the change's step would be refused; J-2156), then every
    /// head it enables lit anew in its mode, on the whole device in the configuration's
    /// turn, without applying anything. Each head it lights, with the buffer it would start
    /// with. A change of a monitor's VRR mode TESTs the VRR its head's policy would want
    /// then, as a change would carry it.
    pub(crate) fn test_outputs(
        &mut self,
        changes: &[OutputChange],
    ) -> Result<TestedOutputs, OutputChangeError> {
        if !self.session.is_active() {
            return Err(OutputChangeError::Paused);
        }
        // As a change would, from the colors the heads' HDR drivers show (G2-3).
        let driven = self.colors_as_driven();
        let changes = changes
            .iter()
            .map(|change| Ok((self.monitor_of(&change.output)?, change.settings)))
            .collect::<Result<Vec<_>, _>>()?;
        let wishes = driven.wishes.changed_many(&changes);
        // A change of a monitor's VRR mode TESTs the VRR it would ask (J-4050).
        let vrr = self.vrr_asks_of(&wishes);
        let retried = self.refused_but_needed(&driven, &wishes);
        self.test_wishes(&driven, &wishes, &retried, &vrr)
    }

    /// TESTs what a change to `wishes` would configure, the app wanting and the heads
    /// showing what `driven` says (as [`Self::test_outputs`] does after it took kokectl's
    /// changes; an output-management `test` too, which tries again the heads KMS refused that
    /// it enables, `retried`, and asks the VRR of its candidate, `vrr`), without applying
    /// anything.
    pub(super) fn test_wishes(
        &mut self,
        driven: &DrivenColors,
        wishes: &OutputWishes,
        retried: &[HeadId],
        vrr: &VrrAsks,
    ) -> Result<TestedOutputs, OutputChangeError> {
        let desired = self.wanted(wishes, &driven.shown);
        let heads = self.configured.heads();
        // What a change would configure: the heads KMS refused stay off (as `want` keeps them).
        let target = refused_kept_off(heads, &desired, &driven.desired, &driven.shown, retried);
        let names: BTreeMap<HeadId, String> = heads
            .iter()
            .map(|head| (head.id, head.identity.connector.clone()))
            .collect();
        let rules = output_config::rules(&self.runtime.state().config().outputs);
        let steps = plan(&driven.shown, &target, &rules)
            .map_err(|e| self.refusal(ConfigureOutputsError::Rules(e)))?;
        // The HDR the change asks of a head (its color step) is refused, before anything is
        // prepared, where its sink cannot show it, as the change's step would be; a head
        // whose color the change leaves starts as it shows (`start_of`).
        let hdr_steps = steps
            .color
            .iter()
            .filter(|step| matches!(step.color, DesiredColor::Hdr(_)));
        for step in hdr_steps {
            let refresh_mhz = target.get(step.head).map_or(0, |o| o.mode.refresh_mhz);
            let asked = vrr.of(step.head, false);
            if let Err(error) = self
                .heads
                .try_start_of(step.head, step.color, refresh_mhz, asked)
            {
                let refused = HdrUnshown {
                    output: names.get(&step.head).cloned().unwrap_or_default(),
                    error,
                };
                return Err(OutputChangeError::Refused(ConfigureOutputsError::Modes(
                    ControlError::Refused(Box::new(refused)),
                )));
            }
        }
        let lit: Vec<(HeadId, Mode)> = heads
            .iter()
            .filter_map(|head| {
                let wanted = target.get(head.id).filter(|o| o.enabled)?;
                Some((head.id, wanted.mode))
            })
            .collect();
        let kms: Vec<KmsStep> = heads
            .iter()
            .map(|head| match lit.iter().find(|(id, _)| *id == head.id) {
                Some(&(head, mode)) => KmsStep::Enable { head, mode },
                None => KmsStep::Disable(head.id),
            })
            .collect();
        let starts = self.starts(&kms, &desired, vrr);
        if self.kms_order.configure_now(self.kms_order.generation()) != Admission::Run {
            return Err(OutputChangeError::Paused);
        }
        let mut device = AppKms {
            kms: &mut *self.kms,
            make: &mut self.make_chain,
        };
        let candidate = CandidateConfig { kms, starts };
        let tested = self
            .configured
            .test_only(&mut device, &mut self.kms_order, &candidate);
        self.kms_order.configured(false);
        self.run_kms_order();
        let refused = |e: ConfigureError| {
            OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Configure(e)))
        };
        let formats = match tested {
            Ok(formats) => formats,
            Err(NotPrepared::Test(e @ TestError::Refused { .. })) => {
                return Err(refused(ConfigureError::TestRefused {
                    reason: e.to_string(),
                }));
            }
            Err(NotPrepared::Prepare(PrepareError::Configure(e))) => return Err(refused(e)),
            Err(NotPrepared::Test(TestError::Unavailable(_))) => {
                return Err(OutputChangeError::Paused);
            }
            Err(e) => return Err(OutputChangeError::Untested(e.to_string())),
        };
        let outputs = formats
            .into_iter()
            .filter_map(|(head, format)| {
                let &(_, mode) = lit.iter().find(|(id, _)| *id == head)?;
                Some(TestedOutput {
                    output: names.get(&head)?.clone(),
                    mode,
                    hdr: candidate
                        .starts
                        .get(&head)
                        .is_some_and(|start| start.color.hdr_metadata.is_some()),
                    format,
                })
            })
            .collect();
        self.test_covered(driven, wishes, vrr)?;
        Ok(TestedOutputs { outputs })
    }
}

/// HDR asked of an output whose sink cannot show it (`kokectl output test`'s answer, as
/// the change's color step is refused).
#[derive(Debug, thiserror::Error)]
#[error("{output}'s HDR: {error}")]
struct HdrUnshown {
    output: String,
    error: ColorChoiceError,
}

/// The TTY app as the backend of one configuration of its heads: its KMS steps are carried
/// out for what the app wants of the heads while it runs (`desired`: how each head starts,
/// and its adoption), and a TEST KMS refuses leads to what `on_refused` says; the rest is the
/// app's own.
pub(super) struct Configuring<'a, C: ScanoutChain, K: KmsSession + ConnectorColors, V: VtSwitch> {
    pub(super) app: &'a mut TtyApp<C, K, V>,
    pub(super) desired: &'a DesiredOutputs,
    /// The VRR it asks of the heads it lights, where not as asked now.
    pub(super) vrr: &'a VrrAsks,
    pub(super) on_refused: OnRefusedTest,
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    BackendControl for Configuring<'_, C, K, V>
{
    fn switch_vt(&mut self, vt: u32) -> Result<(), ControlError> {
        self.app.switch_vt(vt)
    }

    fn configure_outputs(
        &mut self,
        mode: ConfigureMode,
        kms: &[KmsStep],
    ) -> Result<(), ControlError> {
        self.app
            .configure_outputs_with(mode, kms, self.desired, self.vrr, self.on_refused)
    }

    fn set_power(&mut self, head: HeadId, power: Power) -> Result<(), ControlError> {
        self.app.set_power(head, power)
    }

    fn set_color(&mut self, head: HeadId, color: DesiredColor) -> Result<(), ControlError> {
        self.app.set_color(head, color)
    }

    fn request_exit(&mut self) {
        self.app.request_exit();
    }
}
