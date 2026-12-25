// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY backend: facts and operations about the TTY display target (M1a stage 4).
//!
//! It finds the GPU nodes, opens the KMS device through the seat, reads its connectors,
//! chooses the connector, mode and CRTC to drive (pure), and pauses, resumes and switches
//! virtual terminals with the seat. It takes the seat's input devices with libinput
//! (`input`), and passes on the device's hotplug events from udev (`udev`). It leases
//! connectors to a client (`lease`). It knows
//! neither the app layer nor the output presenters: the KMS surface and the GBM device it
//! creates are handed over as Smithay types. koke-timing's `VblankClock` paces the frames.

pub(crate) mod atomic_plan;
pub(crate) mod card;
pub(crate) mod color;
pub(crate) mod device_test;
pub(crate) mod dp_link;
pub(crate) mod edid;
pub(crate) mod error;
pub(crate) mod input;
pub(crate) mod kms;
pub(crate) mod lease;
pub(crate) mod node;
pub(crate) mod output_choice;
pub(crate) mod seat;
pub(crate) mod udev;
