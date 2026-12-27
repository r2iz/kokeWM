// SPDX-License-Identifier: GPL-3.0-or-later
//! Where windows and outputs go when the declared groups change (ADR-022 decision 10;
//! m4-stage2-freeze 7.1): kokeWM changes a group without the policy's command only there.
//!
//! - An output whose group is no longer declared (or no longer for it), or that shows none
//!   while groups are declared for it, shows the first of its groups in the grid's order
//!   (rows, then columns; groups on no grid after, in their declared order), or none.
//! - A window whose group is no longer declared goes into the group its output shows (none
//!   without an output). Its output is the one it overlaps most ([`output_of`]), of the
//!   virtual output it is on, or else the monitors (ADR-051 decision 13).

use crate::contract::{
    GroupDecl, GroupId, HeadIdentity, OutputInfo, PolicyOutputId, PolicyWindowId, Rect, World,
};

/// A group kokeWM changes on its own, after a batch that declared groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupMove {
    /// The window goes into `group`.
    Window {
        /// The window.
        id: PolicyWindowId,
        /// Its group now.
        group: Option<GroupId>,
    },
    /// The output shows `group`.
    Output {
        /// The output.
        id: PolicyOutputId,
        /// The group it shows now.
        group: Option<GroupId>,
    },
}

/// Whether `head` names the monitor `output` is: each field it gives (non-empty) is the
/// output's.
pub fn names(head: &HeadIdentity, output: &HeadIdentity) -> bool {
    let HeadIdentity {
        make,
        model,
        serial,
        connector,
    } = head;
    let field = |given: &String, theirs: &String| given.is_empty() || given == theirs;
    field(make, &output.make)
        && field(model, &output.model)
        && field(serial, &output.serial)
        && field(connector, &output.connector)
}

/// Whether `output` may show `group`: it names no monitor, or `output`'s.
pub fn is_for(group: &GroupDecl, output: &OutputInfo) -> bool {
    group
        .output
        .as_ref()
        .is_none_or(|head| names(head, &output.identity))
}

/// The group `output` shows when the one it showed is gone: the first of `groups` for it.
pub fn first_for(output: &OutputInfo, groups: &[GroupDecl]) -> Option<GroupId> {
    groups
        .iter()
        .enumerate()
        .filter(|(_, group)| is_for(group, output))
        .min_by_key(|(order, group)| match group.cell {
            Some(cell) => (0, cell.row, cell.column, *order),
            None => (1, 0, 0, *order),
        })
        .map(|(_, group)| group.id)
}

/// Of `outputs`, those a window that is on `now` can be on when it goes to `rect`, which names
/// none. A rectangle alone takes no window to a virtual output, where others see it
/// ([`HeadIdentity::is_virtual`], ADR-051): on the one it is on it stays while `rect` overlaps
/// that, and goes to the monitors else.
pub(crate) fn in_reach<'a>(
    rect: &Rect,
    now: Option<PolicyOutputId>,
    outputs: &'a [OutputInfo],
) -> Vec<&'a OutputInfo> {
    let stays = |o: &&OutputInfo| {
        Some(o.id) == now && o.identity.is_virtual() && overlap(rect, &o.rect) > 0.0
    };
    match outputs.iter().find(stays) {
        Some(on) => vec![on],
        None => (outputs.iter())
            .filter(|o| !o.identity.is_virtual())
            .collect(),
    }
}

/// The output a window that was on `now` is on at `rect`, as kokeWM tells it
/// (`WindowInfo::output`): of those [in reach](in_reach) of `outputs`, the one it overlaps most
/// (the last of equals), or none when it overlaps none.
pub fn output_of(
    rect: &Rect,
    now: Option<PolicyOutputId>,
    outputs: &[OutputInfo],
) -> Option<PolicyOutputId> {
    overlaps(rect, now, outputs)
        .fold(
            None,
            |best: Option<(PolicyOutputId, f64)>, (id, area)| match best {
                Some((_, most)) if most > area => best,
                _ => Some((id, area)),
            },
        )
        .map(|(id, _)| id)
}

/// The output a window that was on `now` is on at `rect` for its home, as kokeWM judges it: of
/// those [in reach](in_reach) of `outputs`, the one it overlaps more than any other; none when
/// it overlaps none, or two equally (outputs that overlap each other, as while a monitor comes
/// back where another still is).
pub(crate) fn sole_output_of(
    rect: &Rect,
    now: Option<PolicyOutputId>,
    outputs: &[OutputInfo],
) -> Option<PolicyOutputId> {
    let mut most: Option<(PolicyOutputId, f64)> = None;
    let mut tied = false;
    for (id, area) in overlaps(rect, now, outputs) {
        match most {
            Some((_, best)) if best > area => {}
            Some((_, best)) if best == area => tied = true,
            _ => {
                most = Some((id, area));
                tied = false;
            }
        }
    }
    most.filter(|_| !tied).map(|(id, _)| id)
}

/// How much of `rect` each output in reach that overlaps it holds.
fn overlaps(
    rect: &Rect,
    now: Option<PolicyOutputId>,
    outputs: &[OutputInfo],
) -> impl Iterator<Item = (PolicyOutputId, f64)> {
    in_reach(rect, now, outputs)
        .into_iter()
        .map(|o| (o.id, overlap(rect, &o.rect)))
        .filter(|&(_, area)| area > 0.0)
}

/// The area of what `a` and `b` share.
fn overlap(a: &Rect, b: &Rect) -> f64 {
    let across = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let down = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    across.max(0.0) * down.max(0.0)
}

/// What changes in `world` (as a batch leaves it: its groups as declared, its windows' and
/// outputs' groups as the batch set them, its windows' outputs as the batch placed them) for
/// every group to be a declared one.
pub fn moves(world: &World) -> Vec<GroupMove> {
    let declared = |id: GroupId| world.groups.iter().find(|g| g.id == id);
    let shown: Vec<(PolicyOutputId, Option<GroupId>)> = world
        .outputs
        .iter()
        .map(|output| {
            let kept = output
                .active_group
                .filter(|&id| declared(id).is_some_and(|group| is_for(group, output)));
            (output.id, kept.or_else(|| first_for(output, &world.groups)))
        })
        .collect();
    let outputs = world
        .outputs
        .iter()
        .zip(&shown)
        .filter(|(output, (_, group))| output.active_group != *group)
        .map(|(_, &(id, group))| GroupMove::Output { id, group });
    let windows = world
        .windows
        .iter()
        .filter(|w| w.group.is_some_and(|id| declared(id).is_none()))
        .map(|w| GroupMove::Window {
            id: w.id,
            group: w
                .output
                .and_then(|on| shown.iter().find(|(id, _)| *id == on))
                .and_then(|&(_, group)| group),
        });
    outputs.chain(windows).collect()
}

#[cfg(test)]
mod tests {
    use super::{GroupMove, first_for, is_for, moves, names, output_of, sole_output_of};
    use crate::contract::{
        GridCell, GroupDecl, GroupId, HeadIdentity, OutputInfo, OwnerKind, PolicyOutputId,
        PolicyWindowId, Rect, WindowInfo, WindowState, World,
    };

    fn head(connector: &str) -> HeadIdentity {
        HeadIdentity {
            make: "Maker".into(),
            model: "M".into(),
            serial: String::new(),
            connector: connector.into(),
        }
    }

    fn output(n: u32, active: Option<u32>) -> OutputInfo {
        let at = Rect {
            x: 1000.0 * f64::from(n),
            y: 0.0,
            width: 1000.0,
            height: 800.0,
        };
        OutputInfo {
            id: PolicyOutputId(n),
            identity: head(&format!("DP-{n}")),
            rect: at,
            usable: at,
            scale: 1.0,
            powered: true,
            active_group: active.map(GroupId),
        }
    }

    fn group(id: u32, on: Option<u32>, cell: Option<(u32, u32)>) -> GroupDecl {
        GroupDecl {
            id: GroupId(id),
            name: String::new(),
            output: on.map(|n| head(&format!("DP-{n}"))),
            cell: cell.map(|(column, row)| GridCell { column, row }),
        }
    }

    fn window(n: u32, on: Option<u32>, group: Option<u32>) -> WindowInfo {
        WindowInfo {
            id: PolicyWindowId {
                index: n,
                generation: 0,
            },
            app_id: String::new(),
            title: String::new(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            output: on.map(PolicyOutputId),
            state: WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: None,
            home: None,
            tag: String::new(),
            group: group.map(GroupId),
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        }
    }

    fn world(outputs: Vec<OutputInfo>, windows: Vec<WindowInfo>, groups: Vec<GroupDecl>) -> World {
        World {
            serial: 1,
            outputs,
            windows,
            stack: Vec::new(),
            window_focus: None,
            keyboard_owner_kind: OwnerKind::None,
            pointer: None,
            groups,
        }
    }

    #[test]
    fn a_head_names_a_monitor_by_the_fields_it_gives() {
        let dp1 = head("DP-1");
        assert!(names(&dp1, &dp1));
        assert!(!names(&head("DP-2"), &dp1));
        let any_connector = HeadIdentity {
            connector: String::new(),
            ..dp1.clone()
        };
        assert!(names(&any_connector, &dp1));
        assert!(names(
            &HeadIdentity {
                make: String::new(),
                model: String::new(),
                serial: String::new(),
                connector: String::new(),
            },
            &dp1
        ));
        assert!(is_for(&group(1, None, None), &output(1, None)));
        assert!(is_for(&group(1, Some(1), None), &output(1, None)));
        assert!(!is_for(&group(1, Some(2), None), &output(1, None)));
    }

    /// Rows first, then columns; groups on no grid after them, in their order; never another
    /// monitor's.
    #[test]
    fn an_output_s_first_group_is_by_the_grid() {
        let groups = [
            group(1, Some(2), Some((0, 0))),
            group(2, Some(1), None),
            group(3, Some(1), Some((1, 0))),
            group(4, None, Some((0, 1))),
            group(5, Some(1), Some((2, 0))),
            group(6, None, None),
        ];
        assert_eq!(first_for(&output(1, None), &groups), Some(GroupId(3)));
        assert_eq!(
            first_for(&output(1, None), &groups[3..]),
            Some(GroupId(5)),
            "row 0 before row 1"
        );
        assert_eq!(first_for(&output(1, None), &groups[3..4]), Some(GroupId(4)));
        assert_eq!(
            first_for(
                &output(1, None),
                &[group(2, Some(1), None), group(6, None, None)]
            ),
            Some(GroupId(2))
        );
        assert_eq!(first_for(&output(1, None), &groups[..1]), None);
    }

    /// As kokeWM tells it: the output a window overlaps most, the last of equals, none
    /// when it overlaps none (a touch is no overlap).
    #[test]
    fn a_window_is_on_the_output_it_overlaps_most() {
        let outputs = [output(1, None), output(2, None)];
        let at = |x: f64, width: f64| Rect {
            x,
            y: 100.0,
            width,
            height: 100.0,
        };
        assert_eq!(
            output_of(&at(1100.0, 100.0), None, &outputs),
            Some(PolicyOutputId(1))
        );
        assert_eq!(
            output_of(&at(1850.0, 200.0), None, &outputs),
            Some(PolicyOutputId(1))
        );
        assert_eq!(
            output_of(&at(1950.0, 200.0), None, &outputs),
            Some(PolicyOutputId(2))
        );
        assert_eq!(
            output_of(&at(1900.0, 200.0), None, &outputs),
            Some(PolicyOutputId(2)),
            "the last of equals"
        );
        assert_eq!(output_of(&at(5000.0, 100.0), None, &outputs), None);
        assert_eq!(
            output_of(&at(900.0, 100.0), None, &outputs),
            None,
            "a touch"
        );
        assert_eq!(output_of(&at(1100.0, 100.0), None, &[]), None);
    }

    /// Coordinates take no window to a virtual output (ADR-051): one of a monitor is on the
    /// monitors alone, wherever it reaches, and one of a virtual output is on that while it is
    /// over it, and on the monitors else.
    #[test]
    fn a_rectangle_alone_puts_no_window_on_a_virtual_output() {
        let shared = |n: u32| OutputInfo {
            identity: HeadIdentity {
                make: "kokeWM".into(),
                model: "Virtual".into(),
                serial: String::new(),
                connector: format!("VIRTUAL-{n}"),
            },
            ..output(n, None)
        };
        let outputs = [output(1, None), shared(2), shared(3)];
        let at = |x: f64, width: f64| Rect {
            x,
            y: 100.0,
            width,
            height: 100.0,
        };
        let (monitor, first, second) = (PolicyOutputId(1), PolicyOutputId(2), PolicyOutputId(3));
        for (rect, now, on, why) in [
            (at(2100.0, 100.0), None, None, "a wait for a monitor"),
            (at(2100.0, 100.0), Some(monitor), None, "off its monitor"),
            (at(1900.0, 900.0), Some(monitor), Some(monitor), "over both"),
            (at(1900.0, 900.0), Some(first), Some(first), "over both"),
            (at(2900.0, 900.0), Some(first), Some(first), "over the next"),
            (at(3100.0, 100.0), Some(first), None, "on the next"),
            (
                at(1100.0, 100.0),
                Some(first),
                Some(monitor),
                "to the monitor",
            ),
            (at(2100.0, 100.0), Some(second), None, "from one to another"),
            (at(3100.0, 100.0), Some(second), Some(second), "where it is"),
        ] {
            assert_eq!(output_of(&rect, now, &outputs), on, "{why}: {rect:?}");
            assert_eq!(sole_output_of(&rect, now, &outputs), on, "{why}: {rect:?}");
        }
        let gone = [output(1, None), shared(3)];
        assert_eq!(
            output_of(&at(3100.0, 100.0), Some(first), &gone),
            None,
            "its virtual output went, and another lies there"
        );
    }

    /// The rows of m4-stage2-freeze 7.1 for a batch's groups.
    #[test]
    fn groups_that_went_move_their_windows_and_outputs() {
        let kept = world(
            vec![output(1, Some(10)), output(2, None)],
            vec![window(1, Some(1), Some(10)), window(2, Some(2), None)],
            vec![
                group(10, Some(1), Some((0, 0))),
                group(11, Some(1), Some((1, 0))),
            ],
        );
        assert_eq!(moves(&kept), [], "every group is declared and shown");

        // The output's group went: it shows its first; the window of it goes there too.
        let gone = world(
            vec![output(1, Some(10)), output(2, None)],
            vec![
                window(1, Some(1), Some(10)),
                window(2, Some(2), Some(10)),
                window(3, None, Some(10)),
                window(4, Some(1), Some(11)),
            ],
            vec![group(11, Some(1), Some((1, 0)))],
        );
        assert_eq!(
            moves(&gone),
            [
                GroupMove::Output {
                    id: PolicyOutputId(1),
                    group: Some(GroupId(11)),
                },
                GroupMove::Window {
                    id: window(1, None, None).id,
                    group: Some(GroupId(11)),
                },
                GroupMove::Window {
                    id: window(2, None, None).id,
                    group: None,
                },
                GroupMove::Window {
                    id: window(3, None, None).id,
                    group: None,
                },
            ]
        );

        // Groups declared for an output that showed none: it shows the first.
        let new = world(
            vec![output(2, None)],
            Vec::new(),
            vec![group(20, None, None)],
        );
        assert_eq!(
            moves(&new),
            [GroupMove::Output {
                id: PolicyOutputId(2),
                group: Some(GroupId(20)),
            }]
        );

        // No groups at all: outputs show none, windows are in none.
        let none = world(
            vec![output(1, Some(10))],
            vec![window(1, Some(1), Some(10))],
            Vec::new(),
        );
        assert_eq!(
            moves(&none),
            [
                GroupMove::Output {
                    id: PolicyOutputId(1),
                    group: None,
                },
                GroupMove::Window {
                    id: window(1, None, None).id,
                    group: None,
                },
            ]
        );

        // A group for another monitor is no group for this output.
        let elsewhere = world(
            vec![output(1, Some(10))],
            Vec::new(),
            vec![group(10, Some(2), None)],
        );
        assert_eq!(
            moves(&elsewhere),
            [GroupMove::Output {
                id: PolicyOutputId(1),
                group: None,
            }]
        );
    }
}
