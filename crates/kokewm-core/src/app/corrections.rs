// SPDX-License-Identifier: GPL-3.0-or-later
//! The LUTs of what `outputs.toml` corrects the outputs with ([`CorrectionFiles`]; ADR-048),
//! read and baked by threads of their own, so that the main loop waits for no disk and no
//! table.
//!
//! | | |
//! |---|---|
//! | read | the first time a connected monitor's profile names the files, and again whenever the configuration is reloaded ([`Corrections::read_again`]). Outputs with the same files share one reading and one LUT |
//! | meanwhile | a monitor keeps the LUT it has; one that was only just plugged in is shown as it is, never through another monitor's |
//! | a file that cannot be used | the output is shown as it is, and a WARN says why |
//! | a thread that does not come back (a dead network mount) | holds up its own files only: no other thread is started for them, and nothing waits for it, at the exit neither |

mod files;
#[cfg(test)]
mod tests;

pub(crate) use files::{CorrectionError, CorrectionFiles};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use koke_color::Lut3;

use crate::app::shaders::Wake;
use crate::output::configure::{HeadId, HeadIdentity};

/// The LUTs of the connected heads' files.
pub(crate) struct Corrections {
    /// What the files' relative paths are relative to: the configuration directory.
    dir: PathBuf,
    /// Wakes the loop once a thread is done.
    wake: Wake,
    done: Arc<Mutex<Vec<Done>>>,
    /// The files are to be read again.
    reloaded: bool,
    readings: BTreeMap<CorrectionFiles, Reading>,
    heads: BTreeMap<HeadId, Corrected>,
}

/// What a thread made of the files.
type Done = (CorrectionFiles, Result<Option<Lut3>, CorrectionError>);

/// How far the reading of some files is.
#[derive(Debug)]
struct Reading {
    /// A thread reads them.
    running: bool,
    /// They are to be read (once more, when it is done: it may have read them as they were).
    due: bool,
    /// What they gave last; `None` before the first time.
    lut: Option<Option<Arc<Lut3>>>,
}

/// The monitor of a head, and what it is shown through.
struct Corrected {
    identity: HeadIdentity,
    lut: Option<Arc<Lut3>>,
}

impl Corrections {
    pub(crate) fn new(dir: PathBuf, wake: Wake) -> Self {
        Self {
            dir,
            wake,
            done: Arc::default(),
            reloaded: false,
            readings: BTreeMap::new(),
            heads: BTreeMap::new(),
        }
    }

    /// The next [`Self::follow`] reads the files again.
    pub(crate) fn read_again(&mut self) {
        self.reloaded = true;
    }

    /// Takes what the threads read, starts those for the files to read, and returns each head
    /// that is shown through another LUT from now on. `wanted` are the connected heads with
    /// files, each with its monitor.
    pub(crate) fn follow<'a>(
        &mut self,
        wanted: impl IntoIterator<Item = (HeadId, &'a HeadIdentity, &'a CorrectionFiles)>,
    ) -> Vec<(HeadId, Option<Arc<Lut3>>)> {
        let reloaded = std::mem::take(&mut self.reloaded);
        if reloaded {
            self.readings.values_mut().for_each(|r| r.due = true);
        }
        self.take_done();
        let mut before = std::mem::take(&mut self.heads);
        let mut changed = Vec::new();
        for (head, identity, files) in wanted {
            let read = self.lut_of(files);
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
        if reloaded {
            self.readings.retain(|_, r| r.running || !r.due);
        }
        let gone = before.into_iter().filter(|(_, was)| was.lut.is_some());
        changed.extend(gone.map(|(head, _)| (head, None)));
        changed
    }

    /// What `files` gave last, read now if they are due; `None` until the first time is done.
    fn lut_of(&mut self, files: &CorrectionFiles) -> Option<Option<Arc<Lut3>>> {
        if !self.readings.contains_key(files) {
            let unread = Reading {
                running: false,
                due: true,
                lut: None,
            };
            self.readings.insert(files.clone(), unread);
        }
        let reading = self.readings.get_mut(files)?;
        if reading.due && !reading.running {
            reading.due = false;
            let (done, wake) = (self.done.clone(), self.wake.clone());
            reading.running = start(files, &self.dir, move |read| {
                lock(&done).push(read);
                wake();
            });
            if !reading.running {
                reading.lut = Some(None);
            }
        }
        reading.lut.clone()
    }

    fn take_done(&mut self) {
        let done = std::mem::take(&mut *lock(&self.done));
        for (files, result) in done {
            let Some(reading) = self.readings.get_mut(&files) else {
                continue;
            };
            reading.running = false;
            if reading.due {
                continue;
            }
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
/// They are read as an output's are; those that take longer than `patience` are not waited for.
pub(crate) fn check<'a>(
    dir: &Path,
    all: impl IntoIterator<Item = &'a CorrectionFiles>,
    mut patience: Duration,
) -> Vec<Option<CorrectionError>> {
    let given = patience;
    let read = |files: &'a CorrectionFiles| {
        let (tell, told) = channel();
        if files.is_empty() {
            let _ = tell.send(None);
        } else {
            start(files, dir, move |(_, read)| {
                let _ = tell.send(read.err());
            });
        }
        (files, told)
    };
    let readings: Vec<_> = all.into_iter().map(read).collect();
    let problem = |(files, told): (&CorrectionFiles, Receiver<_>)| {
        told.recv_timeout(patience).unwrap_or_else(|e| match e {
            RecvTimeoutError::Timeout => {
                // The others have had as long.
                patience = Duration::ZERO;
                Some(CorrectionError::Late {
                    files: files.names(dir),
                    patience: given,
                })
            }
            RecvTimeoutError::Disconnected => Some(CorrectionError::Fault),
        })
    };
    readings.into_iter().map(problem).collect()
}

/// Starts a thread that reads `files` and hands what they gave to `done`, and says whether it
/// runs.
fn start(files: &CorrectionFiles, dir: &Path, done: impl FnOnce(Done) + Send + 'static) -> bool {
    let (files, dir) = (files.clone(), dir.to_owned());
    let read = move || {
        let read = std::panic::catch_unwind(|| files.load(&dir));
        done((files, read.unwrap_or(Err(CorrectionError::Fault))));
    };
    let thread = std::thread::Builder::new()
        .name("koke-lut".into())
        .spawn(read);
    if let Err(e) = &thread {
        tracing::warn!(%e, "no thread to read an output's color correction");
    }
    thread.is_ok()
}

fn lock(done: &Mutex<Vec<Done>>) -> MutexGuard<'_, Vec<Done>> {
    done.lock().unwrap_or_else(PoisonError::into_inner)
}
