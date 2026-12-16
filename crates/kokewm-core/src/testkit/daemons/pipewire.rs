// SPDX-License-Identifier: GPL-3.0-or-later
//! A minimal private PipeWire of a test (m3-plan 3 の 48): no device monitor, no realtime,
//! portal or X11 module, no D-Bus, and a check that it opened no device.
//!
//! The user's PipeWire config (`pipewire.conf`) starts the ALSA, V4L2, libcamera and BlueZ
//! monitors, and a private bus does not see the user's PipeWire's ReserveDevice1
//! reservations: a daemon started from it could open the user's sound devices and cameras.
//! So the daemon gets a configuration of its own, in a configuration directory that holds
//! nothing else (`PIPEWIRE_CONFIG_DIR`: no drop-in reaches it), and so do its clients
//! (`client.conf`: the stock one loads module-rt, which asks RTKit on the system bus).
//! A session manager is not needed: two nodes link by hand (`pw-link`; Z12 found that a
//! videotestsrc node streams into a consumer once linked so).

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::DaemonError;
use super::daemon::Daemon;
use crate::testkit::addresses::check_pipewire_remote;
use crate::testkit::sandbox::{Sandbox, SandboxDir};

/// The daemon's configuration (`pipewire -c` takes its name). The modules are those m3-plan
/// 3 の 48 names, and the access module, without which no client is given permissions on
/// the objects; one driver keeps the graph running without a device.
const DAEMON_CONF: &str = "kokewm-test-pipewire.conf";
const DAEMON: &str = r#"context.properties = {
    core.daemon = true
    core.name = pipewire-0
    support.dbus = false
    link.max-buffers = 16
}
context.spa-libs = {
    support.* = support/libspa-support
    video.convert.* = videoconvert/libspa-videoconvert
    videotestsrc = videotestsrc/libspa-videotestsrc
}
context.modules = [
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-access }
    { name = libpipewire-module-metadata }
    { name = libpipewire-module-spa-node-factory }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-link-factory }
]
context.objects = [
    { factory = spa-node-factory
        args = {
            factory.name = support.node.driver
            node.name = Dummy-Driver
            node.group = pipewire.dummy
            priority.driver = 200000
        }
    }
]
"#;
/// The clients' configuration: the stock one's modules but the realtime one.
const CLIENT_CONF: &str = "client.conf";
const CLIENT: &str = r#"context.properties = {
    support.dbus = false
}
context.spa-libs = {
    support.* = support/libspa-support
    video.convert.* = videoconvert/libspa-videoconvert
}
context.modules = [
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-client-device }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-metadata }
]
"#;
/// The daemon listens on its remote and, for session managers, on the remote's name with
/// this suffix next to it (`pipewire-0-manager`).
const MANAGER_SUFFIX: &str = "-manager";
/// The devices the daemon must not open: sound, video and media (cameras) nodes.
const DEVICES: [&str; 3] = ["/dev/snd/", "/dev/video", "/dev/media"];

/// A running private PipeWire of a sandbox, ended when dropped.
#[derive(Debug)]
pub struct PrivatePipeWire {
    daemon: Daemon,
    remote: PathBuf,
    config_dir: PathBuf,
}

impl PrivatePipeWire {
    /// Starts `pipewire` with the minimal configuration in `sandbox`, listening on
    /// [`Sandbox::pipewire_remote`], waits for its socket, and checks that it opened no
    /// device.
    ///
    /// # Errors
    /// A remote outside the sandbox, or one whose sockets (the remote and the manager's next
    /// to it) do not fit a unix address, a daemon that does not come up, or one that opened
    /// a device.
    pub fn start(sandbox: &Sandbox) -> Result<Self, DaemonError> {
        let remote = sandbox.pipewire_remote();
        let mut manager = remote.clone().into_os_string();
        manager.push(MANAGER_SUFFIX);
        for socket in [remote.as_os_str(), &manager] {
            check_pipewire_remote(sandbox, &socket.to_string_lossy())?;
        }
        let config_dir = sandbox.dir(SandboxDir::Config).join("pipewire-test");
        fs::create_dir_all(&config_dir).map_err(|source| DaemonError::Write {
            path: config_dir.clone(),
            source,
        })?;
        for (name, text) in [(DAEMON_CONF, DAEMON), (CLIENT_CONF, CLIENT)] {
            let path = config_dir.join(name);
            fs::write(&path, text).map_err(|source| DaemonError::Write { path, source })?;
        }
        let runtime = sandbox.dir(SandboxDir::Runtime);
        let mut command = sandbox.command("pipewire");
        command
            .args(["-c", DAEMON_CONF])
            .env("PIPEWIRE_CONFIG_DIR", &config_dir)
            .env("PIPEWIRE_RUNTIME_DIR", &runtime);
        let log = runtime.join("pipewire.log");
        let daemon = Daemon::start(sandbox, "pipewire", command, log, &remote)?;
        let pipewire = Self {
            daemon,
            remote,
            config_dir,
        };
        let devices = pipewire.devices()?;
        if !devices.is_empty() {
            return Err(DaemonError::Devices {
                program: pipewire.daemon.program(),
                devices,
            });
        }
        Ok(pipewire)
    }

    /// The daemon's socket.
    pub fn remote(&self) -> &Path {
        &self.remote
    }

    /// What a client of this PipeWire needs besides the sandbox's environment: its remote
    /// (`PIPEWIRE_REMOTE`) and the clients' configuration (`PIPEWIRE_CONFIG_DIR`).
    pub fn env(&self) -> Vec<(&'static str, OsString)> {
        vec![
            ("PIPEWIRE_REMOTE", self.remote.clone().into_os_string()),
            (
                "PIPEWIRE_CONFIG_DIR",
                self.config_dir.clone().into_os_string(),
            ),
        ]
    }

    /// The daemon's pid.
    pub fn pid(&self) -> u32 {
        self.daemon.pid()
    }

    /// The devices among the daemon's open descriptors (`/proc/<pid>/fd`).
    ///
    /// # Errors
    /// When the descriptors cannot be read.
    pub fn devices(&self) -> Result<Vec<PathBuf>, DaemonError> {
        let program = self.daemon.program();
        let fds = fs::read_dir(format!("/proc/{}/fd", self.daemon.pid()))
            .map_err(|source| DaemonError::Descriptors { program, source })?;
        let mut devices: Vec<PathBuf> = fds
            .flatten()
            .filter_map(|fd| fs::read_link(fd.path()).ok())
            .filter(|target| is_device(target))
            .collect();
        devices.sort();
        Ok(devices)
    }
}

/// Whether `target` (what a descriptor names) is a device the daemon must leave alone.
fn is_device(target: &Path) -> bool {
    let target = target.to_string_lossy();
    DEVICES.iter().any(|device| target.starts_with(device))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_video_and_media_nodes_are_devices_to_leave_alone() {
        for device in [
            "/dev/snd/pcmC0D0p",
            "/dev/snd/controlC1",
            "/dev/video0",
            "/dev/media2",
        ] {
            assert!(is_device(Path::new(device)), "{device}");
        }
        for other in [
            "/dev/null",
            "socket:[123]",
            "anon_inode:[eventfd]",
            "/dev/dri/renderD128",
        ] {
            assert!(!is_device(Path::new(other)), "{other}");
        }
    }

    /// m3-plan 3 の 48: the daemon loads only the listed modules, no device monitor and no
    /// realtime, portal, X11 bell or jackdbus module, and talks to no D-Bus.
    #[test]
    fn the_daemon_configuration_starts_no_monitor_and_no_desktop_module() {
        for absent in [
            "module-rt",
            "module-rtkit",
            "module-portal",
            "x11-bell",
            "jackdbus",
            "api.alsa",
            "api.v4l2",
            "api.libcamera",
            "api.bluez5",
            "spa-device-factory",
            "session-manager",
        ] {
            assert!(!DAEMON.contains(absent), "{absent}");
            assert!(!CLIENT.contains(absent), "{absent} in the clients'");
        }
        for module in [
            "protocol-native",
            "client-node",
            "adapter",
            "link-factory",
            "metadata",
            "spa-node-factory",
        ] {
            assert!(
                DAEMON.contains(&format!("libpipewire-module-{module} ")),
                "{module}"
            );
        }
        assert!(DAEMON.contains("support.dbus = false"));
    }
}
