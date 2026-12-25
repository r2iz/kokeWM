// SPDX-License-Identifier: GPL-3.0-or-later
//! Test support: the real xdg-desktop-portal on a private session bus with kokeWM's
//! `kokewm.portal`, and an application that uses its GlobalShortcuts portal.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use koke_dbus::BusAddress;
use zbus::zvariant::{DynamicType, ObjectPath, OwnedObjectPath, OwnedValue, Value};

use crate::testkit::daemons::{BusKind, PrivateBus};
use crate::testkit::sandbox::{Sandbox, SandboxDir};

/// The frontend, as Arch installs it.
const FRONTEND: &str = "/usr/lib/xdg-desktop-portal";
pub(super) const DESKTOP: &str = "org.freedesktop.portal.Desktop";
pub(super) const DESKTOP_PATH: &str = "/org/freedesktop/portal/desktop";
pub(super) const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const TIMEOUT: Duration = Duration::from_secs(10);

pub(super) type Props = HashMap<String, OwnedValue>;

/// A private session bus that starts the real frontend when it is first called.
pub(super) struct PortalBus {
    bus: PrivateBus,
    sandbox: Sandbox,
}

impl PortalBus {
    /// The bus of `test`, on whose desktop the applications `app_ids` are installed, or
    /// `None` (said on stderr) where the frontend is not installed.
    pub(super) fn start(test: &str, app_ids: &[&str]) -> Option<Self> {
        if !Path::new(FRONTEND).exists() {
            eprintln!("skipped: {FRONTEND} is not installed, the portal is not tested with it");
            return None;
        }
        let sandbox = Sandbox::for_test(test).expect("a sandbox");
        let write = |path: std::path::PathBuf, text: &str| {
            fs::create_dir_all(path.parent().expect("a directory")).expect("a directory");
            fs::write(path, text).expect("written");
        };
        let data = sandbox.dir(SandboxDir::Data);
        write(
            data.join("xdg-desktop-portal/portals/kokewm.portal"),
            include_str!("../../../../../data/kokewm.portal"),
        );
        for app_id in app_ids {
            write(
                data.join(format!("applications/{app_id}.desktop")),
                "[Desktop Entry]\nType=Application\nName=Test\nExec=true\n",
            );
        }
        // The other portals' backends are not on this bus.
        write(
            sandbox
                .dir(SandboxDir::Config)
                .join("xdg-desktop-portal/kokewm-portals.conf"),
            "[preferred]\ndefault=none\norg.freedesktop.impl.portal.GlobalShortcuts=kokewm\n",
        );
        let services = data.join("dbus-1/services");
        write(
            services.join(format!("{DESKTOP}.service")),
            &format!(
                "[D-BUS Service]\nName={DESKTOP}\n\
                 Exec=/usr/bin/env XDG_CURRENT_DESKTOP=kokeWM GIO_USE_VFS=local {FRONTEND}\n"
            ),
        );
        let bus = PrivateBus::start(&sandbox, BusKind::Session, &[&services]).expect("a bus");
        Some(Self { bus, sandbox })
    }

    pub(super) fn address(&self) -> BusAddress {
        BusAddress::parse(self.bus.address().to_str().expect("UTF-8")).expect("a unix path")
    }

    /// A client of the bus that is no application of the portal's.
    pub(super) fn connect(&self) -> zbus::blocking::Connection {
        assert!(self.sandbox.root().exists());
        zbus::blocking::connection::Builder::address(self.address().as_str())
            .expect("an address")
            .build()
            .expect("a connection")
    }
}

/// What the portal tells an application of its shortcuts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Told {
    /// Its shortcut went down, at the time in ms.
    Activated(String, u64),
    /// Its shortcut was let go, at the time in ms.
    Deactivated(String, u64),
    /// Its shortcuts' keys as they are now.
    Changed(Vec<(String, String)>),
}

/// An application that uses the GlobalShortcuts portal.
pub(super) struct PortalApp {
    conn: zbus::blocking::Connection,
    responses: mpsc::Receiver<(OwnedObjectPath, u32, Props)>,
    told: mpsc::Receiver<Told>,
    tokens: std::cell::Cell<u32>,
}

impl PortalApp {
    /// The application `app_id`, which tells the portal its id as an application outside a
    /// sandbox does.
    pub(super) fn register(bus: &PortalBus, app_id: &str) -> Self {
        let conn = bus.connect();
        conn.call_method(
            Some(DESKTOP),
            DESKTOP_PATH,
            Some("org.freedesktop.host.portal.Registry"),
            "Register",
            &(app_id, HashMap::<&str, Value<'_>>::new()),
        )
        .unwrap_or_else(|e| panic!("the portal does not take {app_id}: {e}"));
        let (responses_tx, responses) = mpsc::channel();
        follow(&conn, "org.freedesktop.portal.Request", move |message| {
            let path = message.header().path().cloned().expect("a path").into();
            let (response, results): (u32, Props) = message.body().deserialize().expect("(ua{sv})");
            responses_tx.send((path, response, results)).is_ok()
        });
        let (told_tx, told) = mpsc::channel();
        follow(&conn, SHORTCUTS, move |message| {
            let member = message.header().member().expect("a signal").to_string();
            let body = message.body();
            let press = || -> (String, u64) {
                let (_, id, time, _): (OwnedObjectPath, String, u64, Props) =
                    body.deserialize().expect("(osta{sv})");
                (id, time)
            };
            let told = match member.as_str() {
                "Activated" => {
                    let (id, time) = press();
                    Told::Activated(id, time)
                }
                "Deactivated" => {
                    let (id, time) = press();
                    Told::Deactivated(id, time)
                }
                _ => {
                    let (_, shortcuts): (OwnedObjectPath, Vec<(String, Props)>) =
                        body.deserialize().expect("(oa(sa{sv}))");
                    Told::Changed(keys_of(shortcuts))
                }
            };
            told_tx.send(told).is_ok()
        });
        Self {
            conn,
            responses,
            told,
            tokens: std::cell::Cell::new(0),
        }
    }

    /// Calls `method` with `body`, which gets the request's token, and waits for the
    /// portal's response.
    fn request<B>(&self, method: &str, body: impl FnOnce(&str) -> B) -> Result<(u32, Props), String>
    where
        B: serde::Serialize + DynamicType,
    {
        let token = self.token();
        let reply = self
            .conn
            .call_method(
                Some(DESKTOP),
                DESKTOP_PATH,
                Some(SHORTCUTS),
                method,
                &body(&token),
            )
            .map_err(|e| e.to_string())?;
        let request: OwnedObjectPath = reply.body().deserialize().expect("a request's path");
        loop {
            let (path, response, results) = self
                .responses
                .recv_timeout(TIMEOUT)
                .map_err(|e| format!("no response to {method}: {e}"))?;
            if path == request {
                return Ok((response, results));
            }
        }
    }

    fn token(&self) -> String {
        self.tokens.set(self.tokens.get() + 1);
        format!("t{}", self.tokens.get())
    }

    /// `CreateSession`: the session's path.
    pub(super) fn create_session(&self) -> Result<OwnedObjectPath, String> {
        let session = self.token();
        let (response, results) = self.request("CreateSession", |token| {
            (HashMap::from([
                ("handle_token", Value::from(token.to_owned())),
                ("session_handle_token", Value::from(session)),
            ]),)
        })?;
        if response != 0 {
            return Err(format!("response {response}"));
        }
        let path = results.get("session_handle").expect("the session's handle");
        let path = <&str>::try_from(path).expect("a string");
        Ok(ObjectPath::try_from(path).expect("a path").into())
    }

    /// `BindShortcuts` of `shortcuts` (id, description, preferred trigger): the bound ones
    /// and their keys.
    pub(super) fn bind(
        &self,
        session: &OwnedObjectPath,
        shortcuts: &[(&str, &str, Option<&str>)],
    ) -> Result<Vec<(String, String)>, String> {
        let shortcuts: Vec<(&str, HashMap<&str, Value<'_>>)> = shortcuts
            .iter()
            .map(|&(id, description, preferred)| {
                let mut properties = HashMap::from([("description", Value::from(description))]);
                if let Some(keys) = preferred {
                    properties.insert("preferred_trigger", Value::from(keys));
                }
                (id, properties)
            })
            .collect();
        let (response, results) = self.request("BindShortcuts", |token| {
            let options = HashMap::from([("handle_token", Value::from(token.to_owned()))]);
            (session, shortcuts, "", options)
        })?;
        bound(response, results)
    }

    /// `ListShortcuts`: the bound shortcuts and their keys.
    pub(super) fn list(&self, session: &OwnedObjectPath) -> Result<Vec<(String, String)>, String> {
        let (response, results) = self.request("ListShortcuts", |token| {
            let options = HashMap::from([("handle_token", Value::from(token.to_owned()))]);
            (session, options)
        })?;
        bound(response, results)
    }

    /// `ConfigureShortcuts`, which the frontend has for a backend of version 2.
    pub(super) fn configure(&self, session: &OwnedObjectPath) -> Result<(), String> {
        let options = HashMap::<&str, Value<'_>>::new();
        self.conn
            .call_method(
                Some(DESKTOP),
                DESKTOP_PATH,
                Some(SHORTCUTS),
                "ConfigureShortcuts",
                &(session, "", options),
            )
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// Closes `session`.
    pub(super) fn close(&self, session: &OwnedObjectPath) {
        self.conn
            .call_method(
                Some(DESKTOP),
                session,
                Some("org.freedesktop.portal.Session"),
                "Close",
                &(),
            )
            .expect("the session closes");
    }

    /// Leaves the bus, its sessions open (a drop does not: the threads that follow the
    /// signals hold the connection).
    pub(super) fn leave(self) {
        self.conn.close().expect("the connection closes");
    }

    /// What the portal tells next, waited for.
    pub(super) fn told(&self) -> Told {
        self.told.recv_timeout(TIMEOUT).expect("a signal")
    }

    /// Checks that the portal tells nothing within `wait`.
    pub(super) fn told_nothing(&self, wait: Duration) {
        assert_eq!(self.told.recv_timeout(wait), Err(RecvTimeoutError::Timeout));
    }
}

fn bound(response: u32, results: Props) -> Result<Vec<(String, String)>, String> {
    if response != 0 {
        return Err(format!("response {response}"));
    }
    let shortcuts = results
        .get("shortcuts")
        .ok_or("no shortcuts in the results")?;
    let shortcuts = Vec::<(String, Props)>::try_from(shortcuts.try_clone().expect("a value"))
        .map_err(|e| e.to_string())?;
    Ok(keys_of(shortcuts))
}

/// Each shortcut's id and `trigger_description`.
fn keys_of(shortcuts: Vec<(String, Props)>) -> Vec<(String, String)> {
    shortcuts
        .into_iter()
        .map(|(id, properties)| {
            let keys = properties
                .get("trigger_description")
                .and_then(|keys| <&str>::try_from(keys).ok())
                .unwrap_or("(none told)")
                .to_owned();
            (id, keys)
        })
        .collect()
}

/// Hands every signal of `interface` that `conn` gets to `on_signal`, on a thread of its
/// own, until it returns false or the connection closes.
fn follow(
    conn: &zbus::blocking::Connection,
    interface: &'static str,
    on_signal: impl Fn(&zbus::Message) -> bool + Send + 'static,
) {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(interface)
        .expect("an interface")
        .build();
    let signals =
        zbus::blocking::MessageIterator::for_match_rule(rule, conn, None).expect("a match rule");
    thread::spawn(move || {
        for message in signals.flatten() {
            if !on_signal(&message) {
                break;
            }
        }
    });
}
