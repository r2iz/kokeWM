// SPDX-License-Identifier: GPL-3.0-or-later
//! The declared copy a kokewm left in its state directory (`<state>/declared/last-good.bin`),
//! as the e2e reads it to know which declared effect ran and of which stage it is.

use std::path::Path;

use koke_policy::contract::Effect;

/// The id of the effect of the default package's mark standing for the built-in `effect` in
/// the default tier of the declared copy in the state directory `state`; `None` when the copy
/// is missing, does not check, or holds no such effect.
pub fn default_effect_standing_for(state: &Path, effect: Effect) -> Option<u32> {
    crate::app::default_effect_standing_for(state, effect)
}

/// The contract's stage of the declared copy in the state directory `state`: 4, or 5 when a
/// tier holds declarations of the fifth stage; `None` when the copy is missing or does not
/// check.
pub fn copy_stage(state: &Path) -> Option<u32> {
    crate::app::copy_stage(state)
}
