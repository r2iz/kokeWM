// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's workspace groups as the window manager keeps them (ADR-022 decision 10,
//! m4-stage2-freeze 7.1): the groups declared, the outputs there are (where they are and
//! which monitor each is), and which group each output shows; and the rule of which windows
//! a group hides.
//!
//! A window's group hides it when the group is declared for an output there (its monitor is
//! connected, or it names none) and the window's output ([`Groups::output_of`]) shows
//! another group, or the window is on no output. A window of no group, of a group that is
//! not declared, or of a group whose monitor is away (a stray group) is not hidden by it.
//! `Windows` adds the rest of the rule: a window the user drags is never hidden by its
//! group, nor are minimized and hidden windows shown by theirs.

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Rect};

use super::Desk;
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;

/// A group the policy declared; the policy numbers them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct GroupId(pub(crate) u32);

/// A group as the policy declared it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupSpec {
    pub(crate) id: GroupId,
    /// For the user; empty: none.
    pub(crate) name: String,
    /// The monitor whose group it is (each field given must be the monitor's); `None`: any
    /// output may show it.
    pub(crate) head: Option<HeadIdentity>,
    /// Its place on the grid of groups, (column, row) from the top left; `None`: on none.
    pub(crate) cell: Option<(u32, u32)>,
}

impl GroupSpec {
    /// Whether output `head` may show the group.
    fn is_for(&self, head: &HeadIdentity) -> bool {
        self.head.as_ref().is_none_or(|own| names(own, head))
    }

    /// Whether the group is the monitor `head`'s: it names a monitor, and `head` is it.
    pub(crate) fn belongs_to(&self, head: &HeadIdentity) -> bool {
        self.head.as_ref().is_some_and(|own| names(own, head))
    }
}

/// An output as the groups see it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutputSlot {
    pub(crate) id: OutputId,
    pub(crate) desk: Desk,
    pub(crate) head: HeadIdentity,
    /// Where it is.
    pub(crate) rect: Rect<f64, GlobalLogical>,
}

/// The groups, the outputs, and the group each output shows: see the module documentation.
#[derive(Debug, Default)]
pub(crate) struct Groups {
    declared: Vec<GroupSpec>,
    outputs: Vec<OutputSlot>,
    shown: BTreeMap<OutputId, GroupId>,
}

impl Groups {
    /// The groups declared, in the policy's order.
    pub(crate) fn declared(&self) -> &[GroupSpec] {
        &self.declared
    }

    /// The policy declared `groups` instead of the ones before (the windows and outputs keep
    /// theirs: the caller moves them).
    pub(crate) fn declare(&mut self, groups: Vec<GroupSpec>) {
        self.declared = groups;
    }

    /// The outputs are `outputs` now: one that went shows no group any more.
    pub(crate) fn set_outputs(&mut self, outputs: Vec<OutputSlot>) {
        self.shown
            .retain(|id, _| outputs.iter().any(|output| output.id == *id));
        self.outputs = outputs;
    }

    /// Output `output` shows `group` (or none).
    pub(crate) fn show(&mut self, output: OutputId, group: Option<GroupId>) {
        match group {
            Some(group) => {
                self.shown.insert(output, group);
            }
            None => {
                self.shown.remove(&output);
            }
        }
    }

    /// Output `output` as the groups see it, if it is there.
    pub(crate) fn slot(&self, output: OutputId) -> Option<&OutputSlot> {
        self.outputs.iter().find(|o| o.id == output)
    }

    /// The group output `output` shows, if any.
    pub(crate) fn shown_on(&self, output: OutputId) -> Option<GroupId> {
        self.shown.get(&output).copied()
    }

    /// The group each output shows, of those that show one, by output.
    pub(crate) fn shown(&self) -> Vec<(OutputId, GroupId)> {
        self.shown
            .iter()
            .map(|(&output, &group)| (output, group))
            .collect()
    }

    /// The output a window of `desk` at `rect` is on: a virtual output's own window is on
    /// that output, wherever it lies; one of the monitors' on the monitor it overlaps most, if
    /// it overlaps one (the last of them on a tie, as the policy's SDK takes it).
    pub(crate) fn output_of(&self, desk: Desk, rect: Rect<f64, GlobalLogical>) -> Option<OutputId> {
        self.overlaps(desk, rect)
            .fold(
                None,
                |best: Option<(OutputId, f64)>, (id, area)| match best {
                    Some((_, most)) if most > area => best,
                    _ => Some((id, area)),
                },
            )
            .map(|(id, _)| id)
    }

    /// [`Self::output_of`], but none when two monitors overlap the window equally most
    /// (outputs that overlap each other, as while a monitor comes back where another still is
    /// until the layout moves that one away).
    pub(crate) fn sole_output_of(
        &self,
        desk: Desk,
        rect: Rect<f64, GlobalLogical>,
    ) -> Option<OutputId> {
        let mut most: Option<(OutputId, f64)> = None;
        let mut tied = false;
        for (id, area) in self.overlaps(desk, rect) {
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

    /// How much of a window of `desk` at `rect` each output of the desk holds, of those it is
    /// on.
    fn overlaps(
        &self,
        desk: Desk,
        rect: Rect<f64, GlobalLogical>,
    ) -> impl Iterator<Item = (OutputId, f64)> + '_ {
        self.outputs
            .iter()
            .filter(move |o| o.desk == desk)
            .map(move |o| {
                if let Desk::Virtual(_) = desk {
                    return (o.id, f64::INFINITY);
                }
                let across = rect.right().min(o.rect.right()) - rect.left().max(o.rect.left());
                let down = rect.bottom().min(o.rect.bottom()) - rect.top().max(o.rect.top());
                (o.id, across.max(0.0) * down.max(0.0))
            })
            .filter(|&(_, area)| area > 0.0)
    }

    /// Whether a window of `group` on `output` (none: on no output) is hidden by its group
    /// (see the module documentation).
    pub(crate) fn hides(&self, group: Option<GroupId>, output: Option<OutputId>) -> bool {
        self.hides_given(group, output, |output| self.shown_on(output))
    }

    /// Whether a window of `group` on `output` would be hidden by its group were output
    /// `showing.0` to show group `showing.1` (an overview's tile of that group: m4-plan E9),
    /// the other outputs showing theirs.
    pub(crate) fn hides_while(
        &self,
        group: Option<GroupId>,
        output: Option<OutputId>,
        showing: (OutputId, GroupId),
    ) -> bool {
        self.hides_given(group, output, |output| {
            if output == showing.0 {
                Some(showing.1)
            } else {
                self.shown_on(output)
            }
        })
    }

    /// Whether a window of `group` on `output` is hidden by its group (see the module
    /// documentation), for one that is not placed yet.
    pub(crate) fn hides_on(&self, group: GroupId, output: OutputId) -> bool {
        let spec = self.declared.iter().find(|spec| spec.id == group);
        spec.is_some_and(|spec| self.outputs.iter().any(|o| spec.is_for(&o.head)))
            && self.shown_on(output) != Some(group)
    }

    /// Whether output `output` may show `group`: the group is declared and is for the output
    /// (it names the output's monitor, or none), or it is stray (it names a monitor no output
    /// is). Never another connected monitor's group (the contract's `ActivateGroup` rule,
    /// `koke_policy::groups::is_for`, which kokeWM's own switches keep too).
    pub(crate) fn may_show(&self, output: OutputId, group: GroupId) -> bool {
        let Some(slot) = self.outputs.iter().find(|o| o.id == output) else {
            return false;
        };
        self.declared
            .iter()
            .find(|spec| spec.id == group)
            .is_some_and(|spec| {
                spec.is_for(&slot.head) || !self.outputs.iter().any(|o| spec.is_for(&o.head))
            })
    }

    /// The groups output `output` may show that have a cell on the grid of groups, with
    /// their cells (column, row), in the order declared: the grid of its overview.
    pub(crate) fn cells_for(&self, output: OutputId) -> Vec<(GroupId, (u32, u32))> {
        let Some(slot) = self.outputs.iter().find(|o| o.id == output) else {
            return Vec::new();
        };
        self.declared
            .iter()
            .filter(|spec| spec.is_for(&slot.head))
            .filter_map(|spec| Some((spec.id, spec.cell?)))
            .collect()
    }

    /// [`Self::hides`] with output `o` showing `shown_on(o)`.
    fn hides_given(
        &self,
        group: Option<GroupId>,
        output: Option<OutputId>,
        shown_on: impl Fn(OutputId) -> Option<GroupId>,
    ) -> bool {
        let Some(group) = group else {
            return false;
        };
        let Some(spec) = self.declared.iter().find(|g| g.id == group) else {
            return false;
        };
        if !self.outputs.iter().any(|o| spec.is_for(&o.head)) {
            return false;
        }
        output.and_then(shown_on) != Some(group)
    }

    /// The groups on the grid's row of the group output `output` shows that the output may
    /// show, by column (the cube's faces: m4-plan E12), and the place among them of the one
    /// it shows; `None` if it shows none, or that group has no cell.
    pub(crate) fn row_of(&self, output: OutputId) -> Option<(Vec<GroupId>, usize)> {
        let shown = self.shown_on(output)?;
        let head = &self.outputs.iter().find(|o| o.id == output)?.head;
        let (_, row) = self.declared.iter().find(|g| g.id == shown)?.cell?;
        let mut cells: Vec<(u32, GroupId)> = self
            .declared
            .iter()
            .filter(|g| g.is_for(head))
            .filter_map(|g| match g.cell {
                Some((column, on)) if on == row => Some((column, g.id)),
                _ => None,
            })
            .collect();
        cells.sort_unstable();
        let groups: Vec<GroupId> = cells.into_iter().map(|(_, id)| id).collect();
        let at = groups.iter().position(|&g| g == shown)?;
        Some((groups, at))
    }
}

/// Whether `head` names the monitor `output` is: each field it gives (non-empty) is the
/// output's (the contract's rule, `koke_policy::groups::names`).
fn names(head: &HeadIdentity, output: &HeadIdentity) -> bool {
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

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Point, Rect, Size};

    use super::{Desk, GroupId, GroupSpec, Groups, OutputSlot};
    use crate::input::OutputId;
    use crate::output::configure::HeadIdentity;

    fn head(connector: &str) -> HeadIdentity {
        HeadIdentity {
            make: "Maker".into(),
            model: "M".into(),
            serial: String::new(),
            connector: connector.into(),
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    fn slot(n: u32, x: f64) -> OutputSlot {
        OutputSlot {
            id: OutputId(n),
            desk: Desk::Monitors,
            head: head(&format!("DP-{n}")),
            rect: rect(x, 0.0, 1000.0, 800.0),
        }
    }

    fn spec(n: u32, on: Option<&str>) -> GroupSpec {
        GroupSpec {
            id: GroupId(n),
            name: String::new(),
            head: on.map(head),
            cell: None,
        }
    }

    /// DP-1 at 0 shows group 10 (of 10, 11); DP-2 at 1000 shows none; group 12 is DP-9's,
    /// which is away; group 13 is for any output.
    fn desk() -> Groups {
        let mut groups = Groups::default();
        groups.set_outputs(vec![slot(1, 0.0), slot(2, 1000.0)]);
        groups.declare(vec![
            spec(10, Some("DP-1")),
            spec(11, Some("DP-1")),
            spec(12, Some("DP-9")),
            spec(13, None),
        ]);
        groups.show(OutputId(1), Some(GroupId(10)));
        groups
    }

    #[test]
    fn a_window_is_on_the_output_it_overlaps_most() {
        let groups = desk();
        assert_eq!(
            groups.output_of(Desk::Monitors, rect(10.0, 10.0, 100.0, 100.0)),
            Some(OutputId(1))
        );
        assert_eq!(
            groups.output_of(Desk::Monitors, rect(950.0, 10.0, 100.0, 100.0)),
            Some(OutputId(2)),
            "a tie: the last"
        );
        assert_eq!(
            groups.output_of(Desk::Monitors, rect(940.0, 10.0, 100.0, 100.0)),
            Some(OutputId(1))
        );
        assert_eq!(
            groups.output_of(Desk::Monitors, rect(960.0, 10.0, 100.0, 100.0)),
            Some(OutputId(2))
        );
        assert_eq!(
            groups.output_of(Desk::Monitors, rect(-500.0, 10.0, 100.0, 100.0)),
            None
        );
    }

    /// ADR-051: a virtual output has the windows of its own desk, wherever they lie, and no
    /// other, however far that reaches; one that went has none.
    #[test]
    fn a_virtual_output_has_the_windows_of_its_desk_alone() {
        let mut groups = desk();
        let made = OutputId(7);
        let mut slots = vec![slot(1, 0.0), slot(2, 1000.0)];
        slots.push(OutputSlot {
            id: made,
            desk: Desk::Virtual(made),
            ..slot(7, 3000.0)
        });
        groups.set_outputs(slots.clone());
        let there = rect(3010.0, 10.0, 100.0, 100.0);
        let across = rect(900.0, 10.0, 7680.0, 700.0);
        for at in [there, across, rect(10.0, 10.0, 100.0, 100.0)] {
            assert_eq!(groups.output_of(Desk::Virtual(made), at), Some(made));
            assert_eq!(groups.sole_output_of(Desk::Virtual(made), at), Some(made));
        }
        assert_eq!(groups.output_of(Desk::Monitors, there), None);
        assert_eq!(groups.output_of(Desk::Monitors, across), Some(OutputId(2)));

        slots.pop();
        groups.set_outputs(slots);
        assert_eq!(groups.output_of(Desk::Virtual(made), there), None);
    }

    /// m4-stage2-freeze 7.1's rule: no group, the output's group, a group not declared and
    /// a stray group show; another group of the output's, and any group off every output,
    /// hide; a group on an output that shows none hides.
    #[test]
    fn a_group_hides_its_windows_where_their_output_shows_another() {
        let groups = desk();
        let (on_1, on_2, off) = (Some(OutputId(1)), Some(OutputId(2)), None);
        let cases = [
            (None, on_1, false),
            (Some(10), on_1, false),
            (Some(11), on_1, true),
            (Some(12), on_1, false),
            (Some(99), on_1, false),
            (Some(13), on_1, true),
            (Some(13), on_2, true),
            (Some(10), on_2, true),
            (Some(10), off, true),
        ];
        for (group, at, hidden) in cases {
            assert_eq!(
                groups.hides(group.map(GroupId), at),
                hidden,
                "{group:?} at {at:?}"
            );
        }
    }

    /// m4-plan E12: the cube's faces are the groups on the row of the group an output
    /// shows that the output may show, by column, with the place of the one it shows; none
    /// for an output that shows no group, or one whose group has no cell.
    #[test]
    fn the_row_of_the_group_an_output_shows() {
        let mut groups = desk();
        let cell = |n: u32, on: Option<&str>, cell: (u32, u32)| GroupSpec {
            cell: Some(cell),
            ..spec(n, on)
        };
        groups.declare(vec![
            cell(10, Some("DP-1"), (1, 0)),
            cell(11, Some("DP-1"), (0, 0)),
            cell(12, Some("DP-2"), (2, 0)),
            cell(13, None, (3, 0)),
            cell(14, Some("DP-1"), (0, 1)),
            spec(15, Some("DP-1")),
        ]);
        assert_eq!(
            groups.row_of(OutputId(1)),
            Some((vec![GroupId(11), GroupId(10), GroupId(13)], 1))
        );
        groups.show(OutputId(1), Some(GroupId(14)));
        assert_eq!(groups.row_of(OutputId(1)), Some((vec![GroupId(14)], 0)));
        groups.show(OutputId(1), Some(GroupId(15)));
        assert_eq!(groups.row_of(OutputId(1)), None, "no cell");
        assert_eq!(groups.row_of(OutputId(2)), None, "no group shown");
    }

    /// m4-plan E12: whether a group hides a window if an output showed another group than it
    /// does: as [`Groups::hides`] with that output's group replaced.
    #[test]
    fn a_group_hides_as_if_its_output_showed_another() {
        let groups = desk();
        let (on_1, on_2) = (Some(OutputId(1)), Some(OutputId(2)));
        let if_11 = (OutputId(1), GroupId(11));
        assert!(groups.hides_while(Some(GroupId(10)), on_1, if_11));
        assert!(!groups.hides_while(Some(GroupId(11)), on_1, if_11));
        assert!(!groups.hides_while(None, on_1, if_11));
        assert!(
            groups.hides_while(Some(GroupId(11)), on_2, if_11),
            "another output's showing is as it is"
        );
        assert!(!groups.hides(Some(GroupId(10)), on_1), "as it is");
    }

    /// m7 dog1 HOTPLUG (Note 1): an output may show a group for it (its monitor's or any
    /// output's) or a stray group, never another connected monitor's, an undeclared group,
    /// or anything while it is not there.
    #[test]
    fn an_output_may_show_its_own_any_outputs_and_stray_groups() {
        let groups = desk();
        let cases = [
            (1, 10, true),
            (1, 11, true),
            (2, 10, false),
            (2, 12, true),
            (2, 13, true),
            (2, 99, false),
            (9, 13, false),
        ];
        for (output, group, may) in cases {
            assert_eq!(
                groups.may_show(OutputId(output), GroupId(group)),
                may,
                "output {output}, group {group}"
            );
        }
    }

    /// An output that goes shows no group any more; one that comes again shows none until
    /// it is given one.
    #[test]
    fn an_output_that_goes_forgets_its_group() {
        let mut groups = desk();
        groups.set_outputs(vec![slot(2, 1000.0)]);
        assert_eq!(groups.shown_on(OutputId(1)), None);
        assert!(
            !groups.hides(Some(GroupId(10)), Some(OutputId(2))),
            "DP-1's groups are stray while it is away"
        );
        groups.set_outputs(vec![slot(1, 0.0), slot(2, 1000.0)]);
        assert_eq!(groups.shown_on(OutputId(1)), None);
        groups.show(OutputId(1), Some(GroupId(11)));
        assert_eq!(groups.shown_on(OutputId(1)), Some(GroupId(11)));
        groups.show(OutputId(1), None);
        assert_eq!(groups.shown_on(OutputId(1)), None);
    }

    /// m4-plan E9: the grid an output's overview lays out is its groups with cells (those
    /// for it or for any output), and an output would hide another group's windows were it
    /// to show a group, as it hides them for the group it shows.
    #[test]
    fn an_outputs_grid_holds_its_groups_with_cells() {
        let mut groups = desk();
        let cell = |spec: GroupSpec, at| GroupSpec {
            cell: Some(at),
            ..spec
        };
        groups.declare(vec![
            cell(spec(10, Some("DP-1")), (0, 0)),
            cell(spec(11, Some("DP-1")), (1, 0)),
            spec(12, Some("DP-1")),
            cell(spec(13, Some("DP-2")), (0, 0)),
            cell(spec(14, None), (0, 1)),
        ]);
        groups.show(OutputId(1), Some(GroupId(10)));
        assert_eq!(
            groups.cells_for(OutputId(1)),
            [
                (GroupId(10), (0, 0)),
                (GroupId(11), (1, 0)),
                (GroupId(14), (0, 1)),
            ]
        );
        assert_eq!(
            groups.cells_for(OutputId(2)),
            [(GroupId(13), (0, 0)), (GroupId(14), (0, 1))]
        );
        assert!(groups.cells_for(OutputId(9)).is_empty());

        let on_1 = Some(OutputId(1));
        let showing = |group| (OutputId(1), GroupId(group));
        assert!(!groups.hides_while(Some(GroupId(11)), on_1, showing(11)));
        assert!(groups.hides_while(Some(GroupId(10)), on_1, showing(11)));
        assert!(!groups.hides_while(None, on_1, showing(11)));
        assert!(
            groups.hides_while(Some(GroupId(11)), Some(OutputId(2)), showing(11)),
            "DP-2 shows none"
        );
        assert_eq!(groups.shown_on(OutputId(1)), Some(GroupId(10)), "unchanged");
    }
}
