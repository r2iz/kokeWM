// SPDX-License-Identifier: GPL-3.0-or-later
//! The declared copy's writes, off the main loop (m7-plan 4.8): each [`Job`] is the policy's
//! tiers at one moment, numbered in order and of the declarations' generation; the
//! [`Writer`] decides what of them goes into the file and replaces it durably, and
//! [`Thread`] runs the jobs one after the other on a thread of their own.
//!
//! | Tier of a job | Written | Else the file keeps the one before |
//! |---|---|---|
//! | default (first) | it differs from the file's and fits the cap alone | it is the same or there is none ([`TierOutcome::Unchanged`]), or it does not fit ([`TierOutcome::TooLarge`]: the now tier is not written either, the file is left as it was) |
//! | now | it differs from the file's and fits the cap with the default tier written | it is the same, or it does not fit ([`TierOutcome::TooLarge`]); a now tier before that no longer fits with a new default tier is dropped (both cannot be kept) |
//!
//! Nothing new: no write. A failed write leaves the file and what the writer knows of it as
//! they were, for the next job to try again.
//!
//! The shaders' file goes first: the job's shaders and those it held that the tiers on disk
//! still name, so that tiers left on disk (too large, a failed write) never name a shader it
//! lost (CX17-3); a later job leaves out those no tier on disk names. A failed write of the
//! shaders' file writes no tier either: the job ends as a failed write (G2-5).

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use koke_policy::contract::DeclareEffect;

use super::format::{self, STAGE_4, Tiers, encode_tier, file_len};
use super::tier::Tier;
use crate::app::shaders::copy::ShaderCopy;
use crate::app::ui::last_good::file::CopyFile;

/// The policy's tiers to write, as one numbered write.
#[derive(Debug)]
pub(crate) struct Job {
    /// Its place in the order of writes, from 1.
    pub(crate) number: u64,
    /// The declarations' generation it is of (the overflow's WARN is once a generation).
    pub(crate) generation: u64,
    /// The now tier.
    pub(crate) now: Arc<Tier>,
    /// The default tier; `None`: the policy declares none.
    pub(crate) default: Option<Arc<Tier>>,
    /// The checked shaders the tiers name (`super::shaders`), written before the tiers.
    pub(crate) shaders: Arc<[ShaderCopy]>,
}

/// What became of a job's tier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TierOutcome {
    /// In the file.
    Written,
    /// The file's is the same, or the job had none.
    Unchanged,
    /// Past the cap: the file keeps the one before.
    TooLarge,
    /// The wire refuses to frame it.
    Unframed(String),
}

/// A job's end.
#[derive(Clone, Debug)]
pub(crate) struct Done {
    /// The job's number.
    pub(crate) number: u64,
    /// The generation it was of.
    pub(crate) generation: u64,
    /// Its now tier.
    pub(crate) now: TierOutcome,
    /// Its default tier.
    pub(crate) default: TierOutcome,
    /// The file written: its length; `None`: nothing to write; the error of a failed write.
    pub(crate) written: Option<Result<u64, String>>,
}

/// Where the jobs run: a thread ([`Thread`]), or the tests' hand.
pub(crate) trait Writes {
    /// Runs `job` after the ones sent before it; `false`: the writes are gone.
    fn send(&mut self, job: Job) -> bool;
    /// A job that ended, in their order; never blocks.
    fn done(&mut self) -> Option<Done>;
}

/// A tier as the file has it.
#[derive(Debug)]
pub(crate) struct Kept {
    tier: Arc<Tier>,
    frames: Vec<u8>,
}

impl Kept {
    /// `tier`, framed as `frames`.
    pub(crate) fn new(tier: impl Into<Arc<Tier>>, frames: Vec<u8>) -> Self {
        Self {
            tier: tier.into(),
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
    shaders: Option<ShaderFile>,
}

/// The copy's shaders' file and what it holds, as written last.
#[derive(Debug)]
struct ShaderFile {
    file: CopyFile,
    held: Vec<ShaderCopy>,
    bytes: Vec<u8>,
}

/// The frames of `tier`: its effects, then a forget of each it holds as a reference alone, its
/// simulations and its overview modes (`format`'s table).
fn frames_of(tier: &Tier) -> Result<Vec<u8>, String> {
    let forgets: Vec<DeclareEffect> = tier
        .effects
        .references()
        .map(|id| DeclareEffect {
            id,
            body: None,
            default_package: false,
            stands_for: None,
        })
        .collect();
    let mut frames =
        encode_tier(&tier.rules, tier.effects.iter().chain(&forgets)).map_err(|e| e.to_string())?;
    frames.extend(format::encode_simulations(&tier.simulations).map_err(|e| e.to_string())?);
    frames.extend(format::encode_overviews(&tier.overviews).map_err(|e| e.to_string())?);
    Ok(frames)
}

impl Writer {
    /// The writer of `file`, at most `cap` bytes, which holds the tiers `now` and `default`
    /// (as read back, the ones that checked).
    pub(crate) fn new(file: CopyFile, cap: u64, now: Option<Kept>, default: Option<Kept>) -> Self {
        Self {
            file,
            cap,
            now,
            default,
            shaders: None,
        }
    }

    /// It, writing the tiers' shaders to `file` too, which holds `held` now.
    pub(crate) fn with_shaders(mut self, file: CopyFile, held: &[ShaderCopy]) -> Self {
        self.shaders = Some(ShaderFile {
            file,
            held: held.to_vec(),
            bytes: super::shaders::encode(held),
        });
        self
    }

    /// Writes the shaders of `job` before its tiers when they changed, with those it held that
    /// the tiers in the file now name: they stay named if the tiers are not written (too
    /// large, a failed write), and are left out by a later job's write once the file's tiers
    /// no longer name them (CX17-3). Past [`super::shaders::MAX_SHADERS`] together (warned;
    /// J-7553) the file keeps what it held; a failed write keeps it too, and is the error the
    /// job ends in (its tiers are not written; the next job tries again).
    fn write_shaders(&mut self, job: &Job) -> Result<(), String> {
        let Some(shaders) = &mut self.shaders else {
            return Ok(());
        };
        let named: std::collections::HashSet<[u8; 32]> = [&self.now, &self.default]
            .into_iter()
            .flatten()
            .flat_map(|kept| kept.tier.shader_keys())
            .collect();
        let mut union = job.shaders.to_vec();
        for held in &shaders.held {
            if named.contains(&held.key.0) && union.iter().all(|s| s.key != held.key) {
                union.push(held.clone());
            }
        }
        if union.len() > super::shaders::MAX_SHADERS {
            tracing::warn!(
                "kokeWM's copy's shaders and those its tiers on disk still name are too many: \
                 the shaders' file is kept as it was"
            );
            return Ok(());
        }
        let bytes = super::shaders::encode(&union);
        if bytes == shaders.bytes {
            return Ok(());
        }
        shaders
            .file
            .write(&bytes)
            .map_err(|e| format!("its shaders' file: {e}"))?;
        shaders.held = union;
        shaders.bytes = bytes;
        Ok(())
    }

    /// Writes what of `job` is new (the module's table).
    pub(crate) fn write(&mut self, job: Job) -> Done {
        let done = |now, default, written| Done {
            number: job.number,
            generation: job.generation,
            now,
            default,
            written,
        };
        if let Err(e) = self.write_shaders(&job) {
            return done(TierOutcome::Unchanged, TierOutcome::Unchanged, Some(Err(e)));
        }
        let mut default_kept = None;
        let default = match &job.default {
            None => TierOutcome::Unchanged,
            Some(tier) if self.default.as_ref().is_some_and(|k| k.tier == *tier) => {
                TierOutcome::Unchanged
            }
            Some(tier) => match frames_of(tier) {
                Err(why) => TierOutcome::Unframed(why),
                Ok(frames) => {
                    let alone = Tiers {
                        stage: tier.stage(),
                        now: None,
                        default: Some(&frames),
                    };
                    if file_len(alone) > self.cap {
                        return done(TierOutcome::Unchanged, TierOutcome::TooLarge, None);
                    }
                    default_kept = Some(Kept::new(Arc::clone(tier), frames));
                    TierOutcome::Written
                }
            },
        };
        let default_frames = default_kept
            .as_ref()
            .or(self.default.as_ref())
            .map(|k| k.frames.as_slice());
        let fits = |now: &[u8]| {
            file_len(Tiers {
                stage: STAGE_4,
                now: Some(now),
                default: default_frames,
            }) <= self.cap
        };
        let mut now_kept = None;
        let now = if self.now.as_ref().is_some_and(|k| k.tier == job.now) {
            TierOutcome::Unchanged
        } else {
            match frames_of(&job.now) {
                Err(why) => TierOutcome::Unframed(why),
                Ok(frames) if !fits(&frames) => TierOutcome::TooLarge,
                Ok(frames) => {
                    now_kept = Some(Kept::new(Arc::clone(&job.now), frames));
                    TierOutcome::Written
                }
            }
        };
        let drop_now =
            now_kept.is_none() && self.now.as_ref().is_some_and(|old| !fits(&old.frames));
        if default_kept.is_none() && now_kept.is_none() && !drop_now {
            return done(now, default, None);
        }
        let now_written = if drop_now {
            None
        } else {
            now_kept.as_ref().or(self.now.as_ref())
        };
        let default_written = default_kept.as_ref().or(self.default.as_ref());
        let stage = [now_written, default_written]
            .into_iter()
            .flatten()
            .map(|kept| kept.tier.stage())
            .fold(STAGE_4, u32::max);
        let bytes = format::file(Tiers {
            stage,
            now: now_written.map(|k| k.frames.as_slice()),
            default: default_frames,
        });
        match self.file.write(&bytes) {
            Ok(()) => {
                if default_kept.is_some() {
                    self.default = default_kept;
                }
                if now_kept.is_some() {
                    self.now = now_kept;
                } else if drop_now {
                    self.now = None;
                }
                done(now, default, Some(Ok(bytes.len() as u64)))
            }
            Err(e) => done(
                TierOutcome::Unchanged,
                TierOutcome::Unchanged,
                Some(Err(e.to_string())),
            ),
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
            .name("kokewm-declared-copy".into())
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
