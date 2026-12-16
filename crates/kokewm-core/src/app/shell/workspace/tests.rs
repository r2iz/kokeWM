// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 tables of the workspace model (m6-plan 5 章 W5): the model's changes (stray groups,
//! groups for any output, hotplug, declarations that change) and the coordinates of groups
//! whose cells are mixed (J-3539).

use super::{Change, Model, Workspace};
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;
use crate::wm::groups::{GroupId, GroupSpec};

fn head(connector: &str) -> HeadIdentity {
    HeadIdentity {
        make: "Maker".into(),
        model: "M".into(),
        serial: String::new(),
        connector: connector.into(),
    }
}

/// Outputs `ids`, output `n` on connector `DP-n`.
fn outputs(ids: &[u32]) -> Vec<(OutputId, HeadIdentity)> {
    ids.iter()
        .map(|&n| (OutputId(n), head(&format!("DP-{n}"))))
        .collect()
}

fn spec(id: u32, name: &str, on: Option<u32>, cell: Option<(u32, u32)>) -> GroupSpec {
    GroupSpec {
        id: GroupId(id),
        name: name.into(),
        head: on.map(|n| head(&format!("DP-{n}"))),
        cell,
    }
}

fn ws(
    id: u32,
    name: &str,
    cell: Option<(u32, u32)>,
    group: Option<u32>,
    active: bool,
) -> Workspace {
    Workspace {
        id: GroupId(id),
        name: name.into(),
        coordinates: cell,
        group: group.map(OutputId),
        active,
    }
}

fn shows(pairs: &[(u32, u32)]) -> impl Fn(OutputId) -> Option<GroupId> + '_ {
    move |o| {
        pairs
            .iter()
            .find(|(out, _)| OutputId(*out) == o)
            .map(|(_, g)| GroupId(*g))
    }
}

/// DP-1 has groups 10 and 11 and shows 10, DP-2 has 20 and shows it: the SDK's grid.
fn desk_declared() -> Vec<GroupSpec> {
    vec![
        spec(10, "", Some(1), Some((0, 0))),
        spec(11, "", Some(1), Some((1, 0))),
        spec(20, "", Some(2), Some((0, 0))),
    ]
}

fn desk() -> Model {
    Model::of(
        &outputs(&[1, 2]),
        &desk_declared(),
        shows(&[(1, 10), (2, 20)]),
    )
}

fn enter(workspace: u32, group: u32) -> Change {
    Change::Enter {
        workspace: GroupId(workspace),
        group: OutputId(group),
    }
}

fn leave(workspace: u32, group: u32) -> Change {
    Change::Leave {
        workspace: GroupId(workspace),
        group: OutputId(group),
    }
}

#[test]
fn a_bind_is_told_the_groups_the_workspaces_then_the_enters() {
    let now = desk();
    assert_eq!(
        Model::diff(&Model::default(), &now),
        vec![
            Change::GroupAdded(OutputId(1)),
            Change::GroupAdded(OutputId(2)),
            Change::WorkspaceAdded(ws(10, "1,1", Some((0, 0)), Some(1), true)),
            Change::WorkspaceAdded(ws(11, "2,1", Some((1, 0)), Some(1), false)),
            Change::WorkspaceAdded(ws(20, "1,1", Some((0, 0)), Some(2), true)),
            enter(10, 1),
            enter(11, 1),
            enter(20, 2),
        ]
    );
    assert_eq!(now.groups(), &[OutputId(1), OutputId(2)]);
    assert!(
        Model::diff(&now, &desk()).is_empty(),
        "no change, nothing told"
    );
}

/// m6-plan 3 の 15: the group's name, else its cell's, else its number.
#[test]
fn a_workspace_is_named_by_its_group_its_cell_or_its_number() {
    let cases = [
        (spec(10, "Web", Some(1), Some((0, 0))), "Web"),
        (spec(10, "", Some(1), Some((2, 1))), "3,2"),
        (spec(12, "", Some(1), None), "12"),
        (spec(13, "Mail", None, None), "Mail"),
    ];
    for (group, name) in cases {
        let model = Model::of(&outputs(&[1]), std::slice::from_ref(&group), shows(&[]));
        assert_eq!(model.workspaces()[0].name, name, "{group:?}");
    }
}

/// 12 の 8 (J-395): a stray group (its monitor away) and a group any output may show are in no
/// group, cannot be activated, are never active, and keep their names and cells.
#[test]
fn stray_groups_and_groups_for_any_output_are_unassigned() {
    let declared = vec![
        spec(10, "", Some(1), Some((0, 0))),
        spec(30, "Away", Some(9), Some((1, 0))),
        spec(40, "", None, Some((2, 0))),
    ];
    let model = Model::of(&outputs(&[1]), &declared, shows(&[(1, 40)]));
    assert_eq!(
        model.workspaces(),
        &[
            ws(10, "1,1", Some((0, 0)), Some(1), false),
            ws(30, "Away", Some((1, 0)), None, false),
            ws(40, "3,1", Some((2, 0)), None, false),
        ]
    );
    assert!(
        model
            .workspace(GroupId(10))
            .is_some_and(Workspace::can_activate)
    );
    assert!(
        !model
            .workspace(GroupId(30))
            .is_some_and(Workspace::can_activate)
    );
    assert!(
        !model
            .workspace(GroupId(40))
            .is_some_and(Workspace::can_activate),
        "shown on DP-1, but in no group"
    );
    assert_eq!(
        Model::diff(&Model::default(), &model),
        vec![
            Change::GroupAdded(OutputId(1)),
            Change::WorkspaceAdded(ws(10, "1,1", Some((0, 0)), Some(1), false)),
            Change::WorkspaceAdded(ws(30, "Away", Some((1, 0)), None, false)),
            Change::WorkspaceAdded(ws(40, "3,1", Some((2, 0)), None, false)),
            enter(10, 1),
        ],
        "no enter for the unassigned"
    );
}

/// 4.4's hotplug row: the output's group has every workspace leave, then goes; its stray
/// workspaces lose activate and active. Plugged in again, they enter its new group.
#[test]
fn an_unplugged_output_empties_its_group_and_a_replugged_one_fills_it_again() {
    let declared = desk_declared();
    let two = desk();
    let one = Model::of(&outputs(&[1]), &declared, shows(&[(1, 10)]));
    assert_eq!(
        Model::diff(&two, &one),
        vec![
            leave(20, 2),
            Change::GroupRemoved(OutputId(2)),
            Change::Capabilities(GroupId(20), false),
            Change::State(GroupId(20), false),
        ]
    );
    assert_eq!(
        one.workspace(GroupId(20)),
        Some(&ws(20, "1,1", Some((0, 0)), None, false)),
        "stray, its cell kept"
    );
    assert_eq!(
        Model::diff(&one, &two),
        vec![
            Change::GroupAdded(OutputId(2)),
            enter(20, 2),
            Change::Capabilities(GroupId(20), true),
            Change::State(GroupId(20), true),
        ]
    );
}

/// 3 の 17: one declaration that removes, adds, renames and moves groups is told in one
/// diff, leaves first, then removals, additions, enters, and the changes last.
#[test]
fn a_new_declaration_is_told_leaves_removals_additions_enters_then_changes() {
    let before = desk();
    let declared = vec![
        spec(10, "Mail", Some(1), Some((0, 0))),
        spec(20, "", Some(1), Some((2, 0))),
        spec(12, "", Some(1), Some((1, 0))),
        spec(21, "", Some(2), Some((0, 0))),
    ];
    let after = Model::of(&outputs(&[1, 2]), &declared, shows(&[(1, 10), (2, 21)]));
    assert_eq!(
        Model::diff(&before, &after),
        vec![
            leave(11, 1),
            leave(20, 2),
            Change::WorkspaceRemoved(GroupId(11)),
            Change::WorkspaceAdded(ws(12, "2,1", Some((1, 0)), Some(1), false)),
            Change::WorkspaceAdded(ws(21, "1,1", Some((0, 0)), Some(2), true)),
            enter(20, 1),
            enter(12, 1),
            enter(21, 2),
            Change::Name(GroupId(10), "Mail".into()),
            Change::Name(GroupId(20), "3,1".into()),
            Change::Coordinates(GroupId(20), Some((2, 0))),
            Change::State(GroupId(20), false),
        ]
    );
}

#[test]
fn a_switch_of_an_output_changes_only_the_states() {
    let declared = desk_declared();
    let after = Model::of(&outputs(&[1, 2]), &declared, shows(&[(1, 11), (2, 20)]));
    assert_eq!(
        Model::diff(&desk(), &after),
        vec![
            Change::State(GroupId(10), false),
            Change::State(GroupId(11), true),
        ]
    );
}

/// A monitor named by fields more than one output has: its groups are the first output's.
#[test]
fn a_group_whose_monitor_names_two_outputs_is_in_the_first_ones_group() {
    let any_maker = GroupSpec {
        id: GroupId(10),
        name: String::new(),
        head: Some(HeadIdentity {
            make: "Maker".into(),
            model: String::new(),
            serial: String::new(),
            connector: String::new(),
        }),
        cell: None,
    };
    let model = Model::of(&outputs(&[2, 1]), &[any_maker], shows(&[(1, 10)]));
    assert_eq!(model.workspaces(), &[ws(10, "10", None, Some(2), false)]);
}

/// J-3539's table: a group's coordinates are 2-dimensional while each of its workspaces has
/// a cell of its own, else empty for all of them; the other groups keep theirs.
#[test]
fn a_group_with_mixed_cells_has_no_coordinates() {
    let by_make = |id: u32, cell| GroupSpec {
        id: GroupId(id),
        name: String::new(),
        head: Some(HeadIdentity {
            make: "Maker".into(),
            model: String::new(),
            serial: String::new(),
            connector: "DP-1".into(),
        }),
        cell,
    };
    let cases = [
        (
            "every cell",
            vec![
                spec(10, "", Some(1), Some((0, 0))),
                spec(11, "", Some(1), Some((1, 0))),
                spec(20, "", Some(2), Some((0, 0))),
            ],
            [Some((0, 0)), Some((1, 0)), Some((0, 0))],
        ),
        (
            "one without",
            vec![
                spec(10, "", Some(1), Some((0, 0))),
                spec(11, "", Some(1), None),
                spec(20, "", Some(2), Some((0, 0))),
            ],
            [None, None, Some((0, 0))],
        ),
        (
            "none",
            vec![
                spec(10, "", Some(1), None),
                spec(11, "", Some(1), None),
                spec(20, "", Some(2), Some((0, 0))),
            ],
            [None, None, Some((0, 0))],
        ),
        (
            "two monitors' names of DP-1 share a cell",
            vec![
                spec(10, "", Some(1), Some((0, 0))),
                by_make(11, Some((0, 0))),
                spec(20, "", Some(2), Some((0, 0))),
            ],
            [None, None, Some((0, 0))],
        ),
    ];
    for (case, declared, coordinates) in cases {
        let model = Model::of(&outputs(&[1, 2]), &declared, shows(&[]));
        let got: Vec<_> = model.workspaces().iter().map(|w| w.coordinates).collect();
        assert_eq!(got, coordinates, "{case}");
    }
}

/// J-3539: a cell added to the last workspace without one gives the whole group its
/// coordinates in the same diff (and one taken away takes them all).
#[test]
fn a_group_gets_and_loses_its_coordinates_in_one_diff() {
    let mixed = Model::of(
        &outputs(&[1]),
        &[
            spec(10, "", Some(1), Some((0, 0))),
            spec(11, "", Some(1), None),
        ],
        shows(&[(1, 10)]),
    );
    let grid = Model::of(
        &outputs(&[1]),
        &[
            spec(10, "", Some(1), Some((0, 0))),
            spec(11, "", Some(1), Some((1, 0))),
        ],
        shows(&[(1, 10)]),
    );
    assert_eq!(
        Model::diff(&mixed, &grid),
        vec![
            Change::Name(GroupId(11), "2,1".into()),
            Change::Coordinates(GroupId(10), Some((0, 0))),
            Change::Coordinates(GroupId(11), Some((1, 0))),
        ]
    );
    assert_eq!(
        Model::diff(&grid, &mixed),
        vec![
            Change::Name(GroupId(11), "11".into()),
            Change::Coordinates(GroupId(10), None),
            Change::Coordinates(GroupId(11), None),
        ]
    );
}
