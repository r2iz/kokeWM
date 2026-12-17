// SPDX-License-Identifier: GPL-3.0-or-later
//! The switches of the outputs' groups as the windows show them (m4-plan E8, 12 の 23;
//! ADR-027 decision 1).
//!
//! A batch of the policy's commands (or kokeWM's own) may switch the group an output shows:
//! the window manager hides the windows of the group shown before and shows those of the one
//! shown now at once. Comparing the outputs and windows before and after the batch, each
//! output it switched from one group to another closes the popups of the windows the switch
//! hid, and animates the switch as the rules of transitions choose it (the policy's
//! `ActivateGroup`, else the configuration's group switch: Wayfire's slide by default): a
//! slide moves the hidden windows out and the shown ones in from where the groups' cells lie;
//! a fade fades them; a switch that does not slide ends a slide under way there. A window
//! shown before and after (one taken along in the same batch, one of no group) stays where
//! it is. A choice that names a declared group switch effect fx has (m7-plan 4.4's slide; E4)
//! runs it on each window the switch hid or showed, from the step the wall gives (cells times
//! the output's size and the gap): the wall stays Rust's, the effect draws the motion.

use std::collections::{BTreeMap, BTreeSet};

use koke_time::Clock as _;

use crate::app::State;
use crate::app::transitions::{TransitionChoice as Chosen, TransitionTarget};
use crate::fx::declared::Kind;
use crate::fx::{EffectKind, GroupSwitch, Said, TransitionChoice, Trigger, slide_step};
use crate::input::OutputId;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;

/// Before a batch: the group each output shows, and the windows shown and those their groups
/// hide.
#[derive(Debug)]
pub(crate) struct GroupsBefore {
    groups: BTreeMap<OutputId, GroupId>,
    shown: BTreeSet<WindowId>,
    hidden: BTreeSet<WindowId>,
}

impl State {
    /// The groups and windows as they are, for [`Self::group_switches_applied`] after a
    /// batch.
    pub(crate) fn groups_before(&self) -> GroupsBefore {
        let ids: Vec<WindowId> = self.windows.iter().map(|(id, _)| id).collect();
        GroupsBefore {
            groups: self.shown_groups(),
            shown: ids
                .iter()
                .copied()
                .filter(|&id| self.windows.is_shown(id))
                .collect(),
            hidden: ids
                .into_iter()
                .filter(|&id| self.windows.hidden_by_group(id))
                .collect(),
        }
    }

    /// A batch applied after `before`: each output it switched from one group to another
    /// shows the switch (see the module documentation). The transition the batch chose for
    /// an output's switch goes with the batch, switched or not.
    pub(crate) fn group_switches_applied(&mut self, before: GroupsBefore) {
        let outputs: Vec<OutputId> = self.outputs.iter().map(|(output, _)| output).collect();
        for output in outputs {
            let said = self
                .transitions
                .take(TransitionTarget::GroupSwitch(output))
                .map_or(Said::Nothing, Chosen::said);
            let switched = before
                .groups
                .get(&output)
                .zip(self.windows.shown_group(output));
            if let Some((&was, group)) = switched
                && was != group
            {
                self.show_group_switch(output, (was, group), said, &before);
            }
        }
    }

    /// The group each output shows, of those that show one.
    fn shown_groups(&self) -> BTreeMap<OutputId, GroupId> {
        self.outputs
            .iter()
            .filter_map(|(output, _)| Some((output, self.windows.shown_group(output)?)))
            .collect()
    }

    /// Output `output` switched from group `was` to `group` in a batch applied after
    /// `before`, whose commands said `said` of it: the popups of the windows it hid there
    /// are dismissed, and the switch animates as the rules of transitions choose.
    fn show_group_switch(
        &mut self,
        output: OutputId,
        (was, group): (GroupId, GroupId),
        said: Said,
        before: &GroupsBefore,
    ) {
        let on_output = |state: &Self, id: WindowId| state.windows.output_of(id) == Some(output);
        let ids: Vec<WindowId> = self.windows.iter().map(|(id, _)| id).collect();
        // A window a drop is still bringing here is hidden by the switch while it is on
        // another output: its popups go too, but the switch's transition is this output's.
        let went: Vec<WindowId> = ids
            .iter()
            .copied()
            .filter(|&id| before.shown.contains(&id) && self.windows.hidden_by_group(id))
            .collect();
        let hidden: Vec<WindowId> = went
            .iter()
            .copied()
            .filter(|&id| on_output(self, id))
            .collect();
        let shown: Vec<WindowId> = ids
            .iter()
            .copied()
            .filter(|&id| {
                before.hidden.contains(&id) && self.windows.is_shown(id) && on_output(self, id)
            })
            .collect();
        let stays: Vec<WindowId> = ids
            .into_iter()
            .filter(|&id| {
                before.shown.contains(&id) && self.windows.is_shown(id) && on_output(self, id)
            })
            .collect();
        for &id in &went {
            if let Some(toplevel) = self
                .windows
                .get(id)
                .and_then(|record| record.window().toplevel().cloned())
            {
                self.dismiss_popups(toplevel.wl_surface());
            }
        }
        if self.overview_shows_group_switch(output) {
            // The expo's own zoom into the tile, the cube's own turn, or a declared mode's
            // scene shows the switch (m4-plan E9, E12; `ShowsGroupSwitch`).
            return;
        }
        let rules = self.group_switch_by_rules().said();
        let choice = TransitionChoice::choose(
            [said, rules],
            self.transition_defaults.of(Trigger::GroupSwitch),
        );
        let choice = self.through_effect_source(choice);
        let choice = self.standing_in(Trigger::GroupSwitch, choice);
        let now = self.clock.now();
        let area = self
            .outputs
            .get(output)
            .map(|entry| entry.frame.logical_rect());
        // A declared group switch fx has runs on each window the switch hid or showed, from
        // the step the wall gives (the wall stays Rust's: m7-plan 4.4's slide); one it does
        // not have is what the choice says without it.
        if let TransitionChoice::Declared(declared) = &choice
            && self.fx.runs_declared(declared.effect, Kind::GroupSwitch)
            && let Some(area) = area
        {
            let step = slide_step(
                self.cells_between(was, group),
                area.to_f64().size(),
                declared.timing.as_ref(),
            );
            self.fx.end_slide(output, now);
            for id in hidden {
                let choice = self.with_switch_context(id, false, choice.clone(), step);
                let choice = self.admitted(choice);
                self.fx.hide(id, &choice, now);
            }
            for id in shown {
                let choice = self.with_switch_context(id, true, choice.clone(), step);
                let choice = self.admitted(choice);
                self.fx.show(id, &choice, now);
            }
            // As the built-in wall: the windows an earlier switch hid slide on with this one,
            // and those it takes along are drawn where they are.
            for id in self.fx.declared_slides_left(area.to_f64(), now) {
                let choice = self.with_switch_context(id, false, choice.clone(), step);
                let choice = self.admitted(choice);
                self.fx.hide(id, &choice, now);
            }
            for &id in &stays {
                self.fx.end_declared_switch(id, now);
            }
            self.redraw_moved();
            return;
        }
        let choice = choice.built_in().clone();
        // A declared switch under way before this one ends as a slide does (J-6257), on every
        // window its default slide moves on the output (one an earlier switch hid too).
        for &id in hidden.iter().chain(&shown).chain(&stays) {
            self.fx.end_declared_switch(id, now);
        }
        if let Some(area) = area {
            self.fx.end_declared_slides(area.to_f64(), now);
        }
        if let TransitionChoice::Animate(spec) = &choice
            && spec.effect == EffectKind::Slide
            && let Some(area) = area
        {
            let switch = GroupSwitch {
                output,
                cells: self.cells_between(was, group),
                size: area.to_f64().size(),
                hidden,
                shown,
                stays,
            };
            self.fx.slide(switch, spec, now);
            self.redraw_moved();
            return;
        }
        self.fx.end_slide(output, now);
        match &choice {
            TransitionChoice::Animate(spec) if spec.effect == EffectKind::Fade => {
                for id in hidden {
                    self.fx.hide(id, &choice, now);
                }
                for id in shown {
                    self.fx.show(id, &choice, now);
                }
            }
            TransitionChoice::Animate(spec) => {
                tracing::debug!(effect = ?spec.effect, "a group switch shows no such effect; at once");
            }
            TransitionChoice::AtOnce | TransitionChoice::Declared(_) => {}
        }
        self.redraw_moved();
    }

    /// How many cells across and down group `to` lies from group `from` on the grid of
    /// groups; one across, forward or back by their order among the groups declared, where
    /// either has no cell.
    fn cells_between(&self, from: GroupId, to: GroupId) -> (i64, i64) {
        let groups = self.windows.declared_groups();
        let at = |group: GroupId| groups.iter().position(|g| g.id == group);
        let cell = |group: GroupId| at(group).and_then(|i| groups[i].cell);
        match (cell(from), cell(to)) {
            (Some(a), Some(b)) => (
                i64::from(b.0) - i64::from(a.0),
                i64::from(b.1) - i64::from(a.1),
            ),
            _ => match (at(from), at(to)) {
                (Some(a), Some(b)) if b < a => (-1, 0),
                _ => (1, 0),
            },
        }
    }
}
