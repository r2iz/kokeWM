// SPDX-License-Identifier: GPL-3.0-or-later
//! The hotplug events of a fake KMS device: what `backend::tty::udev::ConnectorWatch` hands
//! the TTY app from udev, sent by the test through the app's loop (never the real udev
//! monitor in tests).

use calloop::channel::{Channel, Sender, channel};

use crate::backend::tty::udev::ConnectorsChanged;

/// Sends the TTY app the hotplug events of its fake KMS device.
pub(crate) struct FakeUdev {
    sender: Sender<ConnectorsChanged>,
}

impl FakeUdev {
    /// A fake udev, and the event source the app's loop takes its events from.
    pub(crate) fn new() -> (Self, Channel<ConnectorsChanged>) {
        let (sender, events) = channel();
        (Self { sender }, events)
    }

    /// The device says its connectors may have changed; the app's loop delivers it.
    pub(crate) fn connectors_changed(&self) {
        self.sender
            .send(ConnectorsChanged)
            .expect("the app's loop takes the fake udev's events");
    }
}
