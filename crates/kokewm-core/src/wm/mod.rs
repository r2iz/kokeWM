// SPDX-License-Identifier: GPL-3.0-or-later
//! Window management bookkeeping, independent of the protocol objects it manages: the
//! registry of windows, and the window manager's core (`Windows`: places, the stack, the
//! policy's focus, minimized and hidden windows) with the operations it applies, the
//! outputs a window can be on (`Desk`), the batches of operations that wait for new window
//! sizes (`txn`), the geometry of the user's move
//! or resize (`interactive`), and how a move snaps a window or takes it out of a maximize
//! (`snap`); and the list of the mapped toplevels other programs are shown (`export`).

mod arrivals;
mod desk;
pub(crate) mod export;
mod focus;
pub(crate) mod groups;
mod home;
pub(crate) mod interactive;
pub(crate) mod ops;
mod registry;
pub(crate) mod snap;
mod stack;
pub(crate) mod turn;
pub(crate) mod txn;
mod windows;

pub(crate) use arrivals::{Arrival, ArrivalTicket};
pub(crate) use desk::Desk;
pub(crate) use home::Home;
pub use registry::{WindowId, WindowRegistry};
pub use windows::Windows;
pub(crate) use windows::{ClientFacts, Snapshot, ToplevelTag, WindowView};
