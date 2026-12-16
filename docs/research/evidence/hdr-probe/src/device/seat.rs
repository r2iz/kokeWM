// SPDX-License-Identifier: GPL-3.0-or-later
//! The primary node opened through the seat (libseat; logind on this machine): the seat must
//! become active within a limit, the device's fd is the DRM master that logind made, and the
//! seat's events say when the session is paused. The atomic client capabilities are set at
//! once; the probe stops if either fails (plan 4, step 1).

use std::cell::Cell;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use drm::ClientCapability;
use drm::Device as _;
use libseat::{Seat, SeatEvent};

use super::DeviceError;
use crate::atomic::Errno;
use crate::kms::Clock;

/// The seat and the primary node opened through it.
pub(crate) struct SeatCard {
    /// A duplicate of the device's fd (the same open file, so the same DRM master), for the
    /// ioctls; the seat's own device is kept only to close it through the seat.
    fd: OwnedFd,
    device: Option<libseat::Device>,
    seat: Seat,
    /// A duplicate of the seat's connection fd, to poll it beside the device.
    seat_fd: OwnedFd,
    active: Rc<Cell<bool>>,
}

impl SeatCard {
    /// Opens the seat, waits up to `wait` (by `clock`) for it to become active, then opens
    /// `path` through it with the atomic client capabilities. Returns the time waited.
    pub(crate) fn open(
        path: &Path,
        wait: Duration,
        clock: &impl Clock,
    ) -> Result<(Self, Duration), DeviceError> {
        let active = Rc::new(Cell::new(false));
        let flag = active.clone();
        let mut seat = Seat::open(move |seat, event| match event {
            SeatEvent::Enable => flag.set(true),
            SeatEvent::Disable => {
                flag.set(false);
                let _ = seat.disable();
            }
        })
        .map_err(|e| DeviceError::Seat(Errno(e.0)))?;
        let started = clock.now();
        while !active.get() {
            if clock.now().saturating_sub(started) >= wait {
                return Err(DeviceError::SeatInactive(wait));
            }
            seat.dispatch(100)
                .map_err(|e| DeviceError::Seat(Errno(e.0)))?;
        }
        let waited = clock.now().saturating_sub(started);
        let seat_fd = seat
            .get_fd()
            .map_err(|e| DeviceError::Seat(Errno(e.0)))?
            .try_clone_to_owned()
            .map_err(DeviceError::Query)?;
        let device = seat.open_device(&path).map_err(|e| DeviceError::Open {
            path: path.to_owned(),
            errno: Errno(e.0),
        })?;
        let fd = device
            .as_fd()
            .try_clone_to_owned()
            .map_err(DeviceError::Query)?;
        let card = SeatCard {
            fd,
            device: Some(device),
            seat,
            seat_fd,
            active,
        };
        for (capability, name) in [
            (ClientCapability::UniversalPlanes, "UNIVERSAL_PLANES"),
            (ClientCapability::Atomic, "ATOMIC"),
        ] {
            card.set_client_capability(capability, true)
                .map_err(|source| DeviceError::ClientCapability {
                    capability: name,
                    source,
                })?;
        }
        Ok((card, waited))
    }

    /// Handles the seat's pending events without waiting; whether the session is active.
    /// A failed dispatch is an error, not a pause: the fd may still be the DRM master.
    pub(crate) fn dispatch(&mut self) -> io::Result<bool> {
        self.seat
            .dispatch(0)
            .map_err(|e| io::Error::from_raw_os_error(e.0))?;
        Ok(self.active.get())
    }

    /// The seat's connection, readable when it has events.
    pub(crate) fn seat_fd(&self) -> BorrowedFd<'_> {
        self.seat_fd.as_fd()
    }
}

impl AsFd for SeatCard {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl drm::Device for SeatCard {}

impl drm::control::Device for SeatCard {}

impl Drop for SeatCard {
    fn drop(&mut self) {
        if let Some(device) = self.device.take() {
            let _ = self.seat.close_device(device);
        }
    }
}
