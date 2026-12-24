// SPDX-License-Identifier: GPL-3.0-or-later
//! The server side of EI, libei's protocol, on sockets the portal hands to its clients
//! (ADR-042): a client that emulates input ([`sender::EiSender`]) is offered devices for the
//! desktop it sees, and its requests come out as [`sender::EiInput`]s in the desktop's
//! coordinates; one that receives input ([`receiver::EiReceiver`]) is sent what the user does
//! while a capture goes on.
//!
//! Pure protocol: the app gives the [`Desk`] the devices are made for, reads a connection
//! when its socket is readable, and decides what the input does. No connection blocks, and
//! what a client may make the compositor keep is bounded. The wire is `reis`'s.

mod keymap;
mod link;
pub(crate) mod receiver;
mod relay;
pub(crate) mod sender;
#[cfg(test)]
mod tests;

use koke_geom::{GlobalLogical, Rect};
use reis::eis;
use reis::request::{Connection, Device};

pub(crate) use keymap::EiKeymap;
pub(crate) use link::EiGone;

/// The name of the seat the devices are on.
const SEAT: &str = "seat0";

/// The desktop a connection's devices are made for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Desk {
    /// Where an absolute pointer may be: the outputs.
    pub(crate) regions: Vec<Region>,
    /// The seat's keymap; no keyboard is offered without one.
    pub(crate) keymap: Option<EiKeymap>,
    pub(crate) modifiers: Modifiers,
}

/// An output as an absolute pointer's region.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Region {
    /// The name the output's screen cast has too (`mapping-id`), by which a client finds the
    /// region of the stream it shows.
    pub(crate) mapping_id: String,
    pub(crate) area: Rect<i32, GlobalLogical>,
    /// Physical pixels per logical one.
    pub(crate) scale: f64,
}

/// The seat's modifiers, as xkb's masks.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Modifiers {
    pub(crate) depressed: u32,
    pub(crate) latched: u32,
    pub(crate) locked: u32,
    pub(crate) group: u32,
}

impl Modifiers {
    /// Tells the client of `connection` the modifiers of its keyboard `device`.
    fn tell(self, connection: &Connection, device: &Device) {
        if let Some(keyboard) = device.interface::<eis::Keyboard>() {
            connection.with_next_serial(|serial| {
                keyboard.modifiers(
                    serial,
                    self.depressed,
                    self.locked,
                    self.latched,
                    self.group,
                );
            });
        }
    }
}

/// All one frame scrolls, horizontal first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Scroll {
    /// In logical pixels.
    pub(crate) smooth: [f64; 2],
    /// In 120ths of a wheel's step.
    pub(crate) v120: [i32; 2],
    pub(crate) stop: [bool; 2],
}

/// The kinds of device a client is let use.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Kinds {
    pub(crate) keyboard: bool,
    pub(crate) pointer: bool,
}
