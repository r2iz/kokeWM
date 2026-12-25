// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's fast-switcher (m4-plan E14): Alt+Escape (Alt+Shift+Escape back) goes through
//! the windows of the output under the pointer while Alt is held, the chosen one drawn in
//! front as it is and the others at `inactive_alpha` (0.7); letting the modifier go asks the
//! policy to activate the chosen window from the switcher (`Request::Activate` with the
//! source SWITCHER), and the mode closes; Escape, when it is not the switcher's own key (a
//! binding moved elsewhere), closes it without a choice (J-883). A window that goes, hides
//! or leaves the output while it is open leaves its round; with none left, it closes
//! without a choice (CP-M4-3 Q3-4; the switcher's round too: J-1261). A built-in mode of `app::overview`: while it is open the
//! keyboard is the mode's, so no client sees the modifier go up.

use std::collections::{BTreeMap, BTreeSet};

use smithay::input::keyboard::Keysym;

use super::declared::choice::stepped;
use super::{Choice, ModeKey, Picked};
use crate::app::State;
use crate::fx::InPlace;
use crate::input::OutputId;
use crate::input::binding::{Action, Mods};
use crate::wm::WindowId;

/// Wayfire's `inactive_alpha`.
const INACTIVE_ALPHA: f64 = 0.7;

/// One round of a switcher (the fast switcher's, the switcher's: m4-plan E13): the windows
/// it goes through, front to back as they were when it opened, the one it is on, and the
/// modifiers that keep it open.
#[derive(Debug)]
pub(super) struct Round {
    order: Vec<WindowId>,
    at: usize,
    held: Mods,
}

impl Round {
    /// A round through `order` (front to back), on the window `focus` (the first if it is
    /// not in it), kept open while the modifiers of `held` but Shift are (one of them).
    pub(super) fn new(order: Vec<WindowId>, focus: Option<WindowId>, held: Mods) -> Self {
        let at = focus
            .and_then(|focus| order.iter().position(|&id| id == focus))
            .unwrap_or(0);
        Self {
            order,
            at,
            held: Mods {
                shift: false,
                ..held
            },
        }
    }

    /// The windows it goes through, front to back.
    pub(super) fn order(&self) -> &[WindowId] {
        &self.order
    }

    /// Where it is in [`Self::order`].
    pub(super) fn at(&self) -> usize {
        self.at
    }

    /// One step forward, or back, past the windows of `passed` ([`State::passed_over`]).
    pub(super) fn step(&mut self, backward: bool, passed: &BTreeSet<WindowId>) {
        let by = if backward { -1 } else { 1 };
        let passes = |i: usize| passed.contains(&self.order[i]);
        if let Some(to) = stepped(self.at, by, self.order.len(), passes) {
            self.at = to;
        }
    }

    /// The window it is on.
    pub(super) fn chosen(&self) -> Option<WindowId> {
        self.order.get(self.at).copied()
    }

    /// Keeps the windows `keep` holds to, in their order: it stays on the window it is on,
    /// or, if that one is left out, goes to the one after it (the first past the last).
    pub(super) fn retain(&mut self, keep: impl Fn(WindowId) -> bool) {
        let chosen = self.chosen();
        let before = self.order[..self.at.min(self.order.len())]
            .iter()
            .filter(|&&id| keep(id))
            .count();
        self.order.retain(|&id| keep(id));
        self.at = match chosen.and_then(|chosen| self.order.iter().position(|&id| id == chosen)) {
            Some(at) => at,
            None if before < self.order.len() => before,
            None => 0,
        };
    }

    /// Whether it has no window left.
    pub(super) fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Whether `mods` still hold a modifier of the binding that opened the round.
    pub(super) fn held_by(&self, mods: Mods) -> bool {
        (self.held.alt && mods.alt)
            || (self.held.ctrl && mods.ctrl)
            || (self.held.logo && mods.logo)
    }
}

impl State {
    /// The fast switcher's binding was pressed (outside the mode): it opens on the output
    /// under the pointer (else the focused window's) on the window next to the focused one
    /// (`backward`: before it), unless that output shows no window.
    pub(crate) fn fast_switch(&mut self, backward: bool) {
        let Some(output) = self.pointer_output().or_else(|| {
            self.windows
                .focus()
                .and_then(|id| self.windows.output_of(id))
        }) else {
            return;
        };
        let order = self.switchable_windows(output);
        if order.is_empty() {
            return;
        }
        let held = self.held_modifiers();
        self.open_overview(super::Mode::FastSwitcher, output, None);
        if self.overview_shown() != Some((super::Mode::FastSwitcher, output)) {
            return;
        }
        let passed = self.passed_over(&order);
        let mut round = Round::new(order, self.windows.focus(), held);
        round.step(backward, &passed);
        self.overview.round = Some(round);
        self.fast_switcher_in_place();
    }

    /// A key the fast switcher owns: the release of the modifiers that hold it chooses the
    /// window it is on; its binding's keys go on (or back); Escape, if it is not one of them,
    /// closes it without a choice.
    pub(super) fn fast_switcher_key(&mut self, key: &ModeKey) {
        self.switchers_follow_windows();
        let Some(round) = &self.overview.round else {
            return;
        };
        if !round.held_by(key.mods) {
            let chosen = round.chosen();
            self.overview.round = None;
            self.fx.set_in_place(None);
            self.redraw_moved();
            match chosen {
                Some(window) => self.choose_overview(Choice::Window {
                    window,
                    picked: Picked::Switcher,
                }),
                None => self.cancel_overview(),
            }
            return;
        }
        if !key.pressed {
            return;
        }
        let step = self
            .config_bindings()
            .table
            .find(&key.input(), |_| true)
            .and_then(|binding| match binding.action {
                Action::FastSwitcher { backward } => Some(backward),
                _ => None,
            });
        if step.is_none() && key.syms.contains(&Keysym::Escape) {
            self.cancel_overview();
            return;
        }
        let passed = self.passed_over(round.order());
        if let (Some(backward), Some(round)) = (step, &mut self.overview.round) {
            round.step(backward, &passed);
            self.fast_switcher_in_place();
        }
    }

    /// The windows changed while a switcher may be open (one went, hid, or left an output):
    /// its round keeps those it may still choose, as when it opened; with none left, it
    /// closes without a choice. The fast switcher's (shown, on its output: CP-M4-3 Q3-4)
    /// shows its chosen one whole; the switcher's (mapped, on its output: J-1261) closes its
    /// row up from where the windows after those that went are drawn, and slides it to its
    /// chosen one.
    pub(crate) fn switchers_follow_windows(&mut self) {
        let Some((_, output)) = self.overview_shown() else {
            return;
        };
        if self.overview.declared.is_some() {
            self.declared_windows_changed();
            return;
        }
        if let Some(round) = &self.overview.round {
            let switchable = self.switchable_windows(output);
            if round.order().iter().all(|id| switchable.contains(id)) {
                return;
            }
            let round = self.overview.round.as_mut().expect("a round");
            round.retain(|id| switchable.contains(&id));
            if round.is_empty() {
                self.cancel_overview();
            } else {
                self.fast_switcher_in_place();
            }
            return;
        }
        let Some(switcher) = &self.overview.switcher else {
            return;
        };
        let on_output = self.windows.on_output(output);
        if switcher
            .round
            .order()
            .iter()
            .all(|id| on_output.contains(id))
        {
            return;
        }
        let now = koke_time::Clock::now(&self.clock);
        let switcher = self.overview.switcher.as_mut().expect("a switcher");
        let gone = switcher
            .round
            .order()
            .iter()
            .take(switcher.round.at() + 1)
            .filter(|id| !on_output.contains(id))
            .count();
        switcher.round.retain(|id| on_output.contains(&id));
        if switcher.round.is_empty() {
            self.cancel_overview();
            return;
        }
        switcher.row.close_up(gone, switcher.round.at(), now);
        self.redraw_moved();
    }

    /// The modifiers held now (Shift too, which a round leaves out).
    pub(super) fn held_modifiers(&self) -> Mods {
        let mods = self.seat.keyboard.modifier_state();
        Mods {
            ctrl: mods.ctrl,
            alt: mods.alt,
            shift: mods.shift,
            logo: mods.logo,
        }
    }

    /// The windows of `round` a switcher's step goes past: choosing one gives the focus to its
    /// modal dialog ([`State::dialog_in_front`]), which the round has too. A switcher that
    /// stopped on it would lead from the dialog to the dialog.
    pub(super) fn passed_over(&self, round: &[WindowId]) -> BTreeSet<WindowId> {
        let round: BTreeSet<WindowId> = round.iter().copied().collect();
        (self.windows.modal_fronts().into_iter())
            .filter(|(id, front)| id != front && round.contains(id) && round.contains(front))
            .filter(|&(_, front)| !self.agent_blocked(front))
            .map(|(id, _)| id)
            .collect()
    }

    /// The windows shown on `output`, front to back.
    fn switchable_windows(&self, output: OutputId) -> Vec<WindowId> {
        self.windows
            .stacked()
            .filter(|&(id, _, _, shown)| shown && self.windows.output_of(id) == Some(output))
            .map(|(id, ..)| id)
            .collect()
    }

    /// The chosen window in front as it is, the others of its round (its output's shown
    /// windows) at [`INACTIVE_ALPHA`]; every other window as it is (K6 of judgment-log 142: the
    /// declared fast switcher's reading, J-10636). A round of one window dims nothing (J-6991).
    fn fast_switcher_in_place(&mut self) {
        let in_place = self.overview.round.as_ref().and_then(|round| {
            let chosen = round.chosen()?;
            let alphas: BTreeMap<WindowId, f64> = (round.order().iter())
                .filter(|&&id| id != chosen)
                .map(|&id| (id, INACTIVE_ALPHA))
                .collect();
            (!alphas.is_empty()).then_some(InPlace {
                alphas,
                front: Some(chosen),
            })
        });
        self.fx.set_in_place(in_place);
        self.redraw_moved();
    }
}
