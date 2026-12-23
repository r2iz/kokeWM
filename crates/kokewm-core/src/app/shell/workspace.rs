// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's groups as ext-workspace-v1 shows them (m6-plan 3 の 14–17, 4.4; ADR-030
//! decisions 12–15): a [`Model`] of one state of the groups and outputs, and the [`Change`]s
//! from one model to the next, in the order the protocol tells them before one `done`.
//!
//! - Each output is one workspace group (no capabilities: taskbars cannot create
//!   workspaces). Each declared group is one workspace.
//! - A workspace is in the group of the output its monitor is: the first output, in the
//!   outputs' order, its monitor names. A group whose monitor is away (a stray group) and a
//!   group any output may show are in no group (unassigned): they cannot be activated and are
//!   never active, and keep their names and coordinates. A stray group's workspace enters its
//!   group again when its monitor comes back.
//! - A workspace's name is its group's, or `"{column + 1},{row + 1}"` of its cell, or its
//!   group's number. It is active while its output shows its group (urgent and hidden are not
//!   used), and can be activated while it is in a group.
//! - Its coordinates are its cell, `[column, row]`, while every workspace of its group has a
//!   cell and no two share one; else every workspace of that group has none (the empty array:
//!   ext-workspace asks for unique coordinates of one dimensionality within a group). An
//!   unassigned workspace has its cell, or none.
//!
//! [`Model::diff`] lists the changes in the protocol's order: workspaces leave their groups,
//! the workspaces that went are removed (in no group by then), then the groups that went;
//! then the new groups, the new workspaces (with their name, coordinates, state and
//! capabilities), the workspaces enter their groups, and last the changed names,
//! coordinates, capabilities and states of the workspaces that stay. A client that binds is
//! told `Model::diff(&Model::default(), &now)`.
//!
//! The commits of the activates taskbars ask for are [`commits`]'s.

pub(crate) mod commits;
#[cfg(test)]
mod tests;

use crate::input::OutputId;
use crate::output::configure::HeadIdentity;
use crate::wm::groups::{GroupId, GroupSpec};

/// A workspace: a group the policy declared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Workspace {
    pub(crate) id: GroupId,
    pub(crate) name: String,
    /// `[column, row]`; `None`: the empty array.
    pub(crate) coordinates: Option<(u32, u32)>,
    /// The output whose workspace group it is in; `None`: unassigned.
    pub(crate) group: Option<OutputId>,
    /// Its group's output shows it.
    pub(crate) active: bool,
}

impl Workspace {
    /// Whether it advertises the activate capability (its only one).
    pub(crate) fn can_activate(&self) -> bool {
        self.group.is_some()
    }
}

/// The workspace groups and workspaces of one state of the groups and outputs (see the
/// module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Model {
    /// The workspace groups, one for each output, in the outputs' order.
    groups: Vec<OutputId>,
    /// In the groups' declared order.
    workspaces: Vec<Workspace>,
}

/// One change from one [`Model`] to the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// The workspace leaves the output's group (`workspace_leave`).
    Leave { workspace: GroupId, group: OutputId },
    /// The workspace, in no group, went (its `removed`).
    WorkspaceRemoved(GroupId),
    /// The output's group, with no workspace in it, went (its `removed`).
    GroupRemoved(OutputId),
    /// A group for the output (`workspace_group`, `capabilities(0)`, `output_enter`).
    GroupAdded(OutputId),
    /// A new workspace (`workspace`, `name`, `coordinates`, `state`, `capabilities`).
    WorkspaceAdded(Workspace),
    /// The workspace enters the output's group (`workspace_enter`).
    Enter { workspace: GroupId, group: OutputId },
    /// The workspace's name is this now.
    Name(GroupId, String),
    /// Its coordinates are these now.
    Coordinates(GroupId, Option<(u32, u32)>),
    /// Whether it can be activated now.
    Capabilities(GroupId, bool),
    /// Whether it is active now.
    State(GroupId, bool),
}

impl Model {
    /// The model of the groups `declared` (in the policy's order) on `outputs` (in the
    /// app's order, with their monitors), output `o` showing `shown(o)`.
    pub(crate) fn of(
        outputs: &[(OutputId, HeadIdentity)],
        declared: &[GroupSpec],
        shown: impl Fn(OutputId) -> Option<GroupId>,
    ) -> Self {
        let homes: Vec<Option<OutputId>> = declared
            .iter()
            .map(|spec| {
                outputs
                    .iter()
                    .find(|(_, head)| spec.belongs_to(head))
                    .map(|&(id, _)| id)
            })
            .collect();
        let gridded = |output: OutputId| {
            let mut cells = Vec::new();
            declared
                .iter()
                .zip(&homes)
                .filter(|&(_, &home)| home == Some(output))
                .all(|(spec, _)| match spec.cell {
                    Some(cell) if !cells.contains(&cell) => {
                        cells.push(cell);
                        true
                    }
                    _ => false,
                })
        };
        let ungridded: Vec<OutputId> = outputs
            .iter()
            .map(|&(id, _)| id)
            .filter(|&id| !gridded(id))
            .collect();
        let workspaces = declared
            .iter()
            .zip(homes)
            .map(|(spec, home)| {
                let name = match (spec.name.is_empty(), spec.cell) {
                    (false, _) => spec.name.clone(),
                    (true, Some((column, row))) => format!("{},{}", column + 1, row + 1),
                    (true, None) => spec.id.0.to_string(),
                };
                let in_grid = home.is_none_or(|home| !ungridded.contains(&home));
                Workspace {
                    id: spec.id,
                    name,
                    coordinates: spec.cell.filter(|_| in_grid),
                    group: home,
                    active: home.is_some_and(|home| shown(home) == Some(spec.id)),
                }
            })
            .collect();
        Self {
            groups: outputs.iter().map(|&(id, _)| id).collect(),
            workspaces,
        }
    }

    /// The workspace groups, by their outputs, in the outputs' order.
    #[cfg(test)]
    pub(crate) fn groups(&self) -> &[OutputId] {
        &self.groups
    }

    /// The workspaces, in the groups' declared order.
    pub(crate) fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    /// Workspace `id`, if group `id` is declared.
    pub(crate) fn workspace(&self, id: GroupId) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.id == id)
    }

    /// The changes from `before` to `after`, in the protocol's order (see the module
    /// documentation); none if they are the same.
    pub(crate) fn diff(before: &Self, after: &Self) -> Vec<Change> {
        if before == after {
            return Vec::new();
        }
        let mut changes = Vec::new();
        let group_in = |model: &Self, id| model.workspace(id).and_then(|w| w.group);
        for w in &before.workspaces {
            if let Some(group) = w.group
                && group_in(after, w.id) != Some(group)
            {
                changes.push(Change::Leave {
                    workspace: w.id,
                    group,
                });
            }
        }
        for w in &before.workspaces {
            if after.workspace(w.id).is_none() {
                changes.push(Change::WorkspaceRemoved(w.id));
            }
        }
        for &group in &before.groups {
            if !after.groups.contains(&group) {
                changes.push(Change::GroupRemoved(group));
            }
        }
        for &group in &after.groups {
            if !before.groups.contains(&group) {
                changes.push(Change::GroupAdded(group));
            }
        }
        for w in &after.workspaces {
            if before.workspace(w.id).is_none() {
                changes.push(Change::WorkspaceAdded(w.clone()));
            }
        }
        for w in &after.workspaces {
            if let Some(group) = w.group
                && group_in(before, w.id) != Some(group)
            {
                changes.push(Change::Enter {
                    workspace: w.id,
                    group,
                });
            }
        }
        let kept: Vec<(&Workspace, &Workspace)> = after
            .workspaces
            .iter()
            .filter_map(|w| Some((before.workspace(w.id)?, w)))
            .collect();
        for &(was, now) in &kept {
            if was.name != now.name {
                changes.push(Change::Name(now.id, now.name.clone()));
            }
        }
        for &(was, now) in &kept {
            if was.coordinates != now.coordinates {
                changes.push(Change::Coordinates(now.id, now.coordinates));
            }
        }
        for &(was, now) in &kept {
            if was.can_activate() != now.can_activate() {
                changes.push(Change::Capabilities(now.id, now.can_activate()));
            }
        }
        for &(was, now) in &kept {
            if was.active != now.active {
                changes.push(Change::State(now.id, now.active));
            }
        }
        changes
    }
}
