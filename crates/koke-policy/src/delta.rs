// SPDX-License-Identifier: GPL-3.0-or-later
//! The world as changes (ADR-022 decision 6; version 2): what kokeWM sends instead of the
//! whole world ([`diff`]), how a policy in another process applies it to the world it holds
//! ([`apply`]), and what that policy does when it holds no world a change applies to
//! ([`Replica`]).
//!
//! A change applied to the world it was made from makes the world it was made to, but for
//! the pointer, which no change carries (version 2 sends it with the requests and events that
//! need it): `apply(prev, &diff(prev, now))` is `now` with `prev`'s pointer. The windows of a
//! world are in the order of their ids, and stay so.

use std::collections::{BTreeMap, BTreeSet};

use crate::contract::{PolicyWindowId, WindowInfo, World, WorldDelta};

/// Why a change does not apply to a world. A host that meets one sends
/// [`FromPolicy::Resync`](crate::contract::FromPolicy::Resync); kokeWM never makes one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DeltaError {
    /// The change applies to another world.
    #[error("a change of world {base} for world {held}")]
    Base {
        /// The serial of the world held.
        held: u64,
        /// The serial of the world the change applies to.
        base: u64,
    },
    /// The change both changes and removes a window.
    #[error("a change both changes and removes window {0:?}")]
    RemovedAndChanged(PolicyWindowId),
    /// The change removes a window the world does not have.
    #[error("a change removes window {0:?}, which the world does not have")]
    UnknownRemoved(PolicyWindowId),
    /// The change names a window twice in what it changes, or in what it removes.
    #[error("a change names window {0:?} twice")]
    Twice(PolicyWindowId),
}

/// The change from `prev` to `now`: `now`'s serial on `prev`'s, the windows that differ, the
/// ones that went, and each other part of `now` that differs from `prev`'s.
pub fn diff(prev: &World, now: &World) -> WorldDelta {
    let held: BTreeMap<PolicyWindowId, &WindowInfo> =
        prev.windows.iter().map(|w| (w.id, w)).collect();
    let kept: BTreeSet<PolicyWindowId> = now.windows.iter().map(|w| w.id).collect();
    WorldDelta {
        serial: now.serial,
        base: prev.serial,
        windows: now
            .windows
            .iter()
            .filter(|w| held.get(&w.id) != Some(w))
            .cloned()
            .collect(),
        removed: prev
            .windows
            .iter()
            .filter(|p| !kept.contains(&p.id))
            .map(|p| p.id)
            .collect(),
        outputs: changed(&now.outputs, &prev.outputs),
        stack: changed(&now.stack, &prev.stack),
        window_focus: changed(&now.window_focus, &prev.window_focus),
        keyboard_owner: changed(&now.keyboard_owner_kind, &prev.keyboard_owner_kind),
        groups: changed(&now.groups, &prev.groups),
    }
}

/// `now`, if it differs from `prev`.
fn changed<T: PartialEq + Clone>(now: &T, prev: &T) -> Option<T> {
    (now != prev).then(|| now.clone())
}

/// Whether `delta` changes nothing but the serial.
pub fn is_empty(delta: &WorldDelta) -> bool {
    let WorldDelta {
        serial: _,
        base: _,
        windows,
        removed,
        outputs,
        stack,
        window_focus,
        keyboard_owner,
        groups,
    } = delta;
    windows.is_empty()
        && removed.is_empty()
        && outputs.is_none()
        && stack.is_none()
        && window_focus.is_none()
        && keyboard_owner.is_none()
        && groups.is_none()
}

/// `world` with `delta` applied.
pub fn apply(world: &World, delta: &WorldDelta) -> Result<World, DeltaError> {
    let WorldDelta {
        serial,
        base,
        windows,
        removed,
        outputs,
        stack,
        window_focus,
        keyboard_owner,
        groups,
    } = delta;
    if *base != world.serial {
        return Err(DeltaError::Base {
            held: world.serial,
            base: *base,
        });
    }
    let mut changed = BTreeSet::new();
    for id in windows.iter().map(|w| w.id) {
        if !changed.insert(id) {
            return Err(DeltaError::Twice(id));
        }
    }
    let mut gone = BTreeSet::new();
    for &id in removed {
        if changed.contains(&id) {
            return Err(DeltaError::RemovedAndChanged(id));
        }
        if !gone.insert(id) {
            return Err(DeltaError::Twice(id));
        }
    }
    let mut by_id: BTreeMap<PolicyWindowId, WindowInfo> =
        world.windows.iter().map(|w| (w.id, w.clone())).collect();
    for id in removed {
        if by_id.remove(id).is_none() {
            return Err(DeltaError::UnknownRemoved(*id));
        }
    }
    by_id.extend(windows.iter().map(|w| (w.id, w.clone())));
    let mut now = world.clone();
    now.serial = *serial;
    now.windows = by_id.into_values().collect();
    if let Some(outputs) = outputs {
        now.outputs.clone_from(outputs);
    }
    if let Some(stack) = stack {
        now.stack.clone_from(stack);
    }
    if let Some(focus) = window_focus {
        now.window_focus = *focus;
    }
    if let Some(kind) = keyboard_owner {
        now.keyboard_owner_kind = *kind;
    }
    if let Some(groups) = groups {
        now.groups.clone_from(groups);
    }
    Ok(now)
}

/// What a policy in another process does with a world message it was sent.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Follow {
    /// It holds the world the message makes.
    Applied,
    /// It holds no world the message applies to: it sends `Resync` and waits for the whole
    /// world.
    Resync,
    /// It waits for the whole world after a `Resync`: it drops the change.
    Dropped,
}

/// The world a policy in another process holds, kept by the whole worlds and the changes
/// kokeWM sends (ADR-022 decision 6): it sends `Resync` once when a change does not apply,
/// and drops the changes that follow until the whole world comes. Meanwhile it answers on the
/// world it holds.
#[derive(Clone, Debug, Default)]
pub struct Replica {
    world: Option<World>,
    resyncing: bool,
}

impl Replica {
    /// No world held yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The world held, if any.
    pub fn world(&self) -> Option<&World> {
        self.world.as_ref()
    }

    /// A session starts (`Welcome`): the world of the one before is forgotten.
    pub fn welcome(&mut self) {
        *self = Self::new();
    }

    /// kokeWM sent the whole `world`.
    pub fn full(&mut self, world: World) {
        self.world = Some(world);
        self.resyncing = false;
    }

    /// kokeWM sent `delta`.
    pub fn delta(&mut self, delta: &WorldDelta) -> Follow {
        if self.resyncing {
            return Follow::Dropped;
        }
        match self.world.as_ref().map(|world| apply(world, delta)) {
            Some(Ok(now)) => {
                self.world = Some(now);
                Follow::Applied
            }
            Some(Err(_)) | None => self.unreadable(),
        }
    }

    /// kokeWM sent a message of the world that could not be read (a value this side does not
    /// know): as a change that does not apply.
    pub fn unreadable(&mut self) -> Follow {
        if std::mem::replace(&mut self.resyncing, true) {
            Follow::Dropped
        } else {
            Follow::Resync
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DeltaError, Follow, Replica, apply, diff, is_empty};
    use crate::contract::{
        OwnerKind, PolicyWindowId, Rect, WindowInfo, WindowState, World, WorldDelta,
    };

    fn id(index: u32) -> PolicyWindowId {
        PolicyWindowId {
            index,
            generation: 0,
        }
    }

    fn window(n: u32, title: &str) -> WindowInfo {
        WindowInfo {
            id: id(n),
            app_id: "foot".into(),
            title: title.into(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            output: None,
            state: WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: None,
            home: None,
            tag: String::new(),
            group: None,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        }
    }

    fn world(serial: u64, windows: &[u32]) -> World {
        World {
            serial,
            outputs: Vec::new(),
            windows: windows.iter().map(|&n| window(n, "")).collect(),
            stack: windows.iter().map(|&n| id(n)).collect(),
            window_focus: windows.first().map(|&n| id(n)),
            keyboard_owner_kind: OwnerKind::Window,
            pointer: None,
            groups: Vec::new(),
        }
    }

    fn empty(serial: u64, base: u64) -> WorldDelta {
        WorldDelta {
            serial,
            base,
            windows: Vec::new(),
            removed: Vec::new(),
            outputs: None,
            stack: None,
            window_focus: None,
            keyboard_owner: None,
            groups: None,
        }
    }

    #[test]
    fn a_change_of_another_world_does_not_apply() {
        assert_eq!(
            apply(&world(4, &[1]), &empty(5, 3)),
            Err(DeltaError::Base { held: 4, base: 3 })
        );
    }

    /// The shapes kokeWM never makes (the wire fixture remove-and-update).
    #[test]
    fn a_change_that_contradicts_itself_or_the_world_does_not_apply() {
        let held = world(1, &[1, 3]);
        let both = WorldDelta {
            windows: vec![window(3, "new")],
            removed: vec![id(3)],
            ..empty(2, 1)
        };
        assert_eq!(
            apply(&held, &both),
            Err(DeltaError::RemovedAndChanged(id(3)))
        );
        let unknown = WorldDelta {
            removed: vec![id(9)],
            ..empty(2, 1)
        };
        assert_eq!(
            apply(&held, &unknown),
            Err(DeltaError::UnknownRemoved(id(9)))
        );
        let twice = WorldDelta {
            windows: vec![window(4, "a"), window(4, "b")],
            ..empty(2, 1)
        };
        assert_eq!(apply(&held, &twice), Err(DeltaError::Twice(id(4))));
    }

    /// New windows go in among the others by their ids; changed ones stay where they are.
    #[test]
    fn windows_stay_in_the_order_of_their_ids() {
        let held = world(1, &[1, 5]);
        let delta = WorldDelta {
            windows: vec![window(7, ""), window(5, "changed"), window(3, "")],
            removed: vec![id(1)],
            ..empty(2, 1)
        };
        let ids: Vec<u32> = apply(&held, &delta)
            .expect("a change that fits")
            .windows
            .iter()
            .map(|w| w.id.index)
            .collect();
        assert_eq!(ids, [3, 5, 7]);
    }

    /// An empty part and an absent one differ: the focus goes, or stays.
    #[test]
    fn a_cleared_focus_differs_from_an_unchanged_one() {
        let held = world(1, &[1]);
        let mut cleared = held.clone();
        cleared.serial = 2;
        cleared.window_focus = None;
        let delta = diff(&held, &cleared);
        assert_eq!(delta.window_focus, Some(None));
        assert!(!is_empty(&delta));
        let after = apply(&held, &delta).expect("the change fits");
        assert_eq!(after.window_focus, None);
        let unchanged = apply(&after, &empty(3, 2)).expect("an empty change fits");
        assert_eq!(unchanged.window_focus, None);
        assert_eq!(unchanged.serial, 3);
    }

    /// The host's side (the wire fixture resync-twice): one Resync, then changes are dropped
    /// until the whole world comes.
    #[test]
    fn a_replica_asks_once_and_waits_for_the_whole_world() {
        let mut replica = Replica::new();
        assert_eq!(replica.delta(&empty(2, 1)), Follow::Resync, "no world held");
        replica.full(world(4, &[1]));
        assert_eq!(replica.delta(&empty(5, 3)), Follow::Resync);
        assert_eq!(replica.delta(&empty(6, 5)), Follow::Dropped);
        assert_eq!(replica.unreadable(), Follow::Dropped);
        assert_eq!(
            replica.world().map(|w| w.serial),
            Some(4),
            "answers on what it holds"
        );
        replica.full(world(6, &[1]));
        assert_eq!(replica.delta(&empty(7, 6)), Follow::Applied);
        assert_eq!(replica.world().map(|w| w.serial), Some(7));
        assert_eq!(replica.unreadable(), Follow::Resync);
    }

    #[test]
    fn a_new_session_forgets_the_world() {
        let mut replica = Replica::new();
        replica.full(world(1, &[1]));
        replica.welcome();
        assert_eq!(replica.world(), None);
        assert_eq!(replica.delta(&empty(2, 1)), Follow::Resync);
        replica.welcome();
        replica.full(world(5, &[]));
        assert_eq!(replica.delta(&empty(6, 5)), Follow::Applied);
    }
}
