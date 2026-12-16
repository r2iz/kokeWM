// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's declarations and kokeWM's own (ADR-022 decision 15): the sets a batch of
//! commands may replace ([`Declared`]), and what `ResetDeclarations` puts back.
//!
//! | Set | Declared by | kokeWM's own (`ResetDeclarations`, GiveUp, a handover) |
//! |---|---|---|
//! | key bindings | `SetBindings` | FloatingPolicy's (`FloatingPolicy::bindings`), for FloatingPolicy |
//! | animation rules | `SetAnimationRules` | none (kokeWM's configuration) |
//! | snap zones | `DeclareSnapZones` | [`builtin_snap_zones`] |
//! | groups | `DeclareGroups` | the groups stay |
//! | the UI's slots (version 3) | `UiDeclare`, `UiPatch` | none of the policy's: the app's default stage (m6-plan 3.63) |
//! | the decoration cursors (version 3) | `DeclareCursor` | none: the plain cursor (m6-plan 4.8) |
//! | the effects (version 4) | `DeclareEffect` | none of the policy's: the copy's default stage, else the emergency paths (m7-plan 4.8; the app's) |
//! | the simulations and their rules (version 4) | `DeclareSimulation`, `SetSimulationRules` | none of the policy's: the copy's default stage, else no wobble (m7-plan 4.8, 12 の 15; the app's) |
//! | the overview modes (version 4) | `DeclareOverview` | none of the policy's: the copy's default stage, else the overview does not open (m7-plan 4.8, 12 の 15; the app's) |
//!
//! The UI's commands are checked together after the batch ([`crate::ui`]): the batch keeps
//! them, with its `ResetDeclarations`, in their order ([`Declared::ui`]); so are its cursors
//! ([`crate::cursor`], [`Declared::cursors`]), its effects ([`crate::effect`],
//! [`Declared::effects`]), its simulations and their rules ([`crate::simulation`],
//! [`Declared::simulations`]), and its overview modes ([`crate::overview`],
//! [`Declared::overviews`]).

use crate::contract::{
    AnimationRule, BindingDecl, GroupDecl, SnapEdge, SnapResult, SnapTrigger, SnapZone, SnapZoneId,
};
use crate::cursor::CursorChange;
use crate::effect::EffectChange;
use crate::overview::OverviewChange;
use crate::simulation::SimulationChange;
use crate::ui::UiChange;

/// How deep kokeWM's own snap zone is, in logical pixels (M2's snap at the top edge).
pub const BUILTIN_SNAP_DEPTH: f64 = 10.0;

/// kokeWM's own snap zones: the top edge of every output, [`BUILTIN_SNAP_DEPTH`] deep,
/// maximizes (and not where another output lies past the edge).
pub fn builtin_snap_zones() -> Vec<SnapZone> {
    vec![SnapZone {
        id: SnapZoneId(0),
        outputs: Vec::new(),
        trigger: SnapTrigger {
            edge: SnapEdge::Top,
            depth: BUILTIN_SNAP_DEPTH,
            corner: 0.0,
            inner_edges: false,
        },
        result: SnapResult::Maximize,
        transition: None,
    }]
}

/// What a batch does to one set of declarations.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Setting<T> {
    /// It keeps what it was.
    #[default]
    Kept,
    /// It is kokeWM's own again.
    Builtin,
    /// It is this, as the policy declared it (and kokeWM took it).
    Declared(T),
}

/// What a batch does to each set of declarations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Declared {
    /// The key bindings.
    pub bindings: Setting<Vec<BindingDecl>>,
    /// The animation rules.
    pub animation_rules: Setting<Vec<AnimationRule>>,
    /// The snap zones.
    pub snap_zones: Setting<Vec<SnapZone>>,
    /// The groups; `None`: they stay (kokeWM has no groups of its own).
    pub groups: Option<Vec<GroupDecl>>,
    /// The UI's commands and resets, in the batch's order, for
    /// [`UiDeclarations::apply`](crate::ui::UiDeclarations::apply).
    pub ui: Vec<UiChange>,
    /// The cursors declared and the resets, in the batch's order, for
    /// [`CursorDeclarations::apply`](crate::cursor::CursorDeclarations::apply).
    pub cursors: Vec<CursorChange>,
    /// The effects declared (their shapes checked) and the resets, in the batch's order, for
    /// the app to apply.
    pub effects: Vec<EffectChange>,
    /// The simulations declared, the rules set (their shapes checked) and the resets, in the
    /// batch's order, for the app to apply.
    pub simulations: Vec<SimulationChange>,
    /// The overview modes declared (their shapes checked) and the resets, in the batch's
    /// order, for the app to apply.
    pub overviews: Vec<OverviewChange>,
}

impl Declared {
    /// Whether the batch changes no set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
