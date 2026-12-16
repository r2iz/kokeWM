// SPDX-License-Identifier: GPL-3.0-or-later
//! kokewm's protocol traffic with the host, as `WAYLAND_DEBUG=client` prints it to kokewm's
//! standard error (wayland-backend's format: `[time][rs] -> interface@id.request(args)` for
//! requests and `[time][rs] <- interface@id.event, (args)` for events), and what it says
//! about the host window and the host buffers. The host connection has one surface: the
//! window.

/// One message of the host connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WireMessage {
    /// A request kokewm sent (else an event it received).
    pub(crate) sent: bool,
    pub(crate) interface: String,
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
}

/// What happened to the host window, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WindowEvent {
    /// `xdg_toplevel.configure` (the suggested size, 0 for "choose") completed by
    /// `xdg_surface.configure` with its serial.
    Configure { serial: u32, size: (i32, i32) },
    /// `wl_surface.commit`, with what the requests since the previous commit set.
    Commit {
        ack: Option<u32>,
        /// A buffer was attached.
        buffer: bool,
        /// The attached buffer's size in pixels, from its `create_immed`.
        size: Option<(i32, i32)>,
        /// The viewport destination in effect (it persists across commits).
        dst: Option<(i32, i32)>,
        /// `damage_buffer` rectangles `[x, y, w, h]`.
        damage: Vec<[i32; 4]>,
    },
    /// A frame callback of the window is done.
    FrameDone,
}

/// True if `line` is a message of the host connection.
pub(crate) fn is_wire_line(line: &str) -> bool {
    message(line).is_some()
}

/// The host connection's messages in `log` (other lines are skipped).
pub(crate) fn messages(log: &str) -> Vec<WireMessage> {
    log.lines().filter_map(message).collect()
}

/// The host window's configures, commits and frame dones, in order.
pub(crate) fn window_events(messages: &[WireMessage]) -> Vec<WindowEvent> {
    let mut events = Vec::new();
    let mut toplevel_size = None;
    let mut ack = None;
    let mut buffer = None;
    let mut buffer_sizes = std::collections::HashMap::new();
    let mut dst = None;
    let mut damage = Vec::new();
    let mut frame_callbacks = Vec::new();
    for m in messages {
        match (m.sent, m.interface.as_str(), m.name.as_str()) {
            (false, "xdg_toplevel", "configure") => {
                toplevel_size = Some((int(m, 0), int(m, 1)));
            }
            (false, "xdg_surface", "configure") => events.push(WindowEvent::Configure {
                serial: uint(m, 0),
                size: toplevel_size.take().unwrap_or((0, 0)),
            }),
            (true, "xdg_surface", "ack_configure") => ack = Some(uint(m, 0)),
            (true, "zwp_linux_buffer_params_v1", "create_immed") => {
                buffer_sizes.insert(object_id(&m.args[0]), (int(m, 1), int(m, 2)));
            }
            (true, "wl_surface", "attach") => {
                buffer = m
                    .args
                    .first()
                    .filter(|a| *a != "null")
                    .map(|a| object_id(a));
            }
            (true, "wl_surface", "damage_buffer") => {
                damage.push([int(m, 0), int(m, 1), int(m, 2), int(m, 3)]);
            }
            (true, "wp_viewport", "set_destination") => dst = Some((int(m, 0), int(m, 1))),
            (true, "wl_surface", "frame") => frame_callbacks.push(object_id(&m.args[0])),
            (true, "wl_surface", "commit") => events.push(WindowEvent::Commit {
                ack: ack.take(),
                buffer: buffer.is_some(),
                size: buffer.take().and_then(|id| buffer_sizes.get(&id).copied()),
                dst,
                damage: std::mem::take(&mut damage),
            }),
            (false, "wl_callback", "done") if frame_callbacks.contains(&m.id) => {
                frame_callbacks.retain(|&id| id != m.id);
                events.push(WindowEvent::FrameDone);
            }
            _ => {}
        }
    }
    events
}

/// The modifiers of the host buffers kokewm registered for presenting
/// (`zwp_linux_buffer_params_v1.create_immed`; the start-up probe uses `create`), in order.
pub(crate) fn presented_modifiers(messages: &[WireMessage]) -> Vec<u64> {
    let mut params: Vec<(u32, u64)> = Vec::new();
    let mut modifiers = Vec::new();
    for m in messages.iter().filter(|m| m.sent) {
        match (m.interface.as_str(), m.name.as_str()) {
            ("zwp_linux_buffer_params_v1", "add") => {
                let modifier = (u64::from(uint(m, 4)) << 32) | u64::from(uint(m, 5));
                params.push((m.id, modifier));
            }
            ("zwp_linux_buffer_params_v1", "create_immed") => {
                if let Some(&(_, modifier)) = params.iter().rev().find(|(id, _)| *id == m.id) {
                    modifiers.push(modifier);
                }
            }
            _ => {}
        }
    }
    modifiers
}

/// The message in `line`, if it is one of the host connection.
pub(crate) fn message(line: &str) -> Option<WireMessage> {
    let rest = line.strip_prefix('[')?;
    let (_, rest) = rest.split_once("][rs]")?;
    let (sent, rest) = if let Some(r) = rest.strip_prefix(" -> ") {
        (true, r)
    } else {
        (false, rest.strip_prefix(" <- ")?)
    };
    let (interface, rest) = rest.split_once('@')?;
    let (id, rest) = rest.split_once('.')?;
    let open = rest.find('(')?;
    let name = rest[..open].trim_end_matches([',', ' ']);
    let args = rest[open + 1..].strip_suffix(')')?;
    Some(WireMessage {
        sent,
        interface: interface.to_owned(),
        id: id.parse().ok()?,
        name: name.to_owned(),
        args: split_args(args),
    })
}

/// Splits `a, [1, 2], Some("x, y")` at the commas outside brackets and quotes.
fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quoted = false;
    let mut current = String::new();
    for c in args.chars() {
        match c {
            '"' => quoted = !quoted,
            '[' | '(' if !quoted => depth += 1,
            ']' | ')' if !quoted => depth -= 1,
            ',' if !quoted && depth == 0 => {
                out.push(current.trim().to_owned());
                current.clear();
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_owned());
    }
    out
}

fn int(m: &WireMessage, i: usize) -> i32 {
    arg(m, i)
        .parse()
        .unwrap_or_else(|_| panic!("argument {i} of {m:?} is no int"))
}

fn uint(m: &WireMessage, i: usize) -> u32 {
    arg(m, i)
        .parse()
        .unwrap_or_else(|_| panic!("argument {i} of {m:?} is no uint"))
}

fn arg(m: &WireMessage, i: usize) -> &str {
    m.args
        .get(i)
        .unwrap_or_else(|| panic!("{m:?} has no argument {i}"))
}

/// The id of `interface@id`.
fn object_id(arg: &str) -> u32 {
    arg.rsplit_once('@')
        .and_then(|(_, id)| id.parse().ok())
        .unwrap_or_else(|| panic!("{arg:?} is no object"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
2026-09-29T15:07:31.814854Z  INFO kokewm_core::app::nested: listening socket=\"kokewm-0\"
[2327026.023][rs] -> zwp_linux_buffer_params_v1@11.add(21, 0, 0, 256, 0, 0)
[2327026.049][rs] -> zwp_linux_buffer_params_v1@11.create(64, 64, 875713112, 0)
[2327028.328][rs] <- xdg_toplevel@22.configure, (0, 0, [])
[2327028.361][rs] <- xdg_surface@21.configure, (3)
[2327029.001][rs] -> zwp_linux_buffer_params_v1@30.add(23, 0, 0, 7680, 16777216, 12)
[2327029.002][rs] -> zwp_linux_buffer_params_v1@30.add(24, 1, 8294400, 1024, 16777216, 12)
[2327029.003][rs] -> zwp_linux_buffer_params_v1@30.create_immed(wl_buffer@12, 1280, 800, 875713112, 0)
[2327030.905][rs] -> wl_surface@10.attach(wl_buffer@12, 0, 0)
[2327030.933][rs] -> wl_surface@10.damage_buffer(0, 0, 1280, 800)
[2327030.953][rs] -> wp_viewport@20.set_destination(1280, 800)
[2327030.970][rs] -> wl_surface@10.frame(wl_callback@13)
[2327030.988][rs] -> xdg_surface@21.ack_configure(3)
[2327031.002][rs] -> wl_surface@10.commit()
[2327031.342][rs] <- wp_fractional_scale_v1@19.preferred_scale, (120)
[2327031.353][rs] <- wl_callback@7.done, (1)
[2327031.360][rs] <- wl_callback@13.done, (326275111)
[2327031.399][rs] <- xdg_toplevel@22.configure, (1920, 1080, [1, 0, 0, 0, 4, 0, 0, 0])
[2327031.433][rs] <- xdg_surface@21.configure, (4)
[2327031.500][rs] <- wl_registry@2.global, (13, Some(\"xdg_wm_base\"), 5)
[2331610.995][rs] -> wl_surface@10.frame(wl_callback@11)
[2331611.016][rs] -> xdg_surface@21.ack_configure(4)
[2331611.031][rs] -> wl_surface@10.commit()
";

    #[test]
    fn lines_parse_into_messages_and_other_lines_are_skipped() {
        let messages = messages(LOG);
        assert_eq!(messages.len(), 22);
        assert!(!is_wire_line(LOG.lines().next().unwrap()));
        assert_eq!(
            messages[2],
            WireMessage {
                sent: false,
                interface: "xdg_toplevel".into(),
                id: 22,
                name: "configure".into(),
                args: vec!["0".into(), "0".into(), "[]".into()],
            }
        );
        let global = messages.iter().find(|m| m.name == "global").unwrap();
        assert_eq!(global.args, ["13", "Some(\"xdg_wm_base\")", "5"]);
        let commit = messages.iter().find(|m| m.name == "commit").unwrap();
        assert!(commit.sent && commit.args.is_empty());
    }

    #[test]
    fn window_events_follow_the_surface_and_its_frame_callbacks() {
        let events = window_events(&messages(LOG));
        assert_eq!(
            events,
            [
                WindowEvent::Configure {
                    serial: 3,
                    size: (0, 0)
                },
                WindowEvent::Commit {
                    ack: Some(3),
                    buffer: true,
                    size: Some((1280, 800)),
                    dst: Some((1280, 800)),
                    damage: vec![[0, 0, 1280, 800]],
                },
                WindowEvent::FrameDone,
                WindowEvent::Configure {
                    serial: 4,
                    size: (1920, 1080)
                },
                WindowEvent::Commit {
                    ack: Some(4),
                    buffer: false,
                    size: None,
                    dst: Some((1280, 800)),
                    damage: vec![],
                },
            ],
            "the done of the sync callback 7 is not the window's"
        );
    }

    #[test]
    fn presented_modifiers_skip_the_probe() {
        assert_eq!(presented_modifiers(&messages(LOG)), [0x0100_0000_0000_000c]);
    }
}
