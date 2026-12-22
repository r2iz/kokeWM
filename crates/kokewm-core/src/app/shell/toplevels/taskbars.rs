// SPDX-License-Identifier: GPL-3.0-or-later
//! The taskbars kokeWM serves wlr-foreign-toplevel-management to (m6-plan W3, W4; 4.4,
//! 4.4a): the bound managers and their handles, told the toplevel list's changes
//! ([`State::tell_taskbars`]) as [`super::tell`] says, and the app as the protocol's
//! handler: what a taskbar asks of a toplevel goes the decision point's way
//! ([`State::taskbar_request`]), and its rectangles are kept as the squeezimize's targets
//! ([`super::rectangles`]).
//!
//! The global is for the clients that hold the toplevel_management cap (ADR-030 decision 3).
//! An `output_enter` is sent on each of the client's `wl_output`s of an output, those it binds
//! later too, and an `output_leave` only on those it was entered on and that live. What is
//! logged is ids and counts, never titles (m3-plan 3.51).

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point, Rect};
use koke_resource::census::{Census, Tracked};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource, Weak};

use super::rectangles::Rectangles;
use super::{Reach, Tell, Told, tell};
use crate::app::State;
use crate::app::census_keys::SHELL_TOPLEVEL_HANDLES;
use crate::app::client::{ClientCaps, ClientProcess};
use crate::app::outputs::Outputs;
use crate::app::policy::toplevel::TaskbarAction;
use crate::input::OutputId;
use crate::protocols::foreign_toplevel::{
    self, ForeignToplevelHandler, HandleId, HandleState, ManagerId, ToplevelHandle,
    ToplevelManager, ToplevelRequest,
};
use crate::wm::WindowId;
use crate::wm::export::{ExportId, ToplevelChange, ToplevelInfo, diff};

/// The global a taskbar binds, as its bind's line names it.
const MANAGER_GLOBAL: &str = "zwlr_foreign_toplevel_manager_v1";

/// The bound managers, their handles, and the rectangles they gave.
pub(crate) struct Taskbars {
    bars: BTreeMap<ManagerId, Bar>,
    /// The bar and toplevel of each handle that is told something.
    handles: BTreeMap<HandleId, (ManagerId, ExportId)>,
    /// Every handle object its client has not destroyed (`shell.toplevel_handles`).
    objects: BTreeMap<HandleId, Tracked>,
    rectangles: Rectangles<WindowId, HandleId, Weak<WlSurface>>,
}

/// One manager's handles; the manager, until it is gone (then it makes no new handle).
struct Bar {
    manager: Option<ToplevelManager>,
    shown: BTreeMap<ExportId, Shown>,
}

/// A Live handle, what it was told, and the `wl_output`s it was entered on.
struct Shown {
    handle: ToplevelHandle,
    told: Told,
    entered: Vec<(OutputId, WlOutput)>,
}

impl Taskbars {
    /// No taskbar yet, and the global on `display` for the clients that hold the
    /// toplevel_management cap.
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        foreign_toplevel::create_global::<State>(
            display,
            ClientCaps::filter(ClientCaps::TOPLEVEL_MANAGEMENT),
        );
        Self {
            bars: BTreeMap::new(),
            handles: BTreeMap::new(),
            objects: BTreeMap::new(),
            rectangles: Rectangles::default(),
        }
    }

    /// Makes `bar`'s handle of `toplevel` and tells it the toplevel; `false` once the bar's
    /// manager is gone.
    fn add(
        &mut self,
        bar: ManagerId,
        toplevel: &ToplevelInfo,
        display: &DisplayHandle,
        census: &Census,
        outputs_of: &dyn Fn(&ToplevelHandle, OutputId) -> Vec<WlOutput>,
    ) {
        let Some(b) = self.bars.get_mut(&bar) else {
            return;
        };
        let Some(handle) = b
            .manager
            .as_ref()
            .and_then(|m| m.new_handle::<State>(display))
        else {
            return;
        };
        self.objects
            .insert(handle.id(), census.track(SHELL_TOPLEVEL_HANDLES));
        self.handles.insert(handle.id(), (bar, toplevel.id));
        let told = Told::of(toplevel, reach(&handle));
        let parent = told
            .parent
            .and_then(|p| b.shown.get(&p))
            .map(|p| p.handle.clone());
        let mut events = tell(None, &told);
        if parent.is_none() {
            // A parent whose handle the client destroyed is not named, nor told as null.
            events.retain(|event| !matches!(event, Tell::Parent(_)));
        }
        let mut shown = Shown {
            handle,
            told,
            entered: Vec::new(),
        };
        shown.tell(events, parent.as_ref(), outputs_of);
        b.shown.insert(toplevel.id, shown);
    }

    /// Tells `bar`'s handle of `toplevel` what changed.
    fn change(
        &mut self,
        bar: ManagerId,
        toplevel: &ToplevelInfo,
        outputs_of: &dyn Fn(&ToplevelHandle, OutputId) -> Vec<WlOutput>,
    ) {
        let Some(b) = self.bars.get_mut(&bar) else {
            return;
        };
        let Some(shown) = b.shown.get(&toplevel.id) else {
            return;
        };
        let now = Told::of(toplevel, reach(&shown.handle));
        let events = tell(Some(&shown.told), &now);
        if events.is_empty() {
            return;
        }
        let parent = now
            .parent
            .and_then(|p| b.shown.get(&p))
            .map(|p| p.handle.clone());
        let shown = b.shown.get_mut(&toplevel.id).expect("shown above");
        shown.told = now;
        shown.tell(events, parent.as_ref(), outputs_of);
    }

    /// `toplevel` went: each bar's handle of it is closed (Inert) and loses its rows.
    fn remove(&mut self, toplevel: ExportId) {
        for b in self.bars.values_mut() {
            if let Some(shown) = b.shown.remove(&toplevel) {
                shown.handle.closed();
                self.handles.remove(&shown.handle.id());
                self.rectangles.forget_handle(shown.handle.id());
            }
        }
        self.bars
            .retain(|_, b| b.manager.is_some() || !b.shown.is_empty());
    }

    /// Handle `id` is destroyed: it is told nothing more.
    fn handle_gone(&mut self, id: HandleId) {
        self.objects.remove(&id);
        self.rectangles.forget_handle(id);
        let Some((bar, toplevel)) = self.handles.remove(&id) else {
            return;
        };
        if let Some(b) = self.bars.get_mut(&bar) {
            b.shown.remove(&toplevel);
            if b.manager.is_none() && b.shown.is_empty() {
                self.bars.remove(&bar);
            }
        }
    }

    /// Manager `id` is gone: it makes no new handle; its handles live on.
    fn manager_gone(&mut self, id: ManagerId) {
        if let Some(b) = self.bars.get_mut(&id) {
            b.manager = None;
            if b.shown.is_empty() {
                self.bars.remove(&id);
            }
        }
    }

    /// The managers bound and the Live handles they made, for the tests.
    #[cfg(test)]
    pub(crate) fn counts(&self) -> (usize, usize) {
        let managers = self.bars.values().filter(|b| b.manager.is_some()).count();
        (managers, self.handles.len())
    }
}

/// The `wl_output`s of output `id` of `outputs` that `handle`'s client bound.
fn client_outputs(outputs: &Outputs, handle: &ToplevelHandle, id: OutputId) -> Vec<WlOutput> {
    let (Some(client), Some(entry)) = (handle.client(), outputs.get(id)) else {
        return Vec::new();
    };
    entry.output.client_outputs(&client).collect()
}

/// What `handle` can be told, by its version.
fn reach(handle: &ToplevelHandle) -> Reach {
    Reach {
        fullscreen: handle.tells_fullscreen(),
        parent: handle.tells_parent(),
    }
}

impl Shown {
    /// Sends `events`, where the parent told is `parent` and an output is each of the
    /// client's `wl_output`s `outputs_of` gives.
    fn tell(
        &mut self,
        events: Vec<Tell>,
        parent: Option<&ToplevelHandle>,
        outputs_of: &dyn Fn(&ToplevelHandle, OutputId) -> Vec<WlOutput>,
    ) {
        for event in events {
            match event {
                Tell::Title(title) => self.handle.title(&title),
                Tell::AppId(app_id) => self.handle.app_id(&app_id),
                Tell::Enter(output) => {
                    for wl_output in outputs_of(&self.handle, output) {
                        self.handle.output_enter(&wl_output);
                        self.entered.push((output, wl_output));
                    }
                }
                Tell::Leave(output) => {
                    self.entered.retain(|(entered, wl_output)| {
                        if *entered != output {
                            return true;
                        }
                        self.handle.output_leave(wl_output);
                        false
                    });
                }
                Tell::State(state) => self.handle.state(HandleState {
                    maximized: state.maximized,
                    minimized: state.minimized,
                    activated: state.activated,
                    fullscreen: state.fullscreen,
                }),
                Tell::Parent(_) => self.handle.parent(parent),
                Tell::Done => self.handle.done(),
            }
        }
    }
}

impl State {
    /// Tells the taskbars the toplevel list's `changes` (`publish_toplevels`).
    pub(in crate::app) fn tell_taskbars(&mut self, changes: &[ToplevelChange]) {
        let bars: Vec<ManagerId> = self.taskbars.bars.keys().copied().collect();
        let known = &self.outputs;
        let outputs = |handle: &ToplevelHandle, id: OutputId| client_outputs(known, handle, id);
        for change in changes {
            match change {
                ToplevelChange::Added(toplevel) => {
                    for &bar in &bars {
                        self.taskbars
                            .add(bar, toplevel, &self.display, &self.census, &outputs);
                    }
                }
                ToplevelChange::Changed(toplevel) => {
                    for &bar in &bars {
                        self.taskbars.change(bar, toplevel, &outputs);
                    }
                }
                ToplevelChange::Removed(id) => self.taskbars.remove(*id),
            }
        }
    }

    /// A client bound `wl_output` of `output`: its Live handles of the toplevels on that
    /// output enter it (and are told `done`).
    pub(in crate::app) fn taskbar_output_bound(&mut self, output: &Output, wl_output: &WlOutput) {
        let Some(id) = self
            .outputs
            .iter()
            .find(|(_, entry)| entry.output == *output)
            .map(|(id, _)| id)
        else {
            return;
        };
        let client = wl_output.client();
        for b in self.taskbars.bars.values_mut() {
            for shown in b.shown.values_mut() {
                if shown.told.outputs.contains(&id) && shown.handle.client() == client {
                    shown.handle.output_enter(wl_output);
                    shown.entered.push((id, wl_output.clone()));
                    shown.handle.done();
                }
            }
        }
    }

    /// Where window `id`'s minimize squeezes into by the taskbars' rectangles (m6-plan W4),
    /// as the scene is now; `None`: the squeezimize's default.
    pub(in crate::app) fn taskbar_target(&self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        self.taskbars.rectangles.target(id, |surface| {
            let surface = surface.upgrade().ok()?;
            self.shown_surface_corner(&surface)
        })
    }

    /// Window `id`'s minimize or restore started: the handle that asked for it is forgotten.
    pub(in crate::app) fn taskbar_minimize_started(&mut self, id: WindowId) {
        self.taskbars.rectangles.minimize_started(id);
    }

    /// Where `surface`'s (0, 0) is on the desktop while it shows: a mapped layer surface or
    /// one of its popups, or a shown window's toplevel or popup surface.
    fn shown_surface_corner(&self, surface: &WlSurface) -> Option<Point<f64, GlobalLogical>> {
        let origin = self.surface_origin(surface)?;
        let layer = self.layer_frame(surface).is_some();
        let root = crate::app::windows::root_surface(surface);
        (!layer || self.layer_shown(&root).is_some()).then_some(origin)
    }

    /// The taskbars, for the tests.
    #[cfg(test)]
    pub(crate) fn taskbars(&self) -> &Taskbars {
        &self.taskbars
    }
}

impl ForeignToplevelHandler for State {
    // Some taskbars name the newest seat they saw; a window is activated on the user's.
    fn toplevel_activates_on(&self, seat: &WlSeat) -> bool {
        self.seat.seat.owns(seat) || self.is_agent_seat(seat)
    }

    fn toplevel_manager_bound(&mut self, manager: ToplevelManager) {
        let bar = manager.id();
        let version = manager.version();
        // S11's s11-ime tells fcitx5's bind from the others' by its process (m6-s11 2.1).
        let process = ClientProcess::of(manager.client().as_ref(), &self.display);
        self.taskbars.bars.insert(
            bar,
            Bar {
                manager: Some(manager),
                shown: BTreeMap::new(),
            },
        );
        let changes = diff(&[], self.toplevel_list.list());
        let known = &self.outputs;
        let outputs = |handle: &ToplevelHandle, id: OutputId| client_outputs(known, handle, id);
        for change in &changes {
            if let ToplevelChange::Added(toplevel) = change {
                self.taskbars
                    .add(bar, toplevel, &self.display, &self.census, &outputs);
            }
        }
        tracing::info!(
            ?bar,
            global = %MANAGER_GLOBAL,
            version,
            pid = process.pid.unwrap_or(0),
            comm = ?process.comm().unwrap_or_default(),
            toplevels = changes.len(),
            "a taskbar bound"
        );
    }

    fn toplevel_manager_gone(&mut self, id: ManagerId) {
        self.taskbars.manager_gone(id);
    }

    fn toplevel_request(&mut self, handle: HandleId, request: ToplevelRequest) {
        let Some(&(_, toplevel)) = self.taskbars.handles.get(&handle) else {
            return;
        };
        let window = self.toplevel_list.window(toplevel);
        let action = match request {
            ToplevelRequest::Activate => TaskbarAction::Activate,
            ToplevelRequest::Close => TaskbarAction::Close,
            ToplevelRequest::SetMinimized(minimized) => {
                if let Some(window) = window {
                    self.taskbars.rectangles.minimizing(window, handle);
                }
                TaskbarAction::SetMinimized(minimized)
            }
            ToplevelRequest::SetMaximized(maximized) => TaskbarAction::SetMaximized(maximized),
            ToplevelRequest::SetFullscreen { fullscreen, output } => {
                let output = output.and_then(|wl_output| {
                    let output = Output::from_resource(&wl_output)?;
                    self.outputs
                        .iter()
                        .find(|(_, entry)| entry.output == output)
                        .map(|(id, _)| id)
                });
                TaskbarAction::SetFullscreen { fullscreen, output }
            }
            ToplevelRequest::SetRectangle { surface, rect } => {
                if let Some(window) = window {
                    let hint = rect.map(|rect| (surface.downgrade(), rect));
                    self.taskbars.rectangles.set(window, handle, hint);
                }
                return;
            }
        };
        tracing::debug!(?handle, ?toplevel, ?action, "a taskbar's request");
        self.taskbar_request(toplevel, action);
    }

    fn toplevel_handle_gone(&mut self, id: HandleId) {
        self.taskbars.handle_gone(id);
    }
}
