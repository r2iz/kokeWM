// SPDX-License-Identifier: GPL-3.0-or-later
//! A batch of commands, checked as one (ADR-022 decisions 15, 17; m4-stage2-freeze 7.5): one
//! `Commands`, or an answer's `along`, is checked command by command against the world as the
//! commands before it leave it (a group declared earlier in the batch is known to a
//! `SetGroup` or an `ActivateGroup` after it), and kokeWM applies it once, as the batch
//! leaves it:
//!
//! 1. each command is checked in order (its version too); the ones that pass are kept;
//! 2. the declarations kept make what the batch does to each set ([`Declared`]): the last of
//!    each wins, and `ResetDeclarations` puts kokeWM's own back for those after it; a
//!    declaration refused whole leaves its set as the batch had it before;
//! 3. the groups' moves ([`GroupMove`]) are worked out once, on the groups as the batch
//!    leaves them: a group declared away and back in one batch moves no window, and a window
//!    the batch places is on the output it is placed on (as checked; [`groups::output_of`]),
//!    wherever its `Place` is in the batch;
//! 4. the app applies it all with no input and no frame between.
//!
//! The UI's commands (version 3) are kept, with the batch's resets, in their order
//! ([`Declared::ui`]): they are checked together after the batch, against the UI declared
//! before it ([`crate::ui::UiDeclarations::apply`]; m6-plan 3.46). So are the cursors
//! ([`Declared::cursors`], [`crate::cursor::CursorDeclarations::apply`]). The effects (version
//! 4) are kept so too ([`Declared::effects`]), each with its shape checked
//! ([`crate::effect::check`]), and so are the simulations and their rules
//! ([`Declared::simulations`], [`crate::simulation`]) and the overview modes
//! ([`Declared::overviews`], [`crate::overview`]): the app applies them (m7-stage4-freeze 3).
//! An `OverviewCommand` is no declaration: it is kept with the other commands. A `ShowOverlay`
//! (version 8) is none either, but names the images a batch declares: the batch's are kept
//! apart, in their order ([`Bundle::overlays`]), and checked as the app applies them
//! ([`crate::overlay::check`]).

use crate::check::{Checked, RefusedPart, Rejected};
use crate::contract::{Command, OutputInfo, Rect, RefusedDeclaration, WindowInfo, World};
use crate::cursor::CursorChange;
use crate::declarations::{Declared, Setting};
use crate::effect::{self, EffectChange};
use crate::groups::{self, GroupMove};
use crate::overlay::OverlayChange;
use crate::overview::{self, OverviewChange};
use crate::simulation::{self, SimulationChange};
use crate::ui::UiChange;

/// A batch as kokeWM applies it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    /// The commands that are no declarations, checked, in their order.
    pub commands: Vec<Checked<Command>>,
    /// What the batch does to each set of declarations.
    pub declared: Declared,
    /// The overlays it shows and lets go, in their order.
    pub overlays: Vec<OverlayChange>,
    /// What kokeWM changes of the groups after the batch (applied after the commands).
    pub moves: Vec<GroupMove>,
    /// The commands refused whole, by their place in the batch.
    pub refused: Vec<(usize, Rejected)>,
    /// The parts of the declarations kokeWM refused while it took the rest.
    pub refused_parts: Vec<RefusedPart>,
}

impl Bundle {
    /// The parts of the declarations kokeWM refused, as it tells the policy of them (the
    /// declarations' items, then the effects of a wrong shape, then the simulations and rules
    /// of a wrong shape, then the overview modes of a wrong shape); empty when it took them
    /// all.
    /// The UI's, the cursors' and the overlays' refusals come when they are applied.
    pub fn declarations_refused(&self) -> Vec<RefusedDeclaration> {
        let mut refused = crate::check::declarations_refused(&self.refused_parts);
        refused.extend(self.declared.effects.iter().filter_map(EffectChange::told));
        refused.extend(
            self.declared
                .simulations
                .iter()
                .filter_map(SimulationChange::told),
        );
        refused.extend(
            self.declared
                .overviews
                .iter()
                .filter_map(OverviewChange::told),
        );
        refused
    }
}

/// `commands`, a batch of a session of version `version`, checked against `world`.
pub fn check(commands: Vec<Command>, world: &World, version: u32) -> Bundle {
    let mut staged = world.clone();
    let mut bundle = Bundle {
        commands: Vec::new(),
        declared: Declared::default(),
        overlays: Vec::new(),
        moves: Vec::new(),
        refused: Vec::new(),
        refused_parts: Vec::new(),
    };
    for (at, command) in commands.into_iter().enumerate() {
        let checked = crate::check::version(&command, version)
            .and_then(|()| crate::check::command(command, &staged));
        let checked = match checked {
            Ok(checked) => checked,
            Err(why) => {
                bundle.refused.push((at, why));
                continue;
            }
        };
        let declared = &mut bundle.declared;
        let index = u32::try_from(at).unwrap_or(u32::MAX);
        match checked.get() {
            Command::UiDeclare(declare) => {
                declared.ui.push(UiChange::Declare {
                    index,
                    declare: declare.clone(),
                });
                continue;
            }
            Command::UiPatch(patch) => {
                declared.ui.push(UiChange::Patch {
                    index,
                    patch: patch.clone(),
                });
                continue;
            }
            Command::DeclareCursor(declare) => {
                declared.cursors.push(CursorChange::Declare {
                    index,
                    declare: declare.clone(),
                    version,
                });
                continue;
            }
            Command::DeclareEffect(declare) => {
                declared
                    .effects
                    .push(match effect::check((**declare).clone()) {
                        Ok(declare) => EffectChange::Declare {
                            index,
                            declare: Box::new(declare),
                        },
                        Err(why) => EffectChange::Refused {
                            index,
                            id: declare.id,
                            why,
                        },
                    });
                continue;
            }
            Command::DeclareSimulation(declare) => {
                declared.simulations.push(
                    match simulation::check_declaration((**declare).clone()) {
                        Ok(declare) => SimulationChange::Declare {
                            index,
                            declare: Box::new(declare),
                        },
                        Err(why) => SimulationChange::Refused {
                            index,
                            id: declare.id,
                            why,
                        },
                    },
                );
                continue;
            }
            Command::SetSimulationRules(rules) => {
                declared
                    .simulations
                    .push(match simulation::check_rules(rules.clone()) {
                        Ok(rules) => SimulationChange::Rules { index, rules },
                        Err(why) => SimulationChange::RulesRefused { index, why },
                    });
                continue;
            }
            Command::DeclareOverview(declare) => {
                declared
                    .overviews
                    .push(match overview::check((**declare).clone()) {
                        Ok(declare) => OverviewChange::Declare {
                            index,
                            declare: Box::new(declare),
                        },
                        Err(why) => OverviewChange::Refused {
                            index,
                            id: declare.id,
                            why,
                        },
                    });
                continue;
            }
            Command::ShowOverlay(show) => {
                bundle.overlays.push(OverlayChange {
                    index,
                    show: show.clone(),
                });
                continue;
            }
            Command::ResetDeclarations => {
                declared.ui.push(UiChange::Reset);
                declared.cursors.push(CursorChange::Reset);
                declared.effects.push(EffectChange::Reset);
                declared.simulations.push(SimulationChange::Reset);
                declared.overviews.push(OverviewChange::Reset);
                declared.bindings = Setting::Builtin;
                declared.animation_rules = Setting::Builtin;
                declared.snap_zones = Setting::Builtin;
            }
            Command::SetBindings(bindings) => {
                declared.bindings = Setting::Declared(bindings.clone())
            }
            Command::SetAnimationRules(rules) => {
                declared.animation_rules = Setting::Declared(rules.clone());
            }
            Command::DeclareSnapZones(zones) => {
                declared.snap_zones = Setting::Declared(zones.clone());
            }
            Command::DeclareGroups(groups) => {
                staged.groups.clone_from(groups);
                declared.groups = Some(groups.clone());
            }
            Command::SetGroup { id, group } => {
                if let Some(window) = staged.windows.iter_mut().find(|w| w.id == *id) {
                    window.group = *group;
                }
                bundle.commands.push(checked);
                continue;
            }
            Command::ActivateGroup { output, group, .. } => {
                if let Some(on) = staged.outputs.iter_mut().find(|o| o.id == *output) {
                    on.active_group = Some(*group);
                }
                bundle.commands.push(checked);
                continue;
            }
            Command::Place { id, rect, .. } => {
                let outputs = &staged.outputs;
                if let Some(window) = staged.windows.iter_mut().find(|w| w.id == *id) {
                    placed(window, *rect, outputs);
                }
                bundle.commands.push(checked);
                continue;
            }
            _ => {
                bundle.commands.push(checked);
                continue;
            }
        }
        bundle
            .refused_parts
            .extend(checked.refused().iter().cloned());
    }
    bundle.moves = groups::moves(&staged);
    bundle
}

/// Window `window` as a `Place` to `rect` leaves it in a batch's world: at `rect`, on the
/// output of `outputs` that puts it on ([`groups::output_of`]), and keeping its home unless the
/// place drops it ([`Home::kept_by_place`]): both kokeWM's rules.
///
/// [`Home::kept_by_place`]: crate::contract::Home::kept_by_place
fn placed(window: &mut WindowInfo, rect: Rect, outputs: &[OutputInfo]) {
    let (from, now) = (window.rect, window.output);
    window.home = window
        .home
        .take()
        .filter(|home| home.kept_by_place(now, &from, &rect, outputs));
    window.rect = rect;
    window.output = groups::output_of(&rect, now, outputs);
}

#[cfg(test)]
mod tests {
    use super::{Bundle, check};
    use crate::check::Rejected;
    use crate::contract::{
        AnimationRule, AnimationSpec, AnimationTrigger, BindingAction, BindingDecl, BindingFlags,
        CallbackId, Command, DeclarationKind, Effect, GridCell, GroupDecl, GroupId, HeadIdentity,
        Home, OutputInfo, OwnerKind, PolicyOutputId, PolicyWindowId, Rect, RefusedDeclaration,
        SnapZone, WindowInfo, WindowState, World,
    };
    use crate::contract::{
        CursorId, DeclarationRefusal, DeclareCursor, UiDeclare, UiPatch, UiSlotId,
    };
    use crate::contract::{
        DeclareEffect, EffectBody, EffectCase, EffectId, EffectInput, EffectKind, IrProgram,
    };
    use crate::contract::{DeclareOverview, OverviewCommand, OverviewCommandKind, OverviewModeId};
    use crate::contract::{
        DeclareSimulation, IrSymbol, SimulationBody, SimulationChoice, SimulationId,
        SimulationMesh, SimulationRule, SimulationSymbol,
    };
    use crate::cursor::CursorChange;
    use crate::declarations::{Declared, Setting, builtin_snap_zones};
    use crate::effect::{EffectChange, InvalidEffect};
    use crate::groups::GroupMove;
    use crate::overview::{InvalidOverview, OverviewChange};
    use crate::simulation::{InvalidRule, InvalidSimulation, RefusedRules, SimulationChange};
    use crate::ui::UiChange;

    fn head(connector: &str) -> HeadIdentity {
        HeadIdentity {
            make: String::new(),
            model: String::new(),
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

    fn id(n: u32) -> PolicyWindowId {
        PolicyWindowId {
            index: n,
            generation: 0,
        }
    }

    fn window(n: u32, on: u32, group: Option<u32>) -> WindowInfo {
        WindowInfo {
            id: id(n),
            app_id: String::new(),
            title: String::new(),
            rect: Rect {
                x: 1000.0 * f64::from(on) + 10.0,
                y: 10.0,
                width: 100.0,
                height: 100.0,
            },
            output: Some(PolicyOutputId(on)),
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

    /// A group of output `on`'s monitor at column `column` of row 0.
    fn group(n: u32, on: u32, column: u32) -> GroupDecl {
        GroupDecl {
            id: GroupId(n),
            name: format!("{n}"),
            output: Some(head(&format!("DP-{on}"))),
            cell: Some(GridCell { column, row: 0 }),
        }
    }

    /// Two outputs; DP-1 shows group 10 of its 10 and 11; window 1 in 10, window 2 in 11,
    /// window 3 on DP-2 in none.
    fn desk() -> World {
        World {
            serial: 1,
            outputs: vec![output(1, Some(10)), output(2, None)],
            windows: vec![
                window(1, 1, Some(10)),
                window(2, 1, Some(11)),
                window(3, 2, None),
            ],
            stack: vec![id(1), id(2), id(3)],
            window_focus: Some(id(1)),
            keyboard_owner_kind: OwnerKind::Window,
            pointer: None,
            groups: vec![group(10, 1, 0), group(11, 1, 1)],
        }
    }

    fn rule(effect: Effect) -> AnimationRule {
        AnimationRule {
            trigger: AnimationTrigger::Close,
            window_match: None,
            spec: AnimationSpec {
                effect,
                duration_ms: 250,
                curve: None,
                params: None,
                user_effect: None,
            },
        }
    }

    fn binding(spec: &str) -> BindingDecl {
        BindingDecl {
            spec: spec.into(),
            action: BindingAction::Callback(CallbackId(1)),
            flags: BindingFlags::default(),
        }
    }

    fn activate(output: u32, group: u32) -> Command {
        Command::ActivateGroup {
            output: PolicyOutputId(output),
            group: GroupId(group),
            transition: None,
        }
    }

    fn applied(bundle: &Bundle) -> Vec<Command> {
        bundle.commands.iter().map(|c| c.get().clone()).collect()
    }

    /// A host's first batch (decision 15): a Reset and its declarations, and a switch to a
    /// group it just declared, which the batch's own declaration makes known.
    #[test]
    fn a_batch_knows_the_groups_it_declares() {
        let groups = vec![group(20, 2, 0), group(21, 2, 1)];
        let bundle = check(
            vec![
                Command::ResetDeclarations,
                Command::SetBindings(vec![binding("Mod+1")]),
                Command::DeclareGroups(groups.clone()),
                activate(2, 21),
                Command::SetGroup {
                    id: id(3),
                    group: Some(GroupId(21)),
                },
            ],
            &desk(),
            2,
        );
        assert_eq!(bundle.refused, []);
        assert_eq!(
            bundle.declared,
            Declared {
                bindings: Setting::Declared(vec![binding("Mod+1")]),
                animation_rules: Setting::Builtin,
                snap_zones: Setting::Builtin,
                groups: Some(groups),
                ui: vec![UiChange::Reset],
                cursors: vec![CursorChange::Reset],
                effects: vec![EffectChange::Reset],
                simulations: vec![SimulationChange::Reset],
                overviews: vec![OverviewChange::Reset],
            }
        );
        assert_eq!(
            applied(&bundle),
            [
                activate(2, 21),
                Command::SetGroup {
                    id: id(3),
                    group: Some(GroupId(21)),
                },
            ]
        );
        // DP-1's groups went: it shows none, and its windows are in none.
        assert_eq!(
            bundle.moves,
            [
                GroupMove::Output {
                    id: PolicyOutputId(1),
                    group: None,
                },
                GroupMove::Window {
                    id: id(1),
                    group: None,
                },
                GroupMove::Window {
                    id: id(2),
                    group: None,
                },
            ]
        );
    }

    /// Without the batch's declaration the same switch is to an unknown group.
    #[test]
    fn a_group_not_declared_yet_is_unknown() {
        let bundle = check(vec![activate(2, 21)], &desk(), 2);
        assert_eq!(bundle.refused, [(0, Rejected::UnknownGroup(GroupId(21)))]);
        assert!(bundle.declared.is_empty());
        assert_eq!(bundle.moves, []);
    }

    /// Declared away and back in one batch: no window moves (m4-stage2-freeze 7.5, step 3).
    #[test]
    fn groups_declared_away_and_back_move_nothing() {
        let bundle = check(
            vec![
                Command::ResetDeclarations,
                Command::DeclareGroups(Vec::new()),
                Command::DeclareGroups(desk().groups),
            ],
            &desk(),
            2,
        );
        assert_eq!(bundle.moves, []);
        assert_eq!(bundle.declared.groups, Some(desk().groups));
    }

    /// The output's group goes: it shows its first left, and the windows of it go there.
    #[test]
    fn the_group_an_output_shows_may_go() {
        let bundle = check(
            vec![Command::DeclareGroups(vec![group(11, 1, 1)])],
            &desk(),
            2,
        );
        assert_eq!(
            bundle.moves,
            [
                GroupMove::Output {
                    id: PolicyOutputId(1),
                    group: Some(GroupId(11)),
                },
                GroupMove::Window {
                    id: id(1),
                    group: Some(GroupId(11)),
                },
            ]
        );
    }

    /// A window put in a group the batch then declares away goes where its output's group is.
    #[test]
    fn a_group_set_and_then_declared_away_moves_its_window() {
        let bundle = check(
            vec![
                Command::SetGroup {
                    id: id(2),
                    group: Some(GroupId(10)),
                },
                Command::DeclareGroups(vec![group(11, 1, 0)]),
            ],
            &desk(),
            2,
        );
        assert_eq!(
            bundle.moves,
            [
                GroupMove::Output {
                    id: PolicyOutputId(1),
                    group: Some(GroupId(11)),
                },
                GroupMove::Window {
                    id: id(1),
                    group: Some(GroupId(11)),
                },
                GroupMove::Window {
                    id: id(2),
                    group: Some(GroupId(11)),
                },
            ]
        );
    }

    /// A window the batch places on another output and whose group it declares away goes into
    /// the group of the output it is placed on, in either order (CP-M4-1 H3-2).
    #[test]
    fn a_window_placed_away_from_a_group_declared_away_goes_where_it_is_placed() {
        let mut world = desk();
        world.outputs[1].active_group = Some(GroupId(20));
        world.groups.push(group(20, 2, 0));
        let place = Command::Place {
            id: id(1),
            rect: Rect {
                x: 2100.0,
                y: 100.0,
                width: 300.0,
                height: 200.0,
            },
            transition: None,
        };
        let declare = Command::DeclareGroups(vec![group(11, 1, 1), group(20, 2, 0)]);
        for batch in [vec![place.clone(), declare.clone()], vec![declare, place]] {
            let bundle = check(batch, &world, 2);
            assert_eq!(bundle.refused, []);
            assert_eq!(
                bundle.moves,
                [
                    GroupMove::Output {
                        id: PolicyOutputId(1),
                        group: Some(GroupId(11)),
                    },
                    GroupMove::Window {
                        id: id(1),
                        group: Some(GroupId(20)),
                    },
                ]
            );
        }
    }

    /// The moves take a placed window where kokeWM's check puts it (keeping `REACH` on an
    /// output), not where the batch asked for it.
    #[test]
    fn a_window_placed_past_the_outputs_goes_where_the_check_keeps_it() {
        let mut world = desk();
        world.outputs.truncate(1);
        world.windows.truncate(1);
        let bundle = check(
            vec![
                Command::Place {
                    id: id(1),
                    rect: Rect {
                        x: 5000.0,
                        y: 100.0,
                        width: 300.0,
                        height: 200.0,
                    },
                    transition: None,
                },
                Command::DeclareGroups(vec![group(11, 1, 1)]),
            ],
            &world,
            2,
        );
        assert_eq!(
            bundle.moves,
            [
                GroupMove::Output {
                    id: PolicyOutputId(1),
                    group: Some(GroupId(11)),
                },
                GroupMove::Window {
                    id: id(1),
                    group: Some(GroupId(11)),
                },
            ]
        );
    }

    /// m7 dog2 (the homes, Q2): a batch's world drops a window's home as kokeWM does: a
    /// place on the output it is on keeps it, one onto another output or onto the home's
    /// monitor drops it.
    #[test]
    fn a_place_in_a_batch_keeps_or_drops_the_home_as_kokewm_does() {
        let homed = || {
            let mut w = window(1, 1, Some(10));
            w.home = Some(Home {
                head: head("DP-9"),
                rect: Rect {
                    x: 9010.0,
                    y: 10.0,
                    width: 100.0,
                    height: 100.0,
                },
            });
            w
        };
        let at = |x: f64| Rect {
            x,
            y: 300.0,
            width: 100.0,
            height: 100.0,
        };
        let mut outputs = vec![output(1, Some(10)), output(2, None)];

        let mut w = homed();
        super::placed(&mut w, at(1500.0), &outputs);
        assert!(w.home.is_some(), "a move on the output it is on keeps it");
        assert_eq!((w.rect, w.output), (at(1500.0), Some(PolicyOutputId(1))));

        let mut w = homed();
        super::placed(&mut w, at(2500.0), &outputs);
        assert_eq!(w.home, None, "another output");
        assert_eq!(w.output, Some(PolicyOutputId(2)));

        outputs.push(output(9, None));
        let mut w = homed();
        super::placed(&mut w, at(9010.0), &outputs);
        assert_eq!(w.home, None, "its monitor, back");
        let mut w = homed();
        super::placed(&mut w, at(1200.0), &outputs);
        assert!(w.home.is_some(), "on the output it is on, its monitor back");
    }

    #[test]
    fn another_monitor_s_group_is_refused() {
        let bundle = check(vec![activate(2, 10)], &desk(), 2);
        assert_eq!(
            bundle.refused,
            [(
                0,
                Rejected::GroupNotForOutput {
                    group: GroupId(10),
                    output: PolicyOutputId(2),
                }
            )]
        );
    }

    /// The last of each set wins; a Reset puts kokeWM's own back for what follows it.
    #[test]
    fn resets_and_declarations_follow_their_order() {
        let zones: Vec<SnapZone> = builtin_snap_zones();
        let bundle = check(
            vec![
                Command::SetAnimationRules(vec![rule(Effect::Fade)]),
                Command::ResetDeclarations,
                Command::DeclareSnapZones(zones.clone()),
                Command::ResetDeclarations,
                Command::SetAnimationRules(vec![rule(Effect::Zap)]),
            ],
            &desk(),
            2,
        );
        assert_eq!(
            bundle.declared,
            Declared {
                bindings: Setting::Builtin,
                animation_rules: Setting::Declared(vec![rule(Effect::Zap)]),
                snap_zones: Setting::Builtin,
                groups: None,
                ui: vec![UiChange::Reset, UiChange::Reset],
                cursors: vec![CursorChange::Reset, CursorChange::Reset],
                effects: vec![EffectChange::Reset, EffectChange::Reset],
                simulations: vec![SimulationChange::Reset, SimulationChange::Reset],
                overviews: vec![OverviewChange::Reset, OverviewChange::Reset],
            }
        );
    }

    /// A declaration refused whole leaves its set as the batch had it: kokeWM's own after a
    /// Reset, else what it was.
    #[test]
    fn a_declaration_refused_whole_leaves_its_set_as_it_was() {
        let twice = Command::SetBindings(vec![binding("Mod+1"), binding("Mod+1")]);
        let after_reset = check(vec![Command::ResetDeclarations, twice.clone()], &desk(), 2);
        assert_eq!(after_reset.declared.bindings, Setting::Builtin);
        assert_eq!(
            after_reset.refused,
            [(1, Rejected::DuplicateBinding("Mod+1".into()))]
        );
        let alone = check(vec![twice], &desk(), 2);
        assert_eq!(alone.declared.bindings, Setting::Kept);
    }

    /// A session of version 1 takes no command of version 2 (decision 2).
    #[test]
    fn a_version_1_batch_refuses_version_2_commands() {
        let bundle = check(
            vec![
                Command::SetBindings(vec![binding("Mod+1")]),
                Command::SetAnimationRules(vec![rule(Effect::Fade)]),
                Command::Focus { id: id(2) },
            ],
            &desk(),
            1,
        );
        assert_eq!(
            bundle.refused,
            [(
                1,
                Rejected::NotInVersion {
                    needs: 2,
                    chosen: 1
                }
            )]
        );
        assert_eq!(bundle.declared.animation_rules, Setting::Kept);
        assert_eq!(
            bundle.declared.bindings,
            Setting::Declared(vec![binding("Mod+1")])
        );
        assert_eq!(applied(&bundle), [Command::Focus { id: id(2) }]);
    }

    /// The items a declaration refused are told, by their place in it.
    #[test]
    fn the_refused_items_of_declarations_are_told() {
        let bundle = check(
            vec![Command::DeclareGroups(vec![
                group(10, 1, 0),
                group(10, 1, 1),
            ])],
            &desk(),
            2,
        );
        assert_eq!(
            bundle.declarations_refused(),
            [RefusedDeclaration {
                kind: DeclarationKind::Group,
                index: 1,
                detail: Rejected::DuplicateId.to_string(),
                reason: Some(DeclarationRefusal::Invalid),
                image: Vec::new(),
                slot: None,
                declared_id: None,
                shader: Vec::new(),
            }]
        );
        assert_eq!(bundle.declared.groups, Some(vec![group(10, 1, 0)]));
    }

    fn ui_declare(slot: u32) -> UiDeclare {
        UiDeclare {
            slot: UiSlotId(slot),
            kind: None,
            revision: 1,
        }
    }

    fn ui_patch(slot: u32) -> UiPatch {
        UiPatch {
            slot: UiSlotId(slot),
            ops: Vec::new(),
            window: None,
            revision: 1,
            rebuild_id: None,
        }
    }

    /// m6-plan 3.46: the UI's commands are kept, with the batch's resets, in their order and
    /// by their place, for the check after the batch.
    #[test]
    fn a_batch_keeps_its_ui_commands_in_order_for_after_it() {
        let bundle = check(
            vec![
                Command::UiDeclare(Box::new(ui_declare(1))),
                Command::ResetDeclarations,
                Command::Focus { id: id(1) },
                Command::UiPatch(ui_patch(2)),
            ],
            &desk(),
            3,
        );
        assert_eq!(bundle.refused, []);
        assert_eq!(
            bundle.declared.ui,
            [
                UiChange::Declare {
                    index: 0,
                    declare: Box::new(ui_declare(1)),
                },
                UiChange::Reset,
                UiChange::Patch {
                    index: 3,
                    patch: ui_patch(2),
                },
            ]
        );
        assert_eq!(applied(&bundle), [Command::Focus { id: id(1) }]);
    }

    /// m6-stage3-freeze 2: a session of version 2 refuses the UI's commands (the stage gate),
    /// and takes the rest of the batch.
    #[test]
    fn a_version_2_batch_refuses_version_3_commands() {
        let bundle = check(
            vec![
                Command::UiDeclare(Box::new(ui_declare(1))),
                Command::SetGroup {
                    id: id(1),
                    group: Some(GroupId(11)),
                },
                Command::UiPatch(ui_patch(1)),
            ],
            &desk(),
            2,
        );
        let refused = Rejected::NotInVersion {
            needs: 3,
            chosen: 2,
        };
        assert_eq!(bundle.refused, [(0, refused.clone()), (2, refused)]);
        assert_eq!(bundle.declared.ui, []);
        let cursor = check(
            vec![Command::DeclareCursor(Box::new(forgotten(1)))],
            &desk(),
            2,
        );
        assert_eq!(
            cursor.refused,
            [(
                0,
                Rejected::NotInVersion {
                    needs: 3,
                    chosen: 2
                }
            )]
        );
        assert_eq!(cursor.declared.cursors, []);
        assert_eq!(
            applied(&bundle),
            [Command::SetGroup {
                id: id(1),
                group: Some(GroupId(11)),
            }]
        );
    }

    fn forgotten(id: u32) -> DeclareCursor {
        DeclareCursor {
            id: CursorId(id),
            cursor: None,
        }
    }

    /// m6-plan 3.46, 4.8: the cursors are kept, with the batch's resets, in their order and by
    /// their place, for the check after the batch (once its images are in).
    #[test]
    fn a_batch_keeps_its_cursors_in_order_for_after_it() {
        let bundle = check(
            vec![
                Command::DeclareCursor(Box::new(forgotten(1))),
                Command::Focus { id: id(1) },
                Command::ResetDeclarations,
                Command::DeclareCursor(Box::new(forgotten(2))),
            ],
            &desk(),
            3,
        );
        assert_eq!(bundle.refused, []);
        assert_eq!(
            bundle.declared.cursors,
            [
                CursorChange::Declare {
                    index: 0,
                    declare: Box::new(forgotten(1)),
                    version: 3,
                },
                CursorChange::Reset,
                CursorChange::Declare {
                    index: 3,
                    declare: Box::new(forgotten(2)),
                    version: 3,
                },
            ]
        );
        assert_eq!(applied(&bundle), [Command::Focus { id: id(1) }]);
    }

    /// A cursor keeps its session's version, so that a stage-4 session's is read the stricter way
    /// (J-4630 (1)(2); [`crate::cursor`]).
    #[test]
    fn a_batch_s_cursors_carry_its_session_s_version() {
        let bundle = check(
            vec![Command::DeclareCursor(Box::new(forgotten(1)))],
            &desk(),
            4,
        );
        assert_eq!(
            bundle.declared.cursors,
            [CursorChange::Declare {
                index: 0,
                declare: Box::new(forgotten(1)),
                version: 4,
            }]
        );
    }

    fn effect(id: u32, reach: f32) -> DeclareEffect {
        let program = || IrProgram {
            code: Vec::new(),
            inputs: Vec::new(),
        };
        DeclareEffect {
            id: EffectId(id),
            body: Some(EffectBody {
                kinds: vec![EffectKind::Open],
                atoms: Vec::new(),
                cases: vec![EffectCase {
                    mask: 0,
                    start: program(),
                    values: Vec::new(),
                    frame: program(),
                    outputs: Vec::new(),
                }],
                input: EffectInput::Window,
                reach,
                fallback: None,
                shader: None,
                bindings: Vec::new(),
            }),
            default_package: false,
            stands_for: None,
        }
    }

    /// m7-stage4-freeze 3: the effects are kept, with the batch's resets, in their order and
    /// by their place, for the app to apply after the batch; one of a wrong shape is kept as
    /// refused (by its id: the app keeps the one before), and told as the effect's.
    #[test]
    fn a_batch_keeps_its_effects_in_order_and_tells_of_a_refused_one() {
        let bundle = check(
            vec![
                Command::DeclareEffect(Box::new(effect(1, 700.0))),
                Command::ResetDeclarations,
                Command::DeclareEffect(Box::new(effect(2, f32::NAN))),
            ],
            &desk(),
            4,
        );
        assert_eq!(bundle.refused, []);
        assert_eq!(
            bundle.declared.effects,
            [
                EffectChange::Declare {
                    index: 0,
                    declare: Box::new(effect(1, crate::effect::MAX_REACH)),
                },
                EffectChange::Reset,
                EffectChange::Refused {
                    index: 2,
                    id: EffectId(2),
                    why: InvalidEffect::ReachNotFinite,
                },
            ]
        );
        let told = bundle.declarations_refused();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(
            (told[0].kind, told[0].index, told[0].declared_id),
            (DeclarationKind::Effect, 2, Some(2))
        );
    }

    /// m7-stage4-freeze 2: a session of version 3 refuses version 4's commands whole (warned
    /// once a kind by the app), and a rule of version 4 makes its SetAnimationRules version
    /// 4's.
    #[test]
    fn a_session_of_version_3_refuses_version_4_s_commands() {
        let open = AnimationRule {
            trigger: AnimationTrigger::Open,
            ..rule(Effect::Fade)
        };
        let named = AnimationRule {
            spec: AnimationSpec {
                user_effect: Some(EffectId(1)),
                ..rule(Effect::Fade).spec
            },
            ..rule(Effect::Fade)
        };
        let commands = vec![
            Command::DeclareEffect(Box::new(effect(1, 0.0))),
            Command::SetAnimationRules(vec![open]),
            Command::SetAnimationRules(vec![named]),
            Command::SetAnimationRules(vec![rule(Effect::Fade)]),
        ];
        let bundle = check(commands.clone(), &desk(), 3);
        let not_in_3 = Rejected::NotInVersion {
            needs: 4,
            chosen: 3,
        };
        assert_eq!(
            bundle.refused,
            [(0, not_in_3.clone()), (1, not_in_3.clone()), (2, not_in_3)]
        );
        assert_eq!(bundle.declared.effects, []);
        assert_eq!(
            bundle.declared.animation_rules,
            Setting::Declared(vec![rule(Effect::Fade)])
        );
        assert_eq!(check(commands, &desk(), 4).refused, []);
    }

    fn simulation(id: u32, reach: f32) -> DeclareSimulation {
        let program = || IrProgram {
            code: b"KIR1".to_vec(),
            inputs: vec![IrSymbol::Simulation(SimulationSymbol::Dt)],
        };
        DeclareSimulation {
            id: SimulationId(id),
            body: Some(SimulationBody {
                f64_slots: 64,
                i32_slots: 1,
                mesh: Some(SimulationMesh {
                    position: (0..32).collect(),
                    velocity: (32..64).collect(),
                    velocity_unit: 1.0,
                }),
                init: Some(program()),
                step: Some(program()),
                grab: Some(program()),
                drag: None,
                release: Some(program()),
                resize: None,
                scale: None,
                jump: None,
                reach,
                settle_ms: None,
            }),
            default_package: false,
        }
    }

    fn simulation_rule(path: &str) -> SimulationRule {
        SimulationRule {
            window_match: None,
            choice: SimulationChoice::Simulation(SimulationId(1)),
            enabled_by_config: Some(path.into()),
        }
    }

    /// m7-stage4-freeze 1.3 and 3: a batch keeps its simulations and its rules with its resets
    /// in their order, each shape checked, and tells of a refused declaration by its id and of
    /// refused rules by the rule's place.
    #[test]
    fn a_batch_keeps_its_simulations_and_rules_in_order_and_tells_of_refusals() {
        let bundle = check(
            vec![
                Command::DeclareSimulation(Box::new(simulation(1, 3000.0))),
                Command::SetSimulationRules(vec![simulation_rule("effects.wobbly.enabled")]),
                Command::ResetDeclarations,
                Command::DeclareSimulation(Box::new(simulation(2, f32::NAN))),
                Command::SetSimulationRules(vec![
                    simulation_rule("effects.wobbly.enabled"),
                    simulation_rule("effects.wobbly.friction"),
                ]),
            ],
            &desk(),
            4,
        );
        assert_eq!(bundle.refused, []);
        assert_eq!(bundle.commands, []);
        assert_eq!(
            bundle.declared.simulations,
            [
                SimulationChange::Declare {
                    index: 0,
                    declare: Box::new(simulation(1, crate::simulation::MAX_REACH)),
                },
                SimulationChange::Rules {
                    index: 1,
                    rules: vec![simulation_rule("effects.wobbly.enabled")],
                },
                SimulationChange::Reset,
                SimulationChange::Refused {
                    index: 3,
                    id: SimulationId(2),
                    why: InvalidSimulation::ReachNotFinite,
                },
                SimulationChange::RulesRefused {
                    index: 4,
                    why: RefusedRules {
                        rule: 1,
                        why: InvalidRule::NotABool("effects.wobbly.friction".into()),
                    },
                },
            ]
        );
        let told: Vec<_> = bundle
            .declarations_refused()
            .into_iter()
            .map(|r| (r.kind, r.index, r.declared_id))
            .collect();
        assert_eq!(
            told,
            [
                (DeclarationKind::Simulation, 3, Some(2)),
                (DeclarationKind::SimulationRule, 1, None),
            ]
        );
    }

    /// m7-stage4-freeze 2: both simulation commands are version 4's; a session of version 2 or
    /// 3 refuses them whole (the app warns once a kind), and they leave its sets as they were.
    #[test]
    fn a_session_before_version_4_refuses_the_simulation_commands() {
        let commands = vec![
            Command::DeclareSimulation(Box::new(simulation(1, 0.0))),
            Command::SetSimulationRules(vec![simulation_rule("effects.wobbly.enabled")]),
        ];
        assert_eq!(
            commands.iter().map(Command::version).collect::<Vec<_>>(),
            [4, 4]
        );
        for version in [2, 3] {
            let bundle = check(commands.clone(), &desk(), version);
            let not_in = Rejected::NotInVersion {
                needs: 4,
                chosen: version,
            };
            assert_eq!(bundle.refused, [(0, not_in.clone()), (1, not_in)]);
            assert_eq!(bundle.declared.simulations, []);
            assert!(bundle.declarations_refused().is_empty());
        }
        let bundle = check(commands, &desk(), 4);
        assert_eq!(bundle.refused, []);
        assert_eq!(bundle.declared.simulations.len(), 2);
    }

    /// m7-stage4-freeze 1.4 and 3: a batch keeps its overview modes with its resets, in order,
    /// tells of the ones of a wrong shape (kind OVERVIEW, with their ids), and keeps an
    /// `OverviewCommand` with its other commands.
    #[test]
    fn a_batch_keeps_its_overview_modes_in_order_and_tells_of_refusals() {
        let forget = DeclareOverview {
            id: OverviewModeId(1),
            body: None,
            default_package: false,
            revision: 0,
        };
        let answer = OverviewCommand {
            mode: OverviewModeId(1),
            kind: OverviewCommandKind::Choose,
            instance: 2,
            request: 3,
        };
        let bundle = check(
            vec![
                Command::DeclareOverview(Box::new(forget.clone())),
                Command::ResetDeclarations,
                Command::DeclareOverview(Box::new(overview_without_frame(2))),
                Command::Overview(answer),
            ],
            &desk(),
            4,
        );
        assert_eq!(bundle.refused, []);
        assert_eq!(
            bundle.declared.overviews,
            [
                OverviewChange::Declare {
                    index: 0,
                    declare: Box::new(forget),
                },
                OverviewChange::Reset,
                OverviewChange::Refused {
                    index: 2,
                    id: OverviewModeId(2),
                    why: InvalidOverview::NoFrame,
                },
            ]
        );
        assert_eq!(
            bundle
                .commands
                .iter()
                .map(|c| c.get().clone())
                .collect::<Vec<_>>(),
            [Command::Overview(answer)]
        );
        let told: Vec<_> = bundle
            .declarations_refused()
            .into_iter()
            .map(|r| (r.kind, r.index, r.declared_id))
            .collect();
        assert_eq!(told, [(DeclarationKind::Overview, 2, Some(2))]);
    }

    /// m7-stage4-freeze 2: `DeclareOverview` and `OverviewCommand` are version 4's; a session of
    /// version 2 or 3 refuses them whole (the app warns once a kind).
    #[test]
    fn a_session_before_version_4_refuses_the_overview_commands() {
        let commands = vec![
            Command::DeclareOverview(Box::new(overview_without_frame(1))),
            Command::Overview(OverviewCommand {
                mode: OverviewModeId(1),
                kind: OverviewCommandKind::Close,
                instance: 1,
                request: 1,
            }),
        ];
        assert_eq!(
            commands.iter().map(Command::version).collect::<Vec<_>>(),
            [4, 4]
        );
        for version in [2, 3] {
            let bundle = check(commands.clone(), &desk(), version);
            let not_in = Rejected::NotInVersion {
                needs: 4,
                chosen: version,
            };
            assert_eq!(bundle.refused, [(0, not_in.clone()), (1, not_in)]);
            assert_eq!(bundle.declared.overviews, []);
            assert!(bundle.commands.is_empty());
            assert!(bundle.declarations_refused().is_empty());
        }
        let bundle = check(commands, &desk(), 4);
        assert_eq!(bundle.refused, []);
        assert_eq!(bundle.declared.overviews.len(), 1);
        assert_eq!(bundle.commands.len(), 1);
    }

    /// A mode of every required part but its frame program.
    fn overview_without_frame(id: u32) -> DeclareOverview {
        use crate::contract::ui::{UiAnimation, UiSpring};
        use crate::contract::{
            ActivationSource, GroupSwitchCause, OverviewBody, OverviewClosing, OverviewEntry,
            OverviewOpener, OverviewSource,
        };
        DeclareOverview {
            id: OverviewModeId(id),
            body: Some(OverviewBody {
                entry: Some(OverviewEntry {
                    kind: OverviewOpener::Key("Super+E".into()),
                    flags: BindingFlags::default(),
                    config_action: None,
                }),
                source: OverviewSource::GroupGrid,
                closing: OverviewClosing::AtOnce,
                holds_modifiers: false,
                shows_group_switch: false,
                group_cause: GroupSwitchCause::Expo,
                window_source: ActivationSource::Overview,
                background: 0,
                nodes: Vec::new(),
                frame: None,
                inputs: Vec::new(),
                drag: None,
                wheel: None,
                open_animation: Some(UiAnimation::Spring(UiSpring {
                    response: 0.5,
                    damping_fraction: 1.0,
                })),
                mode_values: Vec::new(),
                item_values: Vec::new(),
                background_from_config: None,
                open_animation_from_config: None,
                pointer_chooses: false,
            }),
            default_package: false,
            revision: 1,
        }
    }
}

#[cfg(test)]
mod home_places_tests;
