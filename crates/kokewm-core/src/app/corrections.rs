// SPDX-License-Identifier: GPL-3.0-or-later
//! The LUTs of what `outputs.toml` corrects the outputs with ([`CorrectionFiles`]; ADR-048),
//! read and baked by threads of their own ([`readers`]), so that the main loop waits for no
//! disk and no table.
//!
//! | | |
//! |---|---|
//! | read | the first time a connected monitor's profile names the files, and again whenever the configuration is reloaded ([`Corrections::read_again`]). Outputs with the same files share one reading and one LUT |
//! | meanwhile | a monitor keeps the LUT it has; one that was only just plugged in is shown as it is, never through another monitor's |
//! | a file that cannot be used | the output is shown as it is, and a WARN says why |
//! | many files at once | wait for each other's threads, and those that no output names any more by then are not read |
//! | a thread that does not come back (a dead network mount) | holds up its own files, and for a second the place of others: no other thread is started for them, and nothing waits for it, at the exit neither |

mod files;
mod readers;
#[cfg(test)]
mod tests;

pub(crate) use files::{CorrectionError, CorrectionFiles};

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_color::Lut3;
use koke_time::{Clock, MonoTime};

use self::readers::{Read, Readers, Start};
use crate::app::clock::MonotonicClock;
use crate::app::shaders::Wake;
use crate::output::configure::{HeadId, HeadIdentity};

/// The LUTs of the connected heads' files.
pub(crate) struct Corrections {
    readers: Readers,
    /// The files are to be read again.
    reloaded: bool,
    readings: BTreeMap<CorrectionFiles, Reading>,
    /// When there is room for a thread, if some files wait for one.
    next_turn: Option<MonoTime>,
    heads: BTreeMap<HeadId, Corrected>,
}

/// How far the reading of some files is.
#[derive(Debug)]
struct Reading {
    /// They are to be read: once there is room for a thread, or once more when the one that
    /// reads them is done, which may have read them as they were.
    due: bool,
    /// A head names them.
    named: bool,
    /// What they gave last; `None` before the first time.
    lut: Option<Option<Arc<Lut3>>>,
}

/// The monitor of a head, and what it is shown through.
struct Corrected {
    identity: HeadIdentity,
    lut: Option<Arc<Lut3>>,
}

impl Corrections {
    /// `wake` wakes the loop, for a [`follow`](Self::follow), once a thread is done.
    pub(crate) fn new(dir: PathBuf, wake: Wake) -> Self {
        Self::reading_with(move |files| files.load(&dir), wake)
    }

    fn reading_with(
        load: impl Fn(&CorrectionFiles) -> Read + Send + Sync + 'static,
        wake: Wake,
    ) -> Self {
        Self {
            readers: Readers::new(load, wake),
            reloaded: false,
            readings: BTreeMap::new(),
            next_turn: None,
            heads: BTreeMap::new(),
        }
    }

    /// The next [`Self::follow`] reads the files again.
    pub(crate) fn read_again(&mut self) {
        self.reloaded = true;
    }

    /// Takes what the threads read, starts those for the files to read, and returns each head
    /// that is shown through another LUT from now on. `wanted` are the connected heads with
    /// files, each with its monitor. Call it again at [`next_turn`](Self::next_turn).
    pub(crate) fn follow<'a>(
        &mut self,
        wanted: impl IntoIterator<Item = (HeadId, &'a HeadIdentity, &'a CorrectionFiles)>,
        now: MonoTime,
    ) -> Vec<(HeadId, Option<Arc<Lut3>>)> {
        let reloaded = std::mem::take(&mut self.reloaded);
        for reading in self.readings.values_mut() {
            reading.due |= reloaded;
            reading.named = false;
        }
        self.take_done();
        self.next_turn = None;
        let mut before = std::mem::take(&mut self.heads);
        let mut changed = Vec::new();
        for (head, identity, files) in wanted {
            let read = self.lut_of(files, now);
            let was = before.remove(&head);
            let shown = was.as_ref().and_then(|was| was.lut.clone());
            let own = was.filter(|was| was.identity == *identity);
            let lut = read.unwrap_or_else(|| own.as_ref()?.lut.clone());
            if lut != shown {
                changed.push((head, lut.clone()));
            }
            let identity = own.map_or_else(|| identity.clone(), |own| own.identity);
            self.heads.insert(head, Corrected { identity, lut });
        }
        let readers = &self.readers;
        self.readings
            .retain(|files, r| !r.due || r.named || readers.read(files));
        let gone = before.into_iter().filter(|(_, was)| was.lut.is_some());
        changed.extend(gone.map(|(head, _)| (head, None)));
        changed
    }

    /// When to [`follow`](Self::follow) at the latest, for files that wait for a thread's turn.
    pub(crate) fn next_turn(&self) -> Option<MonoTime> {
        self.next_turn
    }

    /// What `files`, which a head names, gave last, read from `now` on if they are due and there
    /// is room; `None` until the first time is done.
    fn lut_of(&mut self, files: &CorrectionFiles, now: MonoTime) -> Option<Option<Arc<Lut3>>> {
        if !self.readings.contains_key(files) {
            let unread = Reading {
                due: true,
                named: true,
                lut: None,
            };
            self.readings.insert(files.clone(), unread);
        }
        let reading = self.readings.get_mut(files)?;
        reading.named = true;
        if reading.due && !self.readers.read(files) {
            match self.readers.start(files, now) {
                Start::Reading => reading.due = false,
                Start::NoRoom(until) => self.next_turn = Some(until),
                Start::NoThread => {
                    reading.due = false;
                    reading.lut = Some(None);
                }
            }
        }
        reading.lut.clone()
    }

    fn take_done(&mut self) {
        while let Some((files, result)) = self.readers.take() {
            let Some(reading) = self.readings.get_mut(&files).filter(|r| !r.due) else {
                continue;
            };
            let read = result.unwrap_or_else(|e| {
                tracing::warn!(%e, "an output is shown without its color correction");
                None
            });
            // The LUT there is already, if it is the same.
            let known = reading.lut.take().flatten();
            let known = known.filter(|lut| Some(&**lut) == read.as_ref());
            reading.lut = Some(known.or_else(|| read.map(Arc::new)));
        }
    }
}

/// Why the files of each output of `all` cannot be used, if they cannot, for `--check-config`.
/// They are read as an output's are, the same ones once; those that are not read `patience`
/// after the check began are not waited for.
pub(crate) fn check<'a>(
    dir: &Path,
    all: impl IntoIterator<Item = &'a CorrectionFiles>,
    patience: Duration,
) -> Vec<Option<Rc<CorrectionError>>> {
    let from = dir.to_owned();
    let load = move |files: &CorrectionFiles| files.load(&from);
    check_with(load, dir, all, patience, &MonotonicClock)
}

fn check_with<'a>(
    load: impl Fn(&CorrectionFiles) -> Read + Send + Sync + 'static,
    dir: &Path,
    all: impl IntoIterator<Item = &'a CorrectionFiles>,
    patience: Duration,
    clock: &impl Clock,
) -> Vec<Option<Rc<CorrectionError>>> {
    let began = clock.now();
    let left = || patience.saturating_sub(clock.now().saturating_duration_since(began));
    let mut readers = Readers::new(load, Arc::new(|| {}));
    let all: Vec<_> = all.into_iter().collect();
    let mut unread = VecDeque::new();
    for files in &all {
        if !files.is_empty() && !unread.contains(files) {
            unread.push_back(*files);
        }
    }
    let mut problems = BTreeMap::new();
    let distinct = unread.len();
    while problems.len() < distinct && !left().is_zero() {
        let mut most = left();
        while let Some(files) = unread.pop_front() {
            let now = clock.now();
            match readers.start(files, now) {
                Start::Reading => {}
                Start::NoRoom(until) => {
                    unread.push_front(files);
                    most = most.min(until.saturating_duration_since(now));
                    break;
                }
                Start::NoThread => {
                    let fault = Some(Rc::new(CorrectionError::Fault));
                    problems.insert(files.clone(), fault);
                }
            }
        }
        if let Some((files, read)) = readers.wait(most)
            && !left().is_zero()
        {
            problems.insert(files, read.err().map(Rc::new));
        }
    }
    let late = |files: &CorrectionFiles| {
        let files = files.names(dir);
        Some(Rc::new(CorrectionError::Late { files, patience }))
    };
    let problem = |files: &CorrectionFiles| match problems.get(files) {
        Some(problem) => problem.clone(),
        None if files.is_empty() => None,
        None => late(files),
    };
    all.into_iter().map(problem).collect()
}
