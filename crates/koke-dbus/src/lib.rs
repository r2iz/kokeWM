// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's D-Bus faces (m3-plan 3 の 17, 4.4; ADR-024): an adapter that owns the D-Bus side
//! on a thread of its own and asks the compositor for what it answers.
//!
//! The app gives a [`DbusConfig`] (the session bus's address and the [`Faces`] to publish:
//! koke-dbus never looks for a bus itself), the compositor's side of the faces
//! ([`mutter::MutterBackend`]) and a sender of [`DbusEvent`]s, and gets a [`DbusService`]
//! (the thread, ended when dropped) and a [`mutter::MutterHandle`] to tell the faces of its
//! changes. Questions reach the compositor as typed calls whose [`Reply`] it fills from its
//! own thread; the D-Bus thread waits for each with a deadline and never blocks. On the
//! system bus, when the config asks for it, the same thread holds logind's delay inhibitor
//! of sleep, tells the app of each sleep and follows the lock of its session ([`logind`]).
//! kokeWM is also a portal backend of its own, for global shortcuts ([`shortcuts`]; ADR-037).
//! zbus stays inside: no zbus type or
//! error is part of this API (ADR-007, M3-0 addendum 1).
#![warn(missing_docs)]

mod address;
mod bus_socket;
mod caller;
mod config;
mod deadline;
mod error;
mod event;
#[cfg(test)]
mod log_capture;
pub mod logind;
pub mod mutter;
mod publish;
mod reply;
mod service;
pub mod shortcuts;

pub use address::{AddressError, BusAddress};
pub use config::{DEFAULT_ANSWER_DEADLINE, DEFAULT_CALL_DEADLINE, DbusConfig, Face, Faces};
pub use error::DbusError;
pub use event::DbusEvent;
pub use reply::{Answer, Reply, ReplyError};
pub use service::DbusService;
