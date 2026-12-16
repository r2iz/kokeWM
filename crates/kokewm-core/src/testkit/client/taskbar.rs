// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-foreign-toplevel-management as a [`TestClient`] uses it: a taskbar (waybar's
//! `wlr/taskbar`, fcitx5's per-application state) binds the manager at a version, is told
//! each toplevel through a handle, and asks things of them. Each manager is bound only when
//! asked ([`TestClient::bind_taskbar`]); what each one was told is kept in order
//! ([`TestClient::taskbar_events`]) and as of each handle's latest `done`
//! ([`TestClient::taskbar_toplevels`]). The outputs are named by their `wl_output.name`.

use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self, ZwlrForeignToplevelHandleV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self, ZwlrForeignToplevelManagerV1,
};

use super::layer::ClientLayerSurface;
use super::{BoundOutput, ClientError, ClientToplevel, Events, TestClient};

/// A manager a [`TestClient`] bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientTaskbar(usize);

/// One event a taskbar's manager or one of its handles got; a handle is named by its index
/// in the manager's handles, in the order they came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskbarEvent {
    Toplevel(usize),
    Title(usize, String),
    AppId(usize, String),
    OutputEnter(usize, String),
    OutputLeave(usize, String),
    /// The state array's values.
    State(usize, Vec<u32>),
    /// The parent's index, or null.
    Parent(usize, Option<usize>),
    Done(usize),
    Closed(usize),
    Finished,
}

/// A toplevel as a taskbar's handle told it, as of its latest `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskbarToplevel {
    pub title: String,
    pub app_id: String,
    /// The names of the outputs it entered and has not left, in the order it entered them
    /// (once for each of the client's `wl_output`s of an output).
    pub outputs: Vec<String>,
    /// The state array's values.
    pub state: Vec<u32>,
    /// The parent's index in the manager's handles.
    pub parent: Option<usize>,
    /// How many `done` events it got.
    pub dones: usize,
    /// It was closed.
    pub closed: bool,
}

/// What a taskbar asks of a toplevel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskbarRequest {
    Activate,
    Close,
    SetMinimized,
    UnsetMinimized,
    SetMaximized,
    UnsetMaximized,
    /// On the output of that `wl_output.name`, or the compositor's pick.
    SetFullscreen(Option<String>),
    UnsetFullscreen,
    /// `set_rectangle` on the surface of `on`.
    SetRectangle {
        on: RectangleOn,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
}

/// A surface of the client's a rectangle is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RectangleOn {
    Layer(ClientLayerSurface),
    Toplevel(ClientToplevel),
}

/// The manager's global, the bound managers and what they were told.
#[derive(Default)]
pub(super) struct Taskbars {
    /// The registry and the name and version of the global, once announced.
    global: Option<(WlRegistry, u32, u32)>,
    bars: Vec<Bar>,
}

struct Bar {
    manager: ZwlrForeignToplevelManagerV1,
    handles: Vec<Handle>,
    events: Vec<TaskbarEvent>,
}

struct Handle {
    object: ZwlrForeignToplevelHandleV1,
    /// As of the latest `done`, and since.
    done: TaskbarToplevel,
    pending: TaskbarToplevel,
}

impl Taskbars {
    /// The registry announced the manager's global as `name`.
    pub(super) fn announced(&mut self, registry: &WlRegistry, name: u32, version: u32) {
        self.global = Some((registry.clone(), name, version));
    }

    /// The bar and the index of `handle`.
    fn find(&self, handle: &ZwlrForeignToplevelHandleV1) -> Option<(usize, usize)> {
        self.bars.iter().enumerate().find_map(|(bar, b)| {
            b.handles
                .iter()
                .position(|h| h.object == *handle)
                .map(|index| (bar, index))
        })
    }
}

/// The name of bound output `output`, as its `wl_output.name` said.
fn output_name(outputs: &[BoundOutput], output: &WlOutput) -> String {
    outputs
        .iter()
        .find(|b| b.output == *output)
        .and_then(|b| b.name.clone())
        .unwrap_or_else(|| "?".into())
}

impl TestClient {
    /// The version of the manager's global, once announced.
    pub fn taskbar_global_version(&self) -> Option<u32> {
        self.events.taskbars.global.as_ref().map(|g| g.2)
    }

    /// Binds zwlr_foreign_toplevel_manager_v1 at `version`: the compositor then tells it
    /// every toplevel.
    pub fn bind_taskbar(&mut self, version: u32) -> Result<ClientTaskbar, ClientError> {
        let (registry, name, _) =
            self.events
                .taskbars
                .global
                .clone()
                .ok_or(ClientError::MissingGlobal(
                    "zwlr_foreign_toplevel_manager_v1",
                ))?;
        let manager = registry.bind(name, version, &self.queue.handle(), ());
        self.events.taskbars.bars.push(Bar {
            manager,
            handles: Vec::new(),
            events: Vec::new(),
        });
        Ok(ClientTaskbar(self.events.taskbars.bars.len() - 1))
    }

    /// Asks `bar`'s manager to stop (`stop`): it says so with `finished`.
    pub fn stop_taskbar(&mut self, bar: ClientTaskbar) {
        if let Some(b) = self.events.taskbars.bars.get(bar.0) {
            b.manager.stop();
        }
    }

    /// Every event `bar` and its handles got, in order.
    pub fn taskbar_events(&self, bar: ClientTaskbar) -> Vec<TaskbarEvent> {
        self.events
            .taskbars
            .bars
            .get(bar.0)
            .map_or_else(Vec::new, |b| b.events.clone())
    }

    /// Forgets the events `bar` got so far ([`Self::taskbar_events`] starts again).
    pub fn clear_taskbar_events(&mut self, bar: ClientTaskbar) {
        if let Some(b) = self.events.taskbars.bars.get_mut(bar.0) {
            b.events.clear();
        }
    }

    /// Every toplevel `bar` was told of, in the order it was, as of each one's latest `done`
    /// (closed ones too).
    pub fn taskbar_toplevels(&self, bar: ClientTaskbar) -> Vec<TaskbarToplevel> {
        self.events
            .taskbars
            .bars
            .get(bar.0)
            .map_or_else(Vec::new, |b| {
                b.handles.iter().map(|h| h.done.clone()).collect()
            })
    }

    /// Asks `request` of the `index`th toplevel `bar` was told of.
    pub fn taskbar_request(
        &mut self,
        bar: ClientTaskbar,
        index: usize,
        request: TaskbarRequest,
    ) -> Result<(), ClientError> {
        let handle = self.taskbar_handle(bar, index)?;
        match request {
            TaskbarRequest::Activate => {
                let seat = self
                    .events
                    .seat
                    .clone()
                    .ok_or(ClientError::MissingGlobal("wl_seat"))?;
                handle.activate(&seat);
            }
            TaskbarRequest::Close => handle.close(),
            TaskbarRequest::SetMinimized => handle.set_minimized(),
            TaskbarRequest::UnsetMinimized => handle.unset_minimized(),
            TaskbarRequest::SetMaximized => handle.set_maximized(),
            TaskbarRequest::UnsetMaximized => handle.unset_maximized(),
            TaskbarRequest::SetFullscreen(name) => {
                let output = match name {
                    Some(name) => Some(
                        self.events
                            .outputs
                            .iter()
                            .find(|b| b.name.as_deref() == Some(name.as_str()))
                            .ok_or(ClientError::UnknownOutput)?
                            .output
                            .clone(),
                    ),
                    None => None,
                };
                handle.set_fullscreen(output.as_ref());
            }
            TaskbarRequest::UnsetFullscreen => handle.unset_fullscreen(),
            TaskbarRequest::SetRectangle {
                on,
                x,
                y,
                width,
                height,
            } => {
                let surface = self.rectangle_surface(on)?;
                handle.set_rectangle(&surface, x, y, width, height);
            }
        }
        Ok(())
    }

    /// Destroys the handle of the `index`th toplevel `bar` was told of.
    pub fn destroy_taskbar_handle(
        &mut self,
        bar: ClientTaskbar,
        index: usize,
    ) -> Result<(), ClientError> {
        self.taskbar_handle(bar, index)?.destroy();
        Ok(())
    }

    /// Binds the `index`th output's global once more: a second `wl_output` of it, named as
    /// the first. Returns the new one's index among the client's `wl_output`s.
    pub fn bind_output_again(&mut self, index: usize) -> Result<usize, ClientError> {
        let bound = self
            .events
            .outputs
            .get(index)
            .ok_or(ClientError::UnknownOutput)?;
        let (registry, name, version) = bound.global.clone().ok_or(ClientError::UnknownOutput)?;
        let output = registry.bind(name, version.min(4), &self.queue.handle(), ());
        self.events.outputs.push(BoundOutput {
            output,
            scale: None,
            name: None,
            global: Some((registry, name, version)),
        });
        Ok(self.events.outputs.len() - 1)
    }

    /// Releases the `index`th `wl_output` (`release`, version 3 on); the others keep their
    /// indices.
    pub fn release_output(&mut self, index: usize) -> Result<(), ClientError> {
        self.events
            .outputs
            .get(index)
            .ok_or(ClientError::UnknownOutput)?
            .output
            .release();
        Ok(())
    }

    fn taskbar_handle(
        &self,
        bar: ClientTaskbar,
        index: usize,
    ) -> Result<ZwlrForeignToplevelHandleV1, ClientError> {
        self.events
            .taskbars
            .bars
            .get(bar.0)
            .and_then(|b| b.handles.get(index))
            .map(|h| h.object.clone())
            .ok_or(ClientError::UnknownToplevel)
    }

    fn rectangle_surface(&self, on: RectangleOn) -> Result<WlSurface, ClientError> {
        match on {
            RectangleOn::Layer(layer) => self
                .events
                .layers
                .wl_surface(layer)
                .cloned()
                .ok_or(ClientError::UnknownLayerSurface),
            RectangleOn::Toplevel(toplevel) => self
                .events
                .toplevel(toplevel)
                .map(|t| t.surface.clone())
                .ok_or(ClientError::UnknownToplevel),
        }
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Events {
    fn event(
        events: &mut Self,
        manager: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(bar) = events
            .taskbars
            .bars
            .iter_mut()
            .find(|b| b.manager == *manager)
        else {
            return;
        };
        match event {
            zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } => {
                bar.events.push(TaskbarEvent::Toplevel(bar.handles.len()));
                bar.handles.push(Handle {
                    object: toplevel,
                    done: TaskbarToplevel::default(),
                    pending: TaskbarToplevel::default(),
                });
            }
            zwlr_foreign_toplevel_manager_v1::Event::Finished => {
                bar.events.push(TaskbarEvent::Finished);
            }
            _ => {}
        }
    }

    event_created_child!(Events, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Events {
    fn event(
        events: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Event as E;
        let Some((bar, index)) = events.taskbars.find(handle) else {
            return;
        };
        let event = match event {
            E::Title { title } => TaskbarEvent::Title(index, title),
            E::AppId { app_id } => TaskbarEvent::AppId(index, app_id),
            E::OutputEnter { output } => {
                TaskbarEvent::OutputEnter(index, output_name(&events.outputs, &output))
            }
            E::OutputLeave { output } => {
                TaskbarEvent::OutputLeave(index, output_name(&events.outputs, &output))
            }
            E::State { state } => TaskbarEvent::State(
                index,
                state
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&v| u32::from_ne_bytes(v))
                    .collect(),
            ),
            E::Parent { parent } => {
                let parent = parent
                    .and_then(|p| events.taskbars.find(&p))
                    .map(|(_, i)| i);
                TaskbarEvent::Parent(index, parent)
            }
            E::Done => TaskbarEvent::Done(index),
            E::Closed => TaskbarEvent::Closed(index),
            _ => return,
        };
        let b = &mut events.taskbars.bars[bar];
        let h = &mut b.handles[index];
        match &event {
            TaskbarEvent::Title(_, title) => h.pending.title.clone_from(title),
            TaskbarEvent::AppId(_, app_id) => h.pending.app_id.clone_from(app_id),
            TaskbarEvent::OutputEnter(_, name) => h.pending.outputs.push(name.clone()),
            TaskbarEvent::OutputLeave(_, name) => {
                if let Some(at) = h.pending.outputs.iter().position(|o| o == name) {
                    h.pending.outputs.remove(at);
                }
            }
            TaskbarEvent::State(_, state) => h.pending.state.clone_from(state),
            TaskbarEvent::Parent(_, parent) => h.pending.parent = *parent,
            TaskbarEvent::Done(_) => {
                h.pending.dones += 1;
                h.done = h.pending.clone();
            }
            TaskbarEvent::Closed(_) => {
                h.pending.closed = true;
                h.done.closed = true;
            }
            _ => {}
        }
        b.events.push(event);
    }
}
