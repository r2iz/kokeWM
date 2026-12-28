// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY session's changes of every head at once, as output-management clients ask them
//! (m6-plan 3.18–3.22, 4.13; ADR-030 decisions 16, 17, 20; docs/design/m6-output-change.md).
//!
//! What a client asks of each head becomes the monitors' runtime wishes by one mapping
//! (`HeadWanted::output_settings`), all of them one candidate (`OutputWishes::changed_many`),
//! from the colors the heads' HDR drivers show. The gates refuse first, with nothing
//! touched: a paused session, a rebuild after a device loss that failed (kokeWM stops), a
//! change that does not name each connected head once, one that turns every head off, a mode
//! the head does not offer or a custom one, a scale out of range, VRR asked of a head that
//! cannot run it, and a mode the rules would lower (HDR above its refresh: the client would
//! be told it applied, and see another mode).
//!
//! The candidate is configured through the one path of the outputs, as kokectl's changes
//! are, with the candidate as what the app wants while the configuration runs (each head's
//! start and adoption read it; so does the VRR it asks of a head whose VRR mode it changes,
//! the value the head's VRR policy would want then, worked out without stepping the policy,
//! which its TEST and the head's first modeset carry: CP-M6-2 E1-3) and a TEST KMS refuses
//! answered with the refusal. A head KMS
//! refused before, which the app still wants but keeps off, is tried again when the change
//! enables it (the user's answer J-3815 (b)): KMS refusing it again refuses or puts back the
//! whole change. Only once every step was carried out do the wishes become the candidate. A
//! head KMS refused on the way makes the configuration drive the heads again in the modes
//! they had, which lights them (a modeset makes a head on) and leaves SDR a head whose color
//! KMS refuses then: from what they show then, the change puts back their power and color
//! (CP-M6-2 E1-1), the color KMS refused as the rollback made a head answering its color
//! step. A color or power step the backend refused (which kokectl's changes take as a
//! partial change) puts every head back from what was applied, the app wanting what it
//! wanted before while the put-back runs, one head at a time when KMS refuses its TEST
//! (lighting the heads that were lit beats leaving them dark).
//! A put-back that leaves a head off, or whose color or power is refused, fails: the heads
//! show what they show, and a power or a color they could not be given is no longer wanted.
//! HDR the rules refuse now (`config.toml` lowered them since the head showed it) is not
//! given back either: the put-back asks that head in SDR and does the rest, as if its color
//! step were refused (CP-M6-2 E1's reviewer's note (1)). The put-back asks the VRR from
//! before, and whatever it comes to, the outputs are laid out where the heads are shown then
//! (CP-M6-2 E1-2).
//! Nothing is saved into `outputs.toml`, and a candidate that was not applied whole is never
//! wanted, so no hotplug or reload brings it back.
//!
//! A `test` TESTs what the change would configure, as `kokectl output test` does, and
//! changes nothing. What either asks of a panel under the closed lid is TESTed as if it were
//! open ([`TtyApp::test_covered`]).
//!
//! The change is synchronous: the loop reads no input until it ends, so its log line tells
//! how long it held the loop (`held_us`: its TEST, its turns, its steps and a put-back; each
//! applied turn also tells its own), which S11 reads against the 250 ms of CP-M6-0 P2-22.

use super::TtyApp;
use super::changes::refused_kept_off;
use super::outputs::configuration::OnRefusedTest;
use super::vrr::VrrAsks;
use crate::app::control::ControlError;
use crate::app::output_change::{
    HeadMode, HeadWanted, HeadsBackend, HeadsChange, HeadsChangeFailure, HeadsChangeOutcome,
    HeadsChangeRefusal, OutputChangeError,
};
use crate::app::output_config::{self, Configured, HdrModePlan, RefusedStep, Step};
use crate::app::profiles::OutputWishes;
use crate::app::shell::heads::served::ShowsHeads;
use crate::app::shell::heads::{HeadView, Shown, Snapshot};
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::{
    DesiredColor, DesiredOutput, DesiredOutputs, HeadId, PlanError, Shows, hdr_within_rules,
};
use crate::output::drm::ScanoutChain;

/// A change's candidate: the wishes it makes, what the app would want of the heads then,
/// the heads it enables (KMS is asked for them again if it refused them before: J-3815),
/// and the VRR it asks of the heads whose VRR modes it changes (its TEST and their first
/// modesets carry it: CP-M6-2 E1-3).
struct Candidate {
    wishes: OutputWishes,
    desired: DesiredOutputs,
    enabled: Vec<HeadId>,
    vrr: VrrAsks,
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    fn carry_out_heads_change(&mut self, change: &HeadsChange) -> HeadsChangeOutcome {
        if !self.session.is_active() {
            return HeadsChangeOutcome::Refused(HeadsChangeRefusal::Paused);
        }
        self.rebuild_before_configuring();
        if self.stop.is_stopping() {
            return HeadsChangeOutcome::Refused(HeadsChangeRefusal::NoDevice);
        }
        self.follow_driven_colors();
        let candidate = match self.candidate_of(change, &self.wishes, &self.desired, &self.shown) {
            Ok(candidate) => candidate,
            Err(refusal) => return HeadsChangeOutcome::Refused(refusal),
        };
        let driven = self.colors_as_driven();
        let tested = self.test_covered(&driven, &candidate.wishes, &candidate.vrr);
        if let Err(e) = tested {
            return HeadsChangeOutcome::Refused(test_refusal(e));
        }
        let (shown, desired) = (self.shown.clone(), self.desired.clone());
        let target = refused_kept_off(
            self.configured.heads(),
            &candidate.desired,
            &self.desired,
            &self.shown,
            &candidate.enabled,
        );
        let configured = self.configure_heads_keeping_refused_colors(
            &target,
            &candidate.desired,
            &candidate.vrr,
            OnRefusedTest::Refuse,
        );
        let configured = match configured.map_err(HeadsChangeOutcome::from) {
            Ok(configured) => {
                self.forget_refused_colors();
                configured
            }
            // The configuration drove the heads again in their modes, which lit them and may
            // have left them SDR (as shown now): the put-back gives them back the rest.
            Err(HeadsChangeOutcome::RolledBack(cause)) => {
                return self.put_heads_back(&shown, &desired, &candidate.vrr.undone(), cause);
            }
            Err(outcome) => {
                self.forget_refused_colors();
                return outcome;
            }
        };
        let Configured {
            shown: applied,
            relayout,
            refused,
            unfinished,
        } = configured;
        self.shown = applied;
        let Some(cause) = first_failure(refused, &unfinished) else {
            self.wishes = candidate.wishes;
            self.desired = candidate.desired;
            self.retry.anew();
            if relayout {
                self.lay_out_heads();
            }
            self.log_heads_applied(&desired);
            return HeadsChangeOutcome::Applied;
        };
        self.put_heads_back(&shown, &desired, &candidate.vrr.undone(), cause)
    }

    /// Configures the heads from what they show back to `shown`, the app wanting `desired`
    /// (what it wanted before the change, which it never stopped wanting) while that runs,
    /// and asking `vrr` (the VRR from before) of the heads it lights. HDR of `shown` the rules
    /// refuse now (they were lowered since it was shown) is not given back: the head is put
    /// back in SDR, as if its color step had been refused (CP-M6-2 E1's reviewer's note (1)).
    /// The outputs are laid out where the heads are shown then, whatever the configuration
    /// came to (CP-M6-2 E1-2).
    fn put_heads_back(
        &mut self,
        shown: &DesiredOutputs,
        desired: &DesiredOutputs,
        vrr: &VrrAsks,
        cause: HeadsChangeFailure,
    ) -> HeadsChangeOutcome {
        let rules = output_config::rules(&self.runtime.state().config().outputs);
        let (target, beyond_rules) = hdr_within_rules(&self.shown, shown, &rules);
        let mut desired = desired.clone();
        let mut refused = Vec::with_capacity(beyond_rules.len());
        for error in beyond_rules {
            let PlanError::HdrRefresh { head, .. } = error;
            let (Some(&asked), Some(&wanted)) = (shown.get(head), desired.get(head)) else {
                continue;
            };
            desired.set(
                head,
                DesiredOutput {
                    color: DesiredColor::Sdr,
                    ..wanted
                },
            );
            refused.push(RefusedStep {
                head,
                step: Step::Color(asked.color),
                error: ControlError::Refused(Box::new(error)),
            });
        }
        let configured = self.configure_heads_keeping_refused_colors(
            &target,
            &desired,
            vrr,
            OnRefusedTest::HeadByHead,
        );
        self.forget_refused_colors();
        if let Ok(configured) = &configured {
            self.shown = configured.shown.clone();
        }
        self.lay_out_heads();
        let whole = match configured {
            Ok(configured) => {
                let whole = refused.is_empty()
                    && configured.refused.is_empty()
                    && configured.unfinished.is_empty();
                refused.extend(configured.refused);
                let _ = self.unwish_refused(refused);
                self.finish_hdr_plans(&configured.unfinished);
                whole
            }
            Err(e) => {
                tracing::error!(%e, "the heads cannot be put back as they were");
                let _ = self.unwish_refused(refused);
                false
            }
        };
        if whole {
            return HeadsChangeOutcome::RolledBack(cause);
        }
        let off = self
            .configured
            .heads()
            .iter()
            .map(|head| head.id)
            .filter(|&head| {
                let on = |outputs: &DesiredOutputs| outputs.get(head).is_some_and(|o| o.enabled);
                on(shown) && !on(&self.shown)
            })
            .collect();
        HeadsChangeOutcome::RollbackFailed { cause, off }
    }

    /// The candidate of `change` over `wishes`, the app wanting `desired` and the heads
    /// showing `shown`; or why the gates refuse it.
    fn candidate_of(
        &self,
        change: &HeadsChange,
        wishes: &OutputWishes,
        desired: &DesiredOutputs,
        shown: &DesiredOutputs,
    ) -> Result<Candidate, HeadsChangeRefusal> {
        let heads = self.configured.heads();
        let named_once = heads.iter().all(|head| {
            change
                .heads
                .iter()
                .filter(|(identity, _)| *identity == head.identity)
                .count()
                == 1
        });
        if !named_once || change.heads.len() != heads.len() {
            return Err(HeadsChangeRefusal::Heads);
        }
        if change
            .heads
            .iter()
            .all(|(_, wanted)| *wanted == HeadWanted::Disabled)
        {
            return Err(HeadsChangeRefusal::AllOff);
        }
        let covered = wishes.covered(heads);
        let mut asks = Vec::with_capacity(heads.len());
        for (identity, wanted) in &change.heads {
            let Some(head) = heads.iter().find(|head| head.identity == *identity) else {
                return Err(HeadsChangeRefusal::Heads);
            };
            // Off as the client is told it is: it stays wanted for when the lid opens.
            if *wanted == HeadWanted::Disabled && covered.contains(&head.id) {
                continue;
            }
            let hdr = desired
                .get(head.id)
                .is_some_and(|o| matches!(o.color, DesiredColor::Hdr(_)));
            let mut settings = wanted.output_settings(head, hdr, wishes.vrr_mode(identity))?;
            // A client is told a mirror lies where its source does and runs at a fixed refresh:
            // it keeps its own position and VRR mode for when it ends (ADR-041).
            if shown.get(head.id).is_some_and(mirrors) {
                settings.position = None;
                settings.vrr = None;
            }
            asks.push((identity.clone(), settings));
        }
        let wishes = wishes.changed_many(&asks);
        let desired = self.wanted(&wishes, shown);
        // A mirror left without its source may show black.
        if !desired.has_a_desktop() {
            return Err(HeadsChangeRefusal::AllOff);
        }
        let rules = output_config::rules(&self.runtime.state().config().outputs);
        for (identity, wanted) in &change.heads {
            let HeadWanted::Enabled(settings) = wanted else {
                continue;
            };
            let Some(head) = heads.iter().find(|head| head.identity == *identity) else {
                continue;
            };
            let Some(output) = desired.get(head.id) else {
                continue;
            };
            if let Some(HeadMode::Listed(asked)) = settings.mode
                && output.mode != asked
            {
                return Err(match output.color {
                    DesiredColor::Hdr(_) => HeadsChangeRefusal::Rules(PlanError::HdrRefresh {
                        head: head.id,
                        refresh_mhz: asked.refresh_mhz,
                        max_mhz: rules.hdr_max_refresh_mhz,
                    }),
                    DesiredColor::Sdr | DesiredColor::Sdr10 => {
                        HeadsChangeRefusal::Mode { head: head.id }
                    }
                });
            }
            if settings.adaptive_sync == Some(true)
                && !self.heads.vrr_capable(head.id, output.mode.refresh_mhz)
            {
                return Err(HeadsChangeRefusal::Setting { head: head.id });
            }
        }
        let enabled = change
            .heads
            .iter()
            .filter(|(_, wanted)| matches!(wanted, HeadWanted::Enabled(_)))
            .filter_map(|(identity, _)| heads.iter().find(|h| h.identity == *identity))
            .map(|head| head.id)
            .collect();
        let vrr = self.vrr_asks_of(&wishes);
        Ok(Candidate {
            wishes,
            desired,
            enabled,
            vrr,
        })
    }

    /// One INFO a head once a change is applied (m6-s11 2's s11-outputs): its connector, the
    /// heads' count, whether it is driven, its mode and scale as shown (`-` when off), its VRR
    /// as its presenter applied it last (`on` / `off`), its color as shown (`color`), as wanted
    /// (`wish`) and as wanted before the change (`wish_before`; `sdr` / `hdr`). S11 reads a
    /// hotplug's reapply against the last of them, and that a change kept the colors wanted.
    fn log_heads_applied(&self, desired_before: &DesiredOutputs) {
        let heads = self.configured.heads();
        let color = |outputs: &DesiredOutputs, head: HeadId| match outputs.get(head) {
            Some(DesiredOutput {
                color: DesiredColor::Hdr(_),
                ..
            }) => "hdr",
            _ => "sdr",
        };
        for head in heads {
            let shown = self.shown.get(head.id).filter(|o| o.enabled);
            let vrr = self
                .heads
                .get(head.id)
                .and_then(|h| h.output.presenter().vrr().applied)
                == Some(true);
            tracing::info!(
                connector = %head.identity.connector,
                heads = heads.len(),
                enabled = shown.is_some(),
                mode = %shown.map_or("-".to_owned(), |o| {
                    format!("{}x{}@{}", o.mode.size.w(), o.mode.size.h(), o.mode.refresh_mhz)
                }),
                scale = %shown.map_or("-".to_owned(), |o| o.scale.as_f64().to_string()),
                vrr = %if vrr { "on" } else { "off" },
                color = %color(&self.shown, head.id),
                wish = %color(&self.desired, head.id),
                wish_before = %color(desired_before, head.id),
                "a head as the heads change left it"
            );
        }
    }

    /// One line for `outcome`: INFO when applied, a WARN for a refusal, an ERROR for a
    /// rollback (the head by its connector, the step, the reason); each with how long the
    /// change held the loop (`held_us`: the input waited at most that long while it ran).
    fn log_heads_change(&self, outcome: &HeadsChangeOutcome, held_us: u64) {
        match outcome {
            HeadsChangeOutcome::Applied => tracing::info!(held_us, "the heads changed"),
            HeadsChangeOutcome::Refused(refusal) => tracing::warn!(
                %refusal,
                held_us,
                "the heads change was refused; nothing changed"
            ),
            HeadsChangeOutcome::RolledBack(cause) => tracing::error!(
                connector = %self.name_of(cause.head()),
                %cause,
                held_us,
                "the heads change was rolled back"
            ),
            HeadsChangeOutcome::RollbackFailed { cause, off } => tracing::error!(
                connector = %self.name_of(cause.head()),
                %cause,
                off = ?off.iter().map(|&head| self.name_of(head)).collect::<Vec<_>>(),
                held_us,
                "the heads change could not be rolled back"
            ),
        }
    }
}

/// The first step of a configuration that was not carried out: a color or power step the
/// backend refused, or an HDR mode plan left unfinished.
fn first_failure(
    refused: Vec<RefusedStep>,
    unfinished: &[HdrModePlan],
) -> Option<HeadsChangeFailure> {
    if let Some(RefusedStep { head, step, error }) = refused.into_iter().next() {
        return Some(HeadsChangeFailure::Step {
            head,
            step,
            reason: error.to_string(),
        });
    }
    unfinished
        .first()
        .map(|plan| HeadsChangeFailure::HdrPlan { head: plan.head })
}

/// Why a TEST of a heads change refuses it.
fn test_refusal(error: OutputChangeError) -> HeadsChangeRefusal {
    match error {
        OutputChangeError::Paused => HeadsChangeRefusal::Paused,
        OutputChangeError::Unsupported => HeadsChangeRefusal::Unsupported,
        OutputChangeError::UnknownOutput(_) => HeadsChangeRefusal::Heads,
        OutputChangeError::Rules { error, .. } => HeadsChangeRefusal::Rules(error),
        OutputChangeError::Refused(e) => match HeadsChangeOutcome::from(e) {
            HeadsChangeOutcome::Refused(refusal) => refusal,
            // A TEST touches nothing: no head is applied, so none is put back.
            HeadsChangeOutcome::RolledBack(cause)
            | HeadsChangeOutcome::RollbackFailed { cause, .. } => {
                HeadsChangeRefusal::Test(cause.to_string())
            }
            HeadsChangeOutcome::Applied => HeadsChangeRefusal::Test(String::new()),
        },
        e @ (OutputChangeError::StepsRefused(_)
        | OutputChangeError::NotSaved(_)
        | OutputChangeError::Mirror { .. }
        | OutputChangeError::MirrorPower { .. }
        | OutputChangeError::Untested(_)) => HeadsChangeRefusal::Test(e.to_string()),
    }
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    HeadsBackend for TtyApp<C, K, V>
{
    /// Carries `change` out whole, or not at all (see the module); a WARN tells a refusal,
    /// an ERROR a rollback, and each line how long the change held the loop.
    fn change_heads(&mut self, change: &HeadsChange) -> HeadsChangeOutcome {
        let began = self.runtime.now();
        let outcome = self.carry_out_heads_change(change);
        let held = self.runtime.now().saturating_duration_since(began);
        let held_us = u64::try_from(held.as_micros()).unwrap_or(u64::MAX);
        self.log_heads_change(&outcome, held_us);
        outcome
    }

    /// TESTs what `change` would configure, from the colors the heads' HDR drivers show
    /// (without taking them), and applies nothing: the gates of [`Self::change_heads`],
    /// then the TEST of the whole device in the configuration's turn.
    fn test_heads(&mut self, change: &HeadsChange) -> Result<(), HeadsChangeRefusal> {
        if !self.session.is_active() {
            return Err(HeadsChangeRefusal::Paused);
        }
        let driven = self.colors_as_driven();
        let candidate =
            self.candidate_of(change, &driven.wishes, &driven.desired, &driven.shown)?;
        self.test_wishes(
            &driven,
            &candidate.wishes,
            &candidate.enabled,
            &candidate.vrr,
        )
        .map(drop)
        .map_err(test_refusal)
    }
}

/// Whether `output` mirrors another head.
fn mirrors(output: &DesiredOutput) -> bool {
    output.enabled && matches!(output.shows, Shows::Mirror(_))
}

/// How `head` is shown, as the clients are told it while it is enabled: a mirror lies where
/// its source does (ADR-041 decision 8).
fn shown_as(shown: &DesiredOutputs, head: HeadId) -> Option<Shown> {
    let output = shown.get(head).filter(|o| o.enabled)?;
    let place = match output.shows {
        Shows::Mirror(source) => shown.get(source).unwrap_or(output),
        Shows::Desktop | Shows::Black => output,
    };
    Some(Shown {
        mode: output.mode,
        position: place.position,
        scale: output.scale,
        transform: output.transform,
    })
}

/// Builds a [`Snapshot`] from the TTY backend's configured heads, applied output settings,
/// and per-head applied adaptive-sync state.
fn build_heads_snapshot(
    configured: &super::outputs::TtyHeads,
    shown: &crate::output::configure::DesiredOutputs,
    adaptive_sync: impl Fn(crate::output::configure::HeadId) -> bool,
) -> Snapshot {
    let heads = configured
        .heads()
        .iter()
        .map(|head| HeadView {
            id: head.id,
            identity: head.identity.clone(),
            physical_mm: configured.size_mm(head.id),
            modes: head.modes.clone(),
            preferred: configured.preferred(head.id).to_vec(),
            shown: shown_as(shown, head.id),
            adaptive_sync: adaptive_sync(head.id),
        })
        .collect();
    Snapshot::new(heads)
}

/// Allocation-free check whether [`build_heads_snapshot`] would equal `told`.
fn heads_match(
    configured: &super::outputs::TtyHeads,
    shown: &crate::output::configure::DesiredOutputs,
    adaptive_sync: impl Fn(crate::output::configure::HeadId) -> bool,
    told: &Snapshot,
) -> bool {
    let configured_heads = configured.heads();
    let prev = told.heads();
    if configured_heads.len() != prev.len() {
        return false;
    }
    configured_heads.iter().zip(prev).all(|(head, view)| {
        view.id == head.id
            && view.identity == head.identity
            && view.physical_mm == configured.size_mm(head.id)
            && view.modes == head.modes
            && view.preferred == configured.preferred(head.id)
            && view.shown == shown_as(shown, head.id)
            && view.adaptive_sync == adaptive_sync(head.id)
    })
}

/// The heads as output-management clients are told them: each connected head with its
/// facts and modes, as it is shown (enabled while driven; its mode, position, scale and
/// transform as applied), its adaptive sync as its last flip applied it.
impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    ShowsHeads for TtyApp<C, K, V>
{
    fn heads_snapshot(&mut self) -> Snapshot {
        build_heads_snapshot(&self.configured, &self.shown, |id| {
            self.heads
                .get(id)
                .and_then(|h| h.output.presenter().vrr().applied)
                == Some(true)
        })
    }

    fn heads_unchanged(&self, told: &Snapshot) -> bool {
        heads_match(
            &self.configured,
            &self.shown,
            |id| {
                self.heads
                    .get(id)
                    .and_then(|h| h.output.presenter().vrr().applied)
                    == Some(true)
            },
            told,
        )
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Point, Scale120, Size, Transform};

    use super::{build_heads_snapshot, heads_match, shown_as};
    use crate::app::shell::heads::{HeadView, Shown, Snapshot};
    use crate::app::tty::outputs::{HeadFacts, TtyHeads};
    use crate::backend::tty::output_choice::{ConnectorFacts, ModeFacts};
    use crate::output::configure::{
        DesiredColor, DesiredOutput, DesiredOutputs, HeadId, Mode, Power, Shows,
    };

    fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
        Mode {
            size: Size::new(w, h).expect("valid mode size"),
            refresh_mhz,
        }
    }

    fn sample_heads() -> (TtyHeads, DesiredOutputs, HeadId) {
        let connector = ConnectorFacts {
            id: 10,
            name: "DP-1".into(),
            connected: true,
            modes: vec![
                ModeFacts {
                    width: 1920,
                    height: 1080,
                    refresh_mhz: 60_000,
                    preferred: true,
                },
                ModeFacts {
                    width: 1280,
                    height: 720,
                    refresh_mhz: 60_000,
                    preferred: false,
                },
            ],
            possible_crtcs: vec![1],
            current_crtc: Some(1),
            size_mm: (600, 340),
            non_desktop: false,
        };
        let facts = HeadFacts::read(connector, None);
        let configured = TtyHeads::new(&[facts]);
        let id = configured.heads()[0].id;
        let mut shown = DesiredOutputs::default();
        shown.set(
            id,
            DesiredOutput {
                enabled: true,
                mode: mode(1920, 1080, 60_000),
                position: Point::new(0, 0),
                scale: Scale120::ONE,
                transform: Transform::Normal,
                color: DesiredColor::Sdr,
                power: Power::On,
                shows: Shows::Desktop,
            },
        );
        (configured, shown, id)
    }

    #[test]
    fn heads_match_detects_every_field_change() {
        let (configured, shown, id) = sample_heads();
        let baseline = build_heads_snapshot(&configured, &shown, |_| true);
        assert!(heads_match(&configured, &shown, |_| true, &baseline));

        // Length mismatch (empty snapshot or extra head).
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &Snapshot::default()
        ));

        fn mutated(baseline: &Snapshot, edit: impl FnOnce(&mut HeadView)) -> Snapshot {
            let mut heads = baseline.heads().to_vec();
            edit(&mut heads[0]);
            Snapshot::new(heads)
        }

        // HeadId
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| v.id = HeadId(id.0 + 1))
        ));
        // HeadIdentity
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| v.identity.connector = "HDMI-A-1".into())
        ));
        // physical_mm
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| v.physical_mm = (500, 300))
        ));
        // modes
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| {
                v.modes.pop();
            })
        ));
        // preferred
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| v.preferred.clear())
        ));
        // shown: None vs Some
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| v.shown = None)
        ));
        // shown.mode
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| {
                v.shown.as_mut().expect("shown").mode = mode(1280, 720, 60_000);
            })
        ));
        // shown.position
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| {
                v.shown.as_mut().expect("shown").position = Point::new(100, 0);
            })
        ));
        // shown.scale
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| {
                v.shown.as_mut().expect("shown").scale = Scale120::from_wire(180).expect("1.5");
            })
        ));
        // shown.transform
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| {
                v.shown.as_mut().expect("shown").transform = Transform::_90;
            })
        ));
        // adaptive_sync
        assert!(!heads_match(
            &configured,
            &shown,
            |_| true,
            &mutated(&baseline, |v| v.adaptive_sync = false)
        ));
        assert!(!heads_match(&configured, &shown, |_| false, &baseline));

        // Disabled output compares against `shown: None`.
        let mut disabled = shown;
        disabled.set(
            id,
            DesiredOutput {
                enabled: false,
                mode: mode(1920, 1080, 60_000),
                position: Point::new(0, 0),
                scale: Scale120::ONE,
                transform: Transform::Normal,
                color: DesiredColor::Sdr,
                power: Power::On,
                shows: Shows::Desktop,
            },
        );
        assert!(!heads_match(&configured, &disabled, |_| true, &baseline));
        let disabled_snap = Snapshot::new(vec![HeadView {
            shown: None,
            ..baseline.heads()[0].clone()
        }]);
        assert!(heads_match(
            &configured,
            &disabled,
            |_| true,
            &disabled_snap
        ));
        // Unused Shown import sanity check (also verifies Shown equality).
        assert_eq!(
            baseline.heads()[0].shown,
            Some(Shown {
                mode: mode(1920, 1080, 60_000),
                position: Point::new(0, 0),
                scale: Scale120::ONE,
                transform: Transform::Normal,
            })
        );
    }

    /// ADR-041 decision 8: a mirror lies where its source does, in its own mode, and moves
    /// with it; one that shows black lies where its own wish puts it.
    #[test]
    fn a_mirror_is_told_as_an_enabled_head_at_its_sources_place() {
        let (_, mut shown, id) = sample_heads();
        let source = HeadId(id.0 + 1);
        let mut output = *shown.get(id).expect("the head");
        shown.set(
            source,
            DesiredOutput {
                position: Point::new(300, 40),
                scale: Scale120::from_wire(180).expect("1.5"),
                transform: Transform::_90,
                ..output
            },
        );
        output.position = Point::new(5000, 0);
        output.mode = mode(1280, 720, 60_000);
        let mut told = |shows| {
            shown.set(id, DesiredOutput { shows, ..output });
            shown_as(&shown, id).expect("enabled")
        };

        let own = Shown {
            mode: mode(1280, 720, 60_000),
            position: Point::new(5000, 0),
            scale: Scale120::ONE,
            transform: Transform::Normal,
        };
        assert_eq!(told(Shows::Black), own);
        assert_eq!(
            told(Shows::Mirror(source)),
            Shown {
                position: Point::new(300, 40),
                ..own
            }
        );
    }
}
