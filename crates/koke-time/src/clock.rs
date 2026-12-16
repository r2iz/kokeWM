// SPDX-License-Identifier: GPL-3.0-or-later
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::MonoTime;

/// A source of the current monotonic time.
pub trait Clock {
    /// The current time.
    fn now(&self) -> MonoTime;
}

impl<C: Clock + ?Sized> Clock for &C {
    fn now(&self) -> MonoTime {
        (**self).now()
    }
}

impl<C: Clock + ?Sized> Clock for Rc<C> {
    fn now(&self) -> MonoTime {
        (**self).now()
    }
}

impl<C: Clock + ?Sized> Clock for Arc<C> {
    fn now(&self) -> MonoTime {
        (**self).now()
    }
}

/// A clock that only moves when told to; for tests and simulation.
#[derive(Debug)]
pub struct ManualClock {
    now: Mutex<MonoTime>,
}

impl ManualClock {
    /// A clock that reads `start` until moved.
    pub fn new(start: MonoTime) -> Self {
        ManualClock {
            now: Mutex::new(start),
        }
    }

    /// Moves the clock forward by `d`.
    ///
    /// # Panics
    /// If the resulting time overflows.
    pub fn advance(&self, d: Duration) {
        let mut now = self.lock();
        *now = now
            .checked_add(d)
            .unwrap_or_else(|| panic!("ManualClock overflow: {:?} + {d:?}", *now));
    }

    /// Moves the clock to `t`.
    ///
    /// # Panics
    /// If `t` is earlier than the current time.
    pub fn set(&self, t: MonoTime) {
        let mut now = self.lock();
        assert!(
            t >= *now,
            "ManualClock cannot go backwards: {:?} -> {t:?}",
            *now
        );
        *now = t;
    }

    // A panic in `advance` or `set` leaves the time unchanged, so a poisoned lock is still valid.
    fn lock(&self) -> MutexGuard<'_, MonoTime> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for ManualClock {
    fn now(&self) -> MonoTime {
        *self.lock()
    }
}
