// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Shell.Introspect` (m3-plan P4, 3 の 46): the windows, as xdg-desktop-portal-
//! gnome lists them in its ScreenCast dialog, answered to the portal backend only
//! (`caller`). `WindowsChanged` follows each change of the list. The properties are read
//! by the backend's proxy at its start, before it may own its name, and are answered to
//! anyone: they tell nothing of the windows.
//!
//! The names and signatures are those of GNOME Shell's interface, read as a specification
//! (X5, docs/research/evidence/m3-x5/README.md 1): `GetWindows() → a{ta{sv}}`,
//! `WindowsChanged()`, `AnimationsEnabled` b, `ScreenSize` (ii), `version` u.
//! `GetRunningApplications` is not offered: xdg-desktop-portal-gnome 50's ScreenCast and
//! Screenshot do not call it.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Str};
use zbus::{Connection, fdo, message::Header};

use super::{DisplayState, MutterBackend, Transform, WindowEntry, call_error};
use crate::caller::require_portal_backend;

type Props = HashMap<String, OwnedValue>;

/// The interface's version GNOME Shell 50 reports (X5's record).
const VERSION: u32 = 3;
/// `client-type` of a window whose client speaks Wayland: kokeWM's X windows reach it
/// through xwayland-satellite, a Wayland client, so every window is one.
const CLIENT_TYPE_WAYLAND: u32 = 0;

/// The `Introspect` face's object.
pub(crate) struct IntrospectFace {
    backend: Arc<dyn MutterBackend>,
    deadline: Duration,
}

impl IntrospectFace {
    /// The face of `backend`'s windows, waiting `deadline` for each answer.
    pub(crate) fn new(backend: Arc<dyn MutterBackend>, deadline: Duration) -> Self {
        Self { backend, deadline }
    }
}

#[zbus::interface(name = "org.gnome.Shell.Introspect")]
impl IntrospectFace {
    /// The windows, in the order of their ids; the portal backend's only.
    async fn get_windows(
        &self,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<BTreeMap<u64, Props>> {
        require_portal_backend(conn, &header).await?;
        let windows = self
            .backend
            .windows()
            .wait(self.deadline)
            .await
            .map_err(call_error)?;
        Ok(windows.iter().map(|w| (w.id, wire_window(w))).collect())
    }

    /// The windows changed.
    #[zbus(signal)]
    pub(crate) async fn windows_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// Applications may animate (the portal's settings show it as `enable-animations`).
    #[zbus(property)]
    fn animations_enabled(&self) -> bool {
        true
    }

    /// The desktop's size in logical pixels ((0, 0) when the compositor does not answer).
    #[zbus(property)]
    async fn screen_size(&self) -> (i32, i32) {
        self.backend
            .display_state()
            .wait(self.deadline)
            .await
            .map_or((0, 0), |state| screen_size(&state))
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        VERSION
    }
}

/// A window, as `GetWindows` shows it: `sandboxed-app-id` only when it has one (the
/// backend would take an empty one for the application's id).
fn wire_window(window: &WindowEntry) -> Props {
    let mut props: Props = [
        ("app-id", text(&window.app_id)),
        ("title", text(&window.title)),
        ("client-type", OwnedValue::from(CLIENT_TYPE_WAYLAND)),
        ("is-hidden", OwnedValue::from(window.hidden)),
        ("has-focus", OwnedValue::from(window.focused)),
        ("width", OwnedValue::from(window.width)),
        ("height", OwnedValue::from(window.height)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    if !window.sandboxed_app_id.is_empty() {
        props.insert(
            "sandboxed-app-id".to_owned(),
            text(&window.sandboxed_app_id),
        );
    }
    props
}

/// The extent of the logical monitors of `state`: each the size of its first monitor's
/// current mode in its scale, turned by its transform.
fn screen_size(state: &DisplayState) -> (i32, i32) {
    let mut extent: Option<(i32, i32, i32, i32)> = None;
    for logical in &state.logical_monitors {
        let mode = logical
            .monitors
            .first()
            .and_then(|id| state.monitors.iter().find(|m| &m.id == id))
            .and_then(|m| m.modes.iter().find(|mode| mode.current));
        let Some(mode) = mode else {
            continue;
        };
        let (w, h) = match logical.transform {
            Transform::Rotate90
            | Transform::Rotate270
            | Transform::Flipped90
            | Transform::Flipped270 => (mode.height, mode.width),
            _ => (mode.width, mode.height),
        };
        let scaled = |n: i32| (f64::from(n) / logical.scale).round() as i32;
        let (x1, y1) = (logical.x + scaled(w), logical.y + scaled(h));
        extent = Some(match extent {
            None => (logical.x, logical.y, x1, y1),
            Some((x0, y0, xe, ye)) => {
                (x0.min(logical.x), y0.min(logical.y), xe.max(x1), ye.max(y1))
            }
        });
    }
    extent.map_or((0, 0), |(x0, y0, x1, y1)| (x1 - x0, y1 - y0))
}

fn text(value: &str) -> OwnedValue {
    OwnedValue::from(Str::from(value.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutter::{LogicalMonitor, Monitor, MonitorId, MonitorMode};

    fn get<'a, T: TryFrom<&'a OwnedValue>>(props: &'a Props, key: &str) -> Option<T> {
        props.get(key).and_then(|v| T::try_from(v).ok())
    }

    /// The keys xdg-desktop-portal-gnome reads of each window (X5's contract-calls.txt).
    #[test]
    fn a_window_is_shown_with_the_keys_the_portal_backend_reads() {
        let window = WindowEntry {
            id: 4,
            title: "Terminal".into(),
            app_id: "foot".into(),
            sandboxed_app_id: String::new(),
            focused: true,
            hidden: false,
            width: 640,
            height: 480,
            share_width: 600,
            share_height: 400,
        };
        let props = wire_window(&window);

        assert_eq!(get::<&str>(&props, "app-id"), Some("foot"));
        assert_eq!(get::<&str>(&props, "title"), Some("Terminal"));
        assert_eq!(get::<u32>(&props, "client-type"), Some(0));
        assert_eq!(get::<bool>(&props, "is-hidden"), Some(false));
        assert_eq!(get::<bool>(&props, "has-focus"), Some(true));
        assert_eq!(get::<u32>(&props, "width"), Some(640));
        assert_eq!(get::<u32>(&props, "height"), Some(480));
        assert!(
            !props.contains_key("sandboxed-app-id"),
            "absent unless sandboxed"
        );

        let sandboxed = WindowEntry {
            sandboxed_app_id: "org.example.App".into(),
            hidden: true,
            ..window
        };
        let props = wire_window(&sandboxed);
        assert_eq!(
            get::<&str>(&props, "sandboxed-app-id"),
            Some("org.example.App")
        );
        assert_eq!(get::<bool>(&props, "is-hidden"), Some(true));
    }

    fn monitor(connector: &str, width: i32, height: i32) -> Monitor {
        Monitor {
            id: MonitorId {
                connector: connector.into(),
                vendor: "V".into(),
                product: "P".into(),
                serial: String::new(),
            },
            instance: 1,
            display_name: connector.into(),
            builtin: false,
            modes: vec![MonitorMode {
                width,
                height,
                refresh_mhz: 60_000,
                preferred_scale: 1.0,
                supported_scales: vec![1.0],
                current: true,
                preferred: true,
            }],
        }
    }

    /// The desktop spans every logical monitor: one of 3840x2160 at scale 1.5, and one of
    /// 1920x1080 turned 270 degrees to its right.
    #[test]
    fn the_screen_spans_the_logical_monitors_in_their_scales_and_transforms() {
        let a = monitor("DP-1", 3840, 2160);
        let b = monitor("DP-2", 1920, 1080);
        let state = DisplayState {
            logical_monitors: vec![
                LogicalMonitor {
                    x: 0,
                    y: 0,
                    scale: 1.5,
                    transform: Transform::Normal,
                    primary: true,
                    monitors: vec![a.id.clone()],
                },
                LogicalMonitor {
                    x: 2560,
                    y: 0,
                    scale: 1.0,
                    transform: Transform::Rotate270,
                    primary: false,
                    monitors: vec![b.id.clone()],
                },
            ],
            monitors: vec![a, b],
        };
        assert_eq!(screen_size(&state), (2560 + 1080, 1920));
        assert_eq!(screen_size(&DisplayState::default()), (0, 0));
    }
}
