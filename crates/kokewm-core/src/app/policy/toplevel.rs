// SPDX-License-Identifier: GPL-3.0-or-later
//! What a taskbar asks of a window (wlr-foreign-toplevel-management, version 3 of the
//! contract): kokeWM asks the policy (`RequestKind::Toplevel`), which answers as it answers an
//! activation, `Reply::Allow` with the commands it decided along (m6-stage3-freeze 3, the
//! decision point's table).
//!
//! | # | When | What kokeWM does |
//! |---|---|---|
//! | 0b | the toplevel no longer names a window | nothing |
//! | 0c | it changes nothing (a minimized window minimized, say) | nothing, asking nobody (a pending request of the same kind is cancelled, row 6); an activation and a close always ask |
//! | 0d, 0e, 7 | FloatingPolicy decides (no host, GiveUp, a handover), or the session is of version 2 | FloatingPolicy allows at once (the port's: the request is answered in the host's stead) |
//! | 0f | an activation while the session is locked | waits for the unlock unasked (each window's latest, in the order the requests came: row 9; a pending activation is cancelled, row 6), and is asked then; a close or a change of state is asked |
//! | 1 | allowed | the commands along first, then the action if the window is still there and they do not close it (else the answer is dropped); a restore of a window still mapped is finished as an activation (restored, shown, its group shown, raised and focused: judgment-log 148, every version from 3), also when the window was restored meanwhile; a window no longer mapped gets its commands along (a workspace switch among them) and its flag cleared: the restore gives it no focus, and the commands along move the focus as they always do (a switch that hides the focused window hands the focus to the most recently focused window still shown, on any output: FOCUS#8 of chapter 151, PN-2 of its CP3 review) |
//! | 2 | refused | the commands along alone |
//! | 3, 4, 8 | late, of another kind, the host cut | FloatingPolicy's answer in its stead (the port's) |
//! | 5 | the window went before the answer | the request is forgotten: its answer is dropped |
//! | 6 | a newer request of the same window and kind | it wins, also when it is not asked (rows 0c, 0f): the earlier one is cancelled, and its answer is dropped (a timeout of it answers nothing), and so is one allowed that waits for the unlock (row 9); requests of other kinds wait side by side |
//! | 9 | an allowed activation or restore of a mapped window while the session is locked | waits for the unlock with its commands (each window's latest, in the order the taskbar's requests came, not their answers: an activation or restore of the window asked after it replaces it, and one asked before it is dropped with its commands when its answer comes later; dropped with them if its window goes; FOCUS#4 of chapter 151), and is finished then as an answer is (row 1: a window unmapped meanwhile is only restored) |
//!
//! The typing rule of xdg-activation does not hold a taskbar's activation off (J-3369): the
//! user clicked the taskbar, and taking the keyboard is what was asked. Nor does it hold off
//! a taskbar's restore, which is finished as an activation (judgment-log 148).

use std::collections::BTreeMap;

use koke_policy::contract::{Command, Reply};

use super::bridge::{self, Change, Effect};
use super::{Along, PolicyPort as _, RequestId};
use crate::app::State;
use crate::input::OutputId;
use crate::wm::WindowId;
use crate::wm::export::ExportId;
use crate::wm::ops::{WindowMode, WmOp};

/// What a taskbar asks of a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TaskbarAction {
    /// Restore it, show its group, raise and focus it.
    Activate,
    /// Ask its client to close it.
    Close,
    /// Minimize it, or restore it (allowed, a restore of a mapped window is finished as
    /// [`Self::Activate`]: row 1).
    SetMinimized(bool),
    /// Maximize it, or back from it.
    SetMaximized(bool),
    /// Fullscreen it (on `output`, or the one it is on), or back from it.
    SetFullscreen {
        fullscreen: bool,
        output: Option<OutputId>,
    },
}

/// The kinds of request a newer one of the same window replaces (row 6).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Kind {
    Activate,
    Close,
    Minimized,
    Maximized,
    Fullscreen,
}

impl TaskbarAction {
    fn kind(self) -> Kind {
        match self {
            Self::Activate => Kind::Activate,
            Self::Close => Kind::Close,
            Self::SetMinimized(_) => Kind::Minimized,
            Self::SetMaximized(_) => Kind::Maximized,
            Self::SetFullscreen { .. } => Kind::Fullscreen,
        }
    }

    /// Whether the action leaves `window` as it is (row 0c): an activation and a close never
    /// do.
    pub(crate) fn changes_nothing(self, window: WindowNow) -> bool {
        match self {
            Self::Activate | Self::Close => false,
            Self::SetMinimized(minimized) => window.minimized == minimized,
            Self::SetMaximized(maximized) => (window.mode == WindowMode::Maximized) == maximized,
            Self::SetFullscreen {
                fullscreen: false, ..
            } => window.mode != WindowMode::Fullscreen,
            Self::SetFullscreen {
                fullscreen: true,
                output,
            } => {
                window.mode == WindowMode::Fullscreen
                    && output.is_none_or(|output| window.output == Some(output))
            }
        }
    }

    /// Whether the action, allowed, is finished as an activation of its window, which is
    /// `mapped` or not when the answer is applied (row 1): an activation always; a restore
    /// while its window is still mapped (one asked is of a minimized window, row 0c); an
    /// unmapped window's restore only clears its flag.
    pub(crate) fn activates(self, mapped: bool) -> bool {
        match self {
            Self::Activate => true,
            Self::SetMinimized(false) => mapped,
            Self::Close
            | Self::SetMinimized(true)
            | Self::SetMaximized(_)
            | Self::SetFullscreen { .. } => false,
        }
    }
}

/// What a request's action is weighed against: the window as it is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowNow {
    pub(crate) minimized: bool,
    pub(crate) mode: WindowMode,
    /// The output it is on.
    pub(crate) output: Option<OutputId>,
}

/// When a taskbar's request came, among the others: a later one is greater.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Arrival(u64);

/// A request the policy was asked and has not answered.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) window: WindowId,
    pub(crate) action: TaskbarAction,
    pub(crate) arrival: Arrival,
}

/// An activation, or a restore finished as one, that waits for the unlock.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Waiting {
    /// The policy is to be asked then (row 0f).
    Ask { arrival: Arrival },
    /// The policy allowed `action` with the commands `along` (row 9).
    Allowed {
        action: TaskbarAction,
        along: Along,
        arrival: Arrival,
    },
}

impl Waiting {
    fn arrival(&self) -> Arrival {
        match self {
            Self::Ask { arrival } | Self::Allowed { arrival, .. } => *arrival,
        }
    }
}

/// The taskbar's requests: those the policy was asked about, and the activations that wait
/// for the unlock (see the module documentation).
#[derive(Debug, Default)]
pub(crate) struct TaskbarRequests {
    asked: BTreeMap<RequestId, Asked>,
    until_unlocked: Vec<(WindowId, Waiting)>,
    arrived: u64,
}

impl TaskbarRequests {
    /// A taskbar's request came: when, among the others.
    pub(crate) fn arrive(&mut self) -> Arrival {
        self.arrived += 1;
        Arrival(self.arrived)
    }

    /// The policy was asked `request` about `asked` (after [`Self::cancel_asked`] of its
    /// window and kind).
    pub(crate) fn asked(&mut self, request: RequestId, asked: Asked) {
        self.asked.insert(request, asked);
    }

    /// A newer request of `window` and `kind` came (row 6): the pending one it cancels is
    /// returned, and its answer is dropped when it comes.
    fn cancel_asked(&mut self, window: WindowId, kind: Kind) -> Option<RequestId> {
        let (&id, _) = self
            .asked
            .iter()
            .find(|(_, a)| a.window == window && a.action.kind() == kind)?;
        self.asked.remove(&id);
        Some(id)
    }

    /// A newer request of `window` and `kind` came (row 6): the allowed request or the
    /// activation of that kind it cancels while they wait for the unlock is returned.
    fn cancel_waiting(&mut self, window: WindowId, kind: Kind) -> Option<Waiting> {
        let at = self.until_unlocked.iter().position(|(w, waiting)| {
            let of = match waiting {
                Waiting::Ask { .. } => Kind::Activate,
                Waiting::Allowed { action, .. } => action.kind(),
            };
            *w == window && of == kind
        })?;
        Some(self.until_unlocked.remove(at).1)
    }

    /// The policy answered `request`: what it was asked, if it still waits for the answer.
    pub(crate) fn answered(&mut self, request: RequestId) -> Option<Asked> {
        self.asked.remove(&request)
    }

    /// `window`'s activation waits for the unlock as `waiting` (each window's latest
    /// request waits, by [`Arrival`]: rows 0f and 9): returns the one that does not wait, the
    /// one it replaces or, if the one that waits came after it, `waiting` itself.
    pub(crate) fn wait_for_unlock(
        &mut self,
        window: WindowId,
        waiting: Waiting,
    ) -> Option<Waiting> {
        let at = self.until_unlocked.iter().position(|(w, _)| *w == window);
        if let Some(at) = at
            && self.until_unlocked[at].1.arrival() > waiting.arrival()
        {
            return Some(waiting);
        }
        let replaced = at.map(|at| self.until_unlocked.remove(at).1);
        self.until_unlocked.push((window, waiting));
        replaced
    }

    /// The session was unlocked: the activations that waited, in the order they came.
    pub(crate) fn unlocked(&mut self) -> Vec<(WindowId, Waiting)> {
        std::mem::take(&mut self.until_unlocked)
    }

    /// `window` went (rows 5, 9): its requests are forgotten, and its activation that waited
    /// for the unlock is returned.
    pub(crate) fn forget(&mut self, window: WindowId) -> Option<Waiting> {
        self.asked.retain(|_, a| a.window != window);
        let at = self.until_unlocked.iter().position(|(w, _)| *w == window)?;
        Some(self.until_unlocked.remove(at).1)
    }

    /// Whether nothing is asked or waits.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.asked.is_empty() && self.until_unlocked.is_empty()
    }
}

impl State {
    /// A taskbar asks `action` of toplevel `toplevel` (its handle of
    /// wlr-foreign-toplevel-management): the toplevel's window goes the decision point's way
    /// (see the module documentation); a toplevel that no longer names a window does nothing.
    pub(crate) fn taskbar_request(&mut self, toplevel: ExportId, action: TaskbarAction) {
        match self.toplevel_list.window(toplevel) {
            Some(window) => self.ask_taskbar(window, action),
            None => tracing::debug!(?toplevel, "a taskbar's request of a toplevel that went"),
        }
    }

    /// A taskbar asks `action` of `window` (rows 0b, 6, 0c, 0f, then the policy).
    pub(crate) fn ask_taskbar(&mut self, window: WindowId, action: TaskbarAction) {
        let arrival = self.policy.taskbar.arrive();
        self.ask_taskbar_arrived(window, action, arrival);
    }

    /// [`Self::ask_taskbar`] of a request that came at `arrival` (one that waited for the
    /// unlock keeps its own).
    fn ask_taskbar_arrived(&mut self, window: WindowId, action: TaskbarAction, arrival: Arrival) {
        let Some(now) = self.taskbar_window_now(window) else {
            return;
        };
        if let Some(cancelled) = self.policy.taskbar.cancel_asked(window, action.kind()) {
            tracing::debug!(?cancelled, "a newer request of a taskbar cancels one");
        }
        if let Some(cancelled) = self.policy.taskbar.cancel_waiting(window, action.kind()) {
            tracing::debug!(
                ?window,
                "a newer request of a taskbar cancels one that waits"
            );
            self.drop_taskbar_waiting(cancelled);
        }
        if action.changes_nothing(now) {
            tracing::debug!(?window, ?action, "a taskbar's request that changes nothing");
            return;
        }
        if action == TaskbarAction::Activate && self.activations_locked() {
            let waiting = Waiting::Ask { arrival };
            if let Some(replaced) = self.policy.taskbar.wait_for_unlock(window, waiting) {
                self.drop_taskbar_waiting(replaced);
            }
            return;
        }
        let world = self.policy_world();
        let now = self.policy.now();
        let (outputs, desk) = (&self.outputs, self.windows.desk(window));
        // A client's word takes no window to a virtual output, nor off one.
        let there = |output| outputs.get(output).is_some() && outputs.desk_of(output) == desk;
        let kind = bridge::toplevel(window, action, there);
        let request = self.policy.port.request(kind, &world, now);
        let asked = Asked {
            window,
            action,
            arrival,
        };
        self.policy.taskbar.asked(request, asked);
        self.poll_policy();
    }

    /// The window as a taskbar's request is weighed against; `None` for one that is not
    /// mapped (row 0b).
    fn taskbar_window_now(&self, window: WindowId) -> Option<WindowNow> {
        if !self.windows.is_mapped(window) {
            return None;
        }
        let minimized = self
            .windows
            .world()
            .windows
            .iter()
            .find(|view| view.id == window)
            .is_some_and(|view| view.minimized);
        Some(WindowNow {
            minimized,
            mode: self.windows.mode(window).unwrap_or(WindowMode::Normal),
            output: self.output_of_window(window),
        })
    }

    /// The policy answered the taskbar's request `asked` with `reply` and `along` (rows 1
    /// and 2; an answer of another kind is the port's to replace, row 4).
    pub(super) fn taskbar_answered(&mut self, asked: Asked, reply: Reply, along: Along) {
        match reply {
            Reply::Allow(true) => self.taskbar_allowed(asked, along),
            Reply::Allow(false) => self.apply_along(along),
            _ => {
                tracing::warn!("the policy answered a taskbar's request with no verdict");
                self.answer_dropped(along.seq);
            }
        }
    }

    /// The policy allowed `asked` with `along` (row 1): the commands along first, then the
    /// action in the same batch, unless the window went or they close it (the answer is
    /// dropped then); an activation, or a restore of a mapped window (finished as one), while
    /// the session is locked waits for the unlock (row 9).
    fn taskbar_allowed(&mut self, asked: Asked, along: Along) {
        let Asked {
            window,
            action,
            arrival,
        } = asked;
        if self.windows.get(window).is_none() {
            self.answer_dropped(along.seq);
            return;
        }
        let id = bridge::policy_window(window);
        let closes = along
            .commands
            .iter()
            .any(|command| matches!(command, Command::Close { id: closed } if *closed == id));
        if closes && action != TaskbarAction::Close {
            let seq = along.seq;
            self.apply_along(along);
            self.answer_dropped(seq);
            return;
        }
        if action.activates(self.windows.is_mapped(window)) {
            if self.activations_locked() {
                let waiting = Waiting::Allowed {
                    action,
                    along,
                    arrival,
                };
                if let Some(replaced) = self.policy.taskbar.wait_for_unlock(window, waiting) {
                    self.drop_taskbar_waiting(replaced);
                }
            } else {
                self.activate_allowed(window, along);
            }
            return;
        }
        let focus = self.windows.focus();
        let Along {
            commands, version, ..
        } = along;
        match action {
            TaskbarAction::Activate => unreachable!("activated above"),
            TaskbarAction::Close => {
                self.apply_commands_then(commands, version, vec![Effect::Close(window)]);
                return;
            }
            TaskbarAction::SetMinimized(minimized) => {
                let op = WmOp::SetMinimized(window, minimized);
                self.apply_commands_then(commands, version, vec![Effect::Wm(op)]);
            }
            TaskbarAction::SetMaximized(maximized) => {
                let mode = if maximized {
                    WindowMode::Maximized
                } else {
                    WindowMode::Normal
                };
                self.taskbar_set_mode(window, mode, commands, version);
            }
            TaskbarAction::SetFullscreen { fullscreen, output } => {
                let mode = if fullscreen {
                    self.set_fullscreen_output(window, output);
                    WindowMode::Fullscreen
                } else {
                    WindowMode::Normal
                };
                self.taskbar_set_mode(window, mode, commands, version);
            }
        }
        if self.windows.is_mapped(window) {
            self.tell_policy(Change::ClientChanged(window));
        }
        self.tell_focus_change(focus);
    }

    /// Puts `window` in size mode `mode` after `commands`, as its client's request does
    /// (animated as the policy's rules of trigger `STATE` choose once `commands` applied:
    /// those they declare or reset, CP-M6-2 E2-3).
    fn taskbar_set_mode(
        &mut self,
        window: WindowId,
        mode: WindowMode,
        commands: Vec<Command>,
        version: u32,
    ) {
        let then = vec![
            Effect::StateTransitionByRules(window),
            Effect::Wm(WmOp::SetMode(window, mode)),
        ];
        self.apply_commands_then(commands, version, then);
    }

    /// The session was unlocked: the taskbar's activations and restores that waited go on,
    /// each with its own action (rows 0f, 9).
    pub(in crate::app) fn taskbar_unlocked(&mut self) {
        for (window, waiting) in self.policy.taskbar.unlocked() {
            match waiting {
                Waiting::Ask { arrival } => {
                    self.ask_taskbar_arrived(window, TaskbarAction::Activate, arrival);
                }
                Waiting::Allowed {
                    action,
                    along,
                    arrival,
                } => {
                    let asked = Asked {
                        window,
                        action,
                        arrival,
                    };
                    self.taskbar_allowed(asked, along);
                }
            }
        }
    }

    /// An activation that waited, or was to wait, is dropped (a newer one replaced it, or
    /// waits): so are the commands along its answer.
    fn drop_taskbar_waiting(&mut self, waiting: Waiting) {
        if let Waiting::Allowed { along, .. } = waiting {
            self.answer_dropped(along.seq);
        }
    }

    /// What a taskbar asked of each window, for the tests: whether nothing waits.
    #[cfg(test)]
    pub(crate) fn taskbar_settled(&self) -> bool {
        self.policy.taskbar.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{Arrival, Asked, Kind, TaskbarAction, TaskbarRequests, Waiting, WindowNow};
    use crate::app::policy::{Along, RequestId};
    use crate::input::OutputId;
    use crate::wm::WindowId;
    use crate::wm::ops::WindowMode;

    fn window(n: u32) -> WindowId {
        WindowId::from_parts(n, 1)
    }

    fn now(minimized: bool, mode: WindowMode, output: Option<u32>) -> WindowNow {
        WindowNow {
            minimized,
            mode,
            output: output.map(OutputId),
        }
    }

    fn fullscreen(fullscreen: bool, output: Option<u32>) -> TaskbarAction {
        TaskbarAction::SetFullscreen {
            fullscreen,
            output: output.map(OutputId),
        }
    }

    /// Row 0c: a request that changes nothing is not asked; an activation and a close
    /// always are.
    #[test]
    fn a_request_that_changes_nothing_is_not_asked() {
        let normal = now(false, WindowMode::Normal, Some(1));
        let minimized = now(true, WindowMode::Normal, Some(1));
        let maximized = now(false, WindowMode::Maximized, Some(1));
        let full = now(false, WindowMode::Fullscreen, Some(1));
        let rows = [
            (TaskbarAction::Activate, full, false),
            (TaskbarAction::Close, normal, false),
            (TaskbarAction::SetMinimized(true), minimized, true),
            (TaskbarAction::SetMinimized(true), normal, false),
            (TaskbarAction::SetMinimized(false), normal, true),
            (TaskbarAction::SetMinimized(false), minimized, false),
            (TaskbarAction::SetMaximized(false), normal, true),
            (TaskbarAction::SetMaximized(false), maximized, false),
            (TaskbarAction::SetMaximized(true), maximized, true),
            (TaskbarAction::SetMaximized(true), full, false),
            (fullscreen(true, Some(1)), full, true),
            (fullscreen(true, None), full, true),
            (fullscreen(true, Some(2)), full, false),
            (fullscreen(true, None), normal, false),
            (fullscreen(false, None), normal, true),
            (fullscreen(false, None), maximized, true),
            (fullscreen(false, None), full, false),
        ];
        for (action, window, nothing) in rows {
            assert_eq!(
                action.changes_nothing(window),
                nothing,
                "{action:?} on {window:?}"
            );
        }
    }

    /// Row 1 (judgment-log 148): an allowed activation is an activation, mapped or not; an
    /// allowed restore (asked of a minimized window, row 0c) is one while its window is still
    /// mapped; nothing else is.
    #[test]
    fn an_allowed_restore_activates_while_its_window_is_mapped() {
        let rows = [
            (TaskbarAction::Activate, true, true),
            (TaskbarAction::Activate, false, true),
            (TaskbarAction::SetMinimized(false), true, true),
            (TaskbarAction::SetMinimized(false), false, false),
            (TaskbarAction::SetMinimized(true), true, false),
            (TaskbarAction::SetMaximized(true), true, false),
            (TaskbarAction::SetMaximized(false), true, false),
            (fullscreen(true, None), true, false),
            (fullscreen(false, None), true, false),
            (TaskbarAction::Close, true, false),
        ];
        for (action, mapped, activates) in rows {
            assert_eq!(
                action.activates(mapped),
                activates,
                "{action:?}, mapped {mapped}"
            );
        }
    }

    /// Row 6: a newer request of the same window and kind cancels the pending one; other
    /// kinds and other windows wait side by side.
    #[test]
    fn a_newer_request_of_the_same_kind_wins() {
        let mut requests = TaskbarRequests::default();
        let asked = |n, action| Asked {
            window: window(n),
            action,
            arrival: Arrival(n.into()),
        };
        requests.asked(RequestId(1), asked(1, TaskbarAction::SetMinimized(true)));
        requests.asked(RequestId(2), asked(1, TaskbarAction::Close));
        requests.asked(RequestId(3), asked(2, TaskbarAction::SetMinimized(true)));
        assert_eq!(
            requests.cancel_asked(window(1), Kind::Minimized),
            Some(RequestId(1))
        );
        assert_eq!(requests.cancel_asked(window(1), Kind::Minimized), None);
        assert_eq!(requests.cancel_asked(window(1), Kind::Maximized), None);
        requests.asked(RequestId(4), asked(1, TaskbarAction::SetMinimized(false)));
        assert_eq!(requests.answered(RequestId(1)), None, "dropped");
        assert_eq!(
            requests.answered(RequestId(4)),
            Some(asked(1, TaskbarAction::SetMinimized(false)))
        );
        assert_eq!(
            requests.answered(RequestId(2)),
            Some(asked(1, TaskbarAction::Close))
        );
        assert_eq!(
            requests.answered(RequestId(3)),
            Some(asked(2, TaskbarAction::SetMinimized(true)))
        );
        assert_eq!(requests.answered(RequestId(2)), None, "answered once");
        assert!(requests.is_empty());
    }

    /// Row 6 for a request that waits for the unlock (judgment-log 148): a newer request of
    /// the same window and kind cancels it; a waiting activation the policy is still to be
    /// asked about is of kind activate.
    #[test]
    fn a_newer_request_cancels_a_waiting_one_of_its_kind() {
        let mut requests = TaskbarRequests::default();
        let restore = Waiting::Allowed {
            action: TaskbarAction::SetMinimized(false),
            along: Along {
                seq: Some(3),
                ..Along::default()
            },
            arrival: Arrival(1),
        };
        assert_eq!(requests.wait_for_unlock(window(1), restore.clone()), None);
        assert_eq!(requests.cancel_waiting(window(1), Kind::Activate), None);
        assert_eq!(requests.cancel_waiting(window(2), Kind::Minimized), None);
        assert_eq!(
            requests.cancel_waiting(window(1), Kind::Minimized),
            Some(restore)
        );
        assert!(requests.is_empty());

        let ask = Waiting::Ask {
            arrival: Arrival(2),
        };
        assert_eq!(requests.wait_for_unlock(window(1), ask.clone()), None);
        assert_eq!(requests.cancel_waiting(window(1), Kind::Minimized), None);
        assert_eq!(
            requests.cancel_waiting(window(1), Kind::Activate),
            Some(ask)
        );
        assert!(requests.is_empty());
    }

    /// Rows 6 and 9 (judgment-log 148): a window's restore and activation that wait for the
    /// unlock share its one slot: one that came later, of either kind, replaces the other; one
    /// that came earlier (a restore whose answer comes after a newer activation waits) does
    /// not, and is returned to be dropped (FOCUS#4 of chapter 151: this test had the earlier
    /// restore replace the activation).
    #[test]
    fn a_waiting_restore_and_activation_of_a_window_replace_each_other() {
        let mut requests = TaskbarRequests::default();
        let restore = |arrival| Waiting::Allowed {
            action: TaskbarAction::SetMinimized(false),
            along: Along {
                seq: Some(3),
                ..Along::default()
            },
            arrival: Arrival(arrival),
        };
        let ask = Waiting::Ask {
            arrival: Arrival(2),
        };
        assert_eq!(requests.wait_for_unlock(window(1), restore(1)), None);
        assert_eq!(
            requests.wait_for_unlock(window(1), ask.clone()),
            Some(restore(1))
        );
        assert_eq!(
            requests.wait_for_unlock(window(1), restore(1)),
            Some(restore(1)),
            "the earlier restore does not replace the activation"
        );
        assert_eq!(requests.wait_for_unlock(window(1), restore(3)), Some(ask));
        assert_eq!(requests.unlocked(), [(window(1), restore(3))]);
        assert!(requests.is_empty());
    }

    /// Rows 5 and 9: a window that went forgets its requests and the activation that waited
    /// for the unlock.
    #[test]
    fn the_window_went_before_the_answer() {
        let mut requests = TaskbarRequests::default();
        requests.asked(
            RequestId(1),
            Asked {
                window: window(1),
                action: TaskbarAction::Close,
                arrival: Arrival(1),
            },
        );
        let along = Along {
            seq: Some(7),
            ..Along::default()
        };
        let allowed = |along| Waiting::Allowed {
            action: TaskbarAction::Activate,
            along,
            arrival: Arrival(2),
        };
        assert_eq!(
            requests.wait_for_unlock(window(1), allowed(along.clone())),
            None
        );
        assert_eq!(requests.forget(window(2)), None);
        assert_eq!(requests.forget(window(1)), Some(allowed(along)));
        assert_eq!(requests.answered(RequestId(1)), None);
        assert!(requests.is_empty());
    }

    /// Rows 0f and 9: each window's latest activation waits for the unlock, in the order they
    /// came.
    #[test]
    fn an_activate_while_locked_waits_for_the_unlock() {
        let mut requests = TaskbarRequests::default();
        let ask = |arrival| Waiting::Ask {
            arrival: Arrival(arrival),
        };
        assert_eq!(requests.wait_for_unlock(window(1), ask(1)), None);
        assert_eq!(requests.wait_for_unlock(window(2), ask(2)), None);
        let allowed = Waiting::Allowed {
            action: TaskbarAction::Activate,
            along: Along::default(),
            arrival: Arrival(3),
        };
        assert_eq!(
            requests.wait_for_unlock(window(1), allowed.clone()),
            Some(ask(1))
        );
        assert_eq!(
            requests.unlocked(),
            [(window(2), ask(2)), (window(1), allowed)]
        );
        assert!(requests.is_empty());
    }
}
