// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-output-management as a [`TestClient`] uses it (m6-plan 4.4, 4.4a): wlr-randr, kanshi
//! or wdisplays bind the manager (at a version of their own), read the heads and their modes
//! up to each `done`, and make configurations that enable or disable each head, set its
//! mode, position, transform, scale and adaptive sync, and apply or test them. The manager
//! is bound only when asked, as many times as asked; every event is recorded in the order it
//! came ([`TestClient::output_management_events`]), and the heads are read as of each
//! manager's last `done` ([`TestClient::told_heads`]). Requests a client should not send (a
//! transform or an adaptive sync state outside its enum) are sent raw.

use std::os::fd::RawFd;

use wayland_client::backend::ObjectId;
use wayland_client::backend::protocol::{Argument, Message};
use wayland_client::protocol::wl_output::Transform;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, event_created_child};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1::{self, ZwlrOutputConfigurationHeadV1},
    zwlr_output_configuration_v1::{self, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self, ZwlrOutputModeV1},
};

use super::{ClientError, Events, TestClient};

/// A bound `zwlr_output_manager_v1`, in the order they were bound.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientOutputManager(pub usize);

/// A head object a manager announced, in the order of all managers' announcements.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientHead(pub usize);

/// A mode object a head announced, in the order of all heads' announcements.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientMode(pub usize);

/// A configuration, in the order they were made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientConfiguration(pub usize);

/// A head a configuration enabled, in the order they were enabled.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientConfigurationHead(pub usize);

/// An event of output management, as it came.
#[derive(Clone, Debug, PartialEq)]
pub enum OutputManagementEvent {
    Head(ClientOutputManager, ClientHead),
    Done(ClientOutputManager, u32),
    ManagerFinished(ClientOutputManager),
    Name(ClientHead, String),
    Description(ClientHead, String),
    PhysicalSize(ClientHead, i32, i32),
    Mode(ClientHead, ClientMode),
    Enabled(ClientHead, bool),
    CurrentMode(ClientHead, ClientMode),
    Position(ClientHead, i32, i32),
    Transform(ClientHead, u32),
    Scale(ClientHead, f64),
    HeadFinished(ClientHead),
    Make(ClientHead, String),
    Model(ClientHead, String),
    SerialNumber(ClientHead, String),
    AdaptiveSync(ClientHead, bool),
    Size(ClientMode, i32, i32),
    Refresh(ClientMode, i32),
    Preferred(ClientMode),
    ModeFinished(ClientMode),
    Succeeded(ClientConfiguration),
    Failed(ClientConfiguration),
    Cancelled(ClientConfiguration),
}

/// A mode as a head told it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToldMode {
    pub width: i32,
    pub height: i32,
    /// `None`: not told (no fixed refresh).
    pub refresh_mhz: Option<i32>,
    pub preferred: bool,
    pub finished: bool,
}

/// A head as a manager told it, as of the manager's last `done`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToldHead {
    pub head: Option<ClientHead>,
    pub name: String,
    pub description: String,
    pub physical_size: Option<(i32, i32)>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub serial_number: Option<String>,
    pub modes: Vec<ClientMode>,
    pub enabled: bool,
    pub current_mode: Option<ClientMode>,
    pub position: Option<(i32, i32)>,
    pub transform: Option<u32>,
    pub scale: Option<f64>,
    pub adaptive_sync: Option<bool>,
    pub finished: bool,
}

/// The objects of output management and what they told.
#[derive(Default)]
pub(super) struct OutputManagementObjects {
    /// The registry, the name and the version of the global, once announced.
    global: Option<(WlRegistry, u32, u32)>,
    managers: Vec<ZwlrOutputManagerV1>,
    heads: Vec<ZwlrOutputHeadV1>,
    modes: Vec<ZwlrOutputModeV1>,
    configurations: Vec<ZwlrOutputConfigurationV1>,
    configuration_heads: Vec<ZwlrOutputConfigurationHeadV1>,
    events: Vec<OutputManagementEvent>,
}

impl OutputManagementObjects {
    /// The registry announced the manager's global as `name` at `version`.
    pub(super) fn announced(&mut self, registry: &WlRegistry, name: u32, version: u32) {
        self.global = Some((registry.clone(), name, version));
    }

    fn head_of(&self, head: &ZwlrOutputHeadV1) -> Option<ClientHead> {
        self.heads.iter().position(|h| h == head).map(ClientHead)
    }

    fn mode_of(&self, mode: &ZwlrOutputModeV1) -> Option<ClientMode> {
        self.modes.iter().position(|m| m == mode).map(ClientMode)
    }
}

/// The user data of a manager: its index.
struct ManagerKey(usize);

/// Sends request `opcode` of `proxy` with `args` as they are, whatever the enums allow.
fn send_raw(proxy: &impl Proxy, opcode: u16, args: Vec<Argument<ObjectId, RawFd>>) {
    let message = Message {
        sender_id: proxy.id(),
        opcode,
        args: args.into(),
    };
    if let Some(backend) = proxy.backend().upgrade() {
        // An error here is a dead connection, which the next round trip reports.
        let _ = backend.send_request(message, None, None);
    }
}

impl TestClient {
    /// The version of the output manager's global, if the compositor announced it.
    pub fn output_manager_version(&self) -> Option<u32> {
        self.events
            .output_management
            .global
            .as_ref()
            .map(|&(_, _, version)| version)
    }

    /// Binds zwlr_output_manager_v1 at `version`: it then tells every head and `done`.
    pub fn bind_output_manager(
        &mut self,
        version: u32,
    ) -> Result<ClientOutputManager, ClientError> {
        let objects = &mut self.events.output_management;
        let (registry, name, _) = objects
            .global
            .clone()
            .ok_or(ClientError::MissingGlobal("zwlr_output_manager_v1"))?;
        let key = objects.managers.len();
        let manager = registry.bind(name, version, &self.queue.handle(), ManagerKey(key));
        objects.managers.push(manager);
        Ok(ClientOutputManager(key))
    }

    /// Asks `manager` to stop (`stop`); it says when it did (`finished`).
    pub fn stop_output_manager(&mut self, manager: ClientOutputManager) {
        if let Some(m) = self.events.output_management.managers.get(manager.0) {
            m.stop();
        }
    }

    /// Releases `head` (v3).
    pub fn release_output_head(&mut self, head: ClientHead) {
        if let Some(h) = self.events.output_management.heads.get(head.0) {
            h.release();
        }
    }

    /// Releases `mode` (v3).
    pub fn release_output_mode(&mut self, mode: ClientMode) {
        if let Some(m) = self.events.output_management.modes.get(mode.0) {
            m.release();
        }
    }

    /// Makes a configuration of `manager` at `serial`.
    pub fn create_output_configuration(
        &mut self,
        manager: ClientOutputManager,
        serial: u32,
    ) -> ClientConfiguration {
        let objects = &mut self.events.output_management;
        let key = objects.configurations.len();
        let made =
            objects.managers[manager.0].create_configuration(serial, &self.queue.handle(), key);
        objects.configurations.push(made);
        ClientConfiguration(key)
    }

    /// Enables `head` in `configuration`.
    pub fn enable_output_head(
        &mut self,
        configuration: ClientConfiguration,
        head: ClientHead,
    ) -> ClientConfigurationHead {
        let objects = &mut self.events.output_management;
        let key = objects.configuration_heads.len();
        let made = objects.configurations[configuration.0].enable_head(
            &objects.heads[head.0],
            &self.queue.handle(),
            (),
        );
        objects.configuration_heads.push(made);
        ClientConfigurationHead(key)
    }

    /// Disables `head` in `configuration`.
    pub fn disable_output_head(&mut self, configuration: ClientConfiguration, head: ClientHead) {
        let objects = &self.events.output_management;
        objects.configurations[configuration.0].disable_head(&objects.heads[head.0]);
    }

    /// Applies `configuration`.
    pub fn apply_output_configuration(&mut self, configuration: ClientConfiguration) {
        self.events.output_management.configurations[configuration.0].apply();
    }

    /// Tests `configuration`.
    pub fn test_output_configuration(&mut self, configuration: ClientConfiguration) {
        self.events.output_management.configurations[configuration.0].test();
    }

    /// Destroys `configuration` (and its heads).
    pub fn destroy_output_configuration(&mut self, configuration: ClientConfiguration) {
        self.events.output_management.configurations[configuration.0].destroy();
    }

    /// Asks `mode` of the head `head` configures.
    pub fn set_output_head_mode(&mut self, head: ClientConfigurationHead, mode: ClientMode) {
        let objects = &self.events.output_management;
        objects.configuration_heads[head.0].set_mode(&objects.modes[mode.0]);
    }

    /// Asks a custom mode of the head `head` configures.
    pub fn set_output_head_custom_mode(
        &mut self,
        head: ClientConfigurationHead,
        width: i32,
        height: i32,
        refresh_mhz: i32,
    ) {
        self.events.output_management.configuration_heads[head.0].set_custom_mode(
            width,
            height,
            refresh_mhz,
        );
    }

    /// Asks the head `head` configures at `(x, y)`.
    pub fn set_output_head_position(&mut self, head: ClientConfigurationHead, x: i32, y: i32) {
        self.events.output_management.configuration_heads[head.0].set_position(x, y);
    }

    /// Asks transform `value` (wl_output's, sent as it is) of the head `head` configures.
    pub fn set_output_head_transform(&mut self, head: ClientConfigurationHead, value: u32) {
        let proxy = &self.events.output_management.configuration_heads[head.0];
        match Transform::try_from(value) {
            Ok(transform) => proxy.set_transform(transform),
            Err(()) => send_raw(
                proxy,
                zwlr_output_configuration_head_v1::REQ_SET_TRANSFORM_OPCODE,
                vec![Argument::Int(value as i32)],
            ),
        }
    }

    /// Asks scale `scale` of the head `head` configures.
    pub fn set_output_head_scale(&mut self, head: ClientConfigurationHead, scale: f64) {
        self.events.output_management.configuration_heads[head.0].set_scale(scale);
    }

    /// Asks adaptive sync state `value` (sent as it is) of the head `head` configures (v4).
    pub fn set_output_head_adaptive_sync(&mut self, head: ClientConfigurationHead, value: u32) {
        let proxy = &self.events.output_management.configuration_heads[head.0];
        send_raw(
            proxy,
            zwlr_output_configuration_head_v1::REQ_SET_ADAPTIVE_SYNC_OPCODE,
            vec![Argument::Uint(value)],
        );
    }

    /// Every event of output management, in the order they came.
    pub fn output_management_events(&self) -> &[OutputManagementEvent] {
        &self.events.output_management.events
    }

    /// The serial of `manager`'s last `done`.
    pub fn output_serial(&self, manager: ClientOutputManager) -> Option<u32> {
        self.output_management_events()
            .iter()
            .rev()
            .find_map(|e| match *e {
                OutputManagementEvent::Done(m, serial) if m == manager => Some(serial),
                _ => None,
            })
    }

    /// What `configuration` was answered (`succeeded`, `failed`, `cancelled`), in order.
    pub fn configuration_answers(
        &self,
        configuration: ClientConfiguration,
    ) -> Vec<OutputManagementEvent> {
        self.output_management_events()
            .iter()
            .filter(|e| match e {
                OutputManagementEvent::Succeeded(c)
                | OutputManagementEvent::Failed(c)
                | OutputManagementEvent::Cancelled(c) => *c == configuration,
                _ => false,
            })
            .cloned()
            .collect()
    }

    /// The heads `manager` told, as of its last `done`, in the order it announced them
    /// (finished ones too).
    pub fn told_heads(&self, manager: ClientOutputManager) -> Vec<ToldHead> {
        let events = self.output_management_events();
        let last_done = events
            .iter()
            .rposition(|e| matches!(e, OutputManagementEvent::Done(m, _) if *m == manager));
        let Some(last_done) = last_done else {
            return Vec::new();
        };
        let mut heads: Vec<ToldHead> = Vec::new();
        for event in &events[..last_done] {
            use OutputManagementEvent as E;
            fn head_of(heads: &mut [ToldHead], head: ClientHead) -> Option<&mut ToldHead> {
                heads.iter_mut().find(|h| h.head == Some(head))
            }
            match event {
                E::Head(m, head) if *m == manager => heads.push(ToldHead {
                    head: Some(*head),
                    ..ToldHead::default()
                }),
                E::Name(h, name) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.name.clone_from(name);
                    }
                }
                E::Description(h, d) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.description.clone_from(d);
                    }
                }
                E::PhysicalSize(h, w, ht) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.physical_size = Some((*w, *ht));
                    }
                }
                E::Make(h, s) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.make = Some(s.clone());
                    }
                }
                E::Model(h, s) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.model = Some(s.clone());
                    }
                }
                E::SerialNumber(h, s) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.serial_number = Some(s.clone());
                    }
                }
                E::Mode(h, mode) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.modes.push(*mode);
                    }
                }
                E::Enabled(h, on) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.enabled = *on;
                    }
                }
                E::CurrentMode(h, mode) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.current_mode = Some(*mode);
                    }
                }
                E::Position(h, x, y) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.position = Some((*x, *y));
                    }
                }
                E::Transform(h, v) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.transform = Some(*v);
                    }
                }
                E::Scale(h, s) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.scale = Some(*s);
                    }
                }
                E::AdaptiveSync(h, on) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.adaptive_sync = Some(*on);
                    }
                }
                E::HeadFinished(h) => {
                    if let Some(t) = head_of(&mut heads, *h) {
                        t.finished = true;
                    }
                }
                _ => {}
            }
        }
        heads
    }

    /// `mode` as its head told it, up to now.
    pub fn told_mode(&self, mode: ClientMode) -> ToldMode {
        let mut told = ToldMode::default();
        for event in self.output_management_events() {
            match *event {
                OutputManagementEvent::Size(m, w, h) if m == mode => {
                    told.width = w;
                    told.height = h;
                }
                OutputManagementEvent::Refresh(m, r) if m == mode => told.refresh_mhz = Some(r),
                OutputManagementEvent::Preferred(m) if m == mode => told.preferred = true,
                OutputManagementEvent::ModeFinished(m) if m == mode => told.finished = true,
                _ => {}
            }
        }
        told
    }
}

impl Dispatch<ZwlrOutputManagerV1, ManagerKey> for Events {
    fn event(
        events: &mut Self,
        _: &ZwlrOutputManagerV1,
        event: zwlr_output_manager_v1::Event,
        key: &ManagerKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let objects = &mut events.output_management;
        let manager = ClientOutputManager(key.0);
        let told = match event {
            zwlr_output_manager_v1::Event::Head { head } => {
                objects.heads.push(head);
                OutputManagementEvent::Head(manager, ClientHead(objects.heads.len() - 1))
            }
            zwlr_output_manager_v1::Event::Done { serial } => {
                OutputManagementEvent::Done(manager, serial)
            }
            zwlr_output_manager_v1::Event::Finished => {
                OutputManagementEvent::ManagerFinished(manager)
            }
            _ => return,
        };
        objects.events.push(told);
    }

    event_created_child!(Events, ZwlrOutputManagerV1, [
        zwlr_output_manager_v1::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for Events {
    fn event(
        events: &mut Self,
        proxy: &ZwlrOutputHeadV1,
        event: zwlr_output_head_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use OutputManagementEvent as E;
        let objects = &mut events.output_management;
        let Some(head) = objects.head_of(proxy) else {
            return;
        };
        let told = match event {
            zwlr_output_head_v1::Event::Name { name } => E::Name(head, name),
            zwlr_output_head_v1::Event::Description { description } => {
                E::Description(head, description)
            }
            zwlr_output_head_v1::Event::PhysicalSize { width, height } => {
                E::PhysicalSize(head, width, height)
            }
            zwlr_output_head_v1::Event::Mode { mode } => {
                objects.modes.push(mode);
                E::Mode(head, ClientMode(objects.modes.len() - 1))
            }
            zwlr_output_head_v1::Event::Enabled { enabled } => E::Enabled(head, enabled != 0),
            zwlr_output_head_v1::Event::CurrentMode { mode } => {
                let Some(mode) = objects.mode_of(&mode) else {
                    return;
                };
                E::CurrentMode(head, mode)
            }
            zwlr_output_head_v1::Event::Position { x, y } => E::Position(head, x, y),
            zwlr_output_head_v1::Event::Transform { transform } => E::Transform(
                head,
                match transform {
                    WEnum::Value(t) => t.into(),
                    WEnum::Unknown(v) => v,
                },
            ),
            zwlr_output_head_v1::Event::Scale { scale } => E::Scale(head, scale),
            zwlr_output_head_v1::Event::Finished => E::HeadFinished(head),
            zwlr_output_head_v1::Event::Make { make } => E::Make(head, make),
            zwlr_output_head_v1::Event::Model { model } => E::Model(head, model),
            zwlr_output_head_v1::Event::SerialNumber { serial_number } => {
                E::SerialNumber(head, serial_number)
            }
            zwlr_output_head_v1::Event::AdaptiveSync { state } => E::AdaptiveSync(
                head,
                state == WEnum::Value(zwlr_output_head_v1::AdaptiveSyncState::Enabled),
            ),
            _ => return,
        };
        objects.events.push(told);
    }

    event_created_child!(Events, ZwlrOutputHeadV1, [
        zwlr_output_head_v1::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for Events {
    fn event(
        events: &mut Self,
        proxy: &ZwlrOutputModeV1,
        event: zwlr_output_mode_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use OutputManagementEvent as E;
        let objects = &mut events.output_management;
        let Some(mode) = objects.mode_of(proxy) else {
            return;
        };
        let told = match event {
            zwlr_output_mode_v1::Event::Size { width, height } => E::Size(mode, width, height),
            zwlr_output_mode_v1::Event::Refresh { refresh } => E::Refresh(mode, refresh),
            zwlr_output_mode_v1::Event::Preferred => E::Preferred(mode),
            zwlr_output_mode_v1::Event::Finished => E::ModeFinished(mode),
            _ => return,
        };
        objects.events.push(told);
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZwlrOutputConfigurationV1,
        event: zwlr_output_configuration_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let configuration = ClientConfiguration(*key);
        let told = match event {
            zwlr_output_configuration_v1::Event::Succeeded => {
                OutputManagementEvent::Succeeded(configuration)
            }
            zwlr_output_configuration_v1::Event::Failed => {
                OutputManagementEvent::Failed(configuration)
            }
            zwlr_output_configuration_v1::Event::Cancelled => {
                OutputManagementEvent::Cancelled(configuration)
            }
            _ => return,
        };
        events.output_management.events.push(told);
    }
}

impl Dispatch<ZwlrOutputConfigurationHeadV1, ()> for Events {
    fn event(
        _: &mut Self,
        _: &ZwlrOutputConfigurationHeadV1,
        _: zwlr_output_configuration_head_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
