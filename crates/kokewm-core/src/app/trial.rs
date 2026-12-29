// SPDX-License-Identifier: GPL-3.0-or-later
//! The trial markers of the heavy effects (ADR-021 decision 10 as ADR-027 decision 13 makes
//! it; m4-plan 3 の 23, G8; J-653–J-655): an effect that could hang the GPU is marked on
//! disk before its first use by a build, and proven once that use was done and shown
//! without a loss, so that a session the effect brought down starts the next time without
//! it.
//!
//! - **Where**: the session's state directory's `trial/` (`dir`), held by one process at a
//!   time. Without a state directory (`--config-dir` alone), or when it cannot be made,
//!   held or written, the heavy effects stay off for the session ([`Admission::Unavailable`],
//!   one WARN). `--debug-no-trial-markers` alone bypasses the markers (the tests' way; a
//!   missing state directory never is).
//! - **Unit**: a key of a build ([`TrialKey`], `build::BuildId`): a built-in heavy effect
//!   ([`BuiltinEffect`]) or a user's shader by the SHA-256 of its declared words (M7, m7-plan
//!   4.7; its marker `trial/user-<64 lowercase hex>`).
//! - **Records**: the built-ins' proofs and quarantine are `trial/proven` and
//!   `trial/quarantined`, which the builds before M7 read and rewrite whole too; the user
//!   shaders' are `trial/users-proven` and `trial/users-quarantined`, which no earlier build
//!   opens, so that a rollback's rewrite never loses them (CXR5-1, 2026-11-15). A user
//!   shader's line an earlier M7 build wrote into the built-ins' files moves to the users' at
//!   the start.
//! - **A trial**: the first time an effect is to be used ([`Trials::admit`]), its marker
//!   `trial/<effect>` is written (synced, renamed, the directory synced). The trial is
//!   proven once a submission that used it ([`Trials::used`]) completed on the GPU
//!   ([`Trials::completed`]) and a frame of it or later showed ([`Trials::presented`]), and
//!   [`PROVEN_AFTER`] then passed without a device loss ([`Trials::tick`]): `trial/proven`
//!   takes the effect (durably), then the marker goes. A device loss during a trial fails
//!   it: every effect on trial is quarantined at once ([`Trials::device_lost`]).
//! - **At the start** ([`Trials::open`]): a marker left behind is a trial that never ended.
//!   If `trial/proven` has its effect of its build, the proof was written and only the
//!   marker's removal was missed: it goes. Else the effect of its build is quarantined
//!   (`trial/quarantined`) and the marker goes. A marker that cannot be read (or names
//!   another effect) quarantines the effect of its file's name for this build, proven or
//!   not; a file of no effect's name is left, with a WARN. A file in the user shaders' namespace
//!   (`user-…`) whose name is no key's is as unreadable a marker, but names no key to
//!   quarantine: it goes, with a WARN. The start settles the user shaders' markers like the
//!   built-ins', before any declaration is received.
//! - **An orderly end** ([`Trials::end_in_order`]: SIGTERM, SIGINT or SIGHUP (a logout's),
//!   the exit binding, `--exit-after*`; the GPU done at the exit): a trial no shown submission used ends without a quarantine, its
//!   marker removed; one a shown frame used keeps its marker. A crash, a kill or a device
//!   loss leaves every marker (ADR-027 decision 13's note of 2026-11-15).
//! - **Quarantine**: a quarantined effect is not used ([`Admission::Quarantined`]) until
//!   `kokectl effects reset` ([`Trials::reset`], which takes the user shaders' keys out too); a
//!   new build tries it again. The quarantined user shaders can be asked
//!   ([`Trials::quarantined_users`]). A reload of
//!   the configuration does not bring it back (J-653).

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the heavy effects that ask for their trials come in later waves (E2 and on)"
    )
)]

mod build;
mod dir;
mod key;
mod records;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::Path;
use std::time::Duration;

use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

pub(crate) use build::{BuildId, ExeStamp, UNKNOWN};
use dir::{OpenError, TrialDir};
pub(crate) use key::{BuiltinEffect, TrialKey};
use records::{Marker, RecordKind, Records, Shelf, Shelved};

/// How long after its use completed and showed a trial is proven, if no loss came.
pub(crate) const PROVEN_AFTER: Duration = Duration::from_secs(10);

/// Where and how the session keeps its markers.
#[derive(Debug)]
pub(crate) struct TrialPlace<'a> {
    /// The session's state directory, if it has one.
    pub(crate) state: Option<&'a Path>,
    /// `--debug-no-trial-markers`: no marker is read or written, and every effect is used.
    pub(crate) bypass: bool,
    /// The build's ID (none: it could not be told).
    pub(crate) build: Option<BuildId>,
}

/// Whether an effect may be used now.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    /// Yes: it is proven, or on trial, or the markers are bypassed.
    Allowed,
    /// No: it brought a session down (or failed a trial) with this build.
    Quarantined,
    /// No: the markers cannot be kept this session.
    Unavailable,
}

/// Why the markers cannot be kept this session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MarkersOff {
    /// The session has no state directory.
    NoStateDir,
    /// The build's ID could not be told.
    NoBuildId,
    /// Another kokeWM holds the trial directory.
    Held,
    /// The trial directory cannot be made, opened or written (the error).
    Failed(String),
}

impl fmt::Display for MarkersOff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoStateDir => f.write_str("the session has no state directory"),
            Self::NoBuildId => f.write_str("the build cannot be told apart"),
            Self::Held => f.write_str("another kokeWM holds the trial directory"),
            Self::Failed(e) => write!(f, "the trial directory cannot be kept: {e}"),
        }
    }
}

/// How the markers are kept this session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Markers {
    On,
    /// `--debug-no-trial-markers`.
    Bypassed,
    Off(MarkersOff),
}

/// What is known of an effect with this build.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TrialState {
    /// Not used yet.
    Untried,
    /// On trial.
    Trying,
    Proven,
    Quarantined,
}

/// An effect on trial.
#[derive(Copy, Clone, Debug, Default)]
struct Running {
    /// The first submission that used it.
    used: Option<GpuPoint>,
    /// When that submission was known complete, and when a frame of it or later showed.
    completed: Option<MonoTime>,
    presented: Option<MonoTime>,
}

/// The markers kept on disk.
#[derive(Debug)]
struct Kept<E> {
    dir: TrialDir,
    build: BuildId,
    proven: Shelved,
    quarantined: Shelved,
    running: BTreeMap<TrialKey<E>, Running>,
    /// The trials this process began.
    generation: u64,
}

#[derive(Debug)]
enum Mode<E> {
    Kept(Kept<E>),
    Bypassed,
    Off(MarkersOff),
}

/// The session's trial markers: see the module documentation.
#[derive(Debug)]
pub(crate) struct Trials<E> {
    mode: Mode<E>,
    /// The WARN that the markers are off was given.
    told_off: bool,
}

impl<E: BuiltinEffect> Trials<E> {
    /// Holds the trial directory of `place` and settles what earlier sessions left there
    /// (see the module documentation); the markers are off if it cannot be (the caller
    /// logs how they are kept).
    pub(crate) fn open(place: TrialPlace<'_>) -> Self {
        if place.bypass {
            return Self {
                mode: Mode::Bypassed,
                told_off: false,
            };
        }
        let Some(state) = place.state else {
            return Self::off(MarkersOff::NoStateDir);
        };
        let Some(build) = place.build else {
            return Self::off(MarkersOff::NoBuildId);
        };
        let dir = match TrialDir::open(state) {
            Ok(dir) => dir,
            Err(OpenError::Held) => return Self::off(MarkersOff::Held),
            Err(e) => return Self::off(MarkersOff::Failed(e.to_string())),
        };
        match Kept::settle(dir, build) {
            Ok(kept) => Self {
                mode: Mode::Kept(kept),
                told_off: false,
            },
            Err(e) => Self::off(MarkersOff::Failed(e.to_string())),
        }
    }

    /// How many times [`Self::reopen`] tries, a millisecond apart (at least 10 s): far longer
    /// than a child takes from its fork to its exec, even on a loaded machine.
    #[cfg(test)]
    const REOPEN_TRIES: usize = 10_000;

    /// Opens the markers of `place` again, after an earlier `Trials` there was dropped (a
    /// test's next session): while a child another test forked still holds the lock (its copy
    /// of the descriptor, until it execs:
    /// `a_next_session_waits_out_a_forked_childs_copy_of_the_lock`), the directory is tried
    /// again, up to [`Self::REOPEN_TRIES`] times.
    #[cfg(test)]
    pub(crate) fn reopen<'a>(place: impl Fn() -> TrialPlace<'a>) -> Self {
        for _ in 1..Self::REOPEN_TRIES {
            let trials = Self::open(place());
            if trials.markers() != Markers::Off(MarkersOff::Held) {
                return trials;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Self::open(place())
    }

    fn off(why: MarkersOff) -> Self {
        Self {
            mode: Mode::Off(why),
            told_off: false,
        }
    }

    /// How the markers are kept.
    pub(crate) fn markers(&self) -> Markers {
        match &self.mode {
            Mode::Kept(_) => Markers::On,
            Mode::Bypassed => Markers::Bypassed,
            Mode::Off(why) => Markers::Off(why.clone()),
        }
    }

    /// The build's ID, while the markers are kept.
    pub(crate) fn build(&self) -> Option<&BuildId> {
        match &self.mode {
            Mode::Kept(kept) => Some(&kept.build),
            Mode::Bypassed | Mode::Off(_) => None,
        }
    }

    /// Whether `key` may be used at `now`; its first use with this build writes its marker
    /// first (a marker that cannot be written turns the markers off for the session).
    pub(crate) fn admit(&mut self, key: impl Into<TrialKey<E>>, now: MonoTime) -> Admission {
        let effect = key.into();
        let admitted = match &mut self.mode {
            Mode::Bypassed => return Admission::Allowed,
            Mode::Off(why) => {
                if !std::mem::replace(&mut self.told_off, true) {
                    tracing::warn!(%why, %effect, "a heavy effect does not run");
                }
                return Admission::Unavailable;
            }
            Mode::Kept(kept) => kept.admit(effect, now),
        };
        admitted.unwrap_or_else(|e| {
            tracing::warn!(
                %e,
                %effect,
                "cannot write a trial marker: no heavy effect runs this session"
            );
            self.mode = Mode::Off(MarkersOff::Failed(e.to_string()));
            self.told_off = true;
            Admission::Unavailable
        })
    }

    /// Whether [`Self::admit`] would let `key` be used, without writing its marker: the
    /// markers are bypassed, or kept and the key is not quarantined.
    pub(crate) fn may_admit(&self, key: impl Into<TrialKey<E>>) -> bool {
        match &self.mode {
            Mode::Bypassed => true,
            Mode::Off(_) => false,
            Mode::Kept(kept) => !kept
                .quarantined
                .contains(&key.into().to_string(), kept.build.as_str()),
        }
    }

    /// `key` was used by the submission `point` (its first such submission counts).
    pub(crate) fn used(&mut self, key: impl Into<TrialKey<E>>, point: GpuPoint) {
        if let Mode::Kept(kept) = &mut self.mode
            && let Some(running) = kept.running.get_mut(&key.into())
        {
            running.used.get_or_insert(point);
        }
    }

    /// The GPU completed every submission up to `point`, as known at `now`.
    pub(crate) fn completed(&mut self, point: GpuPoint, now: MonoTime) {
        for running in self.reached_by(point) {
            running.completed.get_or_insert(now);
        }
    }

    /// The frame of submission `point` showed at `now`.
    pub(crate) fn presented(&mut self, point: GpuPoint, now: MonoTime) {
        for running in self.reached_by(point) {
            running.presented.get_or_insert(now);
        }
    }

    /// The trials whose first use is `point` or before.
    fn reached_by(&mut self, point: GpuPoint) -> impl Iterator<Item = &mut Running> {
        let running = match &mut self.mode {
            Mode::Kept(kept) => Some(kept.running.values_mut()),
            Mode::Bypassed | Mode::Off(_) => None,
        };
        running
            .into_iter()
            .flatten()
            .filter(move |r| r.used.is_some_and(|used| used <= point))
    }

    /// The device was lost: every trial fails, and its effect is quarantined.
    pub(crate) fn device_lost(&mut self) {
        if let Mode::Kept(kept) = &mut self.mode {
            kept.fail_all();
        }
    }

    /// The session ends in order (the user's question B5 as its recommendation settles it,
    /// source A; J-7562, J-7657, J-7632): the trials whose effect no shown submission used
    /// (none was presented since their first use, or none used it) end, their markers removed,
    /// so that the next start does not quarantine them. A trial a shown frame used keeps its
    /// marker (it did not end its 10 s: quarantined at the next start), as does every trial of
    /// a session that ends otherwise (a crash, a kill, a device loss).
    pub(crate) fn end_in_order(&mut self) {
        if let Mode::Kept(kept) = &mut self.mode {
            kept.end_unshown();
        }
    }

    /// Proves the trials due by `now` (a proof that cannot be written is tried again at
    /// the next tick).
    pub(crate) fn tick(&mut self, now: MonoTime) {
        if let Mode::Kept(kept) = &mut self.mode {
            kept.prove_due(now);
        }
    }

    /// When the next trial is due to be proven.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        match &self.mode {
            Mode::Kept(kept) => kept.running.values().filter_map(Running::due).min(),
            Mode::Bypassed | Mode::Off(_) => None,
        }
    }

    /// Takes `key` (every key, the user shaders' too, for `None`) of this build out of the
    /// quarantine; returns those that were in it.
    pub(crate) fn reset(&mut self, key: Option<TrialKey<E>>) -> Vec<TrialKey<E>> {
        match &mut self.mode {
            Mode::Kept(kept) => kept.reset(key),
            Mode::Bypassed | Mode::Off(_) => Vec::new(),
        }
    }

    /// The user shaders quarantined with this build, the oldest first (none while the
    /// markers are not kept): what a declaration of one is refused with (`QUARANTINED`).
    pub(crate) fn quarantined_users(&self) -> Vec<[u8; 32]> {
        let Mode::Kept(kept) = &self.mode else {
            return Vec::new();
        };
        kept.quarantined
            .of_build(kept.build.as_str())
            .filter_map(|name| match TrialKey::<E>::from_name(name)? {
                TrialKey::User(key) => Some(key),
                TrialKey::Builtin(_) => None,
            })
            .collect()
    }

    /// What is known of `key` with this build.
    pub(crate) fn state_of(&self, key: impl Into<TrialKey<E>>) -> TrialState {
        let Mode::Kept(kept) = &self.mode else {
            return TrialState::Untried;
        };
        let key = key.into();
        let (name, build) = (key.to_string(), kept.build.as_str());
        let name = name.as_str();
        if kept.running.contains_key(&key) {
            TrialState::Trying
        } else if kept.quarantined.contains(name, build) {
            TrialState::Quarantined
        } else if kept.proven.contains(name, build) {
            TrialState::Proven
        } else {
            TrialState::Untried
        }
    }
}

impl Running {
    /// When the trial is proven if no loss comes: [`PROVEN_AFTER`] after its use both
    /// completed and showed.
    fn due(&self) -> Option<MonoTime> {
        let ready = self.completed?.max(self.presented?);
        ready.checked_add(PROVEN_AFTER)
    }
}

impl<E: BuiltinEffect> Kept<E> {
    /// The markers in `dir` for `build`, with what earlier sessions left there settled
    /// (see the module documentation).
    fn settle(dir: TrialDir, build: BuildId) -> io::Result<Self> {
        let (proven, proven_moved) = read_shelved(&dir, RecordKind::Proven)?;
        let (mut quarantined, quarantined_moved) = read_shelved(&dir, RecordKind::Quarantined)?;
        if proven_moved {
            write_records(&dir, RecordKind::Proven, &proven, Shelf::ALL)?;
        }
        let mut left = Vec::new();
        // The shelves whose quarantine file is to be written.
        let mut quarantine: Vec<Shelf> = if quarantined_moved {
            Shelf::ALL.to_vec()
        } else {
            Vec::new()
        };
        for name in dir.names()? {
            let record = |kind: RecordKind| Shelf::ALL.iter().any(|&on| kind.file(on) == name);
            if RecordKind::ALL.into_iter().any(record) {
                continue;
            }
            if TrialKey::<E>::from_name(&name).is_none() {
                if key::is_user_name(&name) {
                    tracing::warn!(file = %name.escape_debug(), "a user shader's trial marker of no key's name cannot be read: it goes, and no key is quarantined");
                    left.push(name);
                } else {
                    tracing::warn!(file = %name.escape_debug(), "a file of no effect's name in the trial directory is left there");
                }
                continue;
            }
            // A marker that cannot be read (its content, or the file) is a left one too.
            let parsed = match dir.read(&name) {
                Ok(bytes) => Marker::parse(&bytes.unwrap_or_default()).map_err(|e| e.to_string()),
                Err(e) => Err(format!("cannot read it: {e}")),
            };
            // A damaged marker is always quarantined, even when the effect of its name was
            // proven with this build (CP-M4-2 K3-01): kokeWM never leaves one so.
            let (effect, of, damaged) = match parsed {
                Ok(marker) if marker.effect == name => (marker.effect, marker.build, false),
                parsed => {
                    let why = parsed.err().unwrap_or_else(|| "of another effect".into());
                    tracing::warn!(effect = %name, %why, "a trial marker cannot be read: its effect is quarantined with this build");
                    (name.clone(), build.as_str().to_owned(), true)
                }
            };
            if !damaged && proven.contains(&effect, &of) {
                tracing::info!(
                    effect,
                    build = of,
                    "a trial's proof was written but not its marker's removal"
                );
            } else {
                tracing::warn!(
                    effect,
                    build = of,
                    "a trial did not end (the session ended during it): its effect is quarantined"
                );
                quarantined.insert(&effect, &of);
                quarantine.push(Shelf::of(&effect));
            }
            left.push(name);
        }
        write_records(&dir, RecordKind::Quarantined, &quarantined, quarantine)?;
        for name in left {
            dir.remove(&name)?;
        }
        Ok(Self {
            dir,
            build,
            proven,
            quarantined,
            running: BTreeMap::new(),
            generation: 0,
        })
    }

    /// See [`Trials::admit`]; an error is the marker's that could not be written.
    fn admit(&mut self, effect: TrialKey<E>, now: MonoTime) -> io::Result<Admission> {
        let (name, build) = (effect.to_string(), self.build.as_str());
        let name = name.as_str();
        if self.quarantined.contains(name, build) {
            return Ok(Admission::Quarantined);
        }
        if self.running.contains_key(&effect) || self.proven.contains(name, build) {
            return Ok(Admission::Allowed);
        }
        self.generation += 1;
        let marker = Marker {
            build: build.into(),
            effect: name.into(),
            generation: self.generation,
            pid: std::process::id(),
            started: u64::try_from(now.since_origin().as_nanos()).unwrap_or(u64::MAX),
        };
        self.dir.write(name, &marker.to_text())?;
        tracing::info!(
            effect = name,
            generation = self.generation,
            "a heavy effect is on trial"
        );
        self.running.insert(effect, Running::default());
        Ok(Admission::Allowed)
    }

    /// Fails every trial: their effects are quarantined, then their markers go (a marker
    /// that stays quarantines its effect at the next start all the same).
    fn fail_all(&mut self) {
        if self.running.is_empty() {
            return;
        }
        let failed: Vec<TrialKey<E>> = std::mem::take(&mut self.running).into_keys().collect();
        let names: Vec<String> = failed.iter().map(ToString::to_string).collect();
        for name in &names {
            self.quarantined.insert(name, self.build.as_str());
        }
        tracing::warn!(effects = ?names, "the device was lost during their trials: they are quarantined");
        let shelves = names.iter().map(|name| Shelf::of(name));
        if let Err(e) = write_records(
            &self.dir,
            RecordKind::Quarantined,
            &self.quarantined,
            shelves,
        ) {
            tracing::warn!(%e, "cannot write the quarantine; the markers stay");
            return;
        }
        self.remove_markers(&failed);
    }

    /// Ends the trials no shown submission used: their markers go.
    fn end_unshown(&mut self) {
        let unshown: Vec<TrialKey<E>> = self
            .running
            .iter()
            .filter(|(_, running)| running.presented.is_none())
            .map(|(&effect, _)| effect)
            .collect();
        if unshown.is_empty() {
            return;
        }
        for effect in &unshown {
            self.running.remove(effect);
        }
        tracing::info!(
            trials = unshown.len(),
            "the session ends in order: the trials no shown frame used end without a quarantine"
        );
        self.remove_markers(&unshown);
    }

    /// Proves the trials due by `now`: the proof is written, then their markers go.
    fn prove_due(&mut self, now: MonoTime) {
        let due: Vec<TrialKey<E>> = self
            .running
            .iter()
            .filter(|(_, running)| running.due().is_some_and(|due| due <= now))
            .map(|(&effect, _)| effect)
            .collect();
        if due.is_empty() {
            return;
        }
        let mut proven = self.proven.clone();
        for effect in &due {
            proven.insert(&effect.to_string(), self.build.as_str());
        }
        let shelves = due.iter().map(|effect| Shelf::of(&effect.to_string()));
        if let Err(e) = write_records(&self.dir, RecordKind::Proven, &proven, shelves) {
            tracing::warn!(%e, "cannot write the trials' proof; it is tried again");
            return;
        }
        self.proven = proven;
        for effect in &due {
            self.running.remove(effect);
            tracing::info!(%effect, "a heavy effect is proven");
        }
        self.remove_markers(&due);
    }

    /// Removes the markers of `effects` (one that cannot be is logged).
    fn remove_markers(&self, effects: &[TrialKey<E>]) {
        for effect in effects {
            if let Err(e) = self.dir.remove(&effect.to_string()) {
                tracing::warn!(%e, %effect, "cannot remove a trial marker");
            }
        }
    }

    /// See [`Trials::reset`].
    fn reset(&mut self, key: Option<TrialKey<E>>) -> Vec<TrialKey<E>> {
        let name = key.map(|key| key.to_string());
        let removed = self.quarantined.remove(self.build.as_str(), |entry| {
            name.as_deref().is_none_or(|name| name == entry)
        });
        if !removed.is_empty() {
            let shelves = removed.iter().map(|name| Shelf::of(name));
            if let Err(e) = write_records(
                &self.dir,
                RecordKind::Quarantined,
                &self.quarantined,
                shelves,
            ) {
                tracing::warn!(%e, "cannot write the quarantine: the reset holds for this session only");
            }
        }
        removed
            .iter()
            .filter_map(|name| TrialKey::from_name(name))
            .collect()
    }
}

/// The records of `kind` in `dir`'s two files, each entry on its shelf, and whether one was
/// in the other shelf's file ([`Shelved::of_files`]).
fn read_shelved(dir: &TrialDir, kind: RecordKind) -> io::Result<(Shelved, bool)> {
    let builtins = read_records(dir, kind, Shelf::Builtins)?;
    let users = read_records(dir, kind, Shelf::Users)?;
    Ok(Shelved::of_files(builtins, users))
}

/// The records of `kind` on `shelf` in `dir` (none without its file); a damaged file is
/// warned of.
fn read_records(dir: &TrialDir, kind: RecordKind, shelf: Shelf) -> io::Result<Records> {
    let Some(bytes) = dir.read(kind.file(shelf))? else {
        return Ok(Records::default());
    };
    let (records, damage) = Records::parse(kind, &bytes);
    if let Some(damage) = damage {
        tracing::warn!(
            file = kind.file(shelf),
            ?damage,
            "a trial record file is damaged; what it holds of use is kept"
        );
    }
    Ok(records)
}

/// Writes the files of `kind` on `shelves` (each once, the users' first: [`Shelf::ALL`])
/// from `records`.
fn write_records(
    dir: &TrialDir,
    kind: RecordKind,
    records: &Shelved,
    shelves: impl IntoIterator<Item = Shelf>,
) -> io::Result<()> {
    let shelves: Vec<Shelf> = shelves.into_iter().collect();
    for shelf in Shelf::ALL.into_iter().filter(|s| shelves.contains(s)) {
        dir.write(kind.file(shelf), &records.on(shelf).to_text(kind))?;
    }
    Ok(())
}

#[cfg(test)]
impl<E> Trials<E> {
    /// The file operations since the last call.
    fn take_ops(&self) -> Vec<dir::FsOp> {
        match &self.mode {
            Mode::Kept(kept) => kept.dir.take_ops(),
            Mode::Bypassed | Mode::Off(_) => Vec::new(),
        }
    }

    /// A copy of the held directory's descriptor ([`dir::TrialDir::lock_copy`]).
    fn lock_copy(&self) -> Option<std::os::fd::OwnedFd> {
        match &self.mode {
            Mode::Kept(kept) => Some(kept.dir.lock_copy()),
            Mode::Bypassed | Mode::Off(_) => None,
        }
    }
}
