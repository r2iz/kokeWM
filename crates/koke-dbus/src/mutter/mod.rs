// SPDX-License-Identifier: GPL-3.0-or-later
//! The Mutter-compatible faces (m3-plan 4.4, design 6.4): what xdg-desktop-portal-gnome
//! asks a GNOME session for, answered from the compositor's tables.
//!
//! The compositor implements [`MutterBackend`]: each question is a typed method whose
//! [`Reply`] the compositor fills from its own thread (the D-Bus thread awaits it with a
//! deadline). The compositor tells the faces of its changes through a [`MutterHandle`].
//! The interface names and signatures are kokeWM's own zbus definitions, written from the
//! record of X5 (docs/research/evidence/m3-x5/README.md); none of Mutter's or GNOME Shell's
//! files is copied (ADR-001, M3-0 addendum 3).

mod capture;
mod cast_table;
mod clipboard;
mod display_config;
#[cfg(feature = "testing")]
mod fake;
mod idle_holds;
mod input_capture;
mod introspect;
mod power_management;
mod remote;
mod remote_desktop;
mod remote_table;
mod screen_cast;
mod screen_saver;
mod screenshot;
mod selection;
mod service_channel;

use std::os::fd::OwnedFd;

pub use capture::{BarrierRefusal, CaptureId, CaptureNotice, CaptureRequest, Line, Zone, Zones};
pub(crate) use clipboard::Clipboards;
pub(crate) use display_config::DisplayConfigFace;
#[cfg(feature = "testing")]
pub use fake::{
    CaptureAsked, ClipboardAsked, FakeAnswers, FakeMutterBackend, NoticeLog, RemoteAsked,
};
pub(crate) use idle_holds::IdleHolds;
pub(crate) use input_capture::{Captures, InputCaptureFace};
pub(crate) use introspect::IntrospectFace;
pub(crate) use power_management::PowerManagementFace;
pub use remote::{
    AxisSource, DeviceKinds, LockKeys, RemoteId, RemoteInput, RemoteNotice, RemoteRequest,
};
pub(crate) use remote_desktop::{RemoteDesktopFace, Remotes};
pub(crate) use screen_cast::{Casts, ScreenCastFace};
pub(crate) use screen_saver::{LEGACY_PATH as SCREEN_SAVER_LEGACY_PATH, ScreenSaverFace};
pub(crate) use screenshot::ScreenshotFace;
pub use screenshot::{
    PICK_BUSY, PICK_CANCELLED, PickError, PickId, PickKind, PickRequest, PickResult, Picked,
    ShotArea, ShotError, ShotKind, ShotName, ShotNameError, ShotRequest, ShotResult,
};
pub use selection::{ClipboardNotice, ClipboardRequest, ClipboardUser};
pub(crate) use service_channel::ServiceChannelFace;
use zbus::fdo;

use crate::{Reply, ReplyError};

/// The compositor's side of the Mutter-compatible faces. Called on the D-Bus thread: each
/// method only sends the question on and returns at once.
pub trait MutterBackend: Send + Sync {
    /// The monitors and their layout (`DisplayConfig.GetCurrentState`).
    fn display_state(&self) -> Reply<DisplayState>;

    /// The windows other programs are shown (`Introspect.GetWindows`).
    fn windows(&self) -> Reply<Vec<WindowEntry>>;

    /// A new Wayland connection for the portal's dialogs: the client's end of a connection
    /// the compositor serves with the privileges of a portal dialog
    /// (`ServiceChannel.OpenWaylandServiceConnection`). Dropping the answer refuses it.
    fn open_service_connection(&self) -> Reply<OwnedFd>;

    /// Lets a cast have a monitor made for it (`ScreenCast.Session.RecordVirtual`). Dropping
    /// the answer refuses it, as a compositor that makes none does.
    fn record_virtual(&self) -> Reply<()> {
        Reply::channel().1
    }

    /// Starts the screen cast `request` (`ScreenCast.Session.Start`): answered once its
    /// PipeWire node is there. Dropping the answer refuses it (the session closes).
    fn start_cast(&self, request: CastRequest) -> Reply<CastStarted>;

    /// Stops the cast `id` (its session closed). A cast that is not there is no error.
    fn stop_cast(&self, id: CastId);

    /// Takes the screenshot `request` asks for into a new file: the path it wrote
    /// (`Shell.Screenshot`).
    fn screenshot(&self, request: ShotRequest) -> Reply<ShotResult>;

    /// Asks the user for the pick `request` on the compositor's own UI
    /// (`InteractiveScreenshot`, `SelectArea`, `PickColor`): answered once, when the user
    /// picked or cancelled, or the compositor ended it. Never answered after
    /// [`Self::pick_abandoned`] names it. Dropping the answer fails the call.
    fn pick(&self, request: PickRequest) -> Reply<PickResult>;

    /// The caller of the pick `id` left the bus: it ends without an answer (a picture it
    /// wrote is removed). A pick that is not under way any more is no error.
    fn pick_abandoned(&self, id: PickId);

    /// Programs hold the session's idleness back over D-Bus with `holds` cookies now, taken
    /// through ScreenSaver's or PowerManagement's `Inhibit` (0: none does any more). Told on
    /// each change.
    fn idle_holds(&self, holds: usize);

    /// Carries out what a remote desktop session asks (`RemoteDesktop`), in the order asked.
    /// A compositor without them drops it, which refuses it.
    fn remote_desktop(&self, request: RemoteRequest) {
        drop(request);
    }

    /// Carries out what an input capture session asks (`InputCapture`), in the order asked.
    /// A compositor without them drops it, which refuses it.
    fn input_capture(&self, request: CaptureRequest) {
        drop(request);
    }

    /// Carries out what a session does with the clipboard (`Clipboard`), in the order asked:
    /// also between its other requests. A compositor without a clipboard for them drops it,
    /// which refuses it.
    fn clipboard(&self, user: ClipboardUser, request: ClipboardRequest) {
        drop((user, request));
    }
}

/// A screen cast of a session: never the same for two casts of one service.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CastId(pub(crate) u64);

impl CastId {
    /// The id as a number (for logs and for a test's own casts).
    pub fn get(self) -> u64 {
        self.0
    }

    /// The cast numbered `n` (a test's).
    #[cfg(feature = "testing")]
    pub fn from_raw(n: u64) -> Self {
        Self(n)
    }
}

/// What a cast shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CastSource {
    /// The monitor on this connector (`RecordMonitor`).
    Monitor {
        /// Its connector (`DP-2`), as `DisplayConfig` names it.
        connector: String,
        /// [`Monitor::instance`] as it was recorded: another one on the connector when the
        /// cast starts is not shown in its place.
        instance: u64,
    },
    /// The window of this id (`RecordWindow`), as `Introspect.GetWindows` names it.
    Window {
        /// Its id.
        id: u64,
    },
    /// A monitor made for the cast, which goes with it (`RecordVirtual`): of the size its
    /// consumer takes.
    Virtual,
}

/// How a cast shows the cursor (`cursor-mode`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CursorMode {
    /// Not at all.
    Hidden,
    /// Drawn into the frames.
    Embedded,
    /// Beside the frames, as PipeWire's cursor metadata.
    Metadata,
}

/// A screen cast to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CastRequest {
    /// The cast (what [`MutterBackend::stop_cast`] and
    /// [`MutterHandle::cast_closed`] name it by).
    pub id: CastId,
    /// What it shows.
    pub source: CastSource,
    /// How it shows the cursor.
    pub cursor: CursorMode,
}

/// A screen cast that started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastStarted {
    /// The PipeWire node its consumer connects to.
    pub node: u32,
}

/// One window, as `Introspect.GetWindows` shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowEntry {
    /// Names the window to other programs, never the same for two windows (a window that
    /// maps again has a new one).
    pub id: u64,
    /// Its title.
    pub title: String,
    /// Its application's id.
    pub app_id: String,
    /// The id its sandbox gave its application (empty when it is not sandboxed).
    pub sandboxed_app_id: String,
    /// It has the keyboard focus.
    pub focused: bool,
    /// It is not shown (minimized, or hidden by the policy).
    pub hidden: bool,
    /// Its size, in the desktop's logical pixels.
    pub width: u32,
    /// Its size, in the desktop's logical pixels.
    pub height: u32,
    /// The size a share of it shows (what `RecordWindow`'s stream is of), in the desktop's
    /// logical pixels. `GetWindows` does not tell it.
    pub share_width: u32,
    /// The size a share of it shows, in the desktop's logical pixels.
    pub share_height: u32,
}

/// The D-Bus error of a call the compositor did not answer.
pub(crate) fn call_error(e: ReplyError) -> fdo::Error {
    match e {
        ReplyError::TimedOut(_) => fdo::Error::TimedOut(e.to_string()),
        ReplyError::Dropped => fdo::Error::Failed(e.to_string()),
    }
}

/// The monitors and their layout, as the compositor shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayState {
    /// Every monitor that shows the desktop.
    pub monitors: Vec<Monitor>,
    /// Where each monitor is in the desktop.
    pub logical_monitors: Vec<LogicalMonitor>,
}

/// One monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    /// Which monitor it is.
    pub id: MonitorId,
    /// Its presence, never the same for two: one that went and came, or another one put on its
    /// connector, has a new one. It is not told on the bus.
    pub instance: u64,
    /// Its name for people.
    pub display_name: String,
    /// It is part of the machine (a laptop's panel).
    pub builtin: bool,
    /// The modes it is told to offer.
    pub modes: Vec<MonitorMode>,
}

/// Which monitor: its connector and the vendor, product and serial of its EDID. A portal
/// recognizes a monitor again by the last three (its restore data), whatever connector it
/// is on, so they must stay the same for the same monitor.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MonitorId {
    /// The connector it is on (`DP-2`).
    pub connector: String,
    /// Its EDID's vendor.
    pub vendor: String,
    /// Its EDID's product.
    pub product: String,
    /// Its EDID's serial (empty without one).
    pub serial: String,
}

/// A mode of a monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct MonitorMode {
    /// In pixels.
    pub width: i32,
    /// In pixels.
    pub height: i32,
    /// In millihertz.
    pub refresh_mhz: u32,
    /// The scale the monitor would be given in this mode.
    pub preferred_scale: f64,
    /// The scales this mode takes.
    pub supported_scales: Vec<f64>,
    /// The monitor is driven in it.
    pub current: bool,
    /// The monitor prefers it.
    pub preferred: bool,
}

/// Where monitors are in the desktop: one region, its scale and transform.
#[derive(Clone, Debug, PartialEq)]
pub struct LogicalMonitor {
    /// The top left corner, in the desktop's logical pixels.
    pub x: i32,
    /// The top left corner, in the desktop's logical pixels.
    pub y: i32,
    /// Physical pixels per logical one.
    pub scale: f64,
    /// How the monitor's picture is turned.
    pub transform: Transform,
    /// The primary one.
    pub primary: bool,
    /// The monitors it shows.
    pub monitors: Vec<MonitorId>,
}

/// How a monitor's picture is turned (counterclockwise), and whether it is flipped first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Transform {
    /// As it is.
    #[default]
    Normal,
    /// Turned 90 degrees.
    Rotate90,
    /// Turned 180 degrees.
    Rotate180,
    /// Turned 270 degrees.
    Rotate270,
    /// Flipped around the vertical axis.
    Flipped,
    /// Flipped, then turned 90 degrees.
    Flipped90,
    /// Flipped, then turned 180 degrees.
    Flipped180,
    /// Flipped, then turned 270 degrees.
    Flipped270,
}

/// What the compositor tells the faces. Sending never blocks the compositor.
#[derive(Clone, Debug)]
pub struct MutterHandle(async_channel::Sender<Notice>);

/// A change the compositor told the faces of.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Notice {
    MonitorsChanged,
    WindowsChanged,
    CastClosed(CastId),
    /// The face's `Stop` asked for the session numbered so to close (after its call).
    CloseSession(u64),
    /// Whether any program holds the idleness back over D-Bus changed
    /// (`PowerManagement.HasInhibitChanged`).
    IdleHeld(bool),
    /// What the compositor tells a remote desktop session.
    Remote(RemoteNotice),
    /// The remote desktop session's `Stop` asked for it to close (after its call).
    CloseRemote(RemoteId),
    /// What the compositor tells an input capture session.
    Capture(CaptureNotice),
    /// The input capture session's `Close` asked for it to close (after its call).
    CloseCapture(CaptureId),
    /// What the compositor tells a session of the clipboard.
    Clipboard(ClipboardUser, ClipboardNotice),
}

impl MutterHandle {
    /// A handle and the receiver of what it is told.
    pub(crate) fn channel() -> (Self, async_channel::Receiver<Notice>) {
        let (tx, rx) = async_channel::unbounded();
        (Self(tx), rx)
    }

    /// The monitors or their layout changed (`DisplayConfig.MonitorsChanged`). Nothing
    /// happens if no face is published any more.
    pub fn monitors_changed(&self) {
        let _ = self.0.try_send(Notice::MonitorsChanged);
    }

    /// The windows other programs are shown changed (`Introspect.WindowsChanged`). Nothing
    /// happens if no face is published any more.
    pub fn windows_changed(&self) {
        let _ = self.0.try_send(Notice::WindowsChanged);
    }

    /// The compositor ended the cast `id` (its source went, its stream failed): its session
    /// closes (`ScreenCast.Session.Closed`). Nothing happens if it is not there any more.
    pub fn cast_closed(&self, id: CastId) {
        let _ = self.0.try_send(Notice::CastClosed(id));
    }

    /// Tells a remote desktop session of `notice`. Nothing happens if it is not there any
    /// more.
    pub fn remote(&self, notice: RemoteNotice) {
        let _ = self.0.try_send(Notice::Remote(notice));
    }

    /// The remote desktop session `id` is to close (its `Stop` returned).
    pub(crate) fn close_remote(&self, id: RemoteId) {
        let _ = self.0.try_send(Notice::CloseRemote(id));
    }

    /// Tells an input capture session of `notice`. Nothing happens if it is not there any
    /// more.
    pub fn capture(&self, notice: CaptureNotice) {
        let _ = self.0.try_send(Notice::Capture(notice));
    }

    /// The input capture session `id` is to close (its `Close` returned).
    pub(crate) fn close_capture(&self, id: CaptureId) {
        let _ = self.0.try_send(Notice::CloseCapture(id));
    }

    /// Tells the session `user` of the clipboard. Nothing happens if it takes no part in it
    /// any more.
    pub fn clipboard(&self, user: ClipboardUser, notice: ClipboardNotice) {
        let _ = self.0.try_send(Notice::Clipboard(user, notice));
    }

    /// The screen cast session `n` is to close (its `Stop` returned).
    pub(crate) fn close_session(&self, n: u64) {
        let _ = self.0.try_send(Notice::CloseSession(n));
    }

    /// Whether any program holds the idleness back over D-Bus changed to `held`.
    pub(crate) fn idle_held(&self, held: bool) {
        let _ = self.0.try_send(Notice::IdleHeld(held));
    }
}
