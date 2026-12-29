// SPDX-License-Identifier: GPL-3.0-or-later
//! The threads that read the outputs' correction files: one for some files at a time, and few
//! at once, for their files and tables may be large. One that has read for [`PATIENCE`] is
//! taken to wait for files that do not come (a dead network mount): it holds up no other from
//! then on, whether it ever ends or not.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use koke_color::Lut3;
use koke_time::MonoTime;

use super::files::{CorrectionError, CorrectionFiles};
use crate::app::shaders::Wake;

/// The threads that read at once.
const AT_ONCE: usize = 2;

/// How long a thread counts as one of them.
const PATIENCE: Duration = Duration::from_secs(1);

/// What some files give.
pub(super) type Read = Result<Option<Lut3>, CorrectionError>;

/// Reads some files.
type Load = dyn Fn(&CorrectionFiles) -> Read + Send + Sync;

/// What a thread made of the files.
pub(super) type Done = (CorrectionFiles, Read);

/// What became of the files to read.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Start {
    /// A thread reads them.
    Reading,
    /// The threads there are have to end first, or this time to come.
    NoRoom(MonoTime),
    /// The system gives no thread.
    NoThread,
}

pub(super) struct Readers {
    load: Arc<Load>,
    /// Called once a thread is done.
    wake: Wake,
    done: Sender<Done>,
    taken: Receiver<Done>,
    /// The files that threads read, and since when.
    running: BTreeMap<CorrectionFiles, MonoTime>,
}

impl Readers {
    pub(super) fn new(
        load: impl Fn(&CorrectionFiles) -> Read + Send + Sync + 'static,
        wake: Wake,
    ) -> Self {
        let (done, taken) = channel();
        Self {
            load: Arc::new(load),
            wake,
            done,
            taken,
            running: BTreeMap::new(),
        }
    }

    /// Whether a thread reads `files`, as they were when it began.
    pub(super) fn read(&self, files: &CorrectionFiles) -> bool {
        self.running.contains_key(files)
    }

    /// Reads `files`, which no thread reads yet, if there is room for one at `now`.
    pub(super) fn start(&mut self, files: &CorrectionFiles, now: MonoTime) -> Start {
        let ends = self
            .running
            .values()
            .filter_map(|since| since.checked_add(PATIENCE))
            .filter(|end| *end > now);
        if ends.clone().count() >= AT_ONCE
            && let Some(first) = ends.min()
        {
            return Start::NoRoom(first);
        }
        let (load, done, wake) = (self.load.clone(), self.done.clone(), self.wake.clone());
        let own = files.clone();
        let read = move || {
            let read = catch_unwind(AssertUnwindSafe(|| load(&own)));
            // Nobody takes it at the exit.
            let _ = done.send((own, read.unwrap_or(Err(CorrectionError::Fault))));
            wake();
        };
        let thread = std::thread::Builder::new()
            .name("koke-lut".into())
            .spawn(read);
        if let Err(e) = thread {
            tracing::warn!(%e, "no thread to read an output's color correction");
            return Start::NoThread;
        }
        self.running.insert(files.clone(), now);
        Start::Reading
    }

    /// What a thread read, if one is done.
    pub(super) fn take(&mut self) -> Option<Done> {
        let done = self.taken.try_recv().ok()?;
        self.running.remove(&done.0);
        Some(done)
    }

    /// Like [`take`](Self::take), but waits for a thread to be done, for `most` at most; not at
    /// all if none runs.
    pub(super) fn wait(&mut self, most: Duration) -> Option<Done> {
        if self.running.is_empty() {
            return None;
        }
        let done = self.taken.recv_timeout(most).ok()?;
        self.running.remove(&done.0);
        Some(done)
    }
}
