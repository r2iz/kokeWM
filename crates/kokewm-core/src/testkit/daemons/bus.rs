// SPDX-License-Identifier: GPL-3.0-or-later
//! A private `dbus-daemon` of a test: the session bus or the system bus of its sandbox,
//! which activates only what the test's own service directories hold (m3-plan 6.2).

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;

use super::DaemonError;
use super::daemon::Daemon;
use crate::testkit::addresses::check_bus_address;
use crate::testkit::sandbox::{Sandbox, SandboxDir};

/// Which bus a [`PrivateBus`] stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusKind {
    /// The session bus, at [`Sandbox::bus_address`].
    Session,
    /// The system bus, at [`Sandbox::system_bus_address`] (logind's stand-in goes there).
    System,
}

impl BusKind {
    /// The variable that names the bus to a client.
    pub fn var(self) -> &'static str {
        match self {
            Self::Session => "DBUS_SESSION_BUS_ADDRESS",
            Self::System => "DBUS_SYSTEM_BUS_ADDRESS",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::System => "system",
        }
    }

    fn address(self, sandbox: &Sandbox) -> OsString {
        match self {
            Self::Session => sandbox.bus_address(),
            Self::System => sandbox.system_bus_address(),
        }
    }
}

/// A running private bus of a sandbox, ended when dropped together with the services it
/// activated (they run in its process group).
#[derive(Debug)]
pub struct PrivateBus {
    daemon: Daemon,
    kind: BusKind,
    address: OsString,
}

impl PrivateBus {
    /// Starts `dbus-daemon` as the `kind` bus of `sandbox`, which activates only the
    /// services of `service_dirs` (none: nothing is activated), and waits for its socket.
    /// The policy lets every client own and call any name (the standard session bus's);
    /// no standard service or configuration directory is read.
    ///
    /// # Errors
    /// A service directory outside the sandbox, an address outside it (none is: the
    /// sandbox gives its own) or too long for a unix address (a deep sandbox root:
    /// `Sandbox::for_test` makes a short one), or a daemon that does not come up.
    pub fn start(
        sandbox: &Sandbox,
        kind: BusKind,
        service_dirs: &[&Path],
    ) -> Result<Self, DaemonError> {
        Self::start_refusing(sandbox, kind, service_dirs, &[])
    }

    /// Starts the bus as [`Self::start`] does, but its daemon refuses every client's calls
    /// of its own methods named in `refused` (`org.freedesktop.DBus`'s, such as
    /// `NameHasOwner`) with `org.freedesktop.DBus.Error.AccessDenied`: a bus that does not
    /// answer what a client asks of it.
    ///
    /// # Errors
    /// As [`Self::start`]'s.
    pub fn start_refusing(
        sandbox: &Sandbox,
        kind: BusKind,
        service_dirs: &[&Path],
        refused: &[&str],
    ) -> Result<Self, DaemonError> {
        let address = kind.address(sandbox);
        check_bus_address(sandbox, &address.to_string_lossy())?;
        if let Some(dir) = service_dirs.iter().find(|d| !sandbox.contains(d)) {
            return Err(DaemonError::Outside(dir.to_path_buf()));
        }
        let runtime = sandbox.dir(SandboxDir::Runtime);
        let config = runtime.join(format!("bus-{}.conf", kind.name()));
        fs::write(
            &config,
            configuration(kind, &address, service_dirs, refused),
        )
        .map_err(|source| DaemonError::Write {
            path: config.clone(),
            source,
        })?;
        let mut command = sandbox.command("dbus-daemon");
        let mut config_arg = OsString::from("--config-file=");
        config_arg.push(&config);
        command.arg(config_arg).arg("--nofork");
        let socket = address
            .to_str()
            .and_then(|a| a.strip_prefix("unix:path="))
            .map(Path::new)
            .expect("the sandbox's bus is a unix path")
            .to_owned();
        let log = runtime.join(format!("dbus-{}.log", kind.name()));
        let daemon = Daemon::start(sandbox, "dbus-daemon", command, log, &socket)?;
        Ok(Self {
            daemon,
            kind,
            address,
        })
    }

    /// The bus's address.
    pub fn address(&self) -> &OsStr {
        &self.address
    }

    /// The variable and the value that name this bus to a client: `DBUS_SESSION_BUS_ADDRESS`
    /// or `DBUS_SYSTEM_BUS_ADDRESS`.
    pub fn env(&self) -> (&'static str, OsString) {
        (self.kind.var(), self.address.clone())
    }

    /// The daemon's pid.
    pub fn pid(&self) -> u32 {
        self.daemon.pid()
    }
}

/// The bus's configuration: listen on `address`, authenticate by the peer's uid, let every
/// client own and talk to any name but the bus's own methods named in `refused`, and read no
/// standard file (`<standard_*_servicedirs/>`, `session.d`, `system.d`, the system bus's
/// activation helper and user): only `service_dirs`.
fn configuration(
    kind: BusKind,
    address: &OsStr,
    service_dirs: &[&Path],
    refused: &[&str],
) -> String {
    let dirs: String = service_dirs
        .iter()
        .map(|d| {
            format!(
                "  <servicedir>{}</servicedir>\n",
                xml_text(&d.to_string_lossy())
            )
        })
        .collect();
    // After the allows: of a context's rules that match a message, the last one counts.
    let denied: String = refused
        .iter()
        .map(|method| {
            format!(
                "    <deny send_destination=\"org.freedesktop.DBus\" \
                 send_interface=\"org.freedesktop.DBus\" send_member=\"{}\"/>\n",
                xml_text(method)
            )
        })
        .collect();
    format!(
        r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>{kind}</type>
  <listen>{address}</listen>
  <auth>EXTERNAL</auth>
{dirs}  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
{denied}  </policy>
</busconfig>
"#,
        kind = kind.name(),
        address = xml_text(&address.to_string_lossy()),
    )
}

/// `text` escaped for an XML element's content.
fn xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The configuration names only the given service directories: no standard ones, no
    /// included directories, no activation helper or user.
    #[test]
    fn the_configuration_reads_only_the_tests_service_directories() {
        let text = configuration(
            BusKind::System,
            OsStr::new("unix:path=/t/run/system_bus_socket"),
            &[Path::new("/t/data/services & more")],
            &[],
        );

        assert!(text.contains("<type>system</type>"), "{text}");
        assert!(
            text.contains("<listen>unix:path=/t/run/system_bus_socket</listen>"),
            "{text}"
        );
        assert!(
            text.contains("<servicedir>/t/data/services &amp; more</servicedir>"),
            "{text}"
        );
        for absent in [
            "standard_",
            "includedir",
            "<include",
            "servicehelper",
            "<user>",
        ] {
            assert!(!text.contains(absent), "{absent}: {text}");
        }
        assert!(!text.contains("<deny"), "nothing is refused: {text}");
    }

    /// A refused method of the bus is denied to every client, after the allows (the last
    /// matching rule counts).
    #[test]
    fn the_configuration_denies_the_bus_methods_refused() {
        let text = configuration(
            BusKind::Session,
            OsStr::new("unix:path=/t/run/bus"),
            &[],
            &["NameHasOwner"],
        );

        let deny = text
            .find(
                "<deny send_destination=\"org.freedesktop.DBus\" \
                 send_interface=\"org.freedesktop.DBus\" send_member=\"NameHasOwner\"/>",
            )
            .expect("the deny");
        let allows = text.rfind("<allow").expect("the allows");
        assert!(allows < deny, "{text}");
    }
}
