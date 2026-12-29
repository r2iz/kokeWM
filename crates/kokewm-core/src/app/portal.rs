// SPDX-License-Identifier: GPL-3.0-or-later
//! The compositor's side of the D-Bus faces (m3-plan 4.1 `core/app/portal`, 4.4; ADR-024):
//! whether and where they are published (the configuration, the session and the bus
//! addresses the app was given), the answers to koke-dbus's questions from the outputs
//! table and the toplevel list (`wm::export`, the list ext-foreign-toplevel-list shows), the
//! connections of the portal's dialogs (ServiceChannel), the screenshots (`app::screenshot`),
//! the programs that hold the idleness back (`app::idle`), the applications' global
//! shortcuts (`app::global_shortcuts`), and the notices of the outputs'
//! and the windows' changes. koke-dbus owns D-Bus on its own thread; its questions reach the
//! main loop as [`PortalMessage`]s and are answered there without waiting. The same thread
//! watches logind when asked (`app::sleep`, `app::locker`).
//!
//! The buses are the ones the environment names. The one exception is the system bus of a
//! session on the machine's own seat, which login managers leave unnamed: it is at its
//! standard address then ([`system_bus`]). Nested, headless and test sessions reach the
//! system bus only where the environment names one.

use std::ffi::{OsStr, OsString};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::Mutex;

use koke_dbus::logind::SleepEvent;
use koke_dbus::mutter::{
    CaptureRequest, CastId, CastRequest, CastStarted, ClipboardRequest, ClipboardUser,
    DisplayState, LogicalMonitor, Monitor, MonitorId, MonitorMode, MutterBackend, MutterHandle,
    PickId, PickRequest, PickResult, RemoteRequest, ShotRequest, ShotResult, Transform,
    WindowEntry,
};
use koke_dbus::{Answer, BusAddress, DbusConfig, DbusEvent, Face, Faces, Reply};
use koke_geom::Transform as GeomTransform;
use smithay::reexports::wayland_server::Resource;

use super::State;
use super::client::{ClientCaps, sandbox_of};
use super::env_import::SessionKind;
use super::global_shortcuts::ShortcutsQuery;
use super::outputs::{OutputEntry, Outputs};
use super::screencast::switchable;
use crate::config::PortalConfig;
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;

/// The variable that names the session bus to the app.
pub(crate) const SESSION_BUS_ENV: &str = "DBUS_SESSION_BUS_ADDRESS";
/// The variable that names the system bus to the app.
pub(crate) const SYSTEM_BUS_ENV: &str = "DBUS_SYSTEM_BUS_ADDRESS";
/// Where the system bus is on a machine whose environment does not name it.
const STANDARD_SYSTEM_BUS: &str = "unix:path=/run/dbus/system_bus_socket";

/// What the D-Bus thread sends the main loop.
#[derive(Debug)]
pub(crate) enum PortalMessage {
    /// A question to answer from the compositor's tables.
    Query(PortalQuery),
    /// What became of the faces.
    Event(DbusEvent),
    /// logind announced a sleep, or the wake (`app::sleep`).
    Sleep(SleepEvent),
}

/// A question of the faces, or what they tell.
#[derive(Debug)]
pub(crate) enum PortalQuery {
    /// The monitors and their layout.
    DisplayState(Answer<DisplayState>),
    /// The windows other programs are shown.
    Windows(Answer<Vec<WindowEntry>>),
    /// A new connection for the portal's dialogs.
    ServiceConnection(Answer<OwnedFd>),
    /// Whether a cast may have a monitor made for it.
    RecordVirtual(Answer<()>),
    /// A screen cast to start (`app::screencast`).
    StartCast(CastRequest, Answer<CastStarted>),
    /// A screen cast to stop.
    StopCast(CastId),
    /// A screenshot into a new file.
    Screenshot(ShotRequest, Answer<ShotResult>),
    /// A pick on kokeWM's own UI (`app::screenshot`'s operation).
    Pick(PickRequest, Answer<PickResult>),
    /// The caller of a pick went.
    PickAbandoned(PickId),
    /// Programs hold the idleness back over D-Bus with so many cookies now (0: none does).
    IdleHolds(usize),
    /// Of the applications' global shortcuts (`app::global_shortcuts`).
    Shortcuts(ShortcutsQuery),
    /// What a remote desktop session asks (`app::remote_desktop`).
    RemoteDesktop(RemoteRequest),
    /// What an input capture session asks (`app::input_capture`).
    InputCapture(CaptureRequest),
    /// What a session does with the clipboard (`app::session_clipboard`).
    Clipboard(ClipboardUser, ClipboardRequest),
}

/// The bus addresses the app was given (its environment's), unread.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BusAddresses<'a> {
    /// `DBUS_SESSION_BUS_ADDRESS`.
    pub(crate) session: Option<&'a OsStr>,
    /// `DBUS_SYSTEM_BUS_ADDRESS`.
    pub(crate) system: Option<&'a OsStr>,
}

/// The faces' questions, sent to the main loop's channel.
pub(crate) struct PortalBackend {
    // calloop's sender is Send but not Sync; the faces ask from the D-Bus thread only.
    sender: Mutex<calloop::channel::Sender<PortalMessage>>,
}

impl PortalBackend {
    /// Sends the questions to `sender`.
    pub(crate) fn new(sender: calloop::channel::Sender<PortalMessage>) -> Self {
        Self {
            sender: Mutex::new(sender),
        }
    }

    /// Sends `query`; a loop that is gone drops it, which fails the call at once.
    pub(super) fn ask(&self, query: PortalQuery) {
        let sender = self.sender.lock().unwrap_or_else(|e| e.into_inner());
        let _ = sender.send(PortalMessage::Query(query));
    }
}

impl MutterBackend for PortalBackend {
    fn display_state(&self) -> Reply<DisplayState> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::DisplayState(answer));
        reply
    }

    fn windows(&self) -> Reply<Vec<WindowEntry>> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::Windows(answer));
        reply
    }

    fn open_service_connection(&self) -> Reply<OwnedFd> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::ServiceConnection(answer));
        reply
    }

    fn record_virtual(&self) -> Reply<()> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::RecordVirtual(answer));
        reply
    }

    fn start_cast(&self, request: CastRequest) -> Reply<CastStarted> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::StartCast(request, answer));
        reply
    }

    fn stop_cast(&self, id: CastId) {
        self.ask(PortalQuery::StopCast(id));
    }

    fn screenshot(&self, request: ShotRequest) -> Reply<ShotResult> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::Screenshot(request, answer));
        reply
    }

    fn pick(&self, request: PickRequest) -> Reply<PickResult> {
        let (answer, reply) = Reply::channel();
        self.ask(PortalQuery::Pick(request, answer));
        reply
    }

    fn pick_abandoned(&self, id: PickId) {
        self.ask(PortalQuery::PickAbandoned(id));
    }

    fn idle_holds(&self, holds: usize) {
        self.ask(PortalQuery::IdleHolds(holds));
    }

    fn remote_desktop(&self, request: RemoteRequest) {
        self.ask(PortalQuery::RemoteDesktop(request));
    }

    fn input_capture(&self, request: CaptureRequest) {
        self.ask(PortalQuery::InputCapture(request));
    }

    fn clipboard(&self, user: ClipboardUser, request: ClipboardRequest) {
        self.ask(PortalQuery::Clipboard(user, request));
    }
}

/// The system bus's address, unread: the one the environment names (`named`), else, for a
/// session on the machine's own seat (`on_seat`), the standard one. An address that is named
/// is taken as it is, also an empty or unusable one: it says not to use the standard bus.
pub(crate) fn system_bus(named: Option<OsString>, on_seat: bool) -> Option<OsString> {
    named.or_else(|| on_seat.then(|| STANDARD_SYSTEM_BUS.into()))
}

/// What koke-dbus is to do, or `None` when nothing: the Mutter faces when `[portal] mutter`
/// says so, else when kokeWM runs its own session (on in a TTY session, off nested: m3-plan
/// 3 の 17), on the session bus, ScreenCast only when `casts` are served (a PipeWire was
/// named: m3-plan 3 の 47); and logind's delay inhibitor when `logind` (`[power] logind`)
/// says so, else likewise in kokeWM's own session, on the system bus (m3-plan R3), where the
/// session's lock is followed too, but not nested: the login session around a nested kokeWM
/// is its host's, whose lock is not kokeWM's.
/// The buses are those `addresses` name (the app's environment; m3-plan 3 の 47): an
/// address that is not one unix socket path is not used (a WARN); without one, koke-dbus
/// does nothing on that bus (it WARNs).
pub(crate) fn dbus_config(
    portal: &PortalConfig,
    logind: Option<bool>,
    session: SessionKind,
    addresses: BusAddresses<'_>,
    casts: bool,
) -> Option<DbusConfig> {
    let own = session == SessionKind::Own;
    let faces = portal.mutter.unwrap_or(own);
    let logind = logind.unwrap_or(own);
    if !faces && !logind {
        return None;
    }
    let faces = if faces {
        Face::ALL
            .iter()
            .copied()
            .filter(|face| casts || *face != Face::ScreenCast)
            .fold(Faces::none(), Faces::with)
    } else {
        Faces::none()
    };
    let config = DbusConfig::new(bus_address(addresses.session, SESSION_BUS_ENV), faces);
    if !logind {
        return Some(config);
    }
    let config = config.with_logind(bus_address(addresses.system, SYSTEM_BUS_ENV));
    Some(match session {
        SessionKind::Own | SessionKind::Headless => config.with_session_lock(),
        SessionKind::Nested => config,
    })
}

/// The address `value` of variable `var`, if it is one koke-dbus may use (a WARN if not).
fn bus_address(value: Option<&OsStr>, var: &str) -> Option<BusAddress> {
    let value = value?;
    let parsed = value
        .to_str()
        .map_or(Err(None), |text| BusAddress::parse(text).map_err(Some));
    match parsed {
        Ok(address) => Some(address),
        Err(e) => {
            let reason = e.map_or_else(|| "not UTF-8".to_owned(), |e| e.to_string());
            tracing::warn!(%reason, "{var} cannot be used");
            None
        }
    }
}

/// The monitors of `outputs` and their layout, as `DisplayConfig` shows them: each output
/// one monitor in its current mode, named by its connector and its EDID's make, model and
/// serial (the same for the same monitor, whatever its output's id or connector), at its
/// place, scale and transform; the first output the primary one. Only the current mode is
/// offered: the configuration is not changed through D-Bus (m3-plan 3 の 19).
pub(crate) fn display_state(outputs: &Outputs) -> DisplayState {
    let mut state = DisplayState::default();
    for (n, (output, entry)) in outputs.iter().enumerate() {
        let id = monitor_id(&entry.identity);
        state
            .logical_monitors
            .push(logical_monitor(entry, n == 0, id.clone()));
        state.monitors.push(monitor(output, entry, id));
    }
    state
}

/// The source the ScreenCast face records of the monitor `connector`, as it is told of it.
#[cfg(test)]
pub(super) fn recorded(outputs: &Outputs, connector: &str) -> koke_dbus::mutter::CastSource {
    let mut told = display_state(outputs).monitors.into_iter();
    let monitor = told.find(|monitor| monitor.id.connector == connector);
    let monitor = monitor.expect("a monitor of that name");
    koke_dbus::mutter::CastSource::Monitor {
        connector: monitor.id.connector,
        instance: monitor.instance,
    }
}

fn monitor(output: OutputId, entry: &OutputEntry, id: MonitorId) -> Monitor {
    let size = entry.frame.mode_size();
    let scale = entry.frame.scale().as_f64();
    let refresh_mhz = entry
        .output
        .current_mode()
        .and_then(|mode| u32::try_from(mode.refresh).ok())
        .unwrap_or(0);
    Monitor {
        instance: u64::from(output.0),
        display_name: display_name(&entry.identity),
        builtin: entry.identity.is_built_in(),
        modes: vec![MonitorMode {
            width: size.w(),
            height: size.h(),
            refresh_mhz,
            preferred_scale: scale,
            supported_scales: vec![scale],
            current: true,
            preferred: true,
        }],
        id,
    }
}

fn logical_monitor(entry: &OutputEntry, primary: bool, id: MonitorId) -> LogicalMonitor {
    let origin = entry.frame.origin();
    LogicalMonitor {
        x: origin.x(),
        y: origin.y(),
        scale: entry.frame.scale().as_f64(),
        transform: transform(entry.frame.transform()),
        primary,
        monitors: vec![id],
    }
}

fn monitor_id(identity: &HeadIdentity) -> MonitorId {
    MonitorId {
        connector: identity.connector.clone(),
        vendor: identity.make.clone(),
        product: identity.model.clone(),
        serial: identity.serial.clone(),
    }
}

/// The monitor's make and model, or its connector without either.
fn display_name(identity: &HeadIdentity) -> String {
    let name = format!("{} {}", identity.make, identity.model);
    match name.trim() {
        "" => identity.connector.clone(),
        name => name.to_owned(),
    }
}

fn transform(transform: GeomTransform) -> Transform {
    match transform {
        GeomTransform::Normal => Transform::Normal,
        GeomTransform::_90 => Transform::Rotate90,
        GeomTransform::_180 => Transform::Rotate180,
        GeomTransform::_270 => Transform::Rotate270,
        GeomTransform::Flipped => Transform::Flipped,
        GeomTransform::Flipped90 => Transform::Flipped90,
        GeomTransform::Flipped180 => Transform::Flipped180,
        GeomTransform::Flipped270 => Transform::Flipped270,
    }
}

/// The faces, while they are published: what the outputs' changes are told to.
#[derive(Debug, Default)]
pub(crate) struct PortalLink {
    handle: Option<MutterHandle>,
}

impl State {
    /// Tells the faces behind `handle` of the outputs' changes from now on.
    pub(crate) fn link_portal(&mut self, handle: MutterHandle) {
        self.portal.handle = Some(handle);
    }

    /// Answers `query` from the compositor's tables; a connection for the portal's dialogs
    /// is a new client (refused, with a WARN, if it cannot be made); a screenshot is
    /// answered once written, a pick once the user picked or it ended.
    pub(crate) fn answer_portal(&mut self, query: PortalQuery) {
        match query {
            PortalQuery::DisplayState(answer) => {
                answer.send(display_state(&self.outputs));
            }
            PortalQuery::Windows(answer) => {
                answer.send(self.portal_windows());
            }
            PortalQuery::ServiceConnection(answer) => match self.open_portal_connection() {
                Ok(fd) => {
                    answer.send(fd);
                }
                Err(e) => tracing::warn!(%e, "cannot open a connection for the portal's dialogs"),
            },
            PortalQuery::RecordVirtual(answer) => {
                if self.allows_virtual_monitors() {
                    answer.send(());
                }
            }
            PortalQuery::StartCast(request, answer) => self.start_cast(request, answer),
            PortalQuery::StopCast(id) => self.stop_cast(id),
            PortalQuery::Screenshot(request, answer) => self.take_screenshot(request, answer),
            PortalQuery::Pick(request, answer) => self.begin_pick(request, answer),
            PortalQuery::PickAbandoned(id) => self.pick_abandoned(id),
            PortalQuery::IdleHolds(holds) => self.programs_hold_idle(holds),
            PortalQuery::Shortcuts(query) => self.answer_shortcuts(query),
            PortalQuery::RemoteDesktop(request) => self.remote_desktop(request),
            PortalQuery::InputCapture(request) => self.input_capture(request),
            PortalQuery::Clipboard(user, request) => self.session_clipboard(user, request),
        }
    }

    /// The windows as `Introspect.GetWindows` shows them: the toplevel list's (by its ids),
    /// each at its size, with its sandbox's application id when its client is sandboxed; and
    /// after them the switchable share, if the portal's dialog offers it
    /// (`app::screencast::switchable`: no window, and listed nowhere else).
    pub(crate) fn portal_windows(&self) -> Vec<WindowEntry> {
        let world = self.windows.world();
        let switchable = self.offers_switchable_share().then(switchable::entry);
        let windows = self.toplevel_list().list().iter();
        windows
            .map(|toplevel| {
                let window = self.toplevel_list().window(toplevel.id);
                let size = window
                    .and_then(|id| world.windows.iter().find(|view| view.id == id))
                    .map(|view| view.rect.size());
                let share = window.and_then(|id| self.share_size(id)).unwrap_or((0, 0));
                let sandboxed_app_id = window
                    .and_then(|id| self.windows.get(id))
                    .and_then(|record| record.window().toplevel()?.wl_surface().client())
                    .and_then(|client| sandbox_of(&client))
                    .and_then(|sandbox| sandbox.app_id)
                    .unwrap_or_default();
                let logical = |n: f64| n.round().clamp(0.0, f64::from(u32::MAX)) as u32;
                WindowEntry {
                    id: toplevel.id.get(),
                    title: toplevel.title.clone(),
                    app_id: toplevel.app_id.clone(),
                    sandboxed_app_id,
                    focused: toplevel.state.focused,
                    hidden: toplevel.state.minimized || toplevel.state.hidden_by_policy,
                    width: size.map_or(0, |s| logical(s.w())),
                    height: size.map_or(0, |s| logical(s.h())),
                    share_width: share.0,
                    share_height: share.1,
                }
            })
            .chain(switchable)
            .collect()
    }

    /// A new client for the portal's dialogs (ServiceChannel; m3-plan 3.13): it holds the
    /// portal dialog's cap and no privilege, since ServiceChannel answers any caller
    /// (ADR-024 decision 10) and the dialogs are plain windows. Returns the client's end.
    fn open_portal_connection(&mut self) -> Result<OwnedFd, super::InsertClientError> {
        let (served, client) = UnixStream::pair().map_err(super::InsertClientError::from)?;
        self.insert_client_with(served, ClientCaps::PORTAL_DIALOG)?;
        tracing::info!("a connection for the portal's dialogs is open");
        Ok(OwnedFd::from(client))
    }

    /// Ends the remote desktops, the input captures, the screen casts and the holds of the
    /// idleness: nobody could ask for their end any more.
    pub(super) fn end_portal_sessions(&mut self) {
        self.end_remote_desktops();
        self.end_input_captures();
        self.end_casts("kokeWM ends");
        self.programs_hold_idle(0);
    }

    /// The faces' handle, while they are published.
    pub(super) fn portal_handle(&self) -> Option<&MutterHandle> {
        self.portal.handle.as_ref()
    }

    /// The outputs or their layout changed: the faces are told.
    pub(super) fn portal_monitors_changed(&self) {
        if let Some(handle) = &self.portal.handle {
            handle.monitors_changed();
        }
    }

    /// The toplevel list changed: the faces are told.
    pub(super) fn portal_windows_changed(&self) {
        if let Some(handle) = &self.portal.handle {
            handle.windows_changed();
        }
    }
}

#[cfg(test)]
mod login_session_tests;
#[cfg(test)]
mod system_bus_tests;
#[cfg(test)]
mod tests;
