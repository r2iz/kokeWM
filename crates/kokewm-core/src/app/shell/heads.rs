// SPDX-License-Identifier: GPL-3.0-or-later
//! The heads as wlr-output-management tells them (m6-plan 3 の 20, 3 の 21, 3 の 23, 4.4;
//! ADR-030 decisions 18, 19, 21, 22): a [`Snapshot`] of every connected head as it is
//! applied (never what the app wants of it: its mode, position, scale and transform as they
//! are shown, enabled while it is driven, adaptive sync as the last flip applied it; never
//! its color), and the [`Change`]s from one snapshot to the next, in the order the protocol
//! tells them before one `done`.
//!
//! - A head is the monitor on a connector: the same connector with another monitor is
//!   another head (the one before goes, the new one comes).
//! - Its fixed facts: its name is its connector's (`wl_output.name`), its description
//!   `"{make} - {model} - {connector}"` (`wl_output.description`, which a disabled head has
//!   no output for), its physical size in millimetres, its make, model and serial number.
//! - Its modes, the preferred ones told so. A head whose modes changed loses the modes that
//!   went and gains the new ones; a mode that becomes preferred, or stops being, goes and
//!   comes back.
//! - [`Snapshot::diff`] lists the heads that went, then for each head now: a new one with its
//!   facts and modes, then what changed of each (a head newly enabled is told its mode,
//!   position, transform and scale).
//!
//! What a configuration asks becomes a [`HeadsChange`] by [`change_of`]; the heads are
//! served to the clients, and the configurations carried out, by [`served`].

pub(crate) mod served;
#[cfg(test)]
mod tests;

use koke_geom::{GlobalLogical, Point, Scale120, Size, Transform};

use crate::app::output_change::{
    HeadMode, HeadScale, HeadSettings, HeadWanted, HeadsChange, HeadsChangeRefusal,
};
use crate::geom_bridge::{transform_from_smithay, transform_to_smithay};
use crate::output::configure::{HeadId, HeadIdentity, Mode};
use crate::protocols::output_management::{
    AskedHead, AskedMode, HeadFacts, HeadKey, HeadRef, ModeFacts,
};

/// How a driven head shows its output.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    pub(crate) mode: Mode,
    pub(crate) position: Point<i32, GlobalLogical>,
    pub(crate) scale: Scale120,
    pub(crate) transform: Transform,
}

/// One connected head as it is applied.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeadView {
    pub(crate) id: HeadId,
    pub(crate) identity: HeadIdentity,
    /// Width and height in millimetres; `(0, 0)` when unknown.
    pub(crate) physical_mm: (u32, u32),
    /// The modes it offers.
    pub(crate) modes: Vec<Mode>,
    /// Those of its modes its monitor prefers.
    pub(crate) preferred: Vec<Mode>,
    /// How it shows its output while it is enabled; `None`: disabled.
    pub(crate) shown: Option<Shown>,
    /// The last flip applied a variable refresh.
    pub(crate) adaptive_sync: bool,
}

impl HeadView {
    /// What it is told once.
    pub(crate) fn facts(&self) -> HeadFacts {
        let identity = &self.identity;
        let mm = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        HeadFacts {
            name: identity.connector.clone(),
            description: format!(
                "{} - {} - {}",
                identity.make, identity.model, identity.connector
            ),
            physical_size: (mm(self.physical_mm.0), mm(self.physical_mm.1)),
            make: identity.make.clone(),
            model: identity.model.clone(),
            serial_number: identity.serial.clone(),
        }
    }

    /// `mode` as the protocol tells it of this head.
    pub(crate) fn mode_facts(&self, mode: Mode) -> ModeFacts {
        ModeFacts {
            width: mode.size.w(),
            height: mode.size.h(),
            refresh_mhz: i32::try_from(mode.refresh_mhz).unwrap_or(i32::MAX),
            preferred: self.preferred.contains(&mode),
        }
    }

    /// The protocol's key of this head.
    pub(crate) fn key(&self) -> HeadKey {
        head_key(self.id)
    }
}

/// Every connected head, in the backend's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Snapshot {
    heads: Vec<HeadView>,
}

/// One change from one [`Snapshot`] to the next.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    /// The head went (its modes' and its `finished`).
    Removed(HeadId),
    /// A new head with its facts (`head`, `name`, `description`, …), disabled and without
    /// modes until told otherwise.
    Added(HeadView),
    /// The head no longer has this mode (its `finished`).
    ModeRemoved(HeadId, ModeFacts),
    /// The head has this mode too (`mode`, `size`, `refresh`, `preferred`).
    ModeAdded(HeadId, ModeFacts),
    Enabled(HeadId, bool),
    CurrentMode(HeadId, ModeFacts),
    Position(HeadId, Point<i32, GlobalLogical>),
    Transform(HeadId, Transform),
    Scale(HeadId, Scale120),
    AdaptiveSync(HeadId, bool),
}

impl Snapshot {
    /// The snapshot of `heads`.
    pub(crate) fn new(heads: Vec<HeadView>) -> Self {
        Self { heads }
    }

    /// Its heads, in the backend's order.
    pub(crate) fn heads(&self) -> &[HeadView] {
        &self.heads
    }

    /// The head of key `key`.
    fn head_of(&self, key: HeadKey) -> Option<&HeadView> {
        self.heads.iter().find(|h| h.key() == key)
    }

    /// The changes from `before` to `after`, in the protocol's order (see the module).
    pub(crate) fn diff(before: &Self, after: &Self) -> Vec<Change> {
        let same = |a: &HeadView, b: &HeadView| a.id == b.id && a.identity == b.identity;
        let mut changes: Vec<Change> = before
            .heads
            .iter()
            .filter(|was| !after.heads.iter().any(|now| same(was, now)))
            .map(|was| Change::Removed(was.id))
            .collect();
        let nothing = |now: &HeadView| HeadView {
            modes: Vec::new(),
            preferred: Vec::new(),
            shown: None,
            adaptive_sync: false,
            ..now.clone()
        };
        for now in &after.heads {
            let was = match before.heads.iter().find(|was| same(was, now)) {
                Some(was) => was.clone(),
                None => {
                    changes.push(Change::Added(now.clone()));
                    nothing(now)
                }
            };
            head_changes(&was, now, &mut changes);
        }
        changes
    }
}

/// What changed of one head from `was` to `now`.
fn head_changes(was: &HeadView, now: &HeadView, changes: &mut Vec<Change>) {
    let id = now.id;
    let told = |view: &HeadView| -> Vec<ModeFacts> {
        view.modes.iter().map(|&m| view.mode_facts(m)).collect()
    };
    let (modes_was, modes_now) = (told(was), told(now));
    for mode in modes_was.iter().filter(|m| !modes_now.contains(m)) {
        changes.push(Change::ModeRemoved(id, *mode));
    }
    for mode in modes_now.iter().filter(|m| !modes_was.contains(m)) {
        changes.push(Change::ModeAdded(id, *mode));
    }
    match (was.shown, now.shown) {
        (Some(_), None) => changes.push(Change::Enabled(id, false)),
        (None, Some(shown)) => {
            changes.push(Change::Enabled(id, true));
            changes.push(Change::CurrentMode(id, now.mode_facts(shown.mode)));
            changes.push(Change::Position(id, shown.position));
            changes.push(Change::Transform(id, shown.transform));
            changes.push(Change::Scale(id, shown.scale));
        }
        (Some(before), Some(shown)) => {
            if before.mode != shown.mode || !modes_was.contains(&now.mode_facts(shown.mode)) {
                changes.push(Change::CurrentMode(id, now.mode_facts(shown.mode)));
            }
            if before.position != shown.position {
                changes.push(Change::Position(id, shown.position));
            }
            if before.transform != shown.transform {
                changes.push(Change::Transform(id, shown.transform));
            }
            if before.scale != shown.scale {
                changes.push(Change::Scale(id, shown.scale));
            }
        }
        (None, None) => {}
    }
    if was.adaptive_sync != now.adaptive_sync {
        changes.push(Change::AdaptiveSync(id, now.adaptive_sync));
    }
}

/// The change of every head a configuration asks (`heads`, in its order), the heads being
/// `snapshot` (the one its serial told); or why it cannot be one: a head or a mode that went
/// (a client that raced a hotplug: ADR-030 decision 19 (5)), a malformed custom mode or a
/// scale nearer none kokeWM shows (m6-plan 12.9). The backend refuses what else it cannot
/// carry out (a head left out, every head off, a custom mode, …).
pub(crate) fn change_of(
    snapshot: &Snapshot,
    heads: &[AskedHead],
) -> Result<HeadsChange, HeadsChangeRefusal> {
    let mut change = HeadsChange {
        heads: Vec::with_capacity(heads.len()),
    };
    for asked in heads {
        let HeadRef::Live(key) = asked.head else {
            return Err(HeadsChangeRefusal::Heads);
        };
        let head = snapshot.head_of(key).ok_or(HeadsChangeRefusal::Heads)?;
        let wanted = match asked.wanted {
            None => HeadWanted::Disabled,
            Some(settings) => {
                let mode = settings
                    .mode
                    .map(|mode| head_mode(mode).ok_or(HeadsChangeRefusal::Mode { head: head.id }))
                    .transpose()?;
                let scale = settings
                    .scale
                    .map(|scale| {
                        HeadScale::of(scale).ok_or(HeadsChangeRefusal::Setting { head: head.id })
                    })
                    .transpose()?;
                HeadWanted::Enabled(HeadSettings {
                    mode,
                    position: settings.position.map(|(x, y)| Point::new(x, y)),
                    scale,
                    transform: settings.transform.map(|t| transform_from_smithay(t.into())),
                    adaptive_sync: settings.adaptive_sync,
                })
            }
        };
        change.heads.push((head.identity.clone(), wanted));
    }
    Ok(change)
}

/// The mode a configuration asks, as a heads change names it; `None` for a mode that went
/// or one that is not a mode.
fn head_mode(mode: AskedMode) -> Option<HeadMode> {
    match mode {
        AskedMode::Listed(facts) => Some(HeadMode::Listed(Mode {
            size: Size::new(facts.width, facts.height).ok()?,
            refresh_mhz: u32::try_from(facts.refresh_mhz).ok()?,
        })),
        AskedMode::Gone => None,
        AskedMode::Custom {
            width,
            height,
            refresh_mhz,
        } => HeadMode::custom(width, height, refresh_mhz),
    }
}

/// The protocol's key of head `id`.
pub(crate) fn head_key(id: HeadId) -> HeadKey {
    HeadKey(u64::from(id.0))
}

/// The wire's transform of `transform`.
pub(crate) fn wire_transform(
    transform: Transform,
) -> smithay::reexports::wayland_server::protocol::wl_output::Transform {
    transform_to_smithay(transform).into()
}
