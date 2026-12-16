// SPDX-License-Identifier: GPL-3.0-or-later
//! The event source that tells the loop to reload the configuration: the file's changes
//! (`ConfigWatcher`) wait out a quiet time (`Debounce`, on a timerfd) and then come as one
//! [`ConfigChanged`].

use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::Path;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::{EventSource, Interest, Mode, Poll, PostAction, Readiness, Token, TokenFactory};
use koke_time::{Clock as _, MonoTime};
use rustix::time::{
    Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
    timerfd_settime,
};

use crate::app::clock::MonotonicClock;
use crate::config::{CONFIG_FILE, ConfigWatcher, Debounce};

/// The configuration file changed, and has been quiet since.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfigChanged;

/// Emits [`ConfigChanged`] once `config.toml` of a directory has been quiet for a while
/// after it changed. Problems of the watch are logged; the source then ends.
#[derive(Debug)]
pub(crate) struct ConfigSource {
    watcher: ConfigWatcher,
    /// The watcher's inotify instance, as the loop polls it.
    changes: Generic<OwnedFd>,
    /// A timerfd on CLOCK_MONOTONIC at the debounce's deadline.
    quiet: Generic<OwnedFd>,
    debounce: Debounce,
}

impl ConfigSource {
    /// Watches `config.toml` in `dir` (which must exist), with `quiet` time after changes.
    pub(crate) fn new(dir: &Path, quiet: Duration) -> io::Result<Self> {
        let watcher = ConfigWatcher::new(dir, CONFIG_FILE)?;
        let changes = watcher.as_fd().try_clone_to_owned()?;
        let timer = timerfd_create(
            TimerfdClockId::Monotonic,
            TimerfdFlags::NONBLOCK | TimerfdFlags::CLOEXEC,
        )?;
        Ok(Self {
            watcher,
            changes: Generic::new(changes, Interest::READ, Mode::Level),
            quiet: Generic::new(timer, Interest::READ, Mode::Level),
            debounce: Debounce::new(quiet),
        })
    }

    /// Reads the watcher; a change (re)arms the timer at the end of the quiet time.
    fn read_changes(&mut self) -> io::Result<()> {
        if self.watcher.changed()? {
            let due = self.debounce.changed(MonotonicClock.now());
            arm(self.quiet.get_ref(), due)?;
        }
        Ok(())
    }
}

/// Sets `timer` to expire once at `at` (CLOCK_MONOTONIC).
fn arm(timer: &OwnedFd, at: MonoTime) -> io::Result<()> {
    let at = Timespec::try_from(at.since_origin()).map_err(io::Error::other)?;
    timerfd_settime(
        timer,
        TimerfdTimerFlags::ABSTIME,
        &Itimerspec {
            it_interval: Timespec::default(),
            it_value: at,
        },
    )?;
    Ok(())
}

/// Reads the expirations of `timer`, if any.
fn drain(timer: &OwnedFd) -> io::Result<()> {
    let mut expirations = [0; 8];
    match rustix::io::read(timer, &mut expirations) {
        Ok(_) | Err(rustix::io::Errno::AGAIN) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

impl EventSource for ConfigSource {
    type Event = ConfigChanged;
    type Metadata = ();
    type Ret = ();
    type Error = io::Error;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        mut callback: F,
    ) -> Result<PostAction, io::Error>
    where
        F: FnMut(ConfigChanged, &mut ()),
    {
        let mut changed = false;
        self.changes.process_events(readiness, token, |_, _| {
            changed = true;
            Ok(PostAction::Continue)
        })?;
        if changed && let Err(e) = self.read_changes() {
            tracing::warn!(%e, "cannot watch the configuration file any more");
            return Ok(PostAction::Remove);
        }

        let mut expired = false;
        self.quiet.process_events(readiness, token, |_, _| {
            expired = true;
            Ok(PostAction::Continue)
        })?;
        if expired {
            if let Err(e) = drain(self.quiet.get_ref()) {
                tracing::warn!(%e, "cannot watch the configuration file any more");
                return Ok(PostAction::Remove);
            }
            if self.debounce.due(MonotonicClock.now()) {
                callback(ConfigChanged, &mut ());
            }
        }
        Ok(PostAction::Continue)
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.changes.register(poll, factory)?;
        self.quiet.register(poll, factory)
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.changes.reregister(poll, factory)?;
        self.quiet.reregister(poll, factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.changes.unregister(poll)?;
        self.quiet.unregister(poll)
    }
}
