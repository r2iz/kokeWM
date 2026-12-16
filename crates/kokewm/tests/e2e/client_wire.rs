// SPDX-License-Identifier: GPL-3.0-or-later
//! What a real client's protocol traffic with kokewm says (libwayland's `WAYLAND_DEBUG=1`, read
//! by [`im_wire`]): the globals it bound and at which version, and how many of each event it
//! received or request it sent. `nested_real_shell_clients` judges each client by it and keeps
//! only its counts ([`ClientWire::summary`]): the traffic holds the windows' titles and stays
//! an artifact of its test.

use std::collections::BTreeMap;

use crate::im_wire::{self, ClientMessage};

/// A client's traffic with kokewm, over all of its connections.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClientWire {
    messages: Vec<ClientMessage>,
}

impl ClientWire {
    /// The traffic in `log` (its other lines are skipped).
    pub(crate) fn of(log: &str) -> Self {
        Self {
            messages: im_wire::messages(log),
        }
    }

    /// The version the client bound `interface` at (the highest, if it bound it more than
    /// once), or `None` when it did not bind it.
    pub(crate) fn bound(&self, interface: &str) -> Option<u32> {
        self.messages
            .iter()
            .filter(|m| m.sent && m.interface == "wl_registry" && m.name == "bind")
            .filter_map(bind_of)
            .filter(|&(bound, _)| bound == interface)
            .map(|(_, version)| version)
            .max()
    }

    /// The events `name` of `interface` the client received.
    pub(crate) fn events<'a>(
        &'a self,
        interface: &'a str,
        name: &'a str,
    ) -> impl Iterator<Item = &'a ClientMessage> + 'a {
        self.messages
            .iter()
            .filter(move |m| !m.sent && m.interface == interface && m.name == name)
    }

    /// How many requests `name` of `interface` the client sent.
    pub(crate) fn requests(&self, interface: &str, name: &str) -> usize {
        self.messages
            .iter()
            .filter(|m| m.sent && m.interface == interface && m.name == name)
            .count()
    }

    /// Whether the client drew a layer surface: one of its `zwlr_layer_surface_v1` was
    /// configured, acknowledged the configure, and its `wl_surface` then committed a buffer
    /// (not `nil`) attached to it.
    pub(crate) fn presented_layer_surface(&self) -> bool {
        presented(&self.messages, Shell::Layer)
    }

    /// Whether the client drew an xdg toplevel: as [`Self::presented_layer_surface`], for an
    /// `xdg_surface` that has the toplevel role.
    pub(crate) fn presented_xdg_toplevel(&self) -> bool {
        presented(&self.messages, Shell::XdgToplevel)
    }

    /// The counts of `interfaces` alone, one line: each one's bound version, and how many of
    /// each of its events the client received, in name order (`-` for an interface it did not
    /// bind and received nothing of). Nothing of the messages' arguments.
    pub(crate) fn summary(&self, interfaces: &[&str]) -> String {
        let parts: Vec<String> = interfaces
            .iter()
            .map(|&interface| {
                let bound = self
                    .bound(interface)
                    .map_or(String::new(), |v| format!("@{v}"));
                let received = received_of(&self.messages, interface);
                if bound.is_empty() && received.is_empty() {
                    return format!("{interface} -");
                }
                let events: Vec<String> = received
                    .iter()
                    .map(|(name, n)| format!("{name} {n}"))
                    .collect();
                if events.is_empty() {
                    format!("{interface}{bound}")
                } else {
                    format!("{interface}{bound} ({})", events.join(", "))
                }
            })
            .collect();
        parts.join("; ")
    }
}

/// The interface and version of a `wl_registry.bind`'s arguments (`name, "interface",
/// version, new id …`).
fn bind_of(m: &ClientMessage) -> Option<(&str, u32)> {
    let interface = m.args.get(1)?.strip_prefix('"')?.strip_suffix('"')?;
    Some((interface, m.args.get(2)?.parse().ok()?))
}

/// A shell role whose drawing [`presented`] looks for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Shell {
    /// A `zwlr_layer_surface_v1`.
    Layer,
    /// An `xdg_surface` with the toplevel role.
    XdgToplevel,
}

impl Shell {
    /// The interface that is configured and acknowledges, and the request of another that
    /// makes it for a `wl_surface` (its new id first, the surface second).
    fn interface(self) -> (&'static str, (&'static str, &'static str)) {
        match self {
            Self::Layer => (
                "zwlr_layer_surface_v1",
                ("zwlr_layer_shell_v1", "get_layer_surface"),
            ),
            Self::XdgToplevel => ("xdg_surface", ("xdg_wm_base", "get_xdg_surface")),
        }
    }
}

/// One shell object of the role looked for, as its traffic goes.
#[derive(Copy, Clone, Debug)]
struct ShellObject {
    /// Its `wl_surface`.
    surface: u32,
    /// Whether it has the role (an `xdg_surface` takes the toplevel role after it is made).
    role: bool,
    configured: bool,
    acked: bool,
}

/// Whether `messages`, in their order, show a shell object of `shell` configured,
/// acknowledged and then drawn: its `wl_surface` committed a buffer (not `nil`) attached since
/// its last commit. The log merges the client's connections, whose ids repeat: an object is
/// followed from the request that made it, and forgotten when its id or its surface's is made
/// anew or destroyed.
fn presented(messages: &[ClientMessage], shell: Shell) -> bool {
    let (interface, maker) = shell.interface();
    let mut objects: BTreeMap<u32, ShellObject> = BTreeMap::new();
    let mut attached: BTreeMap<u32, bool> = BTreeMap::new();
    for m in messages {
        match (m.sent, m.interface.as_str(), m.name.as_str()) {
            (true, "wl_compositor", "create_surface") | (true, "wl_surface", "destroy") => {
                let surface = if m.name == "destroy" {
                    Some(m.id)
                } else {
                    m.args.first().and_then(|a| object_id(a))
                };
                if let Some(surface) = surface {
                    attached.remove(&surface);
                    objects.retain(|_, o| o.surface != surface);
                }
            }
            (true, i, n) if (i, n) == maker => {
                let made = m.args.first().and_then(|a| object_id(a));
                let surface = m.args.get(1).and_then(|a| object_id(a));
                if let (Some(id), Some(surface)) = (made, surface) {
                    objects.insert(
                        id,
                        ShellObject {
                            surface,
                            role: shell == Shell::Layer,
                            configured: false,
                            acked: false,
                        },
                    );
                }
            }
            (true, "xdg_surface", "get_toplevel") if shell == Shell::XdgToplevel => {
                if let Some(o) = objects.get_mut(&m.id) {
                    o.role = true;
                }
            }
            (false, i, "configure") if i == interface => {
                if let Some(o) = objects.get_mut(&m.id) {
                    o.configured = true;
                }
            }
            (true, i, "ack_configure") if i == interface => {
                if let Some(o) = objects.get_mut(&m.id) {
                    o.acked |= o.configured;
                }
            }
            (true, i, "destroy") if i == interface => {
                objects.remove(&m.id);
            }
            (true, "wl_surface", "attach") => {
                let buffer = m.args.first().is_some_and(|a| a != "nil");
                attached.insert(m.id, buffer);
            }
            (true, "wl_surface", "commit") => {
                let buffer = attached.remove(&m.id).unwrap_or(false);
                if buffer
                    && objects
                        .values()
                        .any(|o| o.surface == m.id && o.role && o.acked)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// The id of an object argument (`wl_surface#39`, `new id xdg_surface#48`), or `None` for
/// `nil`.
fn object_id(arg: &str) -> Option<u32> {
    let arg = arg.strip_prefix("new id ").unwrap_or(arg);
    arg.rsplit_once(['#', '@'])?.1.parse().ok()
}

/// How many of each event of `interface` `messages` received, by name.
fn received_of<'a>(messages: &'a [ClientMessage], interface: &str) -> BTreeMap<&'a str, usize> {
    let mut counts = BTreeMap::new();
    for m in messages
        .iter()
        .filter(|m| !m.sent && m.interface == interface)
    {
        *counts.entry(m.name.as_str()).or_insert(0) += 1;
    }
    counts
}

/// Synthetic traffic of a shell surface, drawn or not (the tests of the clients' judges).
#[cfg(test)]
pub(crate) mod samples {
    /// What a sample's shell surface leaves out of being drawn.
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub(crate) enum Lack {
        /// Nothing: configured, acknowledged, a buffer attached and committed.
        Nothing,
        /// The configure is not acknowledged.
        Ack,
        /// The buffer attached is `nil`.
        Buffer,
        /// The buffer is attached but never committed.
        Commit,
        /// The buffer is attached and committed on another `wl_surface`.
        Surface,
    }

    /// Two surfaces made (`wl_surface#39` and `#40`), the first given its role by `role`.
    fn made(role: &str) -> String {
        format!(
            "[1.000] {{Default Queue}}  -> wl_compositor#8.create_surface(new id wl_surface#39)\n\
             [1.001] {{Default Queue}}  -> wl_compositor#8.create_surface(new id wl_surface#40)\n\
             {role}\
             [1.003] {{Default Queue}}  -> wl_surface#39.commit()\n"
        )
    }

    /// What follows the configure of `role`#`id`, short of `lack`.
    fn drawn(role: &str, id: u32, lack: Lack) -> String {
        let mut log = String::new();
        if lack != Lack::Ack {
            log.push_str(&format!(
                "[1.005] {{Default Queue}}  -> {role}#{id}.ack_configure(6)\n"
            ));
        }
        let (surface, buffer) = match lack {
            Lack::Surface => (40, "wl_buffer#44"),
            Lack::Buffer => (39, "nil"),
            _ => (39, "wl_buffer#44"),
        };
        log.push_str(&format!(
            "[1.006] {{mesa egl surface queue}}  -> wl_surface#{surface}.attach({buffer}, 0, 0)\n"
        ));
        if lack != Lack::Commit {
            log.push_str(&format!(
                "[1.007] {{mesa egl surface queue}}  -> wl_surface#{surface}.commit()\n"
            ));
        }
        log
    }

    /// A layer surface on `wl_surface#39`, configured, short of `lack`.
    pub(crate) fn layer_surface(lack: Lack) -> String {
        made(
            "[1.002] {Default Queue}  -> zwlr_layer_shell_v1#36.get_layer_surface(new id \
             zwlr_layer_surface_v1#42, wl_surface#39, nil, 2, \"a, b\")\n",
        ) + "[1.004] {Default Queue} zwlr_layer_surface_v1#42.configure(6, 1920, 26)\n"
            + &drawn("zwlr_layer_surface_v1", 42, lack)
    }

    /// An xdg toplevel on `wl_surface#39`, configured, short of `lack`.
    pub(crate) fn xdg_toplevel(lack: Lack) -> String {
        made(
            "[1.002] {Default Queue}  -> xdg_wm_base#26.get_xdg_surface(new id xdg_surface#48, \
             wl_surface#39)\n\
             [1.002] {Default Queue}  -> xdg_surface#48.get_toplevel(new id xdg_toplevel#49)\n",
        ) + "[1.004] {Default Queue} xdg_toplevel#49.configure(0, 0, array[0])\n\
             [1.004] {Default Queue} xdg_surface#48.configure(6)\n"
            + &drawn("xdg_surface", 48, lack)
    }
}

#[cfg(test)]
mod tests {
    use super::samples::{Lack, layer_surface, xdg_toplevel};
    use super::*;

    const LOG: &str = "\
[1234567.001]  -> wl_display#1.get_registry(new id wl_registry#2)
[1234567.010] wl_registry#2.global(9, \"zwlr_foreign_toplevel_manager_v1\", 3)
[1234567.020]  -> wl_registry#2.bind(9, \"zwlr_foreign_toplevel_manager_v1\", 3, new id [unknown]#12)
[1234567.021]  -> wl_registry#2.bind(4, \"wl_seat\", 7, new id [unknown]#13)
[1234567.030] zwlr_foreign_toplevel_manager_v1#12.toplevel(new id zwlr_foreign_toplevel_handle_v1#4278190080)
[1234567.031] zwlr_foreign_toplevel_handle_v1#4278190080.title(\"a, b\")
[1234567.032] zwlr_foreign_toplevel_handle_v1#4278190080.state(array[4])
[1234567.033] zwlr_foreign_toplevel_handle_v1#4278190080.done()
[1234567.040] {Default Queue} zwlr_foreign_toplevel_handle_v1#4278190081.state(array[0])
[1234567.050]  -> zwlr_foreign_toplevel_handle_v1#4278190080.activate(wl_seat#13)
waybar: some other line
[1234568.001]  -> wl_display#1.get_registry(new id wl_registry#2)
[1234568.020]  -> wl_registry#2.bind(9, \"zwlr_foreign_toplevel_manager_v1\", 2, new id [unknown]#12)
";

    #[test]
    fn binds_are_read_with_their_versions_the_highest_of_two() {
        let wire = ClientWire::of(LOG);
        assert_eq!(wire.bound("zwlr_foreign_toplevel_manager_v1"), Some(3));
        assert_eq!(wire.bound("wl_seat"), Some(7));
        assert_eq!(wire.bound("ext_workspace_manager_v1"), None);
    }

    #[test]
    fn events_and_requests_are_counted_by_interface_and_name() {
        let wire = ClientWire::of(LOG);
        let states: Vec<&str> = wire
            .events("zwlr_foreign_toplevel_handle_v1", "state")
            .map(|m| m.args[0].as_str())
            .collect();
        assert_eq!(states, ["array[4]", "array[0]"]);
        assert_eq!(
            wire.events("zwlr_foreign_toplevel_handle_v1", "title")
                .count(),
            1
        );
        assert_eq!(
            wire.requests("zwlr_foreign_toplevel_handle_v1", "activate"),
            1
        );
        assert_eq!(wire.requests("zwlr_foreign_toplevel_handle_v1", "state"), 0);
        assert_eq!(wire.requests("wl_registry", "bind"), 3);
    }

    #[test]
    fn the_summary_holds_counts_and_versions_but_no_argument() {
        let wire = ClientWire::of(LOG);
        let summary = wire.summary(&[
            "zwlr_foreign_toplevel_manager_v1",
            "zwlr_foreign_toplevel_handle_v1",
            "ext_workspace_manager_v1",
        ]);
        assert_eq!(
            summary,
            "zwlr_foreign_toplevel_manager_v1@3 (toplevel 1); \
             zwlr_foreign_toplevel_handle_v1 (done 1, state 2, title 1); \
             ext_workspace_manager_v1 -"
        );
        assert!(!summary.contains("a, b"));
    }

    const LACKS: [Lack; 4] = [Lack::Ack, Lack::Buffer, Lack::Commit, Lack::Surface];

    /// A shell surface is drawn once it acknowledged a configure and its own `wl_surface`
    /// committed a buffer: whatever lacks of that, it is not.
    #[test]
    fn a_shell_surface_is_drawn_once_its_own_surface_commits_a_buffer_after_the_ack() {
        assert!(ClientWire::of(&layer_surface(Lack::Nothing)).presented_layer_surface());
        assert!(ClientWire::of(&xdg_toplevel(Lack::Nothing)).presented_xdg_toplevel());
        for lack in LACKS {
            assert!(
                !ClientWire::of(&layer_surface(lack)).presented_layer_surface(),
                "a layer surface lacking {lack:?}"
            );
            assert!(
                !ClientWire::of(&xdg_toplevel(lack)).presented_xdg_toplevel(),
                "an xdg toplevel lacking {lack:?}"
            );
        }
    }

    /// The roles are told apart: a layer surface is no toplevel, nor an xdg surface without
    /// the toplevel role (a popup's).
    #[test]
    fn a_drawn_layer_surface_or_popup_is_no_toplevel() {
        let layer = ClientWire::of(&layer_surface(Lack::Nothing));
        assert!(!layer.presented_xdg_toplevel());
        let toplevel = ClientWire::of(&xdg_toplevel(Lack::Nothing));
        assert!(!toplevel.presented_layer_surface());
        let popup = xdg_toplevel(Lack::Nothing).replace(
            "xdg_surface#48.get_toplevel(new id xdg_toplevel#49)",
            "xdg_surface#48.get_popup(new id xdg_popup#49, nil, xdg_positioner#50)",
        );
        assert!(!ClientWire::of(&popup).presented_xdg_toplevel());
    }

    /// The log merges the client's connections, whose ids repeat: a surface made anew under
    /// a shell surface's id is not that shell surface's.
    #[test]
    fn a_surface_made_anew_under_the_same_id_is_another() {
        let log = layer_surface(Lack::Commit)
            + "[2.000]  -> wl_compositor#8.create_surface(new id wl_surface#39)\n\
               [2.001]  -> wl_surface#39.attach(wl_buffer#44, 0, 0)\n\
               [2.002]  -> wl_surface#39.commit()\n";
        assert!(!ClientWire::of(&log).presented_layer_surface());
    }
}
