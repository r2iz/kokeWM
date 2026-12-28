// SPDX-License-Identifier: GPL-3.0-or-later
//! The configuration tried again after it left heads off for something that passes: a want of
//! fds (H1-5 (a), judgment-log J-11490; W9), or a GPU or KMS that was busy
//! (`present_failures::was_busy`). A head whose first frame failed so
//! (`ConfigureError::may_light_later`) stays off but wanted, and the configuration the app
//! wants is tried again [`RETRY_AFTER`] later, and again each time it leaves heads off so,
//! until no head is left off so, each head the run left off is shown as wanted or no longer
//! wanted on, or the run went on for longer than presents may fail for want of fds
//! ([`OUT_OF_FDS_FOR`], J-10122, from its first refusal): the head then stays off until the
//! heads are configured again. The same bound for a busy GPU or KMS: nothing is lost by a try,
//! and a dark monitor nobody lights is the worst end. A head that was lit, and that the
//! configuration's rollback lit again as it was, stays so between the tries, and whatever they
//! end in. A configuration whose rollback could not drive a head again starts a run too, for the
//! head as the app wanted it before. A change of the outputs (kokectl, output management, the
//! colors the heads drive) keeps such a head off as any refused head, unless an
//! output-management client enables it again (`refused_kept_off`); while the app still wants the
//! head on, the run goes on and its next try configures what the app wants then (W10,
//! judgment-log J-12128 (1)). A try may change what the app wants as it goes (an HDR head falls
//! back to SDR, a refused step is unwished): its refusal of a head the run left off goes on with
//! the run, its 60 s counted from the run's first refusal (W9#9, W10#1). A hotplug's
//! configuration is tried whole and may start a run of its own. A run is told once (a WARN),
//! each refusal after its first at DEBUG; it ends at INFO when a try leaves no head off so, and
//! unannounced at its next try when the app no longer wants its heads on, or they are shown as
//! wanted (W10#2). Meanwhile no other way to light a head is tried (`app::always_lit`); that goes on
//! as the run ends. Output-management clients are answered the refusal as before; a head lit by a
//! retry comes to them as the heads change.

use std::time::Duration;

use koke_time::MonoTime;

use super::TtyApp;
use crate::app::control::ControlError;
use crate::app::output_config::ConfigureOutputsError;
use crate::app::present_failures::OUT_OF_FDS_FOR;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::{DesiredOutputs, HeadId};
use crate::output::drm::ScanoutChain;

/// How long after a configuration left heads off for now it is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(1);

/// A run starts: heads could not be lit for now (a WARN, once for the run).
pub(super) const FD_REFUSED: &str = "a head cannot be lit for now (kokeWM is out of open files, \
     or the GPU or KMS is busy); its configuration is tried again";
/// Each later refusal of the run (DEBUG).
pub(super) const FD_REFUSED_AGAIN: &str =
    "a head still cannot be lit; its configuration is tried again";
/// The run went on for too long (a WARN).
pub(super) const FD_GIVEN_UP: &str = "a head could not be lit for more than 60 s; it stays off \
     until the heads are configured again";
/// A try of the run (DEBUG).
pub(super) const FD_RETRY: &str = "trying again the configuration that left heads off for now";
/// The run ended: the configuration left no head off for now (INFO).
pub(super) const FD_RETRY_ENDED: &str = "no head is left off for now";

/// The run of configurations that left heads off for now, if one is under way.
#[derive(Debug, Default)]
pub(crate) struct FdRetry {
    run: Option<Run>,
    /// A try of the run is under way: [`FdRetry::due`] said so, and no refusal or end of
    /// the configuration came since.
    tried: bool,
}

/// A run of refusals of one configuration for what passes.
#[derive(Debug)]
struct Run {
    /// When its first configuration left heads off.
    since: MonoTime,
    /// What the app wanted of the heads then, or at a try since ([`FdRetry::due`]), or at a
    /// try's refusal ([`FdRetry::refused`]).
    wanted: DesiredOutputs,
    /// The heads its last refusal left off.
    heads: Vec<HeadId>,
    /// When the configuration is tried again.
    at: MonoTime,
}

/// What a configuration that left heads off for now leads to.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Retry {
    /// A run starts (it is told): the configuration is tried again at `at`.
    Starts { at: MonoTime },
    /// The run goes on: the configuration is tried again at `at`.
    Again { at: MonoTime },
    /// The run went on for longer than [`OUT_OF_FDS_FOR`]: it ends, and the configuration is
    /// not tried again.
    GivenUp,
}

impl FdRetry {
    /// A configuration of `wanted` (what the app wants of the heads) left the heads of
    /// `heads` off for now at `now`: the run of `wanted` goes on, or a run of it
    /// starts. A try of the run that refused one of the heads the run left off goes on with
    /// the run whatever it wanted then (the try changed what the app wants as it went).
    pub(crate) fn refused(
        &mut self,
        wanted: &DesiredOutputs,
        heads: &[HeadId],
        now: MonoTime,
    ) -> Retry {
        let at = now.checked_add(RETRY_AFTER).unwrap_or(now);
        let tried = std::mem::take(&mut self.tried);
        // Those the run left off before may be owed still ([`Self::due`]).
        let earlier = self.run.iter().flat_map(|run| run.heads.iter().copied());
        let mut left_off = heads.to_vec();
        left_off.extend(earlier.filter(|head| !heads.contains(head)));
        match &mut self.run {
            Some(run)
                if run.wanted == *wanted
                    || (tried && heads.iter().any(|head| run.heads.contains(head))) =>
            {
                run.wanted = wanted.clone();
                if now.saturating_duration_since(run.since) > OUT_OF_FDS_FOR {
                    self.run = None;
                    return Retry::GivenUp;
                }
                run.heads = left_off;
                run.at = at;
                Retry::Again { at }
            }
            _ => {
                self.run = Some(Run {
                    since: now,
                    wanted: wanted.clone(),
                    heads: left_off,
                    at,
                });
                Retry::Starts { at }
            }
        }
    }

    /// A configuration left no head off for now: the run ends. Whether one was
    /// under way.
    pub(crate) fn ended(&mut self) -> bool {
        self.tried = false;
        self.run.take().is_some()
    }

    /// The session is back at `now` from a pause, in which nothing was tried: the run's time
    /// counts from now.
    pub(crate) fn resumed(&mut self, now: MonoTime) {
        if let Some(run) = &mut self.run {
            run.since = now;
        }
    }

    /// Whether a try of the run is under way.
    pub(crate) fn is_trying(&self) -> bool {
        self.tried
    }

    /// When the configuration is to be tried again.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.run.as_ref().map(|run| run.at)
    }

    /// Whether the configuration will be tried again, the app wanting `wanted` of the heads and
    /// the heads showing `shown`: a head the run left off is owed that still.
    pub(crate) fn will_try(&self, wanted: &DesiredOutputs, shown: &DesiredOutputs) -> bool {
        let mut heads = self.run.iter().flat_map(|run| &run.heads);
        heads.any(|&head| is_owed(wanted, shown, head))
    }

    /// Whether the configuration is to be tried again at `now`, the app wanting `wanted` of
    /// the heads and the heads showing `shown`: once its time came, while a head the run left
    /// off is owed what the app wants of it still ([`is_owed`]; otherwise the run ends). The app
    /// wanting something else goes on with the run, which then tries `wanted`.
    pub(crate) fn due(
        &mut self,
        wanted: &DesiredOutputs,
        shown: &DesiredOutputs,
        now: MonoTime,
    ) -> bool {
        if !self.will_try(wanted, shown) {
            self.run = None;
            self.tried = false;
        }
        let Some(run) = &mut self.run else {
            return false;
        };
        if run.wanted != *wanted {
            run.wanted = wanted.clone();
        }
        self.tried = run.at <= now;
        self.tried
    }
}

/// Whether `head` is `wanted` on, and not `shown` so, whatever its power: it is dark, or lit as
/// it was before.
fn is_owed(wanted: &DesiredOutputs, shown: &DesiredOutputs, head: HeadId) -> bool {
    wanted.enabled(head).is_some_and(|wanted| {
        let shown = shown.get(head).map(|shown| shown.powered(wanted.power));
        shown != Some(*wanted)
    })
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// A configuration failed with `error`: its heads that may light later, and are owed what
    /// the app wants of them, are tried again ([`Self::follow_fd_refusals`]). None when the app
    /// wants only what it did, and the heads are as they were: what was asked is refused then.
    pub(super) fn follow_heads_left_off(&mut self, error: &ConfigureOutputsError) {
        let ConfigureOutputsError::Modes(ControlError::Configure(error)) = error else {
            return;
        };
        let left_off: Vec<HeadId> = error
            .may_light_later()
            .iter()
            .copied()
            .filter(|&head| is_owed(&self.desired, &self.shown, head))
            .collect();
        if !left_off.is_empty() {
            self.follow_fd_refusals(&left_off);
        }
    }

    /// A configuration of what the app wants left the heads of `refused` off for now
    /// (none: it left none so): the run of retries goes on, starts or ends (each told as the
    /// module says), and the retry is armed.
    pub(super) fn follow_fd_refusals(&mut self, refused: &[HeadId]) {
        if refused.is_empty() {
            if self.fd_retry.ended() {
                tracing::info!("{FD_RETRY_ENDED}");
                self.retry.waited();
            }
        } else if self.retry.may_wait() {
            let connectors: Vec<String> = refused.iter().map(|&head| self.name_of(head)).collect();
            let now = self.runtime.now();
            match self.fd_retry.refused(&self.desired, refused, now) {
                Retry::Starts { .. } => tracing::warn!(?connectors, "{FD_REFUSED}"),
                Retry::Again { .. } => tracing::debug!(?connectors, "{FD_REFUSED_AGAIN}"),
                Retry::GivenUp => {
                    tracing::warn!(?connectors, "{FD_GIVEN_UP}");
                    self.retry.waited_in_vain(now);
                }
            }
        }
        self.arm_fd_retry();
    }

    /// The retry is due: the configuration the app wants now is tried again while the run
    /// goes on ([`FdRetry::due`]; `configure_wanted`, which follows the refusals), and the
    /// outputs are laid out again. While stopping the run ends. While paused the try waits for
    /// the activation: that configures the heads for what the app wants, but as a whole, which
    /// a head KMS refuses keeps dark.
    pub(super) fn on_fd_retry_timer(&mut self) {
        self.fd_retry_timer.fired();
        let now = self.runtime.now();
        if self.stop.is_stopping() {
            self.fd_retry.ended();
        } else if !self.session.is_active() {
            return;
        } else if self.fd_retry.due(&self.desired, &self.shown, now) {
            tracing::debug!("{FD_RETRY}");
            self.configure_wanted(self.desired.clone());
            self.lay_out_heads();
        }
        self.arm_fd_retry();
    }

    /// Arms the retry's timer for the run's next try, if one is under way.
    pub(super) fn arm_fd_retry(&mut self) {
        let deadline = self.fd_retry.deadline();
        self.arm(|app| &mut app.fd_retry_timer, deadline);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_geom::{Point, Scale120, Size, Transform};
    use koke_time::MonoTime;

    use super::{FdRetry, Retry};
    use crate::output::configure::{
        ColorOverrides, DesiredColor, DesiredOutput, DesiredOutputs, HeadId, Mode, Power,
    };

    const A: HeadId = HeadId(548);
    const B: HeadId = HeadId(521);

    fn at(millis: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(1_000_000 + millis))
    }

    /// The heads of `outputs`, each enabled or not at its scale, as the app wants or shows
    /// them.
    fn heads(outputs: &[(HeadId, bool, Scale120)]) -> DesiredOutputs {
        let mut heads = DesiredOutputs::default();
        for &(head, enabled, scale) in outputs {
            heads.set(
                head,
                DesiredOutput {
                    enabled,
                    mode: Mode {
                        size: Size::new(1920, 1080).expect("a size"),
                        refresh_mhz: 60_000,
                    },
                    position: Point::new(0, 0),
                    scale,
                    transform: Transform::Normal,
                    color: DesiredColor::Sdr,
                    power: Power::On,
                    shows: crate::output::configure::Shows::Desktop,
                },
            );
        }
        heads
    }

    /// The app wanting (or showing) one head, A, `enabled` or not.
    fn wanted(enabled: bool) -> DesiredOutputs {
        heads(&[(A, enabled, Scale120::ONE)])
    }

    /// The first refusal starts a run: the configuration is tried again a second later, not
    /// before.
    #[test]
    fn a_refusal_for_want_of_fds_is_tried_again_a_second_later() {
        let mut retry = FdRetry::default();
        let (on, shown) = (wanted(true), wanted(false));

        let first = retry.refused(&on, &[A], at(0));

        assert_eq!(first, Retry::Starts { at: at(1_000) });
        assert_eq!(retry.deadline(), Some(at(1_000)));
        assert!(!retry.due(&on, &shown, at(999)), "not yet");
        assert!(retry.due(&on, &shown, at(1_000)));
    }

    /// The refusals of the same configuration go on as one run, each tried again a second
    /// after it, until the run went on for longer than 60 s: then it is given up, and
    /// nothing is due.
    #[test]
    fn refusals_of_the_same_configuration_are_one_run_until_60_s_passed() {
        let mut retry = FdRetry::default();
        let (on, shown) = (wanted(true), wanted(false));
        assert_eq!(
            retry.refused(&on, &[A], at(0)),
            Retry::Starts { at: at(1_000) }
        );

        let again: Vec<Retry> = (1..=60)
            .map(|second| retry.refused(&on, &[A], at(second * 1_000)))
            .collect();
        let after = retry.refused(&on, &[A], at(60_001));

        let each_a_second_later: Vec<Retry> = (2..=61)
            .map(|second| Retry::Again {
                at: at(second * 1_000),
            })
            .collect();
        assert_eq!(again, each_a_second_later);
        assert_eq!(after, Retry::GivenUp);
        assert_eq!(retry.deadline(), None);
        assert!(!retry.due(&on, &shown, at(70_000)));
        assert_eq!(
            retry.refused(&on, &[A], at(70_000)),
            Retry::Starts { at: at(71_000) },
            "a later refusal starts a run of its own"
        );
    }

    /// Nothing was tried while another VT was shown, for however long: a run has its 60 s from
    /// the session's return.
    #[test]
    fn a_run_kept_over_a_pause_counts_its_time_from_the_return() {
        let mut retry = FdRetry::default();
        let on = wanted(true);
        retry.refused(&on, &[A], at(0));

        retry.resumed(at(90_000));

        assert_eq!(
            retry.refused(&on, &[A], at(150_000)),
            Retry::Again { at: at(151_000) }
        );
        assert_eq!(retry.refused(&on, &[A], at(150_001)), Retry::GivenUp);
    }

    /// The app wanting another configuration, which no longer wants the head the run left off
    /// on, ends the run when its try comes: nothing is tried, and a refusal of the other
    /// configuration starts a run of its own.
    #[test]
    fn another_wanted_configuration_ends_the_run() {
        let mut retry = FdRetry::default();
        let (on, off) = (wanted(true), wanted(false));
        retry.refused(&on, &[A], at(0));

        let due = retry.due(&off, &off, at(1_000));

        assert!(!due);
        assert_eq!(retry.deadline(), None);
        assert_eq!(
            retry.refused(&off, &[A], at(1_500)),
            Retry::Starts { at: at(2_500) }
        );
        assert_eq!(
            retry.refused(&on, &[A], at(2_000)),
            Retry::Starts { at: at(3_000) },
            "each configuration's refusals are a run of their own"
        );
    }

    /// A run nobody ended yet tries nothing if it owes no head anything: whoever leaves the light
    /// to it waits in vain.
    #[test]
    fn a_run_that_owes_no_head_anything_will_not_try() {
        let mut retry = FdRetry::default();
        let (on, off) = (wanted(true), wanted(false));
        assert!(!retry.will_try(&on, &off), "no run is under way");
        retry.refused(&on, &[A], at(0));

        assert!(retry.will_try(&on, &off));
        assert!(!retry.will_try(&off, &off), "A is not wanted on any more");
        assert!(!retry.will_try(&on, &on), "A is lit");
        assert!(retry.deadline().is_some());
    }

    /// A configuration that left no head off for now ends the run.
    #[test]
    fn a_configuration_that_lights_the_heads_ends_the_run() {
        let mut retry = FdRetry::default();
        let (on, shown) = (wanted(true), wanted(false));
        retry.refused(&on, &[A], at(0));

        let ended = retry.ended();

        assert!(ended);
        assert_eq!(retry.deadline(), None);
        assert!(!retry.due(&on, &shown, at(1_000)));
        assert!(!retry.ended(), "no run is under way");
    }

    /// W10 T1 (judgment-log J-12128 (1)): the app wants another configuration while A, which
    /// the run left off, is still wanted on and shown off (kokectl changed B's scale, and the
    /// change kept A off as any refused head): the run goes on, and its try comes when it
    /// would have, for the new configuration, whose refusal goes on with the run until 60 s
    /// after its first. The run ends once A is no longer wanted on, or is shown on.
    #[test]
    fn a_run_goes_on_while_its_head_is_still_wanted_and_off_after_another_change() {
        let (one, two) = (Scale120::ONE, Scale120::from_wire(240).expect("2"));
        let both = heads(&[(A, true, one), (B, true, one)]);
        let b_scaled = heads(&[(A, true, one), (B, true, two)]);
        let a_off = heads(&[(A, false, one), (B, true, two)]);
        let a_lit = heads(&[(A, true, one), (B, true, two)]);
        let mut retry = FdRetry::default();
        assert_eq!(
            retry.refused(&both, &[A], at(0)),
            Retry::Starts { at: at(1_000) }
        );

        assert!(!retry.due(&b_scaled, &a_off, at(999)), "not yet");
        assert!(
            retry.due(&b_scaled, &a_off, at(1_000)),
            "the run goes on with the new configuration"
        );
        assert_eq!(retry.deadline(), Some(at(1_000)), "its try is kept");
        assert_eq!(
            retry.refused(&b_scaled, &[A], at(1_000)),
            Retry::Again { at: at(2_000) },
            "the new configuration's refusal goes on with the run"
        );
        assert_eq!(
            retry.refused(&b_scaled, &[A], at(60_001)),
            Retry::GivenUp,
            "60 s after the run's first refusal"
        );

        for (wanted, shown, what) in [
            (&a_off, &a_off, "A is no longer wanted on"),
            (&b_scaled, &a_lit, "A is shown on"),
        ] {
            let mut retry = FdRetry::default();
            retry.refused(&both, &[A], at(0));

            assert!(!retry.due(wanted, shown, at(1_000)), "{what}");
            assert_eq!(retry.deadline(), None, "{what}: the run ended");
        }
    }

    /// W9#9 and W10#1: a try of the run changes what the app wants of the heads as it goes
    /// (the HDR A wanted falls back to SDR: `[outputs]` lowered, or a color refused): the
    /// try's refusal of A goes on with the run (its 60 s from its first refusal), instead of
    /// starting another; without a try before it, another configuration's refusal starts a
    /// run of its own, as a hotplug's does (judgment-log J-12146 (2)).
    #[test]
    fn a_desire_changed_inside_a_try_does_not_restart_the_run() {
        let one = Scale120::ONE;
        let mut hdr = heads(&[(A, true, one), (B, true, one)]);
        let mut a_hdr = hdr.get(A).copied().expect("A");
        a_hdr.color = DesiredColor::Hdr(ColorOverrides::default());
        hdr.set(A, a_hdr);
        let sdr = heads(&[(A, true, one), (B, true, one)]);
        let a_off = heads(&[(A, false, one), (B, true, one)]);
        let mut retry = FdRetry::default();
        assert_eq!(
            retry.refused(&hdr, &[A], at(0)),
            Retry::Starts { at: at(1_000) }
        );

        assert!(retry.due(&hdr, &a_off, at(1_000)), "the try");
        assert_eq!(
            retry.refused(&sdr, &[A], at(1_000)),
            Retry::Again { at: at(2_000) },
            "the try's refusal goes on with the run"
        );
        assert_eq!(
            retry.refused(&sdr, &[A], at(60_001)),
            Retry::GivenUp,
            "60 s after the run's first refusal"
        );

        let mut retry = FdRetry::default();
        retry.refused(&hdr, &[A], at(0));
        assert_eq!(
            retry.refused(&sdr, &[A], at(500)),
            Retry::Starts { at: at(1_500) },
            "no try came: another configuration's refusal starts its own run"
        );
    }

    /// W10#2: the app wants what the run tried, and A, which the run left off, is shown on
    /// (an output-management client enabled it again, and it lit): the run ends at its try
    /// without trying, as it ends after another change.
    #[test]
    fn a_run_whose_head_is_shown_on_ends_without_a_try() {
        let both = heads(&[(A, true, Scale120::ONE), (B, true, Scale120::ONE)]);
        let mut retry = FdRetry::default();
        retry.refused(&both, &[A], at(0));

        let due = retry.due(&both, &both, at(1_000));

        assert!(!due, "A is shown on");
        assert_eq!(retry.deadline(), None, "the run ended");
    }

    /// A head the run left off, lit meanwhile as it was before (its new mode's first frame
    /// failed for now, the old one's did not), is owed what the app wants of it still.
    #[test]
    fn a_run_goes_on_while_its_head_is_lit_but_not_as_wanted() {
        let was = heads(&[(A, true, Scale120::ONE)]);
        let wanted = heads(&[(A, true, Scale120::from_wire(240).expect("2"))]);
        let mut retry = FdRetry::default();
        retry.refused(&wanted, &[A], at(0));

        assert!(retry.due(&wanted, &was, at(1_000)));
    }

    /// While A waits for its try, a change leaves B off for now: the run is both heads' then,
    /// and goes on for A when B is lit or no longer wanted.
    #[test]
    fn a_run_keeps_its_heads_when_another_head_is_left_off() {
        let one = Scale120::ONE;
        let both = heads(&[(A, true, one), (B, true, one)]);
        let a_off = heads(&[(A, false, one), (B, true, one)]);
        let moved = heads(&[
            (A, true, one),
            (B, true, Scale120::from_wire(240).expect("2")),
        ]);
        let moved_a_off = heads(&[
            (A, false, one),
            (B, true, Scale120::from_wire(240).expect("2")),
        ]);
        for (wanted, shown) in [(&both, &a_off), (&moved, &moved_a_off)] {
            let mut retry = FdRetry::default();
            retry.refused(&both, &[A], at(0));

            retry.refused(wanted, &[B], at(500));

            assert!(retry.due(wanted, shown, at(1_500)), "A is still off");
        }
    }
}
