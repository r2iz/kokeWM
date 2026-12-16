// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview modes' state machine (m4-plan 3 の 36, 4.8; ADR-027 decision 9; N5): one
//! mode at a time goes `Inactive → Opening → Active → Closing { chosen | cancelled } →
//! Inactive`, and what ends it decides how. Pure: the caller hands it the events and carries
//! out what it returns ([`Out`]).
//!
//! | ends by | how |
//! |---|---|
//! | a choice (Enter, a click, a key 1–9, the switcher's modifier let go) | the choice is asked of the policy ([`Out::Ask`]: `Request::ActivateGroup` or `Activate`), and the mode closes; a refusal closes it back to where it was ([`Machine::denied`]) |
//! | Escape, the mode's key again | it closes without a choice |
//! | the lock | it ends at once, without a closing and without asking ([`End::Lock`]) |
//! | leaving the VT, a device rebuild | it ends at once ([`End::VtLeft`], [`End::Rebuilt`]) |
//! | its output goes | it ends at once ([`Machine::output_gone`]) |
//! | its output changes (position, size, scale, transform), the groups it shows change | it ends at once ([`End::OutputChanged`], [`End::GroupsChanged`]; CP-M4-4 R3-2, R3-3) |
//! | the GPU time budget sends its effect back | it ends at once ([`End::EffectWithdrawn`]; CP-M4-R1 S2-2) |
//! | the CPU watch stops a declared mode, the policy downgrades (GiveUp, a hand-over, a host before the fourth stage) | it ends at once ([`End::CpuBudget`], [`End::Downgraded`]; O3) |
//!
//! While a mode is anything but inactive, input is the mode's ([`Out::TakeInput`] when it
//! opens, [`Out::GiveInputBack`] once it is inactive again): the keyboard's and the
//! pointer's focus leave the clients, the text inputs with them. The keys of another mode
//! are swallowed meanwhile ([`Opened::Busy`]).
//!
//! A closing may give the keyboard back before it ends ([`Machine::let_keyboard_go`],
//! [`Out::LetKeyboardGo`]: the caller's rule, a mode of windows that closes after its motion;
//! judgment-log 142): it draws on with the pointer still the mode's, and its end gives the
//! pointer back ([`Out::GiveInputBack`], the keyboard already where the logical focus is). An
//! opening meanwhile, of any mode, is told so ([`Opened::Leaving`]) and changes nothing: the
//! caller turns the closing back into an opening ([`Machine::take_input_back`]) or ends it
//! ([`End::Superseded`]) and opens anew.

use crate::input::OutputId;

/// The built-in modes that take the input while they show (ADR-027 decision 9; the others
/// of m4-plan 4.1, alpha, zoom, fisheye, annotate and wrot, are bindings and drags that
/// take no keyboard).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    /// expo: the workspaces side by side.
    Expo,
    /// cube: the workspaces on a cube's faces.
    Cube,
    /// switcher: the windows to choose from.
    Switcher,
    /// fast-switcher: the next window, while its modifier is held.
    FastSwitcher,
    /// A mode the policy declared, by its id (m7-plan 4.6).
    Declared(u32),
}

/// Where a mode is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Inactive,
    /// Its opening runs.
    Opening,
    Active,
    /// Its closing runs, after a choice or without one.
    Closing(Closing),
}

/// How a closing mode ends.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Closing {
    /// With a choice asked of the policy.
    Chosen,
    /// Without one, or with one the policy refused: back where it was.
    Cancelled,
}

/// What ends a mode at once, wherever it is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// The screen locks: the lock shows first, and nothing is asked.
    Lock,
    /// The session's VT is left.
    VtLeft,
    /// The device was rebuilt (v1: the mode does not carry over a rebuild).
    Rebuilt,
    /// Its output changed (its position, size, scale or transform): what it laid out on
    /// the output's area no longer fits it (CP-M4-4 R3-2).
    OutputChanged,
    /// The groups it shows (the expo's grid, the cube's row) are no longer the output's
    /// (CP-M4-4 R3-3).
    GroupsChanged,
    /// The GPU time budget sent the heavy effect it draws with back to its default
    /// (CP-M4-R1 S2-2).
    EffectWithdrawn,
    /// The CPU watch stopped the declared mode (m7-plan 4.11; ADR-027 decision 9's budget).
    CpuBudget,
    /// The policy's declarations went to a lower stage or to kokeWM's own (GiveUp, a manual
    /// hand-over, a host before the fourth stage): a declared mode ends (CX3-5).
    Downgraded,
    /// Another opening came while its closing draws with the keyboard given back (another
    /// mode, another output, a changed declaration: judgment-log 142).
    Superseded,
}

/// What the caller carries out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Out<C> {
    /// The mode takes the keyboard and the pointer.
    TakeInput,
    /// The clients get the keyboard back while the closing draws on; the pointer stays the
    /// mode's (judgment-log 142).
    LetKeyboardGo,
    /// The clients get them back (the focus enters what the logical focus is).
    GiveInputBack,
    /// Ask the policy for the choice.
    Ask(C),
}

/// A mode could not open.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Opened {
    /// It opened.
    Yes,
    /// Another mode shows: its key is swallowed.
    Busy,
    /// The same mode shows: its key closes it (see [`Machine::cancel`]).
    Again,
    /// A closing that gave the keyboard back draws: the caller turns it back
    /// ([`Machine::take_input_back`]) or ends it ([`End::Superseded`]) and opens anew.
    Leaving,
}

/// The modes' state machine: see the module documentation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Machine<C> {
    phase: Phase,
    shown: Option<(Mode, OutputId)>,
    /// Its closing gave the keyboard back (only while closing).
    let_go: bool,
    _choice: std::marker::PhantomData<C>,
}

impl<C> Default for Machine<C> {
    fn default() -> Self {
        Self {
            phase: Phase::Inactive,
            shown: None,
            let_go: false,
            _choice: std::marker::PhantomData,
        }
    }
}

impl<C> Machine<C> {
    /// Where it is.
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }

    /// The mode shown and its output, unless inactive.
    pub(crate) fn shown(&self) -> Option<(Mode, OutputId)> {
        self.shown
    }

    /// Whether the mode has the keyboard: from its opening to the end of its closing, unless
    /// the closing gave it back.
    pub(crate) fn owns_keyboard(&self) -> bool {
        self.phase != Phase::Inactive && !self.let_go
    }

    /// Whether the mode has the pointer: from its opening to the end of its closing.
    pub(crate) fn owns_pointer(&self) -> bool {
        self.phase != Phase::Inactive
    }

    /// Its closing gives the keyboard back to the clients and draws on (once; nothing out of
    /// a closing).
    pub(crate) fn let_keyboard_go(&mut self) -> Vec<Out<C>> {
        if !matches!(self.phase, Phase::Closing(_)) || self.let_go {
            return Vec::new();
        }
        self.let_go = true;
        vec![Out::LetKeyboardGo]
    }

    /// The mode takes the keyboard back from a closing that gave it back, and opens again
    /// (the same mode on the same output; nothing out of such a closing).
    pub(crate) fn take_input_back(&mut self) -> Vec<Out<C>> {
        if !self.let_go {
            return Vec::new();
        }
        self.let_go = false;
        self.phase = Phase::Opening;
        vec![Out::TakeInput]
    }

    /// Opens `mode` on `output`, unless a mode shows.
    pub(crate) fn open(&mut self, mode: Mode, output: OutputId) -> (Opened, Vec<Out<C>>) {
        match self.shown {
            Some(_) if self.let_go => (Opened::Leaving, Vec::new()),
            Some((shown, _)) if shown == mode => (Opened::Again, Vec::new()),
            Some(_) => (Opened::Busy, Vec::new()),
            None => {
                self.phase = Phase::Opening;
                self.shown = Some((mode, output));
                (Opened::Yes, vec![Out::TakeInput])
            }
        }
    }

    /// The opening ended.
    pub(crate) fn opened(&mut self) {
        if self.phase == Phase::Opening {
            self.phase = Phase::Active;
        }
    }

    /// The user chose `choice` (opening or active): it is asked, and the mode closes.
    pub(crate) fn choose(&mut self, choice: C) -> Vec<Out<C>> {
        if !matches!(self.phase, Phase::Opening | Phase::Active) {
            return Vec::new();
        }
        self.phase = Phase::Closing(Closing::Chosen);
        vec![Out::Ask(choice)]
    }

    /// Escape, or the mode's key again (opening or active): the mode closes without a
    /// choice.
    pub(crate) fn cancel(&mut self) {
        if matches!(self.phase, Phase::Opening | Phase::Active) {
            self.phase = Phase::Closing(Closing::Cancelled);
        }
    }

    /// The policy refused the choice asked: the mode closes back where it was (with the
    /// keyboard if its closing had it).
    pub(crate) fn denied(&mut self) {
        if self.phase == Phase::Closing(Closing::Chosen) {
            self.phase = Phase::Closing(Closing::Cancelled);
        }
    }

    /// The closing ended: the mode is inactive.
    pub(crate) fn closed(&mut self) -> Vec<Out<C>> {
        if matches!(self.phase, Phase::Closing(_)) {
            self.inactive()
        } else {
            Vec::new()
        }
    }

    /// `why` ends the mode at once.
    pub(crate) fn end(&mut self, why: End) -> Vec<Out<C>> {
        if self.phase == Phase::Inactive {
            return Vec::new();
        }
        tracing::debug!(?why, mode = ?self.shown, "an overview mode ends at once");
        self.inactive()
    }

    /// `output` went: a mode on it ends at once.
    pub(crate) fn output_gone(&mut self, output: OutputId) -> Vec<Out<C>> {
        match self.shown {
            Some((_, on)) if on == output => self.inactive(),
            _ => Vec::new(),
        }
    }

    fn inactive(&mut self) -> Vec<Out<C>> {
        *self = Self::default();
        vec![Out::GiveInputBack]
    }
}

#[cfg(test)]
mod tests {
    use super::{Closing, End, Machine, Mode, Opened, Out, Phase};
    use crate::input::OutputId;

    const DP2: OutputId = OutputId(1);
    const HDMI: OutputId = OutputId(2);

    /// A choice: a group of an output.
    type Choice = (OutputId, u32);

    fn active(mode: Mode) -> Machine<Choice> {
        let mut m = Machine::default();
        assert_eq!(m.open(mode, DP2), (Opened::Yes, vec![Out::TakeInput]));
        m.opened();
        m
    }

    #[test]
    fn a_mode_opens_takes_the_input_and_closes_with_a_choice() {
        let mut m: Machine<Choice> = Machine::default();
        assert_eq!(m.phase(), Phase::Inactive);
        assert!(!m.owns_keyboard());
        assert_eq!(m.open(Mode::Expo, DP2), (Opened::Yes, vec![Out::TakeInput]));
        assert_eq!(m.phase(), Phase::Opening);
        assert_eq!(m.shown(), Some((Mode::Expo, DP2)));
        assert!(m.owns_keyboard());
        m.opened();
        assert_eq!(m.phase(), Phase::Active);
        assert_eq!(m.choose((DP2, 3)), [Out::Ask((DP2, 3))]);
        assert_eq!(m.phase(), Phase::Closing(Closing::Chosen));
        assert!(
            m.owns_keyboard(),
            "the input stays the mode's until it closed"
        );
        assert_eq!(m.closed(), [Out::GiveInputBack]);
        assert_eq!(m.phase(), Phase::Inactive);
        assert_eq!(m.shown(), None);
        assert!(!m.owns_keyboard());
    }

    /// A choice may come while the mode opens; a second one while it closes is nothing.
    #[test]
    fn a_choice_is_taken_while_opening_once() {
        let mut m: Machine<Choice> = Machine::default();
        m.open(Mode::Switcher, DP2);
        assert_eq!(m.choose((DP2, 1)), [Out::Ask((DP2, 1))]);
        assert_eq!(m.choose((DP2, 2)), []);
        m.cancel();
        assert_eq!(m.phase(), Phase::Closing(Closing::Chosen));
    }

    /// Escape, or the mode's key again: it closes without a choice.
    #[test]
    fn escape_closes_without_a_choice() {
        for phase_opened in [false, true] {
            let mut m: Machine<Choice> = Machine::default();
            m.open(Mode::Expo, DP2);
            if phase_opened {
                m.opened();
            }
            m.cancel();
            assert_eq!(m.phase(), Phase::Closing(Closing::Cancelled));
            assert_eq!(m.choose((DP2, 1)), []);
            assert_eq!(m.closed(), [Out::GiveInputBack]);
        }
        let mut m = active(Mode::Cube);
        assert_eq!(m.open(Mode::Cube, DP2), (Opened::Again, vec![]));
        assert_eq!(m.phase(), Phase::Active, "the caller cancels on Again");
    }

    /// One mode at a time: another mode's key is swallowed, wherever the first one is.
    #[test]
    fn another_modes_key_is_swallowed() {
        let mut m = active(Mode::Expo);
        assert_eq!(m.open(Mode::Cube, HDMI), (Opened::Busy, vec![]));
        assert_eq!(m.shown(), Some((Mode::Expo, DP2)));
        m.cancel();
        assert_eq!(m.open(Mode::Switcher, DP2), (Opened::Busy, vec![]));
        m.closed();
        assert_eq!(m.open(Mode::FastSwitcher, DP2).0, Opened::Yes);
        assert_eq!(m.open(Mode::Switcher, DP2).0, Opened::Busy);
    }

    /// The policy's refusal closes the mode back where it was.
    #[test]
    fn a_refused_choice_closes_back() {
        let mut m = active(Mode::Expo);
        m.choose((DP2, 2));
        m.denied();
        assert_eq!(m.phase(), Phase::Closing(Closing::Cancelled));
        assert_eq!(m.closed(), [Out::GiveInputBack]);
        // A refusal with nothing asked is nothing.
        let mut idle: Machine<Choice> = Machine::default();
        idle.denied();
        assert_eq!(idle.phase(), Phase::Inactive);
    }

    /// The lock, leaving the VT, a rebuild and a change of the output or of the groups end
    /// the mode at once, from any phase, asking nothing; an inactive machine has nothing to
    /// end.
    #[test]
    fn the_lock_the_vt_and_a_rebuild_end_the_mode_at_once() {
        for why in [
            End::Lock,
            End::VtLeft,
            End::Rebuilt,
            End::OutputChanged,
            End::GroupsChanged,
            End::EffectWithdrawn,
            End::CpuBudget,
            End::Downgraded,
            End::Superseded,
        ] {
            for step in 0..4 {
                let mut m: Machine<Choice> = Machine::default();
                m.open(Mode::Expo, DP2);
                if step >= 1 {
                    m.opened();
                }
                if step == 2 {
                    m.cancel();
                }
                if step == 3 {
                    m.choose((DP2, 1));
                }
                assert_eq!(m.end(why), [Out::GiveInputBack], "{why:?} at {step}");
                assert_eq!(m.phase(), Phase::Inactive);
                assert_eq!(m.closed(), [], "a late closing is nothing");
            }
            let mut idle: Machine<Choice> = Machine::default();
            assert_eq!(idle.end(why), []);
        }
    }

    /// The output of the mode going ends it; another output going does not.
    #[test]
    fn the_modes_output_going_ends_it() {
        let mut m = active(Mode::Expo);
        assert_eq!(m.output_gone(HDMI), []);
        assert_eq!(m.phase(), Phase::Active);
        assert_eq!(m.output_gone(DP2), [Out::GiveInputBack]);
        assert_eq!(m.phase(), Phase::Inactive);
    }

    /// A mode of windows closing after its motion (judgment-log 142, T1.1): its closing gives
    /// the keyboard back and draws on with the pointer still the mode's; the end of the
    /// closing gives the pointer back too.
    #[test]
    fn a_closing_that_lets_the_keyboard_go_draws_on_with_the_pointer() {
        let mut m = active(Mode::Declared(3));
        assert_eq!(m.choose((DP2, 1)), [Out::Ask((DP2, 1))]);
        assert_eq!(m.let_keyboard_go(), [Out::LetKeyboardGo]);
        assert!(!m.owns_keyboard(), "the clients have the keyboard");
        assert!(
            m.owns_pointer(),
            "the pointer stays the mode's while it draws"
        );
        assert_eq!(m.shown(), Some((Mode::Declared(3), DP2)));
        assert_eq!(m.phase(), Phase::Closing(Closing::Chosen));
        assert_eq!(m.let_keyboard_go(), [], "once");
        assert_eq!(m.closed(), [Out::GiveInputBack]);
        assert_eq!(m.phase(), Phase::Inactive);
        assert!(!m.owns_pointer());
        assert_eq!(m.open(Mode::Declared(3), DP2).0, Opened::Yes);
        assert!(m.owns_keyboard(), "a new open takes the keyboard");
    }

    /// T1.2: an opening while a closing that gave the keyboard back draws is told so, the
    /// state as it was, whatever the mode or the output; taking the input back opens the same
    /// mode again from there.
    #[test]
    fn an_opening_while_a_let_go_closing_draws_is_told_and_may_turn_it_back() {
        let mut m = active(Mode::Declared(3));
        m.cancel();
        assert_eq!(m.let_keyboard_go(), [Out::LetKeyboardGo]);
        for (mode, output) in [
            (Mode::Declared(3), DP2),
            (Mode::Declared(1), DP2),
            (Mode::Declared(3), HDMI),
            (Mode::Expo, HDMI),
        ] {
            assert_eq!(m.open(mode, output), (Opened::Leaving, vec![]), "{mode:?}");
            assert_eq!(m.phase(), Phase::Closing(Closing::Cancelled));
            assert_eq!(m.shown(), Some((Mode::Declared(3), DP2)));
            assert!(!m.owns_keyboard());
        }
        assert_eq!(m.take_input_back(), [Out::TakeInput]);
        assert_eq!(m.phase(), Phase::Opening);
        assert!(m.owns_keyboard() && m.owns_pointer());
        assert_eq!(m.shown(), Some((Mode::Declared(3), DP2)));
        assert_eq!(m.take_input_back(), [], "once");
        assert_eq!(m.open(Mode::Declared(3), DP2), (Opened::Again, vec![]));
    }

    /// T1.3: every end of a closing that gave the keyboard back gives the pointer back
    /// (`GiveInputBack`: the keyboard is where the logical focus is already), and the next
    /// open takes the keyboard again.
    #[test]
    fn every_end_of_a_let_go_closing_gives_the_rest_of_the_input_back() {
        for n in 0..4 {
            let mut m = active(Mode::Declared(3));
            m.choose((DP2, 1));
            assert_eq!(m.let_keyboard_go(), [Out::LetKeyboardGo], "end {n}");
            assert!(!m.owns_keyboard(), "end {n}");
            let outs = match n {
                0 => m.closed(),
                1 => m.end(End::Superseded),
                2 => m.end(End::Lock),
                _ => m.output_gone(DP2),
            };
            assert_eq!(outs, [Out::GiveInputBack], "end {n}");
            assert_eq!(m.phase(), Phase::Inactive, "end {n}");
            assert!(!m.owns_pointer(), "end {n}");
            assert_eq!(m.open(Mode::Declared(1), DP2).0, Opened::Yes, "end {n}");
            assert!(m.owns_keyboard(), "end {n}: the next open has the keyboard");
        }
    }

    /// T1.4: letting the keyboard go and taking the input back are nothing out of a closing
    /// (and taking it back out of a let-go one); a refusal while let go closes back, still
    /// without the keyboard.
    #[test]
    fn letting_go_and_taking_back_out_of_phase_are_nothing() {
        let mut idle: Machine<Choice> = Machine::default();
        assert_eq!(idle.let_keyboard_go(), []);
        assert_eq!(idle.take_input_back(), []);
        assert_eq!(idle.phase(), Phase::Inactive);
        let mut opening: Machine<Choice> = Machine::default();
        opening.open(Mode::Declared(3), DP2);
        let mut active = active(Mode::Declared(3));
        for m in [&mut opening, &mut active] {
            let phase = m.phase();
            assert_eq!(m.let_keyboard_go(), []);
            assert_eq!(m.take_input_back(), []);
            assert_eq!(m.phase(), phase);
            assert!(m.owns_keyboard());
        }
        active.choose((DP2, 1));
        assert_eq!(active.take_input_back(), [], "a closing with the keyboard");
        assert_eq!(active.phase(), Phase::Closing(Closing::Chosen));
        assert_eq!(active.let_keyboard_go(), [Out::LetKeyboardGo]);
        active.denied();
        assert_eq!(active.phase(), Phase::Closing(Closing::Cancelled));
        assert!(
            !active.owns_keyboard(),
            "a refusal keeps the keyboard with the clients"
        );
        assert!(active.owns_pointer());
    }

    /// Events out of their phase are nothing.
    #[test]
    fn events_out_of_phase_are_nothing() {
        let mut m: Machine<Choice> = Machine::default();
        m.opened();
        m.cancel();
        assert_eq!(m.choose((DP2, 1)), []);
        assert_eq!(m.closed(), []);
        assert_eq!(m.phase(), Phase::Inactive);
        let mut active = active(Mode::Expo);
        assert_eq!(active.closed(), []);
        active.opened();
        assert_eq!(active.phase(), Phase::Active);
    }
}
