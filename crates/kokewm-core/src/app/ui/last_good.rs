// SPDX-License-Identifier: GPL-3.0-or-later
//! The last good copy of the policy's UI (m6-plan U10, 4.3a's lifetime stages and the copy's
//! set, 4.11; ADR-031 decisions 41–43): kokeWM keeps, in its state directory, the
//! declarations it last applied (the **now stage**) and the default package's last one that
//! holds the default stage's condition (the **default stage**), and draws from them while no
//! host declares.
//!
//! | Scene | What the windows draw |
//! |---|---|
//! | kokeWM starts | the now stage as the policy's declarations ([`Restored::start`]), else the default stage |
//! | the policy resets its declarations, kokeWM gives up on the host, the user hands the policy over, a host of the second stage | the default stage (the policy's declarations are kokeWM's own, none: the windows draw kokeWM's own tree, `UiWindows::set_own`) |
//! | the host is away (restarting, its compile failed) | the last tree it declared, as it was |
//! | the policy is handed back | the host's, kept meanwhile (`app::policy::declarations`) |
//! | no stage | the emergency frame (`super::emergency`) |
//! | a window no slot matches | the default stage, else the emergency frame |
//!
//! The default stage is what [`LastGood::default_stage`] holds (read back at the start, then
//! each one the writes take); the app sets it as its own tree whenever it changes, with the
//! pins of the images it names for as long as it is (a window may draw it with no host to
//! name them again; a stage whose images the store does not take leaves the tree before:
//! `app::ui::drive`, CP-M6-R R2-1).
//!
//! | The copy | |
//! |---|---|
//! | when it is written | a batch of the policy's that changed its UI ([`LastGood::changed`]) starts a second ([`Limits::coalesce`]); then ([`LastGood::poll`]) the policy's sets go to the writer as one numbered job (which shares them), unless they are the ones sent last (told where they are, nothing copied: J-4821); one job at a time: the next one waits for it and takes the sets of its own moment; while one is in flight, [`LastGood::deadline`] looks for its end a second after the last look |
//! | what it is not | kokeWM's own UI: a handover, GiveUp or a welcome of a host without a UI meanwhile freezes the due write's sets as the host declared them last ([`LastGood::freeze`]), until a batch of the host's changes them again |
//! | where it is written | off the main loop (`writer`): its stages each checked on their own, the file of at most [`Limits::file_bytes`] (`format`) replaced durably (`file`); a stage that does not fit or a default package that does not hold its condition keeps the copy's stage before (WARN once) |
//! | how it is read | at the start: the header, length and digest, then each stage through the host's checks (`set`) and the default stage through its condition (`default_stage`); a copy or stage that does not check is not used (WARN once) |
//! | no writable state directory | no copy (WARN once): nothing is read or written |
//!
//! Its size is the ledger's `ui.last_good.bytes`.
//!
//! kokewm's log tells the stage the windows draw (S11's s11-policy and s11-glass; m6-s11
//! 2.1): the one kokeWM starts on, as the copy is read, and the one kokeWM's own UI draws when
//! it applies without a host's ([`LastGood::own_applies`]).

pub(crate) mod default_stage;
pub(crate) mod file;
pub(crate) mod format;
pub(crate) mod set;
pub(crate) mod writer;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use koke_policy::contract::DeclareImage;
use koke_policy::ui::UiDeclarations;
use koke_resource::census::{Census, CensusKey, Tracked};
use koke_time::MonoTime;
use koke_ui::Tree;

use self::default_stage::NotDefault;
use self::file::CopyFile;
use self::set::{CheckedStage, HeldTrees, StageSet, Unusable};
use self::writer::{DefaultOutcome, Done, Job, Kept, StageOutcome, Thread, Writer, Writes};
use crate::app::policy::images::ImageStore;

/// The ledger's key of the copy's file, in bytes.
pub(crate) const LAST_GOOD_BYTES: CensusKey = CensusKey::new("ui.last_good.bytes");

/// How large the copy is and how long its writes wait.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    /// The file's cap, in bytes.
    pub(crate) file_bytes: u64,
    /// From a change to its write.
    pub(crate) coalesce: Duration,
}

impl Limits {
    /// 4.11's: 16 MiB, written a second after a change (both inferred).
    pub(crate) const PLAN: Self = Self {
        file_bytes: 16 << 20,
        coalesce: Duration::from_secs(1),
    };
}

/// What the copy is made of: the policy's declarations and the images it declared.
pub(crate) trait CopySource {
    /// The policy's declarations as kokeWM applied them.
    fn declarations(&self) -> &UiDeclarations;
    /// The image of `key` (the wire's), if kokeWM holds it.
    fn image(&self, key: &[u8]) -> Option<DeclareImage>;
}

/// The app's [`CopySource`]: the policy's declarations and its image store.
pub(crate) struct Declared<'a, T> {
    /// The declarations.
    pub(crate) ui: &'a UiDeclarations,
    /// The images.
    pub(crate) images: &'a ImageStore<T>,
}

impl<T> CopySource for Declared<'_, T> {
    fn declarations(&self) -> &UiDeclarations {
        self.ui
    }

    fn image(&self, key: &[u8]) -> Option<DeclareImage> {
        self.images.image(key).map(|view| DeclareImage {
            key: key.to_vec(),
            width: view.width,
            height: view.height,
            scale120: view.scale120,
            rgba: view.rgba.to_vec(),
        })
    }
}

/// The default stage: the default package's declaration, checked, and the tree kokeWM draws
/// of it.
#[derive(Debug)]
pub(crate) struct DefaultStage {
    /// The tree.
    pub(crate) tree: Arc<Tree>,
    /// The declaration (its one slot) and its images, which the app declares before it draws
    /// the tree.
    pub(crate) checked: CheckedStage,
}

/// Why a set is not the default stage.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NotTaken {
    /// Not one slot.
    #[error("a default stage of {0} slots")]
    NotOne(usize),
    /// The host's checks refuse it.
    #[error(transparent)]
    Unusable(#[from] Unusable),
    /// It does not hold the default stage's condition.
    #[error(transparent)]
    NotDefault(#[from] NotDefault),
}

impl DefaultStage {
    /// The default stage of `set`, which holds the default package's one slot.
    pub(crate) fn of(set: StageSet) -> Result<Self, NotTaken> {
        if set.slots.len() != 1 {
            return Err(NotTaken::NotOne(set.slots.len()));
        }
        let checked = set.check()?;
        let (_, _, decoration) = checked
            .declarations
            .slots()
            .next()
            .ok_or(NotTaken::NotOne(0))?;
        let tree = default_stage::check(decoration)?;
        Ok(Self { tree, checked })
    }
}

/// What kokeWM read of the copy at its start.
#[derive(Clone, Debug, Default)]
pub(crate) struct Restored {
    /// The now stage.
    pub(crate) now: Option<CheckedStage>,
    /// The default stage.
    pub(crate) default: Option<Arc<DefaultStage>>,
}

impl Restored {
    /// The stage the windows draw at kokeWM's start, before a host declares: `now`, else
    /// `default`, else `emergency` (the frame).
    pub(crate) fn stage(&self) -> &'static str {
        if self.now.is_some() {
            "now"
        } else if self.default.is_some() {
            "default"
        } else {
            "emergency"
        }
    }

    /// The policy's declarations kokeWM starts with (the module's first table; `None`:
    /// kokeWM's own). The app declares the now stage's images first; kokeWM's own tree is
    /// the default stage's, which the app takes with its images' pins (`State::take_default_stage`,
    /// J-5262), never a tree of its own here.
    pub(crate) fn start(&self) -> Option<UiDeclarations> {
        self.now.as_ref().map(|now| now.declarations.clone())
    }
}

/// Why kokeWM's own UI applies without a batch of the host's (the module's first table).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum OwnCause {
    /// kokeWM gave up on the host.
    GiveUp,
    /// The user handed the policy over to FloatingPolicy.
    HandOver,
    /// A host of the second stage was welcomed.
    SecondStage,
}

impl std::fmt::Display for OwnCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::GiveUp => "give_up",
            Self::HandOver => "hand_over",
            Self::SecondStage => "second_stage",
        })
    }
}

/// The copy's counts, for `kokectl debug ui`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LastGoodCounts {
    /// No writable state directory: no copy.
    pub(crate) disabled: bool,
    /// The file's bytes.
    pub(crate) bytes: u64,
    /// The writes done.
    pub(crate) writes: u64,
    /// The copies (or stages of one) read and not used.
    pub(crate) unusable: u64,
    /// The stages past the cap, kept as they were.
    pub(crate) too_large: u64,
    /// The default package's declarations that did not hold the default stage's condition.
    pub(crate) not_default: u64,
    /// The writes that failed.
    pub(crate) failed: u64,
}

/// The WARNs told once.
#[derive(Debug, Default)]
struct Warned {
    too_large: bool,
    not_default: bool,
    failed: bool,
    missing: bool,
    fourth_stage: bool,
}

/// The sets sent last (the job holds them too).
type Sent = (Option<Arc<StageSet>>, Option<Arc<StageSet>>);

/// The last good copy: see the module documentation.
pub(crate) struct LastGood {
    writes: Option<Box<dyn Writes>>,
    coalesce: Duration,
    /// When the sets are written next.
    due: Option<MonoTime>,
    /// The sets the due write takes instead of the source's of its moment ([`Self::freeze`]).
    frozen: Option<Sent>,
    /// The job in flight and when the loop last looked for its end.
    in_flight: Option<(u64, MonoTime)>,
    numbered: u64,
    sent: Option<Sent>,
    /// The declarations' trees last told to make the sets sent: while the declarations hold
    /// these, the sets are those sent without a tree compared (J-5005).
    told: Option<HeldTrees>,
    default: Option<Arc<DefaultStage>>,
    counts: LastGoodCounts,
    warned: Warned,
    census: Census,
    tracked: Option<Tracked>,
}

impl std::fmt::Debug for LastGood {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LastGood")
            .field("counts", &self.counts)
            .field("due", &self.due)
            .field("in_flight", &self.in_flight)
            .finish_non_exhaustive()
    }
}

impl LastGood {
    /// The copy of `state` (the state directory; `None`: there is none), its writes on a
    /// thread of their own, and what kokeWM reads of it; its size counted in `census`.
    pub(crate) fn open(state: Option<&Path>, census: &Census, limits: Limits) -> (Self, Restored) {
        let mut spawned = true;
        let (mut last_good, restored) = Self::open_with(state, census, limits, |writer| {
            match Thread::spawn(writer) {
                Ok(thread) => Box::new(thread),
                Err(e) => {
                    tracing::warn!(%e, "cannot start the last good copy's writer: kokeWM writes no copy");
                    spawned = false;
                    Box::new(Gone)
                }
            }
        });
        if !spawned {
            last_good.disable();
        }
        (last_good, restored)
    }

    /// [`Self::open`], its writes run by what `run` makes of the writer (the tests').
    pub(crate) fn open_with(
        state: Option<&Path>,
        census: &Census,
        limits: Limits,
        run: impl FnOnce(Writer) -> Box<dyn Writes>,
    ) -> (Self, Restored) {
        let mut last_good = Self {
            writes: None,
            coalesce: limits.coalesce,
            due: None,
            frozen: None,
            in_flight: None,
            numbered: 0,
            sent: None,
            told: None,
            default: None,
            counts: LastGoodCounts {
                disabled: true,
                ..LastGoodCounts::default()
            },
            warned: Warned::default(),
            census: census.clone(),
            tracked: None,
        };
        let Some(state) = state else {
            tracing::warn!("no state directory: kokeWM keeps no copy of the policy's UI");
            return (last_good, Restored::default());
        };
        let file = match CopyFile::open(state) {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(
                    %e,
                    "the state directory is not writable: kokeWM keeps no copy of the policy's UI"
                );
                return (last_good, Restored::default());
            }
        };
        let (restored, now, default) = last_good.read(&file, limits.file_bytes);
        tracing::info!(
            stage = %restored.stage(),
            default = restored.default.is_some(),
            "kokeWM starts on a stage of its copy of the policy's UI"
        );
        last_good.default.clone_from(&restored.default);
        last_good.counts.disabled = false;
        last_good.writes = Some(run(Writer::new(file, limits.file_bytes, now, default)));
        (last_good, restored)
    }

    /// Reads the copy at the start: what kokeWM restores, and the stages the writer keeps.
    fn read(&mut self, file: &CopyFile, cap: u64) -> (Restored, Option<Kept>, Option<Kept>) {
        let mut restored = Restored::default();
        let bytes = match file.read(cap) {
            Ok(None) => return (restored, None, None),
            Ok(Some(bytes)) => bytes,
            Err(e) => {
                self.counts.unusable += 1;
                tracing::warn!(%e, "kokeWM cannot read its copy of the policy's UI: not used");
                return (restored, None, None);
            }
        };
        self.track(bytes.len() as u64);
        let stages = match format::stages(&bytes) {
            Ok(stages) => stages,
            Err(e) => {
                self.counts.unusable += 1;
                tracing::warn!(%e, "kokeWM's copy of the policy's UI is not used");
                return (restored, None, None);
            }
        };
        let mut problems = Vec::new();
        let mut now_kept = None;
        if let Some(frames) = stages.now {
            match format::decode_stage(frames)
                .map_err(|e| e.to_string())
                .and_then(|set| {
                    set.clone()
                        .check()
                        .map(|checked| (set, checked))
                        .map_err(|e| e.to_string())
                }) {
                Ok((set, checked)) => {
                    restored.now = Some(checked);
                    now_kept = Some(Kept::new(set, frames.to_vec()));
                }
                Err(e) => problems.push(format!("the now stage: {e}")),
            }
        }
        let mut default_kept = None;
        if let Some(frames) = stages.default {
            match format::decode_stage(frames)
                .map_err(|e| e.to_string())
                .and_then(|set| {
                    DefaultStage::of(set.clone())
                        .map(|stage| (set, stage))
                        .map_err(|e| e.to_string())
                }) {
                Ok((set, stage)) => {
                    restored.default = Some(Arc::new(stage));
                    default_kept = Some(Kept::new(set, frames.to_vec()));
                }
                Err(e) => problems.push(format!("the default stage: {e}")),
            }
        }
        if !problems.is_empty() {
            self.counts.unusable += 1;
            tracing::warn!(
                problems = problems.join("; "),
                "kokeWM does not use stages of its copy of the policy's UI"
            );
        }
        (restored, now_kept, default_kept)
    }

    /// kokeWM's own UI applies for `cause`: logs the stage its windows draw, the default
    /// stage when kokeWM has its own tree (`own`: a default stage it took, its images held:
    /// `UiWindows::set_own`) or else the emergency frame.
    pub(crate) fn own_applies(cause: OwnCause, own: bool) {
        let stage = if own { "default" } else { "emergency" };
        tracing::info!(
            stage = %stage,
            %cause,
            "kokeWM's own UI applies: its windows draw a stage of its copy"
        );
    }

    /// A batch of the policy's changed its UI at `now`: the copy is written a second later.
    pub(crate) fn changed(&mut self, now: MonoTime) {
        if self.writes.is_none() {
            return;
        }
        self.frozen = None;
        if self.due.is_none() {
            self.due = now.checked_add(self.coalesce).or(Some(now));
        }
    }

    /// The policy's UI is about to become kokeWM's own without a batch of the host's (a
    /// handover, GiveUp, a welcome of a host without one): a write that is due takes the sets
    /// of `source` as they are now, the ones the host declared last, and not kokeWM's own of
    /// the moment it goes (those never reach the copy). A second freeze before it goes keeps
    /// the first's sets; a batch of the host's after it is the newest again.
    pub(crate) fn freeze(&mut self, source: &dyn CopySource) {
        if self.due.is_some() && self.frozen.is_none() {
            // The sets sent last, when they are the host's still, are frozen shared (nothing
            // copied, and the due poll tells them by identity: J-5008).
            let sent = self
                .sent
                .clone()
                .filter(|_| self.sent_is_now(source.declarations()));
            self.frozen = Some(sent.unwrap_or_else(|| self.sets_of(source)));
        }
    }

    /// When [`Self::poll`] has work next (`None`: none): the due write, or, while one is in
    /// flight, a second after the loop last looked for its end (never a time already past,
    /// however long the write lasts).
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.writes.as_ref()?;
        match self.in_flight {
            None => self.due,
            Some((_, looked)) => {
                let next = looked.checked_add(self.coalesce).unwrap_or(looked);
                Some(self.due.map_or(next, |due| due.max(next)))
            }
        }
    }

    /// One loop's work at `now`: takes the writes that ended (the new default stage, if one
    /// was taken), then sends the sets of `source` (or the frozen ones, [`Self::freeze`])
    /// when they are due and no write is in flight.
    pub(crate) fn poll(
        &mut self,
        now: MonoTime,
        source: &dyn CopySource,
    ) -> Option<Arc<DefaultStage>> {
        let mut taken = None;
        while let Some(done) = self.writes.as_mut()?.done() {
            self.in_flight = None;
            if let Some(stage) = self.ended(done) {
                taken = Some(stage);
            }
        }
        if let Some((_, looked)) = &mut self.in_flight {
            *looked = now;
        } else if self.due.is_some_and(|due| due <= now) {
            self.due = None;
            let sets = match self.frozen.take() {
                Some(sets) => Some(sets),
                // The sets sent last, told where they are: nothing is copied (J-4821).
                None if self.sent_is_now(source.declarations()) => None,
                None => Some(self.sets_of(source)),
            };
            if let Some(sets) =
                sets.filter(|sets| !self.sent.as_ref().is_some_and(|sent| same(sent, sets)))
            {
                self.send(now, sets);
            }
        }
        taken
    }

    /// Whether the sets sent are the ones `ui` makes now: told by the trees' identity while
    /// `ui` holds the trees last told so, else compared ([`is_sent`]) and, when they are, the
    /// trees held (J-5005: equal trees declared anew are compared once, not at every poll).
    fn sent_is_now(&mut self, ui: &UiDeclarations) -> bool {
        let Some(sent) = &self.sent else {
            return false;
        };
        if self.told.as_ref().is_some_and(|told| told.are_of(ui)) {
            return true;
        }
        let same = is_sent(sent, ui);
        self.told = same.then(|| HeldTrees::of(ui));
        same
    }

    /// The sets of `source` as the copy's stages (a stage not whole: `None`, WARN once; a
    /// stage with a part of the fourth stage, a shader fill: `None`, told once, as this file is
    /// the M6 build's too: m7-plan 4.8, J-7416).
    fn sets_of(&mut self, source: &dyn CopySource) -> Sent {
        let (now_set, default_set) = self.whole_sets_of(source);
        let third = |set: &Option<Arc<StageSet>>| set.as_ref().is_none_or(|set| !set.has_fills());
        if third(&now_set) && third(&default_set) {
            return (now_set, default_set);
        }
        if !std::mem::replace(&mut self.warned.fourth_stage, true) {
            tracing::info!(
                "a stage of the policy's UI fills with a shader: kokeWM's M6 copy of the UI \
                 keeps its stage before (told once)"
            );
        }
        (
            now_set.filter(|set| !set.has_fills()),
            default_set.filter(|set| !set.has_fills()),
        )
    }

    /// The sets of `source` as the copy's stages, each if whole (else `None`, WARN once).
    fn whole_sets_of(&mut self, source: &dyn CopySource) -> Sent {
        let ui = source.declarations();
        let now_set = match StageSet::now_of(ui, source) {
            Ok(set) => Some(Arc::new(set)),
            Err(e) => {
                self.warn_missing(&e);
                None
            }
        };
        let default_set = match StageSet::default_of(ui, source) {
            None => None,
            Some(Ok(set)) => Some(Arc::new(set)),
            Some(Err(e)) => {
                self.warn_missing(&e);
                None
            }
        };
        (now_set, default_set)
    }

    /// Sends `sets`, which are not the ones sent last.
    fn send(&mut self, now: MonoTime, sets: Sent) {
        self.numbered += 1;
        let job = Job {
            number: self.numbered,
            now: sets.0.clone(),
            default: sets.1.clone(),
        };
        let Some(writes) = self.writes.as_mut() else {
            return;
        };
        if writes.send(job) {
            self.in_flight = Some((self.numbered, now));
            self.sent = Some(sets);
            self.told = None;
        } else {
            tracing::warn!("the last good copy's writer is gone: kokeWM writes no copy");
            self.disable();
        }
    }

    fn warn_missing(&mut self, e: &set::MissingImage) {
        if !std::mem::replace(&mut self.warned.missing, true) {
            tracing::warn!(%e, "a stage of the policy's UI is not whole: the copy keeps it as it was");
        }
    }

    /// Takes a write that ended; the default stage it took, if one.
    fn ended(&mut self, done: Done) -> Option<Arc<DefaultStage>> {
        match done.written {
            None => {}
            Some(Ok(bytes)) => {
                self.counts.writes += 1;
                self.track(bytes);
            }
            Some(Err(e)) => {
                self.counts.failed += 1;
                self.sent = None;
                self.told = None;
                if !std::mem::replace(&mut self.warned.failed, true) {
                    tracing::warn!(%e, number = done.number, "kokeWM cannot write its copy of the policy's UI");
                }
            }
        }
        let too_large = [
            matches!(done.now, StageOutcome::TooLarge),
            matches!(done.default, DefaultOutcome::TooLarge),
        ];
        for (past, stage) in too_large.into_iter().zip(["now", "default"]) {
            if past {
                self.counts.too_large += 1;
                if !std::mem::replace(&mut self.warned.too_large, true) {
                    tracing::warn!(
                        stage,
                        "a stage of the policy's UI is past the copy's cap: the copy keeps the one before"
                    );
                }
            }
        }
        if let StageOutcome::Unframed(why) = &done.now {
            tracing::warn!(%why, "the now stage cannot be framed: the copy keeps the one before");
        }
        match done.default {
            DefaultOutcome::Taken(stage) => {
                self.default = Some(Arc::clone(&stage));
                Some(stage)
            }
            DefaultOutcome::NotDefault(why) => {
                self.counts.not_default += 1;
                if !std::mem::replace(&mut self.warned.not_default, true) {
                    tracing::warn!(
                        %why,
                        "the default package's declaration is not kept as the default stage"
                    );
                }
                None
            }
            DefaultOutcome::Unframed(why) => {
                tracing::warn!(%why, "the default stage cannot be framed: the copy keeps the one before");
                None
            }
            DefaultOutcome::Unchanged | DefaultOutcome::TooLarge => None,
        }
    }

    fn track(&mut self, bytes: u64) {
        self.counts.bytes = bytes;
        self.tracked = Some(self.census.track_bytes(LAST_GOOD_BYTES, bytes));
    }

    fn disable(&mut self) {
        self.writes = None;
        self.due = None;
        self.frozen = None;
        self.in_flight = None;
        self.counts.disabled = true;
    }

    /// The default stage: kokeWM's own tree, drawn by the windows no slot matches and by
    /// every window while the policy's declarations are kokeWM's own.
    #[cfg(test)]
    pub(crate) fn default_stage(&self) -> Option<&Arc<DefaultStage>> {
        self.default.as_ref()
    }

    /// The counts (`kokectl debug ui`).
    pub(crate) fn counts(&self) -> LastGoodCounts {
        self.counts
    }
}

/// Whether sets `a` and `b` are the same: each stage the same `Arc`, else equal (J-5008: a
/// frozen set is the one sent, shared; equal sets are compared whole).
fn same(a: &Sent, b: &Sent) -> bool {
    let stage = |a: &Option<Arc<StageSet>>, b: &Option<Arc<StageSet>>| match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
        (a, b) => a.is_none() && b.is_none(),
    };
    stage(&a.0, &b.0) && stage(&a.1, &b.1)
}

/// Whether `sent` are the sets `ui` makes now (`false` when it cannot tell: a now stage that
/// was not whole, `None`, is made again and compared).
fn is_sent(sent: &Sent, ui: &UiDeclarations) -> bool {
    let (Some(now), default) = sent else {
        return false;
    };
    now.is_now_of(ui)
        && match default {
            Some(default) => default.is_default_of(ui),
            None => !ui.slots().any(|(_, _, d)| d.default_package),
        }
}

/// The writes of a writer that could not start: none ends.
struct Gone;

impl Writes for Gone {
    fn send(&mut self, _: Job) -> bool {
        false
    }

    fn done(&mut self) -> Option<Done> {
        None
    }
}

#[cfg(test)]
mod tests;
