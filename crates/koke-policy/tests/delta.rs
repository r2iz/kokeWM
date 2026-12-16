// SPDX-License-Identifier: GPL-3.0-or-later
//! The world's changes (ADR-022 decision 6): a change applied to the world it was made from
//! makes the world it was made to, and a world changes nothing from itself.

mod strategies;

use koke_policy::delta::{apply, diff, is_empty};
use proptest::prelude::*;
use strategies::world_v2;

proptest! {
    #[test]
    fn a_change_applied_to_its_world_makes_the_new_one(prev in world_v2(), now in world_v2()) {
        let delta = diff(&prev, &now);
        prop_assert_eq!(delta.base, prev.serial);
        prop_assert_eq!(delta.serial, now.serial);
        prop_assert_eq!(apply(&prev, &delta), Ok(now));
    }

    #[test]
    fn a_world_changes_nothing_from_itself(world in world_v2(), serial in any::<u64>()) {
        let now = koke_policy::contract::World { serial, ..world.clone() };
        let delta = diff(&world, &now);
        prop_assert!(is_empty(&delta), "{delta:?}");
        prop_assert_eq!(apply(&world, &delta), Ok(now));
    }

    /// Only what changed travels: a world that differs in one window carries that window.
    #[test]
    fn a_change_carries_only_the_windows_that_changed(prev in world_v2(), title in "\\PC{1,8}") {
        prop_assume!(!prev.windows.is_empty());
        let mut now = prev.clone();
        now.serial = prev.serial.wrapping_add(1);
        now.windows[0].title = format!("{}{title}", now.windows[0].title);
        let delta = diff(&prev, &now);
        prop_assert_eq!(&delta.windows, &now.windows[..1]);
        prop_assert!(delta.removed.is_empty());
        prop_assert_eq!((&delta.outputs, &delta.stack, &delta.window_focus), (&None, &None, &None));
        prop_assert_eq!((&delta.keyboard_owner, &delta.groups), (&None, &None));
    }
}
