// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-output-management-unstable-v1, version 4, as kokeWM serves it (m6-plan 3 の 18–23, 4.4,
//! 4.4a; ADR-030 decisions 1, 2, 5, 16–23). This module only speaks the protocol: its
//! objects, the events each version has, its errors and the objects' lifetimes. What the
//! heads are is told to it by the app, one change at a time ([`OutputManagement::add_head`],
//! [`OutputManagement::set_position`], …, then [`OutputManagement::done`] with the serial);
//! what clients ask of the heads is handed to the handler as one [`ConfigurationAsk`] per
//! `apply` or `test`, which the handler answers ([`OutputManagement::answer`]) when it
//! decided, in the dispatch or later.
//!
//! - A manager bound is told every head (its fixed facts, its modes, whether it is enabled
//!   and, if so, its current mode, position, transform and scale; from v4 its adaptive sync)
//!   and `done`. A version is told only the events it has: `make`, `model` and
//!   `serial_number` from v2 (and only those the head knows), `adaptive_sync` from v4. A mode
//!   object is of its head's version. `stop` is answered `finished` in the same dispatch;
//!   that manager's heads and modes are told nothing more (`done` is the manager's), while
//!   its configurations still answer.
//! - A head that goes is told: its modes' `finished`, its own `finished`, then (with the
//!   app's `done`) the manager's `done`. Its objects are inert: only `release` (from v3) is
//!   taken. A released head or mode is told nothing more, and a released mode is never named
//!   by `current_mode`.
//! - A configuration holds its serial, the heads of the time it was made, and what it asks.
//!   Enabling or disabling a head twice is `already_configured_head`; an attribute of a head
//!   set twice is `already_set` (`set_mode` and `set_custom_mode` set one attribute); a live
//!   mode of another head is `invalid_mode`, while a mode that went is taken (its `apply`
//!   or `test` is then cancelled or fails: a client that raced a hotplug is not
//!   disconnected); a custom mode without a positive size or with a negative refresh is
//!   `invalid_custom_mode`, a scale not above 0 `invalid_scale`, a transform or an adaptive
//!   sync state outside its enum `invalid_transform` and `invalid_adaptive_sync_state`. Once
//!   applied or tested, every request but `destroy` is `already_used` (a head enabled then is
//!   made inert first: every `new_id` is initialized), and its heads' requests are ignored.
//!   Destroying it destroys its heads; an answer not sent by then is never sent.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use koke_resource::census::{Census, CensusKey, Tracked};
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::{
    zwlr_output_configuration_head_v1::{self, ZwlrOutputConfigurationHeadV1},
    zwlr_output_configuration_v1::{self, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self, AdaptiveSyncState, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self, ZwlrOutputModeV1},
};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_output::Transform;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

/// The version of the global: 4 adds adaptive sync.
pub(crate) const VERSION: u32 = 4;

/// A head as the app names it to this module: a new head (one that went and came back
/// too) is added again under its key once the one before was removed.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct HeadKey(pub(crate) u64);

/// What a head is told once, as it is announced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeadFacts {
    pub(crate) name: String,
    pub(crate) description: String,
    /// In millimetres; `(0, 0)`, unknown, is not told.
    pub(crate) physical_size: (i32, i32),
    /// The next three are told from v2, each only when not empty.
    pub(crate) make: String,
    pub(crate) model: String,
    pub(crate) serial_number: String,
}

/// A mode of a head. A head's modes differ in their size or refresh.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModeFacts {
    pub(crate) width: i32,
    pub(crate) height: i32,
    /// In millihertz; 0 (no fixed refresh) is not told.
    pub(crate) refresh_mhz: i32,
    pub(crate) preferred: bool,
}

impl ModeFacts {
    /// Whether `other` is this mode (preferred or not).
    fn is(&self, other: &ModeFacts) -> bool {
        (self.width, self.height, self.refresh_mhz)
            == (other.width, other.height, other.refresh_mhz)
    }
}

/// A configuration while it lives (never reused).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ConfigurationId(u64);

/// Whether a configuration is to be applied or only tested.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum AskKind {
    Apply,
    Test,
}

/// A head a configuration names.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HeadRef {
    /// A head that is there.
    Live(HeadKey),
    /// A head object that went (`finished`): no head the app has.
    Gone,
}

/// A mode a configuration asks of a head.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum AskedMode {
    /// One of the head's modes.
    Listed(ModeFacts),
    /// A mode object that went (`finished`).
    Gone,
    /// A custom mode of a positive size and a refresh (mHz; 0: any) not below 0.
    Custom {
        width: i32,
        height: i32,
        refresh_mhz: i32,
    },
}

/// What a configuration asks of a head it enables; what it does not set stays.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct AskedSettings {
    pub(crate) mode: Option<AskedMode>,
    pub(crate) position: Option<(i32, i32)>,
    pub(crate) transform: Option<Transform>,
    /// Above 0.
    pub(crate) scale: Option<f64>,
    pub(crate) adaptive_sync: Option<bool>,
}

/// A head of a configuration: enabled with its settings, or disabled (`None`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct AskedHead {
    pub(crate) head: HeadRef,
    pub(crate) wanted: Option<AskedSettings>,
}

/// An `apply` or a `test` of a configuration, as the handler is handed it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConfigurationAsk {
    pub(crate) configuration: ConfigurationId,
    pub(crate) kind: AskKind,
    /// It was applied or tested before.
    pub(crate) used: bool,
    /// The serial it was made at (what its client had seen).
    pub(crate) made_at: u32,
    /// It enables or disables each head there was when it was made.
    pub(crate) names_every_head: bool,
    /// In the order they were enabled or disabled.
    pub(crate) heads: Vec<AskedHead>,
}

/// What a configuration is answered.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// It was used before: the `already_used` error.
    AlreadyUsed,
    /// Its client saw heads that changed since (`cancelled`).
    Cancelled,
    /// It leaves a head out: the `unconfigured_head` error.
    UnconfiguredHead,
    Succeeded,
    Failed,
}

/// The census keys this module counts its objects under.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ObjectKeys {
    pub(crate) heads: CensusKey,
    pub(crate) modes: CensusKey,
    pub(crate) configurations: CensusKey,
}

/// What the compositor does with what clients ask of the heads.
pub(crate) trait OutputManagementHandler {
    /// The protocol's state.
    fn output_management(&mut self) -> &mut OutputManagement;

    /// A client applied or tested a configuration; the handler answers it
    /// ([`OutputManagement::answer`]), now or later.
    fn configuration_asked(&mut self, ask: ConfigurationAsk);
}

/// Creates the `zwlr_output_manager_v1` global on `display`, for the clients that
/// `can_view` lets see it.
pub(crate) fn create_global<D>(
    display: &DisplayHandle,
    can_view: impl Fn(&Client) -> bool + Send + Sync + 'static,
) -> GlobalId
where
    D: GlobalDispatch<ZwlrOutputManagerV1, ManagerGlobal> + 'static,
{
    display.create_global::<D, ZwlrOutputManagerV1, _>(
        VERSION,
        ManagerGlobal {
            can_view: Box::new(can_view),
        },
    )
}

/// The global's data: who may see it.
pub(crate) struct ManagerGlobal {
    can_view: Box<dyn Fn(&Client) -> bool + Send + Sync>,
}

/// A bound manager's data.
#[derive(Debug)]
pub(crate) struct ManagerData(());

/// A head object's data.
#[derive(Debug)]
pub(crate) struct HeadData {
    key: HeadKey,
    /// Its head went (`finished`).
    gone: AtomicBool,
    _tracked: Tracked,
}

/// A mode object's data.
#[derive(Debug)]
pub(crate) struct ModeData {
    head: HeadKey,
    facts: ModeFacts,
    /// It went (`finished`).
    gone: AtomicBool,
    _tracked: Tracked,
}

/// A configuration's data.
#[derive(Debug)]
pub(crate) struct ConfigurationData {
    id: ConfigurationId,
    made_at: u32,
    /// The heads there were when it was made.
    heads_then: Vec<HeadKey>,
    /// It was applied or tested (shared with its heads, which are then inert).
    used: Arc<AtomicBool>,
    inner: Mutex<ConfigurationInner>,
    _tracked: Tracked,
}

#[derive(Debug, Default)]
struct ConfigurationInner {
    heads: Vec<Entry>,
    /// Its heads' objects, destroyed with it.
    children: Vec<ZwlrOutputConfigurationHeadV1>,
}

/// A head a configuration enabled or disabled.
#[derive(Debug)]
struct Entry {
    head: HeadRef,
    /// The head object named (told apart when its head went).
    object: ObjectId,
    /// `None`: disabled.
    settings: Option<Arc<Mutex<AskedSettings>>>,
}

/// A configuration head's data.
#[derive(Debug)]
pub(crate) struct ConfigurationHeadData {
    head: HeadRef,
    settings: Arc<Mutex<AskedSettings>>,
    /// Its configuration was used: every request is ignored.
    used: Arc<AtomicBool>,
}

/// What a head is told, as of the last change.
#[derive(Copy, Clone, Debug, PartialEq)]
struct HeadState {
    enabled: bool,
    current: Option<ModeFacts>,
    position: (i32, i32),
    transform: Transform,
    scale: f64,
    adaptive_sync: bool,
}

impl Default for HeadState {
    fn default() -> Self {
        Self {
            enabled: false,
            current: None,
            position: (0, 0),
            transform: Transform::Normal,
            scale: 1.0,
            adaptive_sync: false,
        }
    }
}

/// A head, and its objects on every manager.
#[derive(Debug)]
struct HeadRecord {
    key: HeadKey,
    facts: HeadFacts,
    modes: Vec<ModeFacts>,
    state: HeadState,
    objects: Vec<HeadObject>,
}

/// A head's object on one manager, with its modes' (by the record's modes; `None`:
/// released).
#[derive(Debug)]
struct HeadObject {
    head: ZwlrOutputHeadV1,
    manager: ObjectId,
    /// Its manager was not stopped: it is told the head's changes.
    told: bool,
    modes: Vec<Option<ZwlrOutputModeV1>>,
}

impl HeadObject {
    fn mode_of(&self, modes: &[ModeFacts], facts: &ModeFacts) -> Option<&ZwlrOutputModeV1> {
        let index = modes.iter().position(|m| m.is(facts))?;
        self.modes.get(index)?.as_ref()
    }
}

/// The protocol's state: the heads as they were told, the managers that are told, and the
/// configurations that may still be answered.
#[derive(Debug)]
pub(crate) struct OutputManagement {
    display: DisplayHandle,
    census: Census,
    keys: ObjectKeys,
    heads: Vec<HeadRecord>,
    managers: Vec<ZwlrOutputManagerV1>,
    configurations: BTreeMap<ConfigurationId, ZwlrOutputConfigurationV1>,
    next_configuration: u64,
    /// The serial of the last `done`.
    serial: u32,
}

impl OutputManagement {
    /// No head yet, at serial 0; its objects counted in `census` under `keys`.
    pub(crate) fn new(display: &DisplayHandle, census: &Census, keys: ObjectKeys) -> Self {
        Self {
            display: display.clone(),
            census: census.clone(),
            keys,
            heads: Vec::new(),
            managers: Vec::new(),
            configurations: BTreeMap::new(),
            next_configuration: 0,
            serial: 0,
        }
    }

    /// A new head `key`, disabled and without modes until told otherwise, is announced to
    /// every manager.
    pub(crate) fn add_head<D>(&mut self, key: HeadKey, facts: HeadFacts)
    where
        D: Dispatch<ZwlrOutputHeadV1, HeadData> + Dispatch<ZwlrOutputModeV1, ModeData> + 'static,
    {
        self.remove_head(key);
        let mut record = HeadRecord {
            key,
            facts,
            modes: Vec::new(),
            state: HeadState::default(),
            objects: Vec::new(),
        };
        for manager in &self.managers {
            if let Some(object) = self.announce::<D>(manager, &record) {
                record.objects.push(object);
            }
        }
        self.heads.push(record);
    }

    /// Head `key` went: its modes and it are told `finished`, and its objects are inert.
    pub(crate) fn remove_head(&mut self, key: HeadKey) {
        let Some(index) = self.heads.iter().position(|h| h.key == key) else {
            return;
        };
        let record = self.heads.remove(index);
        for object in &record.objects {
            for mode in object.modes.iter().flatten() {
                if let Some(data) = mode.data::<ModeData>() {
                    data.gone.store(true, Ordering::Relaxed);
                }
                if object.told {
                    mode.finished();
                }
            }
            if let Some(data) = object.head.data::<HeadData>() {
                data.gone.store(true, Ordering::Relaxed);
            }
            if object.told {
                object.head.finished();
            }
        }
    }

    /// Head `key` has mode `mode` too.
    pub(crate) fn add_mode<D>(&mut self, key: HeadKey, mode: ModeFacts)
    where
        D: Dispatch<ZwlrOutputModeV1, ModeData> + 'static,
    {
        let (display, census, keys) = (&self.display, &self.census, self.keys);
        let Some(record) = self.heads.iter_mut().find(|h| h.key == key) else {
            return;
        };
        if record.modes.iter().any(|m| m.is(&mode)) {
            return;
        }
        record.modes.push(mode);
        for object in &mut record.objects {
            let made = object
                .told
                .then(|| make_mode::<D>(display, census, keys, &object.head, key, mode))
                .flatten();
            object.modes.push(made);
        }
    }

    /// Head `key` no longer has mode `mode`: it is told `finished`.
    pub(crate) fn remove_mode(&mut self, key: HeadKey, mode: ModeFacts) {
        let Some(record) = self.heads.iter_mut().find(|h| h.key == key) else {
            return;
        };
        let Some(index) = record.modes.iter().position(|m| m.is(&mode)) else {
            return;
        };
        record.modes.remove(index);
        if record.state.current.is_some_and(|c| c.is(&mode)) {
            record.state.current = None;
        }
        for object in &mut record.objects {
            if index >= object.modes.len() {
                continue;
            }
            if let Some(gone) = object.modes.remove(index) {
                if let Some(data) = gone.data::<ModeData>() {
                    data.gone.store(true, Ordering::Relaxed);
                }
                if object.told {
                    gone.finished();
                }
            }
        }
    }

    /// Head `key` is enabled or not. A head enabled is then told its current mode,
    /// position, transform and scale ([`Self::set_current_mode`] and the others).
    pub(crate) fn set_enabled(&mut self, key: HeadKey, enabled: bool) {
        self.change(
            key,
            |state| state.enabled = enabled,
            |object, _, _| {
                object.head.enabled(i32::from(enabled));
            },
        );
    }

    /// Head `key` runs in `mode` (one of its modes).
    pub(crate) fn set_current_mode(&mut self, key: HeadKey, mode: ModeFacts) {
        self.change(
            key,
            |state| state.current = Some(mode),
            |object, modes, state| {
                if state.enabled
                    && let Some(current) = object.mode_of(modes, &mode)
                {
                    object.head.current_mode(current);
                }
            },
        );
    }

    /// Head `key` is at `(x, y)` (global logical coordinates).
    pub(crate) fn set_position(&mut self, key: HeadKey, x: i32, y: i32) {
        self.change(
            key,
            |state| state.position = (x, y),
            |object, _, state| {
                if state.enabled {
                    object.head.position(x, y);
                }
            },
        );
    }

    /// Head `key` shows its output so.
    pub(crate) fn set_transform(&mut self, key: HeadKey, transform: Transform) {
        self.change(
            key,
            |state| state.transform = transform,
            |object, _, state| {
                if state.enabled {
                    object.head.transform(transform);
                }
            },
        );
    }

    /// Head `key` is at scale `scale`.
    pub(crate) fn set_scale(&mut self, key: HeadKey, scale: f64) {
        self.change(
            key,
            |state| state.scale = scale,
            |object, _, state| {
                if state.enabled {
                    object.head.scale(scale);
                }
            },
        );
    }

    /// Head `key` runs at a variable refresh or not (told from v4).
    pub(crate) fn set_adaptive_sync(&mut self, key: HeadKey, on: bool) {
        self.change(
            key,
            |state| state.adaptive_sync = on,
            |object, _, _| {
                if object.head.version() >= zwlr_output_head_v1::EVT_ADAPTIVE_SYNC_SINCE {
                    object.head.adaptive_sync(adaptive_sync_state(on));
                }
            },
        );
    }

    /// The changes told since the last `done` are one: every manager is told `done(serial)`.
    pub(crate) fn done(&mut self, serial: u32) {
        self.serial = serial;
        for manager in &self.managers {
            manager.done(serial);
        }
    }

    /// Answers configuration `id`, unless it was destroyed.
    pub(crate) fn answer(&mut self, id: ConfigurationId, answer: Answer) {
        let Some(configuration) = self.configurations.get(&id) else {
            return;
        };
        match answer {
            Answer::AlreadyUsed => configuration.post_error(
                zwlr_output_configuration_v1::Error::AlreadyUsed,
                "the configuration was applied or tested already",
            ),
            Answer::UnconfiguredHead => configuration.post_error(
                zwlr_output_configuration_v1::Error::UnconfiguredHead,
                "the configuration leaves a head out",
            ),
            Answer::Cancelled => configuration.cancelled(),
            Answer::Succeeded => configuration.succeeded(),
            Answer::Failed => configuration.failed(),
        }
    }

    /// Whether configuration `id` is still there (not destroyed).
    pub(crate) fn is_live(&self, id: ConfigurationId) -> bool {
        self.configurations.contains_key(&id)
    }

    /// Changes the state of head `key` by `set`, then tells each of its objects that are
    /// told by `tell` (the object, the head's modes, its state after the change).
    fn change(
        &mut self,
        key: HeadKey,
        set: impl FnOnce(&mut HeadState),
        tell: impl Fn(&HeadObject, &[ModeFacts], &HeadState),
    ) {
        let Some(record) = self.heads.iter_mut().find(|h| h.key == key) else {
            return;
        };
        set(&mut record.state);
        for object in record.objects.iter().filter(|o| o.told) {
            tell(object, &record.modes, &record.state);
        }
    }

    /// Announces `record` on `manager`: the head object and its fixed facts, its modes, its
    /// state. `None` when the manager's client is gone.
    fn announce<D>(&self, manager: &ZwlrOutputManagerV1, record: &HeadRecord) -> Option<HeadObject>
    where
        D: Dispatch<ZwlrOutputHeadV1, HeadData> + Dispatch<ZwlrOutputModeV1, ModeData> + 'static,
    {
        let client = manager.client()?;
        let data = HeadData {
            key: record.key,
            gone: AtomicBool::new(false),
            _tracked: self.census.track(self.keys.heads),
        };
        let head = client
            .create_resource::<ZwlrOutputHeadV1, HeadData, D>(
                &self.display,
                manager.version(),
                data,
            )
            .ok()?;
        manager.head(&head);
        let facts = &record.facts;
        head.name(facts.name.clone());
        head.description(facts.description.clone());
        if facts.physical_size != (0, 0) {
            head.physical_size(facts.physical_size.0, facts.physical_size.1);
        }
        if head.version() >= zwlr_output_head_v1::EVT_MAKE_SINCE {
            for (told, event) in [
                (
                    &facts.make,
                    ZwlrOutputHeadV1::make as fn(&ZwlrOutputHeadV1, String),
                ),
                (&facts.model, ZwlrOutputHeadV1::model),
                (&facts.serial_number, ZwlrOutputHeadV1::serial_number),
            ] {
                if !told.is_empty() {
                    event(&head, told.clone());
                }
            }
        }
        let modes = record
            .modes
            .iter()
            .map(|&mode| {
                make_mode::<D>(
                    &self.display,
                    &self.census,
                    self.keys,
                    &head,
                    record.key,
                    mode,
                )
            })
            .collect();
        let object = HeadObject {
            head,
            manager: manager.id(),
            told: true,
            modes,
        };
        let state = &record.state;
        object.head.enabled(i32::from(state.enabled));
        if state.enabled {
            if let Some(current) = state
                .current
                .and_then(|current| object.mode_of(&record.modes, &current))
            {
                object.head.current_mode(current);
            }
            object.head.position(state.position.0, state.position.1);
            object.head.transform(state.transform);
            object.head.scale(state.scale);
        }
        if object.head.version() >= zwlr_output_head_v1::EVT_ADAPTIVE_SYNC_SINCE {
            object
                .head
                .adaptive_sync(adaptive_sync_state(state.adaptive_sync));
        }
        Some(object)
    }

    /// `manager` was bound: it is told every head, then `done`.
    fn bound<D>(&mut self, manager: ZwlrOutputManagerV1)
    where
        D: Dispatch<ZwlrOutputHeadV1, HeadData> + Dispatch<ZwlrOutputModeV1, ModeData> + 'static,
    {
        let objects: Vec<Option<HeadObject>> = self
            .heads
            .iter()
            .map(|record| self.announce::<D>(&manager, record))
            .collect();
        for (record, object) in self.heads.iter_mut().zip(objects) {
            record.objects.extend(object);
        }
        manager.done(self.serial);
        self.managers.push(manager);
    }

    /// `manager` stopped: it is told `finished` (and goes), and its heads and modes are
    /// told nothing more.
    fn stop(&mut self, manager: &ZwlrOutputManagerV1) {
        let id = manager.id();
        self.managers.retain(|m| m.id() != id);
        for object in self.heads.iter_mut().flat_map(|h| h.objects.iter_mut()) {
            if object.manager == id {
                object.told = false;
            }
        }
        manager.finished();
    }

    /// The manager `id` went (with its client, or after `finished`).
    fn manager_gone(&mut self, id: &ObjectId) {
        self.managers.retain(|m| m.id() != *id);
        for object in self.heads.iter_mut().flat_map(|h| h.objects.iter_mut()) {
            if object.manager == *id {
                object.told = false;
            }
        }
    }

    /// The head object `id` was released (or its client went).
    fn head_object_gone(&mut self, id: &ObjectId) {
        for record in &mut self.heads {
            record.objects.retain(|o| o.head.id() != *id);
        }
    }

    /// The mode object `id` was released (or its client went).
    fn mode_object_gone(&mut self, id: &ObjectId) {
        let slots = self
            .heads
            .iter_mut()
            .flat_map(|h| h.objects.iter_mut())
            .flat_map(|o| o.modes.iter_mut());
        for slot in slots {
            if slot.as_ref().is_some_and(|mode| mode.id() == *id) {
                *slot = None;
            }
        }
    }

    /// A new configuration's data, made at `serial`.
    fn configuration_data(&mut self, serial: u32) -> ConfigurationData {
        let id = ConfigurationId(self.next_configuration);
        self.next_configuration += 1;
        ConfigurationData {
            id,
            made_at: serial,
            heads_then: self.heads.iter().map(|h| h.key).collect(),
            used: Arc::new(AtomicBool::new(false)),
            inner: Mutex::default(),
            _tracked: self.census.track(self.keys.configurations),
        }
    }
}

/// The wire's adaptive sync state.
fn adaptive_sync_state(on: bool) -> AdaptiveSyncState {
    if on {
        AdaptiveSyncState::Enabled
    } else {
        AdaptiveSyncState::Disabled
    }
}

/// Makes the object of `mode` for `head` (of the head's version) and tells it.
fn make_mode<D>(
    display: &DisplayHandle,
    census: &Census,
    keys: ObjectKeys,
    head: &ZwlrOutputHeadV1,
    key: HeadKey,
    mode: ModeFacts,
) -> Option<ZwlrOutputModeV1>
where
    D: Dispatch<ZwlrOutputModeV1, ModeData> + 'static,
{
    let client = head.client()?;
    let data = ModeData {
        head: key,
        facts: mode,
        gone: AtomicBool::new(false),
        _tracked: census.track(keys.modes),
    };
    let object = client
        .create_resource::<ZwlrOutputModeV1, ModeData, D>(display, head.version(), data)
        .ok()?;
    head.mode(&object);
    object.size(mode.width, mode.height);
    if mode.refresh_mhz > 0 {
        object.refresh(mode.refresh_mhz);
    }
    if mode.preferred {
        object.preferred();
    }
    Some(object)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<D> GlobalDispatch2<ZwlrOutputManagerV1, D> for ManagerGlobal
where
    D: Dispatch<ZwlrOutputManagerV1, ManagerData>
        + Dispatch<ZwlrOutputHeadV1, HeadData>
        + Dispatch<ZwlrOutputModeV1, ModeData>
        + OutputManagementHandler
        + 'static,
{
    fn bind(
        &self,
        state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrOutputManagerV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        let manager = data_init.init(resource, ManagerData(()));
        state.output_management().bound::<D>(manager);
    }

    fn can_view(&self, client: &Client) -> bool {
        (self.can_view)(client)
    }
}

impl<D> Dispatch2<ZwlrOutputManagerV1, D> for ManagerData
where
    D: Dispatch<ZwlrOutputConfigurationV1, ConfigurationData> + OutputManagementHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &ZwlrOutputManagerV1,
        request: zwlr_output_manager_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zwlr_output_manager_v1::Request::CreateConfiguration { id, serial } => {
                let management = state.output_management();
                let data = management.configuration_data(serial);
                let configuration_id = data.id;
                let configuration = data_init.init(id, data);
                management
                    .configurations
                    .insert(configuration_id, configuration);
            }
            zwlr_output_manager_v1::Request::Stop => state.output_management().stop(resource),
            _ => unreachable!("zwlr_output_manager_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, resource: &ZwlrOutputManagerV1) {
        state.output_management().manager_gone(&resource.id());
    }
}

impl<D> Dispatch2<ZwlrOutputHeadV1, D> for HeadData
where
    D: OutputManagementHandler + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &ZwlrOutputHeadV1,
        request: zwlr_output_head_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            // The head object is gone once the request is handled (`destroyed`).
            zwlr_output_head_v1::Request::Release => {}
            _ => unreachable!("zwlr_output_head_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, resource: &ZwlrOutputHeadV1) {
        state.output_management().head_object_gone(&resource.id());
    }
}

impl<D> Dispatch2<ZwlrOutputModeV1, D> for ModeData
where
    D: OutputManagementHandler + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &ZwlrOutputModeV1,
        request: zwlr_output_mode_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zwlr_output_mode_v1::Request::Release => {}
            _ => unreachable!("zwlr_output_mode_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, resource: &ZwlrOutputModeV1) {
        state.output_management().mode_object_gone(&resource.id());
    }
}

impl ConfigurationData {
    /// What the configuration asks, as `kind`.
    fn ask(&self, kind: AskKind, used: bool) -> ConfigurationAsk {
        let inner = lock(&self.inner);
        let heads: Vec<AskedHead> = inner
            .heads
            .iter()
            .map(|entry| AskedHead {
                head: entry.head,
                wanted: entry.settings.as_ref().map(|settings| *lock(settings)),
            })
            .collect();
        let names_every_head = self
            .heads_then
            .iter()
            .all(|&key| heads.iter().any(|h| h.head == HeadRef::Live(key)));
        ConfigurationAsk {
            configuration: self.id,
            kind,
            used,
            made_at: self.made_at,
            names_every_head,
            heads,
        }
    }

    /// Whether `head` (of object `object`) is enabled or disabled already: by its key while
    /// it is there, by its object once it went.
    fn names(&self, head: HeadRef, object: &ObjectId) -> bool {
        lock(&self.inner).heads.iter().any(|entry| match head {
            HeadRef::Live(_) => entry.head == head,
            HeadRef::Gone => entry.object == *object,
        })
    }
}

/// The head `head` names (its key while it is there).
fn head_ref(head: &ZwlrOutputHeadV1) -> HeadRef {
    match head.data::<HeadData>() {
        Some(data) if !data.gone.load(Ordering::Relaxed) => HeadRef::Live(data.key),
        _ => HeadRef::Gone,
    }
}

impl<D> Dispatch2<ZwlrOutputConfigurationV1, D> for ConfigurationData
where
    D: Dispatch<ZwlrOutputConfigurationHeadV1, ConfigurationHeadData>
        + OutputManagementHandler
        + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &ZwlrOutputConfigurationV1,
        request: zwlr_output_configuration_v1::Request,
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        use zwlr_output_configuration_v1::{Error, Request};
        let used = self.used.load(Ordering::Relaxed);
        match request {
            Request::EnableHead { id, head } => {
                let named = head_ref(&head);
                let settings = Arc::new(Mutex::new(AskedSettings::default()));
                let child = data_init.init(
                    id,
                    ConfigurationHeadData {
                        head: named,
                        settings: Arc::clone(&settings),
                        used: Arc::clone(&self.used),
                    },
                );
                if used {
                    resource.post_error(Error::AlreadyUsed, "the configuration was used");
                    return;
                }
                if self.names(named, &head.id()) {
                    resource.post_error(Error::AlreadyConfiguredHead, "the head is configured");
                    return;
                }
                let mut inner = lock(&self.inner);
                inner.heads.push(Entry {
                    head: named,
                    object: head.id(),
                    settings: Some(settings),
                });
                inner.children.push(child);
            }
            Request::DisableHead { head } => {
                if used {
                    resource.post_error(Error::AlreadyUsed, "the configuration was used");
                    return;
                }
                let named = head_ref(&head);
                if self.names(named, &head.id()) {
                    resource.post_error(Error::AlreadyConfiguredHead, "the head is configured");
                    return;
                }
                lock(&self.inner).heads.push(Entry {
                    head: named,
                    object: head.id(),
                    settings: None,
                });
            }
            Request::Apply => {
                self.used.store(true, Ordering::Relaxed);
                state.configuration_asked(self.ask(AskKind::Apply, used));
            }
            Request::Test => {
                self.used.store(true, Ordering::Relaxed);
                state.configuration_asked(self.ask(AskKind::Test, used));
            }
            Request::Destroy => {
                let children = std::mem::take(&mut lock(&self.inner).children);
                for child in children {
                    if child.is_alive() {
                        let _ = handle.backend_handle().destroy_object::<D>(&child.id());
                    }
                }
            }
            _ => unreachable!("zwlr_output_configuration_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &ZwlrOutputConfigurationV1) {
        state.output_management().configurations.remove(&self.id);
    }
}

impl<D> Dispatch2<ZwlrOutputConfigurationHeadV1, D> for ConfigurationHeadData
where
    D: OutputManagementHandler + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        resource: &ZwlrOutputConfigurationHeadV1,
        request: zwlr_output_configuration_head_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        use zwlr_output_configuration_head_v1::{Error, Request};
        if self.used.load(Ordering::Relaxed) {
            return;
        }
        let mut settings = lock(&self.settings);
        let refused = |error: Error, why: &str| {
            resource.post_error(error, why.to_owned());
        };
        macro_rules! once {
            ($field:ident, $value:expr) => {{
                if settings.$field.is_some() {
                    refused(Error::AlreadySet, "the property is set already");
                } else {
                    settings.$field = Some($value);
                }
            }};
        }
        match request {
            Request::SetMode { mode } => {
                let Some(asked) = self.mode_of(&mode) else {
                    refused(Error::InvalidMode, "the mode is not the head's");
                    return;
                };
                once!(mode, asked);
            }
            Request::SetCustomMode {
                width,
                height,
                refresh,
            } => {
                if settings.mode.is_some() {
                    refused(Error::AlreadySet, "the mode is set already");
                    return;
                }
                if width <= 0 || height <= 0 || refresh < 0 {
                    refused(Error::InvalidCustomMode, "the custom mode is malformed");
                    return;
                }
                settings.mode = Some(AskedMode::Custom {
                    width,
                    height,
                    refresh_mhz: refresh,
                });
            }
            Request::SetPosition { x, y } => once!(position, (x, y)),
            Request::SetTransform { transform } => {
                let WEnum::Value(transform) = transform else {
                    refused(Error::InvalidTransform, "no such transform");
                    return;
                };
                once!(transform, transform);
            }
            Request::SetScale { scale } => {
                if scale.is_nan() || scale <= 0.0 {
                    refused(Error::InvalidScale, "the scale is not above 0");
                    return;
                }
                once!(scale, scale);
            }
            Request::SetAdaptiveSync { state } => {
                let on = match state {
                    WEnum::Value(AdaptiveSyncState::Enabled) => true,
                    WEnum::Value(AdaptiveSyncState::Disabled) => false,
                    _ => {
                        refused(
                            Error::InvalidAdaptiveSyncState,
                            "no such adaptive sync state",
                        );
                        return;
                    }
                };
                once!(adaptive_sync, on);
            }
            _ => unreachable!("zwlr_output_configuration_head_v1 has no other request"),
        }
    }
}

impl ConfigurationHeadData {
    /// What `set_mode(mode)` asks of this head: the mode, or one that went; `None` for a
    /// mode of another head that is there (`invalid_mode`).
    fn mode_of(&self, mode: &ZwlrOutputModeV1) -> Option<AskedMode> {
        let data = mode.data::<ModeData>()?;
        if data.gone.load(Ordering::Relaxed) {
            return Some(AskedMode::Gone);
        }
        (self.head == HeadRef::Live(data.head)).then_some(AskedMode::Listed(data.facts))
    }
}
