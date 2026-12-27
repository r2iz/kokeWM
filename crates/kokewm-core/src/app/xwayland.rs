// SPDX-License-Identifier: GPL-3.0-or-later
//! X11 clients through xwayland-satellite (m2-plan 3.37): kokeWM holds an X display's
//! listening sockets ([`X11Sockets`]) from the start, tells its children `DISPLAY=:<n>`,
//! and runs the satellite as an on-demand service ([`satellite_service`]): the first
//! connection starts it, it inherits the sockets and serves the clients waiting on them,
//! and once it has ended the next connection starts it again (`app::services`).

mod sockets;

#[cfg(test)]
mod tests;

use std::io;
use std::path::PathBuf;

pub(crate) use sockets::{X11Sockets, XSocketPlace};

use super::launch;
use super::services::{ServiceLink, ServiceSpec, plain_exit};
use super::supervisor::RestartMode;

/// The X display could not be set up.
#[derive(Debug, thiserror::Error)]
pub(crate) enum XwaylandError {
    /// Every display number of the range is taken.
    #[error("no X display from :{first} to :{last} is free")]
    NoFreeDisplay {
        /// The first number tried.
        first: u32,
        /// The last number tried.
        last: u32,
    },
    /// The socket directory could not be created.
    #[error("cannot create the X socket directory {}: {source}", path.display())]
    SocketDir {
        /// The directory.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A listening socket could not be handed on.
    #[error("cannot hand on the X sockets: {0}")]
    Socket(#[source] io::Error),
}

/// The name X clients reach the display of `sockets` by: `:<n>`.
pub(crate) fn display_name(sockets: &X11Sockets) -> String {
    format!(":{}", sockets.display())
}

/// The satellite (`command`, `[xwayland] command`) as an on-demand service of the display of
/// `sockets`: `command :<n> -listenfd <fd> -listenfd <fd>` with the sockets passed at those
/// fds. It connects through the listening socket: given a connection of its own
/// (`WAYLAND_SOCKET`), it leaves the variable to the Xwayland it starts, which then takes
/// that connection instead of the satellite's (seen in the e2e with 0.8.2).
pub(crate) fn satellite_service(
    command: &[String],
    sockets: &X11Sockets,
) -> Result<ServiceSpec, XwaylandError> {
    let listeners = sockets.listeners();
    let mut argv = command.to_vec();
    argv.push(display_name(sockets));
    for index in 0..listeners.len() {
        argv.push("-listenfd".into());
        argv.push(launch::passed_fd(index).to_string());
    }
    let sockets = listeners
        .into_iter()
        .map(|fd| fd.try_clone_to_owned())
        .collect::<Result<_, _>>()
        .map_err(XwaylandError::Socket)?;
    Ok(ServiceSpec {
        argv,
        restart: RestartMode::OnDemand,
        link: ServiceLink::Display,
        sockets,
        check: None,
        vars: Vec::new(),
        restart_vars: Vec::new(),
        exit: plain_exit,
    })
}
