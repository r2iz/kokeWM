// SPDX-License-Identifier: GPL-3.0-or-later
//! The order of one output's color switch (ADR-008): hold the output's drawing, wait until
//! no flip is pending, present black, apply the connector's color state, set the scanout
//! format, use the new color and present a full frame, release. A refused black frame ends
//! the switch on the original choice; a failed later step rolls back to it; a lost session
//! completes the switch on resume. Pure: it takes events and returns the actions its driver
//! runs, and treats the color choice as opaque.
//!
//! The driver reports every completed flip (`Flipped`) while it holds, and `NoFlipPending`
//! once no flip is pending after a `Hold` or a `Flipped`. It reports every `Paused` and
//! `Resumed` of the session, also while no switch runs. A step that fails because the
//! session lost the device is not refused: `Apply` and `SetFormat` end in `SessionGone`, and
//! for a present the driver reports nothing and waits for the `Paused`. A step ignores the
//! events it does not wait for.

use std::mem;

/// How a step the driver ran ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum StepResult {
    /// The step took effect.
    Ok,
    /// The step was refused or did not take effect as asked.
    Failed,
    /// The session lost the device (not DRM master, or the device is inactive): not a
    /// failure of the switch.
    SessionGone,
}

/// What happened to the output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SwitchEvent<C> {
    /// The output should show `to`; it shows `from`. During a switch `from` is not read:
    /// the request waits, and starts from the switch's result.
    Requested { from: C, to: C },
    /// No flip is pending on the output.
    NoFlipPending,
    /// A frame's flip completed.
    Flipped,
    /// The display refused the black frame (`PresentBlack`). Nothing was applied yet.
    BlackRefused,
    /// `Apply` ended.
    Applied(StepResult),
    /// `SetFormat` ended.
    FormatSet(StepResult),
    /// The display refused the first frame (`PresentFull` or `ResetStateAndPresent`).
    FirstFrameRefused,
    /// The session was paused.
    Paused,
    /// The session was resumed, and the driver applied its desired choice in full.
    Resumed,
}

/// What the driver does, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SwitchAction<C> {
    /// Stop drawing the output until `Release`.
    Hold,
    /// Present a black frame in the current format and color.
    PresentBlack,
    /// Apply this choice's connector color state (a blocking modeset; no flip is pending).
    Apply(C),
    /// Set this choice's scanout format.
    SetFormat(C),
    /// Draw the output's frames for this choice from now on.
    UseColor(C),
    /// Present a frame with full damage.
    PresentFull,
    /// Present a frame with full damage again, committing the whole display state.
    ResetStateAndPresent,
    /// Draw the output again.
    Release,
    /// Make this the desired choice, which the resume applies in full. The hold stays until
    /// the `Release` that follows `Resumed`.
    CompleteOnResume(C),
    /// The rollback failed: the output's state is unknown. Stop. The hold stays, and the
    /// waiting request is dropped.
    Fatal,
}

/// One output's color switch, and the one request that waits for it.
#[derive(Debug)]
pub(crate) struct ColorSwitch<C> {
    phase: Phase<C>,
    /// The latest request made during the switch, unless it is for the switch's goal.
    queued: Option<C>,
    /// The session is paused.
    paused: bool,
}

/// A switch on its way to `to`, before anything was applied.
#[derive(Debug)]
struct Switch<C> {
    from: C,
    to: C,
}

/// Where the steps from `Apply` on lead.
#[derive(Debug)]
enum Leg<C> {
    Forward(Switch<C>),
    /// The forward leg failed: back to the choice the switch started from.
    RollingBack {
        original: C,
    },
}

impl<C> Leg<C> {
    fn target(&self) -> &C {
        match self {
            Leg::Forward(switch) => &switch.to,
            Leg::RollingBack { original } => original,
        }
    }

    fn into_target(self) -> C {
        match self {
            Leg::Forward(switch) => switch.to,
            Leg::RollingBack { original } => original,
        }
    }
}

/// What the switch waits for.
#[derive(Debug)]
enum Phase<C> {
    Idle,
    /// The hold is asked; waits for no flip pending.
    Holding(Switch<C>),
    /// The black frame is presented; waits for its flip.
    WaitingFlip(Switch<C>),
    /// The black frame is on the screen; waits for no flip pending to apply.
    ShowingBlack(Switch<C>),
    Applying(Leg<C>),
    SettingFormat(Leg<C>),
    /// The first frame is presented, again with the whole state if `retried`.
    ShowingFirst {
        leg: Leg<C>,
        retried: bool,
    },
    /// The session is gone; waits for the resume to apply `goal`.
    Interrupted {
        goal: C,
    },
}

impl<C> Phase<C> {
    /// The choice the output ends with, if a switch runs.
    fn goal(&self) -> Option<&C> {
        match self {
            Phase::Idle => None,
            Phase::Holding(switch) | Phase::WaitingFlip(switch) | Phase::ShowingBlack(switch) => {
                Some(&switch.to)
            }
            Phase::Applying(leg) | Phase::SettingFormat(leg) | Phase::ShowingFirst { leg, .. } => {
                Some(leg.target())
            }
            Phase::Interrupted { goal } => Some(goal),
        }
    }
}

type Transition<C> = (Phase<C>, Vec<SwitchAction<C>>);

impl<C: Clone + PartialEq> ColorSwitch<C> {
    /// An idle switch of an active session.
    pub(crate) fn new() -> Self {
        Self {
            phase: Phase::Idle,
            queued: None,
            paused: false,
        }
    }

    /// Takes one event and returns the actions to run, in order.
    pub(crate) fn handle(&mut self, event: SwitchEvent<C>) -> Vec<SwitchAction<C>> {
        let phase = mem::replace(&mut self.phase, Phase::Idle);
        let (phase, actions) = self.transition(phase, event);
        self.phase = phase;
        actions
    }

    fn transition(&mut self, phase: Phase<C>, event: SwitchEvent<C>) -> Transition<C> {
        use StepResult as R;
        use SwitchAction as A;
        use SwitchEvent as E;
        match (phase, event) {
            (phase, E::Requested { from, to }) => self.request(phase, from, to),
            (phase, E::Paused) => {
                self.paused = true;
                self.interrupt(phase)
            }
            (Phase::Interrupted { goal }, E::Resumed) => {
                self.paused = false;
                self.finish(goal)
            }
            (phase, E::Resumed) => {
                self.paused = false;
                (phase, vec![])
            }
            (Phase::Holding(switch), E::NoFlipPending) => {
                (Phase::WaitingFlip(switch), vec![A::PresentBlack])
            }
            (Phase::WaitingFlip(switch), E::Flipped) => (Phase::ShowingBlack(switch), vec![]),
            (Phase::WaitingFlip(switch), E::BlackRefused) => self.finish(switch.from),
            (Phase::ShowingBlack(switch), E::NoFlipPending) => {
                let apply = A::Apply(switch.to.clone());
                (Phase::Applying(Leg::Forward(switch)), vec![apply])
            }
            (Phase::Applying(leg), E::Applied(R::Ok)) => {
                let set_format = A::SetFormat(leg.target().clone());
                (Phase::SettingFormat(leg), vec![set_format])
            }
            (Phase::SettingFormat(leg), E::FormatSet(R::Ok)) => {
                let use_color = A::UseColor(leg.target().clone());
                let phase = Phase::ShowingFirst {
                    leg,
                    retried: false,
                };
                (phase, vec![use_color, A::PresentFull])
            }
            (Phase::ShowingFirst { leg, .. }, E::Flipped) => self.finish(leg.into_target()),
            (
                Phase::ShowingFirst {
                    leg,
                    retried: false,
                },
                E::FirstFrameRefused,
            ) => {
                let phase = Phase::ShowingFirst { leg, retried: true };
                (phase, vec![A::ResetStateAndPresent])
            }
            (Phase::Applying(leg), E::Applied(R::Failed))
            | (Phase::SettingFormat(leg), E::FormatSet(R::Failed))
            | (Phase::ShowingFirst { leg, retried: true }, E::FirstFrameRefused) => self.fail(leg),
            (phase @ Phase::Applying(_), E::Applied(R::SessionGone))
            | (phase @ Phase::SettingFormat(_), E::FormatSet(R::SessionGone)) => {
                self.interrupt(phase)
            }
            (phase, _) => (phase, vec![]),
        }
    }

    /// Starts a switch, or changes what follows the running one.
    fn request(&mut self, phase: Phase<C>, from: C, to: C) -> Transition<C> {
        use SwitchAction as A;
        match phase {
            Phase::Idle if from == to => (Phase::Idle, vec![]),
            Phase::Idle if self.paused => {
                let phase = Phase::Interrupted { goal: to.clone() };
                (phase, vec![A::Hold, A::CompleteOnResume(to)])
            }
            Phase::Idle => (Phase::Holding(Switch { from, to }), vec![A::Hold]),
            Phase::Interrupted { goal } if goal == to => (Phase::Interrupted { goal }, vec![]),
            Phase::Interrupted { .. } => {
                let phase = Phase::Interrupted { goal: to.clone() };
                (phase, vec![A::CompleteOnResume(to)])
            }
            running => {
                self.queued = (running.goal() != Some(&to)).then_some(to);
                (running, vec![])
            }
        }
    }

    /// The session is gone: a running switch is completed by the resume, which applies the
    /// latest goal at once.
    fn interrupt(&mut self, phase: Phase<C>) -> Transition<C> {
        if matches!(phase, Phase::Interrupted { .. }) {
            return (phase, vec![]);
        }
        let Some(goal) = phase.goal() else {
            return (phase, vec![]);
        };
        let goal = self.queued.take().unwrap_or_else(|| goal.clone());
        let phase = Phase::Interrupted { goal: goal.clone() };
        (phase, vec![SwitchAction::CompleteOnResume(goal)])
    }

    /// A leg's step failed: roll back, or give up if the rollback failed.
    fn fail(&mut self, leg: Leg<C>) -> Transition<C> {
        match leg {
            Leg::Forward(switch) => {
                let apply = SwitchAction::Apply(switch.from.clone());
                let phase = Phase::Applying(Leg::RollingBack {
                    original: switch.from,
                });
                (phase, vec![apply])
            }
            Leg::RollingBack { .. } => {
                self.queued = None;
                (Phase::Idle, vec![SwitchAction::Fatal])
            }
        }
    }

    /// The output shows `current`: release it, and start the waiting request.
    fn finish(&mut self, current: C) -> Transition<C> {
        use SwitchAction as A;
        match self.queued.take() {
            Some(next) if next != current => {
                let phase = Phase::Holding(Switch {
                    from: current,
                    to: next,
                });
                (phase, vec![A::Release, A::Hold])
            }
            _ => (Phase::Idle, vec![A::Release]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StepResult as Step;
    use super::SwitchAction::*;
    use super::SwitchEvent::*;
    use super::{ColorSwitch, SwitchAction, SwitchEvent};

    /// A stand-in for the app's output color choice.
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    enum Choice {
        Sdr,
        Hdr,
        Other,
    }

    use Choice::{Hdr, Other, Sdr};

    type Event = SwitchEvent<Choice>;
    type Action = SwitchAction<Choice>;
    type Steps = Vec<(Event, Vec<Action>)>;

    fn requested(from: Choice, to: Choice) -> Event {
        Requested { from, to }
    }

    /// A switch that goes through: each event with the actions it returns.
    fn switch_steps(from: Choice, to: Choice) -> Steps {
        vec![
            (requested(from, to), vec![Hold]),
            (NoFlipPending, vec![PresentBlack]),
            (Flipped, vec![]),
            (NoFlipPending, vec![Apply(to)]),
            (Applied(Step::Ok), vec![SetFormat(to)]),
            (FormatSet(Step::Ok), vec![UseColor(to), PresentFull]),
            (Flipped, vec![Release]),
        ]
    }

    /// The steps a switch waits at, as the number of `switch_steps` that bring it there.
    const HOLDING: usize = 1;
    const WAITING_FLIP: usize = 2;
    const SHOWING_BLACK: usize = 3;
    const APPLYING: usize = 4;
    const SETTING_FORMAT: usize = 5;
    const SHOWING_FIRST: usize = 6;
    const STAGES: [(&str, usize); 6] = [
        ("holding", HOLDING),
        ("waiting for the flip", WAITING_FLIP),
        ("showing black", SHOWING_BLACK),
        ("applying", APPLYING),
        ("setting the format", SETTING_FORMAT),
        ("showing the first frame", SHOWING_FIRST),
    ];

    /// The rollback to `original` after the failure that asked `Apply(original)`.
    fn rollback_steps(original: Choice) -> Steps {
        vec![
            (Applied(Step::Ok), vec![SetFormat(original)]),
            (FormatSet(Step::Ok), vec![UseColor(original), PresentFull]),
            (Flipped, vec![Release]),
        ]
    }

    /// Feeds the events, checking each one's actions.
    #[track_caller]
    fn expect_steps(switch: &mut ColorSwitch<Choice>, steps: &[(Event, Vec<Action>)]) {
        for (n, (event, actions)) in steps.iter().enumerate() {
            assert_eq!(
                &switch.handle(event.clone()),
                actions,
                "step {n}: {event:?}"
            );
        }
    }

    /// A new switch from `from` to `to`, brought to the step `stage` waits at.
    #[track_caller]
    fn at_stage(stage: usize, from: Choice, to: Choice) -> ColorSwitch<Choice> {
        let mut switch = ColorSwitch::new();
        expect_steps(&mut switch, &switch_steps(from, to)[..stage]);
        switch
    }

    /// A new switch from `from` to `to` whose `Apply` failed: it is rolling back, at its
    /// `Apply(from)`.
    #[track_caller]
    fn rolling_back(from: Choice, to: Choice) -> ColorSwitch<Choice> {
        let mut switch = at_stage(APPLYING, from, to);
        expect_steps(&mut switch, &[(Applied(Step::Failed), vec![Apply(from)])]);
        switch
    }

    #[test]
    fn sdr_to_hdr_holds_shows_black_applies_sets_the_format_and_shows_a_full_frame() {
        let mut switch = ColorSwitch::new();
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr));
    }

    #[test]
    fn hdr_to_sdr_takes_the_same_steps() {
        let mut switch = ColorSwitch::new();
        expect_steps(&mut switch, &switch_steps(Hdr, Sdr));
    }

    #[test]
    fn switches_follow_one_another() {
        let mut switch = ColorSwitch::new();
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr));
        expect_steps(&mut switch, &switch_steps(Hdr, Sdr));
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr));
    }

    /// Every step waits for its own event: the others change nothing, and the switch goes
    /// on when its event comes. The black frame is presented only once no flip is pending,
    /// and the color applied only once its flip is done and no flip is pending.
    #[test]
    fn a_step_ignores_the_events_it_does_not_wait_for() {
        let others: [Event; 11] = [
            NoFlipPending,
            Flipped,
            BlackRefused,
            Applied(Step::Ok),
            Applied(Step::Failed),
            FormatSet(Step::Ok),
            FormatSet(Step::Failed),
            FirstFrameRefused,
            Resumed,
            Applied(Step::SessionGone),
            FormatSet(Step::SessionGone),
        ];
        let awaited = |stage: usize, event: &Event| match stage {
            HOLDING | SHOWING_BLACK => *event == NoFlipPending,
            WAITING_FLIP => matches!(event, Flipped | BlackRefused),
            APPLYING => matches!(event, Applied(_)),
            SETTING_FORMAT => matches!(event, FormatSet(_)),
            SHOWING_FIRST => matches!(event, Flipped | FirstFrameRefused),
            _ => unreachable!(),
        };
        for (name, stage) in STAGES {
            for event in others.iter().filter(|event| !awaited(stage, event)) {
                let mut switch = at_stage(stage, Sdr, Hdr);
                assert_eq!(switch.handle(event.clone()), vec![], "{name}: {event:?}");
                expect_steps(&mut switch, &switch_steps(Sdr, Hdr)[stage..]);
            }
        }
    }

    #[test]
    fn an_idle_switch_ignores_everything_but_requests() {
        let mut switch = ColorSwitch::new();
        for event in [
            NoFlipPending,
            Flipped,
            BlackRefused,
            Applied(Step::Ok),
            Applied(Step::Failed),
            Applied(Step::SessionGone),
            FormatSet(Step::Ok),
            FormatSet(Step::Failed),
            FormatSet(Step::SessionGone),
            FirstFrameRefused,
            Resumed,
        ] {
            assert_eq!(switch.handle(event.clone()), vec![], "{event:?}");
        }
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr));
    }

    /// Nothing was applied yet: the switch ends on the original choice, without a rollback.
    #[test]
    fn a_refused_black_frame_ends_the_switch_on_the_original_choice() {
        for (from, to) in [(Sdr, Hdr), (Hdr, Sdr)] {
            let mut switch = at_stage(WAITING_FLIP, from, to);
            expect_steps(
                &mut switch,
                &[
                    (BlackRefused, vec![Release]),
                    (Flipped, vec![]),
                    (NoFlipPending, vec![]),
                ],
            );
            expect_steps(&mut switch, &switch_steps(from, to));
        }
    }

    #[test]
    fn a_request_waiting_on_a_refused_black_frame_starts_from_the_original_choice() {
        let mut switch = at_stage(WAITING_FLIP, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (requested(Hdr, Other), vec![]),
                (BlackRefused, vec![Release, Hold]),
            ],
        );
        expect_steps(&mut switch, &switch_steps(Sdr, Other)[1..]);

        let mut switch = at_stage(WAITING_FLIP, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[(requested(Hdr, Sdr), vec![]), (BlackRefused, vec![Release])],
        );
        assert_eq!(switch.handle(NoFlipPending), vec![], "nothing waited");
    }

    #[test]
    fn a_failed_apply_rolls_back_to_the_original_choice() {
        for (from, to) in [(Sdr, Hdr), (Hdr, Sdr)] {
            let mut switch = rolling_back(from, to);
            expect_steps(&mut switch, &rollback_steps(from));
        }
    }

    #[test]
    fn a_failed_format_rolls_back_to_the_original_choice() {
        for (from, to) in [(Sdr, Hdr), (Hdr, Sdr)] {
            let mut switch = at_stage(SETTING_FORMAT, from, to);
            expect_steps(&mut switch, &[(FormatSet(Step::Failed), vec![Apply(from)])]);
            expect_steps(&mut switch, &rollback_steps(from));
        }
    }

    #[test]
    fn a_refused_first_frame_is_presented_again_with_the_whole_state() {
        for (from, to) in [(Sdr, Hdr), (Hdr, Sdr)] {
            let mut switch = at_stage(SHOWING_FIRST, from, to);
            expect_steps(
                &mut switch,
                &[
                    (FirstFrameRefused, vec![ResetStateAndPresent]),
                    (Flipped, vec![Release]),
                ],
            );
            expect_steps(&mut switch, &switch_steps(to, from));
        }
    }

    #[test]
    fn a_first_frame_refused_again_after_the_reset_rolls_back() {
        for (from, to) in [(Sdr, Hdr), (Hdr, Sdr)] {
            let mut switch = at_stage(SHOWING_FIRST, from, to);
            expect_steps(
                &mut switch,
                &[
                    (FirstFrameRefused, vec![ResetStateAndPresent]),
                    (FirstFrameRefused, vec![Apply(from)]),
                ],
            );
            expect_steps(&mut switch, &rollback_steps(from));
        }
    }

    /// The rollback's first frame gets the same one retry with the whole state.
    #[test]
    fn a_refused_rollback_frame_is_presented_again_with_the_whole_state() {
        let mut switch = rolling_back(Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (Applied(Step::Ok), vec![SetFormat(Sdr)]),
                (FormatSet(Step::Ok), vec![UseColor(Sdr), PresentFull]),
                (FirstFrameRefused, vec![ResetStateAndPresent]),
                (Flipped, vec![Release]),
            ],
        );
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr));
    }

    #[test]
    fn a_failed_rollback_is_fatal() {
        let failures: [(&str, Steps); 3] = [
            ("apply", vec![(Applied(Step::Failed), vec![Fatal])]),
            (
                "format",
                vec![
                    (Applied(Step::Ok), vec![SetFormat(Sdr)]),
                    (FormatSet(Step::Failed), vec![Fatal]),
                ],
            ),
            (
                "first frame",
                vec![
                    (Applied(Step::Ok), vec![SetFormat(Sdr)]),
                    (FormatSet(Step::Ok), vec![UseColor(Sdr), PresentFull]),
                    (FirstFrameRefused, vec![ResetStateAndPresent]),
                    (FirstFrameRefused, vec![Fatal]),
                ],
            ),
        ];
        for (name, steps) in failures {
            let mut switch = rolling_back(Sdr, Hdr);
            expect_steps(&mut switch, &steps);
            assert_eq!(
                switch.handle(Flipped),
                vec![],
                "{name}: no release after Fatal"
            );
        }
    }

    /// The session is gone during the switch: the resume applies the requested choice, and
    /// the switch neither rolls back nor fails.
    #[test]
    fn a_pause_at_any_step_completes_the_switch_on_resume() {
        for (from, to) in [(Sdr, Hdr), (Hdr, Sdr)] {
            for (name, stage) in STAGES {
                let mut switch = at_stage(stage, from, to);
                expect_steps(
                    &mut switch,
                    &[
                        (Paused, vec![CompleteOnResume(to)]),
                        (Applied(Step::Failed), vec![]),
                        (FormatSet(Step::Failed), vec![]),
                        (FirstFrameRefused, vec![]),
                        (BlackRefused, vec![]),
                        (Flipped, vec![]),
                        (NoFlipPending, vec![]),
                        (Paused, vec![]),
                        (Resumed, vec![Release]),
                    ],
                );
                assert_eq!(
                    switch.handle(Flipped),
                    vec![],
                    "{name}: idle after the resume"
                );
                expect_steps(&mut switch, &switch_steps(to, from));
            }
        }
    }

    #[test]
    fn a_pause_after_the_reset_completes_the_switch_on_resume() {
        let mut switch = at_stage(SHOWING_FIRST, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (FirstFrameRefused, vec![ResetStateAndPresent]),
                (Paused, vec![CompleteOnResume(Hdr)]),
                (FirstFrameRefused, vec![]),
                (Resumed, vec![Release]),
            ],
        );
    }

    #[test]
    fn a_lost_session_at_apply_or_format_completes_the_switch_on_resume() {
        for (from, to) in [(Sdr, Hdr), (Hdr, Sdr)] {
            for (stage, gone) in [
                (APPLYING, Applied(Step::SessionGone)),
                (SETTING_FORMAT, FormatSet(Step::SessionGone)),
            ] {
                let mut switch = at_stage(stage, from, to);
                expect_steps(
                    &mut switch,
                    &[
                        (gone.clone(), vec![CompleteOnResume(to)]),
                        (Paused, vec![]),
                        (Applied(Step::Failed), vec![]),
                        (Resumed, vec![Release]),
                    ],
                );
                expect_steps(&mut switch, &switch_steps(to, from));
            }
        }
    }

    /// A rollback that loses the session completes on resume to the original choice, the
    /// rollback's goal.
    #[test]
    fn a_pause_or_a_lost_session_during_the_rollback_completes_it_on_resume() {
        let rollback_prefixes: [(&str, Steps); 4] = [
            ("apply", vec![]),
            ("format", vec![(Applied(Step::Ok), vec![SetFormat(Sdr)])]),
            (
                "first frame",
                vec![
                    (Applied(Step::Ok), vec![SetFormat(Sdr)]),
                    (FormatSet(Step::Ok), vec![UseColor(Sdr), PresentFull]),
                ],
            ),
            (
                "reset",
                vec![
                    (Applied(Step::Ok), vec![SetFormat(Sdr)]),
                    (FormatSet(Step::Ok), vec![UseColor(Sdr), PresentFull]),
                    (FirstFrameRefused, vec![ResetStateAndPresent]),
                ],
            ),
        ];
        for (name, prefix) in &rollback_prefixes {
            let mut switch = rolling_back(Sdr, Hdr);
            expect_steps(&mut switch, prefix);
            expect_steps(
                &mut switch,
                &[
                    (Paused, vec![CompleteOnResume(Sdr)]),
                    (Applied(Step::Failed), vec![]),
                    (FirstFrameRefused, vec![]),
                    (Resumed, vec![Release]),
                ],
            );
            assert_eq!(switch.handle(Flipped), vec![], "{name}");
        }
        for (prefix, gone) in [
            (vec![], Applied(Step::SessionGone)),
            (
                vec![(Applied(Step::Ok), vec![SetFormat(Sdr)])],
                FormatSet(Step::SessionGone),
            ),
        ] {
            let mut switch = rolling_back(Sdr, Hdr);
            expect_steps(&mut switch, &prefix);
            expect_steps(
                &mut switch,
                &[
                    (gone.clone(), vec![CompleteOnResume(Sdr)]),
                    (Paused, vec![]),
                    (Resumed, vec![Release]),
                ],
            );
        }
    }

    #[test]
    fn a_request_for_the_current_choice_does_nothing() {
        let mut switch = ColorSwitch::new();
        assert_eq!(switch.handle(requested(Sdr, Sdr)), vec![]);
        assert_eq!(switch.handle(requested(Hdr, Hdr)), vec![]);
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr));
    }

    /// A request for the choice the switch heads to adds nothing, and is not tried again
    /// when the switch fails.
    #[test]
    fn a_request_for_the_switch_target_does_nothing() {
        for (name, stage) in STAGES {
            let mut switch = at_stage(stage, Sdr, Hdr);
            assert_eq!(switch.handle(requested(Sdr, Hdr)), vec![], "{name}");
            expect_steps(&mut switch, &switch_steps(Sdr, Hdr)[stage..]);
            assert_eq!(switch.handle(NoFlipPending), vec![], "{name}: idle");
        }

        let mut switch = at_stage(APPLYING, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (requested(Sdr, Hdr), vec![]),
                (Applied(Step::Failed), vec![Apply(Sdr)]),
            ],
        );
        expect_steps(&mut switch, &rollback_steps(Sdr));
        assert_eq!(switch.handle(NoFlipPending), vec![], "idle on the original");
    }

    /// A request during a switch waits, and starts from the switch's result once it is done.
    #[test]
    fn a_request_during_a_switch_waits_for_it() {
        for (name, stage) in STAGES {
            let mut switch = at_stage(stage, Sdr, Hdr);
            assert_eq!(switch.handle(requested(Hdr, Sdr)), vec![], "{name}");
            let mut rest = switch_steps(Sdr, Hdr)[stage..].to_vec();
            rest.last_mut().unwrap().1 = vec![Release, Hold];
            expect_steps(&mut switch, &rest);
            expect_steps(&mut switch, &switch_steps(Hdr, Sdr)[1..]);
        }
    }

    /// Only one request waits: the latest replaces it, and a request for the switch's target
    /// drops it.
    #[test]
    fn only_the_latest_request_waits() {
        let mut switch = at_stage(APPLYING, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (requested(Hdr, Other), vec![]),
                (requested(Other, Sdr), vec![]),
                (Applied(Step::Ok), vec![SetFormat(Hdr)]),
                (FormatSet(Step::Ok), vec![UseColor(Hdr), PresentFull]),
                (Flipped, vec![Release, Hold]),
            ],
        );
        expect_steps(&mut switch, &switch_steps(Hdr, Sdr)[1..]);

        let mut switch = at_stage(HOLDING, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (requested(Hdr, Other), vec![]),
                (requested(Other, Hdr), vec![]),
            ],
        );
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr)[HOLDING..]);
        assert_eq!(switch.handle(NoFlipPending), vec![], "nothing waited");
    }

    /// After a rollback, the waiting request starts from the original choice; one for the
    /// original choice does nothing.
    #[test]
    fn a_request_waiting_on_a_rollback_starts_from_the_original_choice() {
        let mut switch = rolling_back(Sdr, Hdr);
        assert_eq!(switch.handle(requested(Hdr, Other)), vec![]);
        let mut rollback = rollback_steps(Sdr);
        rollback.last_mut().unwrap().1 = vec![Release, Hold];
        expect_steps(&mut switch, &rollback);
        expect_steps(&mut switch, &switch_steps(Sdr, Other)[1..]);

        let mut switch = at_stage(APPLYING, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (requested(Hdr, Sdr), vec![]),
                (Applied(Step::Failed), vec![Apply(Sdr)]),
            ],
        );
        expect_steps(&mut switch, &rollback_steps(Sdr));
        assert_eq!(switch.handle(NoFlipPending), vec![], "nothing waited");
    }

    /// A fatal rollback drops the waiting request.
    #[test]
    fn a_fatal_rollback_drops_the_waiting_request() {
        let mut switch = rolling_back(Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (requested(Hdr, Other), vec![]),
                (Applied(Step::Failed), vec![Fatal]),
                (Flipped, vec![]),
                (NoFlipPending, vec![]),
            ],
        );
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr));
    }

    /// The resume applies the latest request at once: a waiting request becomes the goal.
    #[test]
    fn a_pause_completes_the_waiting_request_on_resume() {
        let mut switch = at_stage(SETTING_FORMAT, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (requested(Hdr, Other), vec![]),
                (Paused, vec![CompleteOnResume(Other)]),
                (Resumed, vec![Release]),
            ],
        );
        expect_steps(&mut switch, &switch_steps(Other, Sdr));
    }

    /// While the switch waits for the resume, a request changes what the resume applies.
    #[test]
    fn a_request_while_paused_changes_the_goal_of_the_resume() {
        let mut switch = at_stage(APPLYING, Sdr, Hdr);
        expect_steps(
            &mut switch,
            &[
                (Paused, vec![CompleteOnResume(Hdr)]),
                (requested(Hdr, Hdr), vec![]),
                (requested(Hdr, Sdr), vec![CompleteOnResume(Sdr)]),
                (requested(Sdr, Sdr), vec![]),
                (requested(Sdr, Other), vec![CompleteOnResume(Other)]),
                (Resumed, vec![Release]),
            ],
        );
        expect_steps(&mut switch, &switch_steps(Other, Hdr));
    }

    /// A request while the session is paused (no switch running) is completed on resume.
    #[test]
    fn a_request_while_the_session_is_paused_completes_on_resume() {
        let mut switch = ColorSwitch::new();
        expect_steps(
            &mut switch,
            &[
                (Paused, vec![]),
                (requested(Sdr, Sdr), vec![]),
                (requested(Sdr, Hdr), vec![Hold, CompleteOnResume(Hdr)]),
                (NoFlipPending, vec![]),
                (Resumed, vec![Release]),
            ],
        );
        expect_steps(&mut switch, &switch_steps(Hdr, Sdr));

        let mut switch = ColorSwitch::new();
        expect_steps(&mut switch, &[(Paused, vec![]), (Resumed, vec![])]);
        expect_steps(&mut switch, &switch_steps(Sdr, Hdr));
    }
}
