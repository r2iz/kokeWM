// SPDX-License-Identifier: GPL-3.0-or-later
//! The hotplug events of the KMS device (m2-plan 3.25, 4.10): udev's change events of the
//! device, as one fact for the app ([`ConnectorsChanged`]), which reads the connectors
//! again and hands them to its debouncer (`output::hotplug`). Nothing here probes a
//! connector.
//!
//! Only [`ConnectorWatch`] listens to udev, and only in a TTY session: the tests send the
//! fact through the testkit's `FakeUdev`.

use std::io;

use calloop::{EventSource, Poll, PostAction, Readiness, Token, TokenFactory};
use smithay::backend::udev::{UdevBackend, UdevEvent};

/// The connectors of the KMS device may have changed (the kernel's hotplug event).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConnectorsChanged;

/// udev's events of one KMS device, as [`ConnectorsChanged`]: an event source for the app's
/// loop.
pub(crate) struct ConnectorWatch {
    udev: UdevBackend,
    /// The device number of the KMS device's node.
    device: u64,
}

impl ConnectorWatch {
    /// Listens to udev's events of the DRM devices of `seat`, and passes on those of the
    /// device of number `device`.
    pub(crate) fn open(seat: &str, device: u64) -> io::Result<Self> {
        Ok(Self {
            udev: UdevBackend::new(seat)?,
            device,
        })
    }
}

impl EventSource for ConnectorWatch {
    type Event = ConnectorsChanged;
    type Metadata = ();
    type Ret = ();
    type Error = io::Error;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        mut callback: F,
    ) -> io::Result<PostAction>
    where
        F: FnMut(ConnectorsChanged, &mut ()),
    {
        let device = self.device;
        self.udev.process_events(readiness, token, |event, _| {
            if changes_connectors(&event, device) {
                callback(ConnectorsChanged, &mut ());
            }
        })
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.udev.register(poll, factory)
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.udev.reregister(poll, factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.udev.unregister(poll)
    }
}

/// Whether `event` says that the connectors of the device of number `device` may have
/// changed: a change of that device. Its removal is not one (kokeWM does not recover a lost
/// device, m2-plan 3.41).
fn changes_connectors(event: &UdevEvent, device: u64) -> bool {
    match event {
        UdevEvent::Changed { device_id } => *device_id == device,
        UdevEvent::Removed { device_id } => {
            if *device_id == device {
                tracing::error!("the KMS device was removed");
            }
            false
        }
        UdevEvent::Added { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use smithay::backend::udev::UdevEvent;

    use super::changes_connectors;

    const CARD1: u64 = 0xe201;

    #[test]
    fn only_a_change_of_the_kms_device_changes_its_connectors() {
        let changed = |device_id| UdevEvent::Changed { device_id };

        assert!(changes_connectors(&changed(CARD1), CARD1));
        assert!(!changes_connectors(&changed(0xe200), CARD1), "another card");
        assert!(!changes_connectors(
            &UdevEvent::Added {
                device_id: CARD1,
                path: PathBuf::from("/dev/dri/card1"),
            },
            CARD1
        ));
        assert!(!changes_connectors(
            &UdevEvent::Removed { device_id: CARD1 },
            CARD1
        ));
    }
}
