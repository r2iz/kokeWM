// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspaces the restored windows go back to (ADR-038 decision 9): a workspace is known by
//! its monitor and its cell of the grid ([`Workspace`]), and is one of the groups the policy
//! declares, which may not be there as the window comes back.
//!
//! | When | The window |
//! |---|---|
//! | the policy declared no groups yet, or its monitor is away | is placed as the policy has it, and goes into its workspace in the batch that declares it, or once it is home |
//! | the login ([`State::is_login`]) | is kept in it: the policy host declares its groups for its built-in policy first and for the user's once that runs, which may have another grid, and puts the windows of the world it knows, not always the latest, into the groups shown |
//! | it was moved into another group, by the user or the policy, or dropped by the user on another monitor | stays there |
//!
//! Until the window is in its workspace, that one stays the remembered one.

use std::collections::BTreeMap;

use super::remembered::{Workspace, the_monitor};
use crate::app::State;
use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;
use crate::wm::WindowId;
use crate::wm::groups::{GroupId, GroupSpec};
use crate::wm::ops::WmOp;

/// A restored window, and the group that is its workspace.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct RestoredGroup {
    window: WindowId,
    group: GroupId,
    /// It was in the group already.
    stays: bool,
}

impl RestoredGroup {
    /// What puts the window into the group.
    pub(in crate::app) fn effect(&self) -> Effect {
        Effect::Wm(WmOp::SetGroup(self.window, Some(self.group)))
    }
}

/// The restored windows that are to go into a workspace, or to be kept in it.
#[derive(Debug, Default)]
pub(super) struct Awaiting(BTreeMap<WindowId, Awaited>);

#[derive(Debug)]
struct Awaited {
    workspace: Workspace,
    /// The output the window was placed on: the one it is on until it maps.
    output: Option<OutputId>,
    until: Until,
}

/// How long a window waits.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Until {
    /// Until its workspace is there.
    ItIsThere,
    /// Until the login ends. `None`: the policy has no such workspace so far.
    LoginEnds(Option<Put>),
}

/// How far a window put into the group of its workspace is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Put {
    /// Its batch may wait for the sizes it asks for.
    OnItsWay(GroupId),
    There(GroupId),
}

impl Awaiting {
    /// Window `id` is left where it is.
    pub(super) fn forget(&mut self, id: WindowId) {
        self.0.remove(&id);
    }
}

impl Awaited {
    /// Its group is `group` now: it may have arrived.
    fn is_in(&mut self, group: Option<GroupId>) {
        if let Until::LoginEnds(Some(put)) = &mut self.until
            && let Put::OnItsWay(to) = *put
            && group == Some(to)
        {
            *put = Put::There(to);
        }
    }

    /// Whether it was moved out of its workspace since it was there; `group` is its group now.
    fn was_taken_out(&self, group: Option<GroupId>) -> bool {
        matches!(self.until, Until::LoginEnds(Some(Put::There(put))) if group != Some(put))
    }
}

impl State {
    /// Restored window `id`, placed on `output`, was in `workspace`, which is `group` now
    /// (`None`: it is not there).
    pub(super) fn await_workspace(
        &mut self,
        id: WindowId,
        workspace: Workspace,
        output: Option<OutputId>,
        group: Option<GroupId>,
    ) {
        let until = match group {
            None => Until::ItIsThere,
            Some(group) if self.is_login() => Until::LoginEnds(Some(Put::There(group))),
            Some(_) => return,
        };
        let awaited = Awaited {
            workspace,
            output,
            until,
        };
        let awaiting = &mut self.session_restore.windows.awaiting;
        awaiting.0.insert(id, awaited);
    }

    /// The workspace window `id` is remembered in though it may not be in it.
    pub(super) fn awaited_workspace(&self, id: WindowId) -> Option<&Workspace> {
        let awaited = self.session_restore.windows.awaiting.0.get(&id)?;
        let is_over = matches!(awaited.until, Until::LoginEnds(_)) && !self.is_login();
        let is_elsewhere = awaited.was_taken_out(self.windows.group(id));
        (!is_over && !is_elsewhere).then_some(&awaited.workspace)
    }

    /// Takes the restored windows that came home, or whose workspace is there, into it. Every
    /// loop iteration calls it before its frames, and before the deadlines of the batches.
    pub(crate) fn follow_restored_windows(&mut self) {
        let restore = &self.session_restore;
        // The user may be dragging one of them.
        if restore.windows.awaiting.0.is_empty() || self.interactive.is_active() {
            return;
        }
        let restored = self.restored_groups(false);
        if !restored.is_empty() {
            self.apply_batch(restored.iter().map(RestoredGroup::effect).collect());
            self.groups_restored(&restored);
        }
    }

    /// The restored windows whose workspace is there now, each with it; if the policy started
    /// `anew`, those that are kept in theirs too. The caller puts them there
    /// ([`RestoredGroup::effect`]), after what the policy does with them, and then calls
    /// [`Self::groups_restored`].
    pub(in crate::app) fn restored_groups(&mut self, anew: bool) -> Vec<RestoredGroup> {
        let awaiting = std::mem::take(&mut self.session_restore.windows.awaiting);
        let is_login = self.is_login();
        let mut restored = Vec::new();
        for (window, mut awaited) in awaiting.0 {
            let now = self.windows.group(window);
            awaited.is_in(now);
            let is_over = matches!(awaited.until, Until::LoginEnds(_)) && !is_login;
            if is_over || awaited.was_taken_out(now) {
                continue;
            }
            let is_put = matches!(awaited.until, Until::LoginEnds(Some(_)));
            if !is_put || anew {
                let on = awaited.output.filter(|_| !self.windows.is_mapped(window));
                let on = on.or_else(|| self.output_of_window(window));
                if let Some(group) = self.group_of(&awaited.workspace, on) {
                    let stays = awaited.until == Until::LoginEnds(Some(Put::There(group)));
                    restored.push(RestoredGroup {
                        window,
                        group,
                        stays,
                    });
                    if !is_login {
                        continue;
                    }
                    if !stays {
                        awaited.until = Until::LoginEnds(Some(Put::OnItsWay(group)));
                    }
                } else if self.may_come(&awaited.workspace, window, on) {
                    awaited.until = Until::ItIsThere;
                } else if is_login {
                    awaited.until = Until::LoginEnds(None);
                } else {
                    continue;
                }
            }
            let awaiting = &mut self.session_restore.windows.awaiting;
            awaiting.0.insert(window, awaited);
        }
        restored
    }

    /// The windows `restored` were put into their workspaces: nothing of what their clients were
    /// started with brings the user to one that is not shown.
    pub(in crate::app) fn groups_restored(&mut self, restored: &[RestoredGroup]) {
        for &RestoredGroup {
            window,
            group,
            stays,
        } in restored
        {
            let now = self.windows.group(window);
            let awaiting = &mut self.session_restore.windows.awaiting;
            if let Some(awaited) = awaiting.0.get_mut(&window) {
                awaited.is_in(now);
            }
            // A batch may wait for the sizes it asks for: the window is in no other group yet.
            let is_seen = now == Some(group) && !self.is_out_of_sight(window);
            if !stays && !is_seen {
                self.refuse_earlier_activations(window);
            }
        }
    }

    /// The user dropped window `id`. If that settled where it belongs (it has no home on another
    /// monitor), it stays in the workspace they see it in.
    pub(in crate::app) fn restored_window_dropped(&mut self, id: WindowId) {
        if self.windows.home(id).is_none() {
            self.session_restore.windows.awaiting.forget(id);
        }
    }

    /// The workspace `group` is, for a window on the monitor `on`, by what outlives the policy's
    /// numbers; `None`: it is on no grid.
    pub(super) fn workspace_of(&self, group: GroupId, on: &HeadIdentity) -> Option<Workspace> {
        let mut declared = self.windows.declared_groups().iter();
        let spec = declared.find(|spec| spec.id == group)?;
        // Of two monitors that say they are the same, the one the window is on.
        let connected = self.outputs.iter().map(|(_, entry)| &entry.identity);
        let own = std::iter::once(on)
            .chain(connected)
            .find(|head| spec.belongs_to(head));
        Some(Workspace {
            monitor: own.or(spec.head.as_ref()).cloned(),
            cell: spec.cell?,
        })
    }

    /// The connected monitor of `workspace`, if it is one's and that is there.
    fn monitor_of(&self, workspace: &Workspace) -> Option<(OutputId, &HeadIdentity)> {
        let outputs = self.outputs.iter();
        let heads: Vec<_> = outputs.map(|(id, entry)| (id, &entry.identity)).collect();
        the_monitor(workspace.monitor.as_ref()?, &heads, |(_, head)| head).copied()
    }

    /// The group that is `workspace` now, for a window on `output`; `None`: there is none, or it
    /// is another connected monitor's, which `output` does not show.
    pub(super) fn group_of(
        &self,
        workspace: &Workspace,
        output: Option<OutputId>,
    ) -> Option<GroupId> {
        let there = self.monitor_of(workspace);
        if there.is_some_and(|(id, _)| Some(id) != output) {
            return None;
        }
        // As it is connected now: the policy may name it by its connector.
        let head = there.map(|(_, head)| head).or(workspace.monitor.as_ref());
        self.windows
            .declared_groups()
            .iter()
            .filter(|spec| spec.cell == Some(workspace.cell))
            .find(|spec| match head {
                Some(head) => spec.belongs_to(head),
                None => spec.head.is_none(),
            })
            .map(|spec| spec.id)
    }

    /// Whether `workspace` may come yet, however late, for window `id` on `output` to be in it:
    /// the policy has declared none, or none of the monitor's the window is back on, or that
    /// monitor is away and the window's home.
    fn may_come(&self, workspace: &Workspace, id: WindowId, output: Option<OutputId>) -> bool {
        let declared = self.windows.declared_groups();
        let home = self.windows.home(id);
        let is_away = home
            .zip(workspace.monitor.as_ref())
            .is_some_and(|(home, monitor)| home.is_on(monitor));
        let has_none_yet = || {
            self.monitor_of(workspace).is_some_and(|(on, head)| {
                let is_anothers = |spec: &GroupSpec| spec.head.is_some() && !spec.belongs_to(head);
                output == Some(on) && declared.iter().all(is_anothers)
            })
        };
        declared.is_empty() || is_away || has_none_yet()
    }
}
