// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU time watch of users' shaders (M7, m7-plan 4.7's budget; G5): an output's frames
//! that drew users' shaders are timed apart ([`PassKind::User`], koke-render's
//! `PassTimes::user`), and their window trips by the rule of the other kinds (the latest 2 s,
//! at least 24 frames, at least half over twice the 2 ms budget). A trip sends every shader
//! that drew in the overrunning frames back to its fallback for the session; a reload of the
//! configuration and `kokectl effects reset` bring them back ([`UserWatch::restore`]).
//!
//! Pure, as the effects' monitor: the caller hands each settled frame with the shaders it drew
//! (by their keys, the SHA-256 of their declared words), and the events that cut the windows.
//! The app holds it in its effects' gate (`Effects`), which the draw path asks before each
//! user draw.

use std::collections::BTreeSet;

use koke_render::FrameTimes;
use koke_time::MonoTime;

use super::{BudgetMonitor, PassEffects, PassKind, Submission, Trip, WindowReport};
use crate::input::OutputId;

/// A user's shader as the watch knows it: the SHA-256 of its declared words.
pub(crate) type ShaderKey = [u8; 32];

/// The watch: see the module documentation.
#[derive(Debug)]
pub(crate) struct UserWatch(BudgetMonitor<ShaderKey>);

impl Default for UserWatch {
    fn default() -> Self {
        Self(BudgetMonitor::watching(&[PassKind::User]))
    }
}

impl UserWatch {
    /// The frame of `output` that began rendering `at` settled with `times`, having drawn
    /// `shaders`; returns the trips with something new to tell (the shaders sent back now).
    pub(crate) fn settled(
        &mut self,
        output: OutputId,
        at: MonoTime,
        times: FrameTimes,
        shaders: &BTreeSet<ShaderKey>,
    ) -> Vec<Trip<ShaderKey>> {
        let effects = shaders
            .iter()
            .fold(PassEffects::default(), |effects, &key| {
                effects.with(PassKind::User, key)
            });
        self.0.submitted(Submission {
            output,
            at,
            times,
            effects: &effects,
        })
    }

    /// Whether `shader` was sent back to its fallback for the session.
    pub(crate) fn sent_back(&self, shader: &ShaderKey) -> bool {
        self.0.reverted(*shader).is_some()
    }

    /// The shaders sent back to their fallbacks.
    pub(crate) fn sent_back_shaders(&self) -> impl Iterator<Item = ShaderKey> + '_ {
        self.0.reverted_effects().map(|(key, _)| key)
    }

    /// Brings `shader` back (every shader for `None`: a reload of the configuration, `kokectl
    /// effects reset`).
    pub(crate) fn restore(&mut self, shader: Option<ShaderKey>) {
        self.0.restore(shader);
    }

    /// The device was rebuilt: every window starts again.
    pub(crate) fn generation_changed(&mut self) {
        self.0.generation_changed();
    }

    /// `output`'s mode or size changed: its window starts again.
    pub(crate) fn output_changed(&mut self, output: OutputId) {
        self.0.output_changed(output);
    }

    /// `output` went: its window goes.
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.0.output_gone(output);
    }

    /// What each output's window holds at `now`, for `kokectl effects status` (the pass
    /// `user`).
    pub(crate) fn windows(&self, now: MonoTime) -> Vec<WindowReport> {
        self.0.windows(now)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use koke_render::{FrameTimes, PassTimes};
    use koke_time::MonoTime;

    use super::{ShaderKey, UserWatch};
    use crate::app::effects::budget::{
        BudgetMonitor, MIN_SUBMISSIONS, PassEffects, PassKind, Scope, Submission,
    };
    use crate::input::OutputId;

    const ONE: OutputId = OutputId(1);
    const TWO: OutputId = OutputId(2);
    const FRAME: Duration = Duration::from_millis(16);
    const A: ShaderKey = [0xaa; 32];
    const NONE: [ShaderKey; 0] = [];
    const B: ShaderKey = [0xbb; 32];

    /// Twice the user draws' 2 ms and a little: an overrun; and well within it.
    const OVER: u64 = 4_100;
    const UNDER: u64 = 3_900;

    fn user_times(us: u64) -> FrameTimes {
        FrameTimes::Measured(PassTimes {
            user: Some(Duration::from_micros(us)),
            ..PassTimes::default()
        })
    }

    struct Feed {
        watch: UserWatch,
        now: MonoTime,
    }

    impl Feed {
        fn new() -> Self {
            Self {
                watch: UserWatch::default(),
                now: MonoTime::from_since_origin(Duration::from_secs(10)),
            }
        }

        /// `n` frames of `output`, one frame interval apart, each with `times` and drawing
        /// `shaders`; returns the shaders sent back by them.
        fn many(
            &mut self,
            n: usize,
            output: OutputId,
            times: FrameTimes,
            shaders: &[ShaderKey],
        ) -> Vec<ShaderKey> {
            let shaders: BTreeSet<ShaderKey> = shaders.iter().copied().collect();
            let mut sent = Vec::new();
            for _ in 0..n {
                self.now = self.now.checked_add(FRAME).unwrap();
                for trip in self.watch.settled(output, self.now, times, &shaders) {
                    assert_eq!(trip.scope, Scope::Output(PassKind::User, output));
                    sent.extend(trip.reverted);
                }
            }
            sent
        }
    }

    /// The user draws' kind: a 2 ms budget, watched per output, timed by `PassTimes::user`,
    /// and none of the kinds whose overruns send the built-in effects back.
    #[test]
    fn the_user_kind_is_a_2_ms_budget_per_output() {
        assert_eq!(PassKind::User.budget(), Duration::from_millis(2));
        assert!(PassKind::User.per_output());
        assert_eq!(PassKind::User.name(), "user");
        let FrameTimes::Measured(times) = user_times(5) else {
            unreachable!();
        };
        assert_eq!(PassKind::User.time(&times), Some(Duration::from_micros(5)));
        assert_eq!(PassKind::User.time(&PassTimes::default()), None);
        assert!(!PassKind::ALL.contains(&PassKind::User));
    }

    /// The effects' monitor does not watch the user draws: their overruns trip nothing there.
    #[test]
    fn the_effects_monitor_leaves_the_user_draws_alone() {
        let mut monitor: BudgetMonitor<u8> = BudgetMonitor::default();
        let effects = PassEffects::default().with(PassKind::User, 1);
        let mut at = MonoTime::from_since_origin(Duration::from_secs(10));
        for _ in 0..2 * MIN_SUBMISSIONS {
            at = at.checked_add(FRAME).unwrap();
            let trips = monitor.submitted(Submission {
                output: ONE,
                at,
                times: user_times(OVER),
                effects: &effects,
            });
            assert!(trips.is_empty());
        }
        assert!(monitor.windows(at).is_empty());
    }

    /// At least half of 24 frames over 4 ms: the shaders the overrunning frames drew go back
    /// to their fallbacks for the session, once each.
    #[test]
    fn overrunning_frames_send_their_shaders_back() {
        let mut feed = Feed::new();
        assert_eq!(
            feed.many(MIN_SUBMISSIONS - 1, ONE, user_times(OVER), &[A]),
            NONE
        );
        assert_eq!(feed.many(1, ONE, user_times(OVER), &[A, B]), [A, B]);
        assert!(feed.watch.sent_back(&A) && feed.watch.sent_back(&B));
        assert_eq!(feed.watch.sent_back_shaders().collect::<Vec<_>>(), [A, B]);
        assert_eq!(
            feed.many(MIN_SUBMISSIONS, ONE, user_times(OVER), &[A]),
            NONE
        );
    }

    /// Frames within twice the budget trip nothing; a frame that drew no user shader is no
    /// measurement (it neither fills nor dilutes the window).
    #[test]
    fn frames_within_the_line_or_without_user_draws_trip_nothing() {
        let mut feed = Feed::new();
        assert_eq!(
            feed.many(4 * MIN_SUBMISSIONS, ONE, user_times(UNDER), &[A]),
            NONE
        );
        let mut feed = Feed::new();
        let none = FrameTimes::Measured(PassTimes::default());
        feed.many(MIN_SUBMISSIONS / 2, ONE, user_times(OVER), &[A]);
        feed.many(4 * MIN_SUBMISSIONS, ONE, none, &[A]);
        let report = feed.watch.windows(feed.now);
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].submissions, MIN_SUBMISSIONS / 2);
        assert!(!feed.watch.sent_back(&A));
    }

    /// Each output is watched apart: half the overruns on each of two outputs trip neither.
    #[test]
    fn each_output_is_watched_apart() {
        let mut feed = Feed::new();
        for _ in 0..MIN_SUBMISSIONS {
            feed.many(1, ONE, user_times(OVER), &[A]);
            feed.many(1, TWO, user_times(UNDER), &[A]);
        }
        assert!(feed.watch.sent_back(&A), "ONE's window tripped alone");
        let mut feed = Feed::new();
        for _ in 0..MIN_SUBMISSIONS / 2 {
            feed.many(1, ONE, user_times(OVER), &[A]);
            feed.many(1, TWO, user_times(OVER), &[A]);
        }
        assert!(!feed.watch.sent_back(&A));
    }

    /// A reload or `effects reset` brings the shaders back: one, or every one; a device
    /// rebuild cuts the windows.
    #[test]
    fn a_reload_or_reset_brings_the_shaders_back() {
        let mut feed = Feed::new();
        feed.many(MIN_SUBMISSIONS, ONE, user_times(OVER), &[A, B]);
        feed.watch.restore(Some(A));
        assert!(!feed.watch.sent_back(&A) && feed.watch.sent_back(&B));
        feed.watch.restore(None);
        assert!(!feed.watch.sent_back(&B));
        feed.many(MIN_SUBMISSIONS - 1, ONE, user_times(OVER), &[A]);
        feed.watch.generation_changed();
        assert_eq!(feed.many(1, ONE, user_times(OVER), &[A]), NONE);
        feed.many(2, ONE, user_times(OVER), &[A]);
        feed.watch.output_changed(ONE);
        assert!(feed.watch.windows(feed.now).is_empty());
        feed.many(2, ONE, user_times(OVER), &[A]);
        feed.watch.output_gone(ONE);
        assert!(feed.watch.windows(feed.now).is_empty());
    }
}
