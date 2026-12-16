// SPDX-License-Identifier: GPL-3.0-or-later
//! The copy's writes, off the main loop (ADR-031 decision 42): each [`Job`] is the policy's
//! sets at one moment, numbered in order; the [`Writer`] decides what of them goes into the
//! file and writes it, and [`Thread`] runs the jobs one after the other on a thread of their
//! own.
//!
//! | Stage of a job | Written | Else the file keeps the one before |
//! |---|---|---|
//! | default | its set differs from the one in the file, holds the default stage's condition (`super::default_stage`, laid out here) and fits the cap alone | it is the same ([`DefaultOutcome::Unchanged`]; also when the policy declares none), does not hold ([`DefaultOutcome::NotDefault`]) or does not fit ([`DefaultOutcome::TooLarge`]) |
//! | now | its set differs from the one in the file and fits the cap with the default stage written | it is the same, was not whole ([`Job::now`] `None`), or does not fit ([`StageOutcome::TooLarge`]); a now stage before that no longer fits with a new default stage is dropped |
//!
//! Nothing new: no write. A failed write leaves the file and what the writer knows of it as
//! they were, for the next job to try again.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use super::DefaultStage;
use super::file::CopyFile;
use super::format::{self, encode_stage, fits};
use super::set::StageSet;

/// The policy's sets to write, as one numbered write.
#[derive(Debug)]
pub(crate) struct Job {
    /// Its place in the order of writes, from 1.
    pub(crate) number: u64,
    /// The now stage; `None`: it was not whole (a slot names an image not held).
    pub(crate) now: Option<Arc<StageSet>>,
    /// The default package's slot; `None`: the policy declares none.
    pub(crate) default: Option<Arc<StageSet>>,
}

/// What became of a job's now stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StageOutcome {
    /// In the file.
    Written,
    /// The file's is the same, or the job had none.
    Unchanged,
    /// Past the cap: the file keeps the one before.
    TooLarge,
    /// The wire refuses to frame it (a message past its frame).
    Unframed(String),
}

/// What became of a job's default stage.
#[derive(Clone, Debug)]
pub(crate) enum DefaultOutcome {
    /// In the file: the new default stage.
    Taken(Arc<DefaultStage>),
    /// The file's is the same, or the policy declares none.
    Unchanged,
    /// It does not hold the default stage's condition (or the host's checks): kept.
    NotDefault(String),
    /// Past the cap alone: the file keeps the one before.
    TooLarge,
    /// The wire refuses to frame it.
    Unframed(String),
}

/// A job's end.
#[derive(Clone, Debug)]
pub(crate) struct Done {
    /// The job's number.
    pub(crate) number: u64,
    /// Its now stage.
    pub(crate) now: StageOutcome,
    /// Its default stage.
    pub(crate) default: DefaultOutcome,
    /// The file written: its length; `None`: nothing to write; the error of a failed write.
    pub(crate) written: Option<Result<u64, String>>,
}

/// Where the jobs run: a thread ([`Thread`]), or the tests' hand.
pub(crate) trait Writes {
    /// Runs `job` after the ones sent before it; `false`: the writes are gone, and no job
    /// will end.
    fn send(&mut self, job: Job) -> bool;
    /// A job that ended, in their order; never blocks.
    fn done(&mut self) -> Option<Done>;
}

/// A stage as the file has it.
#[derive(Debug)]
pub(crate) struct Kept {
    set: Arc<StageSet>,
    frames: Vec<u8>,
}

impl Kept {
    /// `set`, framed as `frames`.
    pub(crate) fn new(set: impl Into<Arc<StageSet>>, frames: Vec<u8>) -> Self {
        Self {
            set: set.into(),
            frames,
        }
    }
}

/// The copy's file and what is in it.
#[derive(Debug)]
pub(crate) struct Writer {
    file: CopyFile,
    cap: u64,
    now: Option<Kept>,
    default: Option<Kept>,
}

impl Writer {
    /// The writer of `file`, at most `cap` bytes, which holds the stages `now` and `default`
    /// (as read back, the ones that checked).
    pub(crate) fn new(file: CopyFile, cap: u64, now: Option<Kept>, default: Option<Kept>) -> Self {
        Self {
            file,
            cap,
            now,
            default,
        }
    }

    /// Writes what of `job` is new (the module's table).
    pub(crate) fn write(&mut self, job: Job) -> Done {
        let mut default_kept = None;
        let default = match job.default {
            None => DefaultOutcome::Unchanged,
            Some(set) if self.default.as_ref().is_some_and(|k| k.set == set) => {
                DefaultOutcome::Unchanged
            }
            Some(set) => match DefaultStage::of(StageSet::clone(&set)) {
                Err(why) => DefaultOutcome::NotDefault(why.to_string()),
                Ok(stage) => match encode_stage(&set) {
                    Err(why) => DefaultOutcome::Unframed(why.to_string()),
                    Ok(frames) if !fits(None, Some(&frames), self.cap) => DefaultOutcome::TooLarge,
                    Ok(frames) => {
                        default_kept = Some(Kept::new(set, frames));
                        DefaultOutcome::Taken(Arc::new(stage))
                    }
                },
            },
        };
        let default_frames = default_kept
            .as_ref()
            .or(self.default.as_ref())
            .map(|k| k.frames.as_slice());
        let mut now_kept = None;
        let mut drop_now = false;
        let now = match job.now {
            None => StageOutcome::Unchanged,
            Some(set) if self.now.as_ref().is_some_and(|k| k.set == set) => StageOutcome::Unchanged,
            Some(set) => match encode_stage(&set) {
                Err(why) => StageOutcome::Unframed(why.to_string()),
                Ok(frames) if !fits(Some(&frames), default_frames, self.cap) => {
                    StageOutcome::TooLarge
                }
                Ok(frames) => {
                    now_kept = Some(Kept::new(set, frames));
                    StageOutcome::Written
                }
            },
        };
        if now_kept.is_none()
            && let Some(old) = &self.now
            && !fits(Some(&old.frames), default_frames, self.cap)
        {
            drop_now = true;
        }
        let changed = default_kept.is_some() || now_kept.is_some() || drop_now;
        let written = changed.then(|| {
            let now_frames = if drop_now {
                None
            } else {
                now_kept
                    .as_ref()
                    .or(self.now.as_ref())
                    .map(|k| k.frames.as_slice())
            };
            let bytes = format::file(now_frames, default_frames);
            self.file
                .write(&bytes)
                .map(|()| bytes.len() as u64)
                .map_err(|e| e.to_string())
        });
        match &written {
            Some(Ok(_)) => {
                if default_kept.is_some() {
                    self.default = default_kept;
                }
                if now_kept.is_some() {
                    self.now = now_kept;
                } else if drop_now {
                    self.now = None;
                }
                Done {
                    number: job.number,
                    now,
                    default,
                    written,
                }
            }
            Some(Err(_)) => Done {
                number: job.number,
                now: StageOutcome::Unchanged,
                default: DefaultOutcome::Unchanged,
                written,
            },
            None => Done {
                number: job.number,
                now,
                default,
                written,
            },
        }
    }
}

/// A thread that runs the jobs in their order; dropped, it ends after the job it runs.
#[derive(Debug)]
pub(crate) struct Thread {
    jobs: Option<Sender<Job>>,
    done: Receiver<Done>,
    handle: Option<JoinHandle<()>>,
}

impl Thread {
    /// Starts the thread of `writer`.
    pub(crate) fn spawn(mut writer: Writer) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, done) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("kokewm-last-good".into())
            .spawn(move || {
                for job in inbox {
                    if outbox.send(writer.write(job)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs: Some(jobs),
            done,
            handle: Some(handle),
        })
    }
}

impl Writes for Thread {
    fn send(&mut self, job: Job) -> bool {
        let sent = self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok());
        if !sent {
            self.jobs = None;
        }
        sent
    }

    fn done(&mut self) -> Option<Done> {
        self.done.try_recv().ok()
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
