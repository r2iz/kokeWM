// SPDX-License-Identifier: GPL-3.0-or-later
//! The sessions' file, `<state>/sessions/toplevels.json` (ADR-038 decision 5): read once, as
//! kokeWM starts (or as `[session] restore` is first turned on), and written by a thread of its
//! own, so that the main loop does not wait for the disk.
//!
//! | | |
//! |---|---|
//! | whose it is | one kokeWM's: it holds a lock (`sessions/lock`) while it runs. Another of the same state directory (one nested in the user's session) neither reads nor writes the file, and remembers in memory alone |
//! | read | a file that is not kokeWM's form, or of another version, or too long, is set aside as `toplevels.json.bad` (the one set aside before goes) with a WARN, and kokeWM starts with none. One that cannot be read stays as it is, and is not written |
//! | written | [`Pace::quiet`] after the last change, and at the latest [`Pace::longest`] after the first, whole and durably (`last_good::file`: `0600`, a temporary file renamed over it). What could not be written is written with the next change, or at the end |
//! | the end | dropping the [`Disk`] writes what is not written yet, and waits for it |
//!
//! The writer is given all sessions each time, which share what did not change, and takes the
//! latest alone: however fast clients change theirs, no more than that waits for a slow disk.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use koke_time::Clock as _;
use rustix::fs::{FlockOperation, Mode, OFlags};

use super::format;
use super::store::{Session, Sessions};
use crate::app::clock::MonotonicClock;
use crate::app::ui::last_good::file::{CopyFile, CopyPlace};
use crate::protocols::xdg_session_management::SessionId;

/// Where the file is in the state directory.
const PLACE: CopyPlace = CopyPlace {
    dir: "sessions",
    name: "toplevels.json",
};

/// How long the writes wait for more changes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pace {
    /// From the last change.
    pub(crate) quiet: Duration,
    /// From the first change not written.
    pub(crate) longest: Duration,
}

impl Pace {
    /// A session's: a window moved step by step is one write, and what a crash loses is recent.
    pub(crate) const SESSION: Self = Self {
        quiet: Duration::from_secs(1),
        longest: Duration::from_secs(10),
    };
}

/// The file, and the thread that writes it.
#[derive(Debug)]
pub(crate) struct Disk {
    next: Arc<Next>,
    writer: Option<JoinHandle<()>>,
}

/// What the writer is to write next.
#[derive(Debug, Default)]
struct Next {
    waiting: Mutex<Waiting>,
    more: Condvar,
    /// How many times the sessions could not be written.
    #[cfg(test)]
    failures: std::sync::atomic::AtomicUsize,
}

#[derive(Debug, Default)]
struct Waiting {
    /// The sessions as they are now, if they are not written.
    sessions: Option<Sessions>,
    /// How many changes came.
    changes: u64,
    /// Nothing comes any more.
    ended: bool,
}

impl Next {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until there is something to write, and then as long as `pace` says. Returns the
    /// sessions to write, if any, and whether nothing comes any more.
    fn take(&self, pace: Pace) -> (Option<Sessions>, bool) {
        let mut waiting = self
            .more
            .wait_while(self.lock(), |w| w.sessions.is_none() && !w.ended)
            .unwrap_or_else(PoisonError::into_inner);
        let since = MonotonicClock.now();
        while !waiting.ended {
            let waited = MonotonicClock.now().saturating_duration_since(since);
            let left = pace.longest.saturating_sub(waited).min(pace.quiet);
            let seen = waiting.changes;
            waiting = self
                .more
                .wait_timeout_while(waiting, left, |w| w.changes == seen && !w.ended)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            if waiting.changes == seen || left.is_zero() {
                break;
            }
        }
        (waiting.sessions.take(), waiting.ended)
    }
}

/// What the writer's thread has.
struct Writer {
    file: CopyFile,
    max: usize,
    pace: Pace,
    /// Another kokeWM reads and writes the file once this goes.
    _lock: Lock,
}

/// The directory of the file is this kokeWM's until this goes.
#[derive(Debug)]
struct Lock(OwnedFd);

impl Lock {
    fn take(dir: &Path) -> Result<Self, DiskError> {
        let lock = rustix::fs::open(
            dir.join("lock"),
            OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(io::Error::from)?;
        match rustix::fs::flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Self(lock)),
            Err(rustix::io::Errno::WOULDBLOCK) => Err(DiskError::InUse),
            Err(e) => Err(io::Error::from(e).into()),
        }
    }
}

impl Drop for Lock {
    /// Closing it is not enough: a program being started holds a copy of it until it executes.
    fn drop(&mut self) {
        let _unlocked = rustix::fs::flock(&self.0, FlockOperation::Unlock);
    }
}

/// The sessions' file cannot be used.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DiskError {
    #[error("another kokeWM uses it")]
    InUse,
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Disk {
    /// The file of the state directory `state`, at most `max` bytes, and the sessions in it.
    pub(crate) fn open(
        state: &Path,
        max: usize,
        pace: Pace,
    ) -> Result<(Self, BTreeMap<SessionId, Session>), DiskError> {
        let file = CopyFile::open_at(state, PLACE)?;
        let dir = state.join(PLACE.dir);
        let lock = Lock::take(&dir)?;
        let sessions = read(&file, &dir, max)?;
        let writer = Writer {
            file,
            max,
            pace,
            _lock: lock,
        };
        let next = Arc::new(Next::default());
        let of_writer = Arc::clone(&next);
        let writer = std::thread::Builder::new()
            .name("kokewm-sessions".into())
            .spawn(move || writer.run(&of_writer))?;
        let disk = Self {
            next,
            writer: Some(writer),
        };
        Ok((disk, sessions))
    }

    /// The sessions are `sessions` from now on: they are written soon.
    pub(crate) fn changed(&self, sessions: Sessions) {
        let mut waiting = self.next.lock();
        let before = waiting.sessions.replace(sessions);
        waiting.changes += 1;
        drop(waiting);
        self.next.more.notify_one();
        drop(before);
    }

    /// Nothing changes any more: what is not written yet is written now, without waiting for
    /// it (the drop does).
    pub(crate) fn close(&mut self) {
        self.next.lock().ended = true;
        self.next.more.notify_one();
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.close();
        if let Some(writer) = self.writer.take() {
            // A writer that panicked said why on its own.
            let _ended = writer.join();
        }
    }
}

/// The sessions in `file` of the directory `dir`; none, with what is there set aside, if it
/// is none of kokeWM's. An error: it cannot be read.
fn read(file: &CopyFile, dir: &Path, max: usize) -> io::Result<BTreeMap<SessionId, Session>> {
    let why = match file.read(max as u64) {
        Ok(None) => return Ok(BTreeMap::new()),
        Ok(Some(bytes)) => match format::decode(&bytes) {
            Ok(sessions) => return Ok(sessions),
            Err(e) => e.to_string(),
        },
        // The system's error says nothing about what is in the file.
        Err(e) if e.raw_os_error().is_some() => return Err(e),
        Err(e) => e.to_string(),
    };
    let from = dir.join(PLACE.name);
    let aside = dir.join(format!("{}.bad", PLACE.name));
    let kept = std::fs::rename(&from, &aside);
    tracing::warn!(
        why,
        kept = %kept.map_or_else(|e| e.to_string(), |()| aside.display().to_string()),
        "the sessions' file does not read: no window's place is remembered from before"
    );
    Ok(BTreeMap::new())
}

impl Writer {
    /// Writes the sessions as they change, until nothing comes any more.
    fn run(self, next: &Next) {
        let mut unwritten = None;
        loop {
            let (sessions, ended) = next.take(self.pace);
            unwritten = sessions
                .or(unwritten)
                .filter(|sessions| !self.write(sessions));
            #[cfg(test)]
            next.failures.fetch_add(
                usize::from(unwritten.is_some()),
                std::sync::atomic::Ordering::Relaxed,
            );
            if ended {
                return;
            }
        }
    }

    /// Writes `sessions`. Returns whether that succeeded.
    fn write(&self, sessions: &Sessions) -> bool {
        let written = format::encode(sessions, self.max)
            .map_err(|e| e.to_string())
            .and_then(|(bytes, left_out)| {
                self.file.write(&bytes).map_err(|e| e.to_string())?;
                Ok((bytes.len(), left_out))
            });
        match &written {
            Ok((bytes, 0)) => tracing::debug!(bytes, "the sessions are written"),
            Ok((bytes, left_out)) => {
                tracing::debug!(bytes, left_out, "the sessions that fit are written");
            }
            Err(why) => tracing::warn!(why, "cannot write the sessions: tried again later"),
        }
        written.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use super::{Disk, DiskError, Lock, Pace};
    use crate::app::session_restore::remembered::testing::window_at;
    use crate::app::session_restore::store::{Owner, Session, Sessions, Toplevel};
    use crate::protocols::xdg_session_management::SessionId;

    const MAX: usize = 1 << 16;
    /// Longer than any test waits: only the end writes.
    const NEVER: Pace = Pace {
        quiet: Duration::from_secs(3_600),
        longest: Duration::from_secs(3_600),
    };

    fn state_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("a directory for the test")
    }

    fn open(state: &Path, pace: Pace) -> (Disk, BTreeMap<SessionId, Session>) {
        Disk::open(state, MAX, pace).expect("the sessions' file")
    }

    fn file(state: &Path) -> PathBuf {
        state.join("sessions/toplevels.json")
    }

    fn id(id: &str) -> SessionId {
        SessionId(id.into())
    }

    fn session(x: f64) -> Session {
        let toplevel = Toplevel {
            used: 1,
            window: window_at(x),
        };
        Session {
            owner: Owner::User,
            used: 1,
            toplevels: BTreeMap::from([("w".to_owned(), toplevel)]),
        }
    }

    /// One session, "a", of a window at (`x`, 0).
    fn one(x: f64) -> Sessions {
        BTreeMap::from([(id("a"), Arc::new(session(x)))])
    }

    #[test]
    fn the_end_writes_what_waits() {
        let state = state_dir();
        let (disk, read) = open(state.path(), NEVER);
        assert_eq!(read, BTreeMap::new());
        let both = [(id("a"), session(1.0)), (id("b"), session(2.0))];
        disk.changed(both.map(|(id, session)| (id, Arc::new(session))).into());
        disk.changed(one(3.0));
        assert!(!file(state.path()).exists(), "nothing yet");
        drop(disk);
        let mode = file(state.path())
            .metadata()
            .expect("written")
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
        let (_disk, read) = open(state.path(), NEVER);
        assert_eq!(read, BTreeMap::from([(id("a"), session(3.0))]));
    }

    /// Whether `written` holds of the file before long.
    fn soon(state: &Path, written: impl Fn(&[u8]) -> bool) -> bool {
        (0..5_000).any(|_| {
            std::thread::sleep(Duration::from_millis(1));
            std::fs::read(file(state)).is_ok_and(|bytes| written(&bytes))
        })
    }

    #[test]
    fn a_change_is_written_while_kokewm_runs() {
        let state = state_dir();
        let pace = Pace {
            quiet: Duration::from_millis(1),
            longest: Duration::from_secs(3_600),
        };
        let (disk, _) = open(state.path(), pace);
        for x in [100.0, 200.0] {
            disk.changed(one(x));
            let place = format!("[{x:.1},0.0,");
            assert!(soon(state.path(), |bytes| {
                String::from_utf8_lossy(bytes).contains(&place)
            }));
        }
    }

    /// Changes that never cease are written all the same.
    #[test]
    fn changes_without_end_are_written() {
        let state = state_dir();
        let pace = Pace {
            quiet: Duration::from_secs(3_600),
            longest: Duration::from_millis(20),
        };
        let (disk, _) = open(state.path(), pace);
        let written = (0..5_000).any(|n| {
            disk.changed(one(f64::from(n)));
            std::thread::sleep(Duration::from_millis(1));
            file(state.path()).exists()
        });
        assert!(written);
    }

    /// What could not be written is not lost.
    #[test]
    fn the_end_tries_again_what_could_not_be_written() {
        let state = state_dir();
        let pace = Pace {
            quiet: Duration::from_millis(1),
            longest: Duration::from_millis(1),
        };
        let (disk, _) = open(state.path(), pace);
        // Nothing renames a file over a directory that is not empty.
        std::fs::create_dir_all(file(state.path()).join("in the way")).expect("made");
        disk.changed(one(1.0));
        while disk.next.failures.load(Ordering::Relaxed) == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::fs::remove_dir_all(file(state.path())).expect("removed");
        drop(disk);
        assert_eq!(open(state.path(), NEVER).1.len(), 1);
    }

    /// A program being started has a copy of every descriptor for a moment.
    #[test]
    fn a_copy_of_the_lock_does_not_keep_it() {
        let state = state_dir();
        let lock = Lock::take(state.path()).expect("free");
        let copy = lock.0.try_clone().expect("a copy");
        assert!(matches!(Lock::take(state.path()), Err(DiskError::InUse)));
        drop(lock);
        let _again = Lock::take(state.path()).expect("free again");
        drop(copy);
    }

    /// The system's error is not the file's fault.
    #[test]
    fn a_file_that_cannot_be_read_stays() {
        let state = state_dir();
        drop(open(state.path(), NEVER));
        std::fs::create_dir(file(state.path())).expect("made");
        let opened = Disk::open(state.path(), MAX, NEVER);
        assert!(matches!(opened, Err(DiskError::Io(_))), "{opened:?}");
        assert!(file(state.path()).is_dir());
    }

    #[test]
    fn a_file_that_does_not_read_is_set_aside() {
        for wrong in [&b"not json"[..], b"{\"version\":9}", &[b' '; MAX + 1]] {
            let state = state_dir();
            drop(open(state.path(), NEVER));
            std::fs::write(file(state.path()), wrong).expect("written");
            let (disk, read) = open(state.path(), NEVER);
            assert_eq!(read, BTreeMap::new());
            let aside = state.path().join("sessions/toplevels.json.bad");
            assert_eq!(std::fs::read(aside).expect("kept"), wrong);
            assert!(!file(state.path()).exists());
            disk.changed(one(1.0));
            drop(disk);
            assert_eq!(open(state.path(), NEVER).1.len(), 1, "it works after it");
        }
    }

    /// Nobody writes to it: kokeWM would never start.
    #[test]
    fn a_fifo_in_place_of_the_file_is_not_waited_for() {
        let state = state_dir();
        drop(open(state.path(), NEVER));
        let mode = rustix::fs::Mode::from_raw_mode(0o600);
        rustix::fs::mknodat(
            rustix::fs::CWD,
            file(state.path()),
            rustix::fs::FileType::Fifo,
            mode,
            0,
        )
        .expect("made");
        assert_eq!(open(state.path(), NEVER).1, BTreeMap::new());
    }

    #[test]
    fn another_kokewm_keeps_off_the_file() {
        let state = state_dir();
        let (first, _) = open(state.path(), NEVER);
        let second = Disk::open(state.path(), MAX, NEVER);
        assert!(matches!(second, Err(DiskError::InUse)), "{second:?}");
        drop(first);
        assert!(Disk::open(state.path(), MAX, NEVER).is_ok());
    }
}
