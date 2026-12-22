// SPDX-License-Identifier: GPL-3.0-or-later
//! The bubblewrap command of an application in a session: the system's programs, an empty
//! home and one Wayland socket. No network, GPU, bus, control socket or file of the user's.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

const RUNTIME: &str = "/run/kokewm-app";

/// `argv` in its sandbox, as a client of the Wayland socket `wayland`. The program is
/// searched in the sandbox's `/usr/bin` and is not run by a shell.
pub(super) fn command(wayland: &Path, argv: &[OsString]) -> Command {
    let mut command = Command::new("/usr/bin/bwrap");
    command.env_clear().current_dir("/").args([
        "--unshare-user",
        "--disable-userns",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-net",
        "--unshare-uts",
        "--unshare-cgroup-try",
        "--new-session",
        "--die-with-parent",
        "--cap-drop",
        "ALL",
        "--clearenv",
        "--ro-bind",
        "/usr",
        "/usr",
        "--ro-bind-try",
        "/etc/fonts",
        "/etc/fonts",
    ]);
    for name in ["bin", "sbin", "lib", "lib64"] {
        command.args(["--symlink", &format!("usr/{name}"), &format!("/{name}")]);
    }
    command.args([
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--dir",
        "/home/agent",
        "--perms",
        "0700",
        "--dir",
        RUNTIME,
        "--ro-bind",
    ]);
    command.arg(wayland).arg(format!("{RUNTIME}/wayland-0"));
    for (name, value) in [
        ("HOME", "/home/agent"),
        ("PATH", "/usr/bin"),
        ("SHELL", "/bin/sh"),
        ("LANG", "C.UTF-8"),
        ("XDG_RUNTIME_DIR", RUNTIME),
        ("XDG_SESSION_TYPE", "wayland"),
        ("WAYLAND_DISPLAY", "wayland-0"),
        ("GDK_BACKEND", "wayland"),
        ("QT_QPA_PLATFORM", "wayland"),
        ("SDL_VIDEODRIVER", "wayland"),
        // There is no GPU to find.
        ("GSK_RENDERER", "cairo"),
        ("LIBGL_ALWAYS_SOFTWARE", "1"),
    ] {
        command.args(["--setenv", name, value]);
    }
    command.args(["--chdir", "/home/agent", "--"]).args(argv);
    command
}
