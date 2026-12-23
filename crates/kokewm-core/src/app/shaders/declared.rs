// SPDX-License-Identifier: GPL-3.0-or-later
//! The shaders the policy declared, as the app holds them (m7-plan 4.7, G3; freeze table
//! 1.5's refusal table): one table per connection over the session's checked shaders and
//! remembered refusals ([`ShaderStates`]), handing what it takes to the checker.
//!
//! | A `DeclareShader` | What the host is told |
//! |---|---|
//! | of a wrong wire form (koke-policy's `shader::check` with kokeWM's SHA-256) | `DeclarationsRefused(SHADER, INVALID)` naming the key |
//! | of a key the connection declared already | the `ShaderRejected` it was told again at once, if it was refused; else nothing |
//! | of a new key past the connection's [`MAX_KNOWN_SHADERS`] | `DeclarationsRefused(SHADER, BUDGET)` naming the key: not remembered |
//! | past the connection's [`MAX_SHADERS`] or [`MAX_SHADER_STORE_BYTES`], or the checker's queue full | `DeclarationsRefused(SHADER, BUDGET)` naming the key: not remembered, the host may send it again |
//! | of a key the session refused for good | `ShaderRejected` again at once |
//! | of a key the trial records quarantined with this build | `ShaderRejected(QUARANTINED)` at once, until `kokectl effects reset` |
//! | of a key the session checked | nothing: it is ready |
//! | any other | checked on the checker's worker; a refusal is `ShaderRejected` once its result comes ([`DeclaredShaders::follow`]) |
//!
//! The connection's store counts the keys being checked or ready (a refused key holds no
//! words). A reset of the host's declarations forgets the keys they do not name but those
//! being checked and those the host declared since its reset before (a generation's own, sent
//! before its reset: [`DeclaredShaders::forget_unnamed`]), so a hot reload's versions do not
//! pile up in it. Results are matched by the connection's generation and the key: those of a
//! connection that ended are dropped ([`DeclaredShaders::connection_ended`]). The checker is
//! started at the first shader to check, so a policy that declares none starts no thread.
//!
//! The quarantine (G5; m7-plan 4.7's 試用中の印) is the trial records', which the app hands
//! over whenever they change ([`DeclaredShaders::follow_quarantine`]): a quarantined key draws
//! its fallback wherever it is named, the copy's shaders too (the same original key), and is
//! neither re-read nor copied; a key that leaves the quarantine draws again (one refused at
//! its declaration is checked then, from the words it was declared with, waiting for room in
//! the checker's queue if it is full; a copy's held back when the copy was read is re-read
//! then).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use koke_policy::contract::{
    DeclarationKind, DeclarationRefusal, DeclareShader, RefusedDeclaration, ShaderRejected,
    ShaderRejection,
};
use koke_policy::limits::{MAX_SHADER_STORE_BYTES, MAX_SHADERS};
use koke_policy::shader as wire;

use super::checker::{CheckJob, CheckResult, CheckSink, Checker, Submitted};
use super::copy::ShaderCopy;
use super::protocol::Mode;
use super::recheck::CheckedShader;
use super::recheck::Outcome;
#[cfg(not(test))]
use super::run_child::SpawnedChild;
use super::source::{Sha256Key, ShaderKey, ShaderKind, ShaderSource};
use super::state::{Declared, Finished, ShaderStates, State};
#[cfg(not(test))]
use super::tool_paths::ToolPaths;

/// The checker as the table hands it shaders: kokeWM's [`Checker`], or the tests' own.
pub(crate) trait CheckQueue {
    /// Queues `job`, unless the queue is full; its result goes to the table's [`Inbox`].
    fn submit(&self, job: CheckJob) -> Submitted;
    /// Drops the waiting jobs of generations before `generation`.
    fn forget_before(&self, generation: u64);
}

impl CheckQueue for Checker {
    fn submit(&self, job: CheckJob) -> Submitted {
        Checker::submit(self, job)
    }

    fn forget_before(&self, generation: u64) {
        Checker::forget_before(self, generation);
    }
}

pub(crate) use super::Wake;

/// Where checks' results wait for the main loop ([`DeclaredShaders::follow`]).
#[derive(Default)]
pub(crate) struct Inbox {
    results: Mutex<Vec<CheckResult>>,
    wake: Mutex<Option<Wake>>,
}

impl Inbox {
    fn take(&self) -> Vec<CheckResult> {
        std::mem::take(&mut *self.results.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl std::fmt::Debug for Inbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inbox").finish_non_exhaustive()
    }
}

impl CheckSink for Arc<Inbox> {
    fn deliver(&self, result: CheckResult) {
        self.results
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(result);
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// Starts the checker the table hands its shaders to, delivering to the inbox.
pub(crate) type StartChecks = Box<dyn Fn(Arc<Inbox>) -> Box<dyn CheckQueue>>;

/// What the policy is told of a declared shader at once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Told {
    /// `DeclarationsRefused` with this refusal (SHADER: INVALID or BUDGET).
    Refused(RefusedDeclaration),
    /// The session refused the key before: `ShaderRejected` again.
    Rejected(ShaderRejected),
}

/// What an effect naming a shader draws with now (m7-plan 4.7, 4.9).
#[derive(Clone, Debug)]
pub(crate) enum Drawn {
    /// This checked shader.
    Shader(Arc<CheckedShader>),
    /// The effect's fallback.
    Fallback,
}

/// A ready shader an effect draws with now ([`DeclaredShaders::drawn`]): the key it was
/// declared by (the effect's own, or the one it named before), its kind and its checked words.
#[derive(Clone, Debug)]
pub(crate) struct DrawnShader {
    pub(crate) key: ShaderKey,
    pub(crate) kind: ShaderKind,
    pub(crate) shader: Arc<CheckedShader>,
}

/// What a change of the quarantine came to ([`DeclaredShaders::follow_quarantine`]).
#[derive(Debug, Default)]
pub(crate) struct Quarantine {
    /// `ShaderRejected` to tell: `QUARANTINED` for each key the connection holds that the
    /// quarantine took now (and a refusal of a released key's check that the session
    /// remembers).
    pub(crate) told: Vec<ShaderRejected>,
    /// Whether a key left the quarantine: what names it may draw again.
    pub(crate) released: bool,
}

/// A key's state as `kokectl effects status` reads it (J-7231).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Readout {
    /// Its check runs (a copy's: its re-read).
    Checking,
    /// Checked: its frames look this pipeline up.
    Ready(koke_render::UserDrawKey),
    /// Refused, for this reason.
    Rejected(ShaderRejection),
    /// The trial records quarantined it with this build.
    Quarantined,
}

/// One key the connection or the copy holds ([`DeclaredShaders::readout`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReadoutRow {
    pub(crate) key: ShaderKey,
    pub(crate) kind: ShaderKind,
    pub(crate) state: Readout,
}

/// A shader of the copy: its kind, and its words while they are re-read (to re-read again if
/// the checking child fails on its own), then its checked words.
#[derive(Clone, Debug)]
struct CopyShader {
    kind: ShaderKind,
    reread: Option<ShaderCopy>,
    checked: Option<Arc<CheckedShader>>,
}

/// A key the connection declared: its kind, the bytes of its words, and the refusal the host
/// was told of it (a resend is told it again).
#[derive(Clone, Debug)]
struct Held {
    kind: ShaderKind,
    bytes: usize,
    rejected: Option<ShaderRejected>,
}

/// The most keys a connection knows: being checked, ready, refused or quarantined (the final
/// freeze's A1, CX17-1, J-7499). A new key past them is refused for the budget.
pub(crate) const MAX_KNOWN_SHADERS: usize = 1024;

/// The generation of the copy's re-reads (J-7227): no connection's, and never forgotten by
/// a connection's end (`CheckQueue::forget_before`).
const COPY: u64 = u64::MAX;

/// The policy's declared shaders: see the module documentation.
pub(crate) struct DeclaredShaders {
    states: ShaderStates,
    generation: u64,
    /// How many times the table's declared, ready, refused, quarantined, or copied shaders
    /// changed (for [`State::follow_shader_pipelines`]'s fast path).
    change_gen: u64,
    connection: HashMap<ShaderKey, Held>,
    inbox: Arc<Inbox>,
    start: StartChecks,
    checks: Option<Box<dyn CheckQueue>>,
    /// The copy's shaders, by key, while they are re-read or once ready: a ready one holds its
    /// checked words, which the session's bounded cache may drop (J-7315).
    copies: HashMap<ShaderKey, CopyShader>,
    /// The copy's shaders the checker's queue did not take yet, re-read once it has room.
    copies_waiting: VecDeque<ShaderCopy>,
    /// The copy's shaders whose re-read the checking child failed on its own, re-read at the
    /// next connection's change (J-7316: such a failure is kept for a connection only).
    copies_retry: Vec<ShaderCopy>,
    /// The kinds of the keys ended connections declared, for the copy alone ([`Self::copies`]:
    /// the host's last tiers still name them; nothing draws by them).
    ended: HashMap<ShaderKey, ShaderKind>,
    /// A shader became ready since [`Self::take_readied`]: the copy holds it from now on.
    readied: bool,
    /// The keys the trial records quarantined with this build.
    quarantined: HashSet<ShaderKey>,
    /// The words of the connection's keys refused `QUARANTINED` at their declaration, to check
    /// once released.
    held_back: HashMap<ShaderKey, ShaderSource>,
    /// The keys the host declared (or declared again) since its last reset of its declarations:
    /// the generation's own, which its reset keeps ([`Self::forget_unnamed`]; J-7949).
    declared_since_reset: HashSet<ShaderKey>,
    /// The checks of released keys the checker's queue did not take yet (CX17-5), handed to it
    /// once it has room; the connection's own (its end drops them).
    released_waiting: VecDeque<CheckJob>,
    /// The copy's shaders found quarantined when it was read, to re-read once released.
    held_back_copies: HashMap<ShaderKey, ShaderCopy>,
}

impl std::fmt::Debug for DeclaredShaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclaredShaders")
            .field("generation", &self.generation)
            .field("declared", &self.connection.len())
            .field("checking", &self.checks.is_some())
            .finish_non_exhaustive()
    }
}

impl DeclaredShaders {
    /// No shader yet; the checker `start` makes is started at the first shader to check.
    pub(crate) fn new(start: StartChecks) -> Self {
        let mut states = ShaderStates::default();
        let generation = states.connect();
        Self {
            states,
            generation,
            change_gen: 0,
            connection: HashMap::new(),
            inbox: Arc::default(),
            start,
            checks: None,
            copies: HashMap::new(),
            copies_waiting: VecDeque::new(),
            copies_retry: Vec::new(),
            ended: HashMap::new(),
            readied: false,
            quarantined: HashSet::new(),
            held_back: HashMap::new(),
            declared_since_reset: HashSet::new(),
            released_waiting: VecDeque::new(),
            held_back_copies: HashMap::new(),
        }
    }

    /// kokeWM's: the checking children are the running build (`kokewm --check-spirv`), handed
    /// the tools' absolute paths that the start of the checker resolves on the `PATH` kokeWM
    /// was started with (J-7223); without them every shader is refused as `NO_TOOLS`.
    #[cfg(not(test))]
    pub(crate) fn of_this_build() -> Self {
        Self::new(Box::new(|inbox| {
            let path = std::env::var_os("PATH").unwrap_or_default();
            tracing::info!("the policy declared a shader: kokeWM starts checking shaders");
            match ToolPaths::find(&path) {
                Some(tools) => Box::new(Checker::start(SpawnedChild::this_build(&tools), inbox)),
                None => {
                    tracing::warn!(
                        "spirv-opt or spirv-val is not in an absolute directory of kokeWM's \
                         PATH: the policy's shaders are refused (NO_TOOLS) and their effects \
                         draw their fallbacks"
                    );
                    let none = ToolPaths {
                        optimizer: "/".into(),
                        validator: "/".into(),
                    };
                    Box::new(Checker::start(SpawnedChild::this_build(&none), inbox).without_tools())
                }
            }
        }))
    }

    /// A table whose checker never answers: every shader to check stays being checked (the
    /// app's tests that do not check shaders; those that do give their own checker).
    #[cfg(test)]
    pub(crate) fn unanswered() -> Self {
        struct Unanswered;
        impl CheckQueue for Unanswered {
            fn submit(&self, _: CheckJob) -> Submitted {
                Submitted::Queued
            }
            fn forget_before(&self, _: u64) {}
        }
        Self::new(Box::new(|_| Box::new(Unanswered)))
    }

    /// Monotonic counter bumped whenever shader availability or declarations change.
    pub(crate) fn change_generation(&self) -> u64 {
        self.change_gen
    }

    fn bump_change(&mut self) {
        self.change_gen = self.change_gen.wrapping_add(1);
    }

    /// Wakes the loop with `wake` once a result waits ([`Self::follow`]).
    pub(crate) fn set_wake(&mut self, wake: Wake) {
        *self
            .inbox
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(wake);
    }

    /// The host declared `shader`: what it is told at once, if anything (the module's table).
    pub(crate) fn declare(&mut self, shader: DeclareShader) -> Option<Told> {
        let checked = match wire::check(shader, &Sha256Key) {
            Ok(checked) => checked,
            Err(refused) => return Some(Told::Refused(refused.told())),
        };
        let source = ShaderSource::from(checked);
        let key = source.key;
        if let Some(held) = self.connection.get(&key) {
            self.declared_since_reset.insert(key);
            return held.rejected.clone().map(Told::Rejected);
        }
        if self.connection.len() >= MAX_KNOWN_SHADERS {
            let known = self.connection.len() + 1;
            let why = format!("{known} known shaders, over {MAX_KNOWN_SHADERS}");
            return Some(Told::Refused(budget(key, why)));
        }
        let mut held = Held {
            kind: source.kind,
            bytes: source.bytes(),
            rejected: None,
        };
        // A quarantined key is a remembered refusal: answered before the store is counted.
        if self.quarantined.contains(&key) {
            let told = quarantined(key);
            held.rejected = Some(told.clone());
            self.hold(key, held);
            self.held_back.insert(key, source);
            return Some(Told::Rejected(told));
        }
        // A remembered refusal is answered before the store is counted (freeze table 1.5 as
        // written; J-7222 as choice (d) settled it).
        if self.states.remembered(&key).is_none()
            && let Some(why) = self.past_store(held.bytes)
        {
            return Some(Told::Refused(budget(key, why)));
        }
        match self.states.declare(key) {
            Declared::Known => None,
            Declared::Ready(_) => {
                self.hold(key, held);
                None
            }
            Declared::Rejected(rejected) => {
                let told = wire::rejected(policy_key(key), rejected.reason.into(), &rejected.log);
                held.rejected = Some(told.clone());
                self.hold(key, held);
                Some(Told::Rejected(told))
            }
            Declared::Check(ticket) => {
                let job = CheckJob {
                    ticket,
                    source,
                    mode: Mode::Normalize,
                    expected: None,
                };
                match self.checks().submit(job) {
                    Submitted::Queued => {
                        self.hold(key, held);
                        None
                    }
                    Submitted::Budget => {
                        self.states.not_taken(ticket);
                        Some(Told::Refused(budget(
                            key,
                            "the checker's queue is full".to_owned(),
                        )))
                    }
                }
            }
        }
    }

    /// The connection holds `key`, declared since the host's last reset.
    fn hold(&mut self, key: ShaderKey, held: Held) {
        self.connection.insert(key, held);
        self.declared_since_reset.insert(key);
        self.bump_change();
    }

    /// The host reset its declarations (`ResetDeclarations`; the final freeze's A2, J-7498):
    /// the connection forgets each key `named` does not hold, that the host did not declare
    /// since its reset before (J-7949) and that is not being checked (its state, its words held
    /// back by the quarantine, and what the copy took of it from the connection). The session's
    /// checked words, its remembered refusals and the quarantine stay: a key declared again is
    /// answered at once.
    pub(crate) fn forget_unnamed(&mut self, named: &HashSet<ShaderKey>) {
        let before = self.connection.len();
        let since = std::mem::take(&mut self.declared_since_reset);
        let (states, held_back) = (&mut self.states, &mut self.held_back);
        self.connection.retain(|key, _| {
            let kept =
                named.contains(key) || since.contains(key) || states.state(key) == State::Checking;
            if !kept {
                states.forget(key);
                held_back.remove(key);
            }
            kept
        });
        if self.connection.len() != before {
            self.bump_change();
        }
    }

    /// The host's connection ended (or another was welcomed): its keys are forgotten, the
    /// results of their checks dropped; the session's checked shaders and refusals stay.
    pub(crate) fn connection_ended(&mut self) {
        self.generation = self.states.connect();
        self.bump_change();
        self.held_back.clear();
        self.declared_since_reset.clear();
        self.released_waiting.clear();
        let ended = self.connection.drain().map(|(key, held)| (key, held.kind));
        self.ended.extend(ended);
        let states = &self.states;
        self.ended.retain(|key, _| states.checked(key).is_some());
        if let Some(checks) = &self.checks {
            checks.forget_before(self.generation);
        }
        // Results already delivered are of the old generation: stale (the copy's are kept).
        for result in self.inbox.take() {
            if result.ticket.generation == COPY {
                self.copy_reread(result);
            } else {
                let _ = self.states.finish(result.ticket, result.outcome);
            }
        }
        // The old generation's waiting checks are gone: room for the copy's, and those its
        // child failed on are tried again.
        self.copies_waiting.extend(self.copies_retry.drain(..));
        if !self.copies_waiting.is_empty() {
            self.reread_waiting_copies();
        }
    }

    /// The copy's `shaders` are re-read on the checker's worker (`spirv-val` and the post
    /// checks, no R2S; m7-plan 4.7 '写しの中の SPIR-V'), each but those the session knows;
    /// once ready they draw for the copy's effects, as for a declaration of their key. One the
    /// session checked already (a host declared it) draws for them at once, unread (J-7335:
    /// the copy's default tier after a give-up draws a dead host's shaders as a restart
    /// would). A quarantined one is held back until its release ([`Self::follow_quarantine`]).
    pub(crate) fn reread_copies(&mut self, shaders: &[ShaderCopy]) {
        for shader in shaders {
            if let Some(checked) = self.states.checked(&shader.key).cloned() {
                if self.quarantined.contains(&shader.key) {
                    self.held_back_copies.insert(shader.key, shader.clone());
                } else {
                    self.copies_waiting.retain(|w| w.key != shader.key);
                    self.copies_retry.retain(|w| w.key != shader.key);
                    self.copies.entry(shader.key).or_insert_with(|| CopyShader {
                        kind: shader.kind,
                        reread: None,
                        checked: Some(checked),
                    });
                }
                continue;
            }
            let known = self.states.remembered(&shader.key).is_some()
                || self.copies.contains_key(&shader.key)
                || self.copies_waiting.iter().any(|w| w.key == shader.key)
                || self.copies_retry.iter().any(|w| w.key == shader.key);
            // G6: a UI fill's shader is re-read too (a copied UI draws it).
            if known {
                continue;
            }
            if self.quarantined.contains(&shader.key) {
                self.held_back_copies.insert(shader.key, shader.clone());
                continue;
            }
            self.copies_waiting.push_back(shader.clone());
        }
        self.reread_waiting_copies();
        self.bump_change();
    }

    /// The copy keeps the shaders of `needed` alone (CXM1-1): those its tiers, the
    /// declarations and the effects under way name. Each tier the copy takes is re-read into
    /// it, so without this every version a long hot reload built would stay held. A re-read
    /// under way of a key dropped here only reaches the session's bounded cache.
    pub(crate) fn retain_copies(&mut self, needed: &HashSet<ShaderKey>) {
        let before = self.copies.len()
            + self.copies_waiting.len()
            + self.copies_retry.len()
            + self.held_back_copies.len();
        self.copies.retain(|key, _| needed.contains(key));
        self.copies_waiting
            .retain(|copy| needed.contains(&copy.key));
        self.copies_retry.retain(|copy| needed.contains(&copy.key));
        self.held_back_copies.retain(|key, _| needed.contains(key));
        let after = self.copies.len()
            + self.copies_waiting.len()
            + self.copies_retry.len()
            + self.held_back_copies.len();
        if after != before {
            self.bump_change();
        }
    }

    /// Hands the checker the copy's shaders waiting for room in its queue, while it takes
    /// them (the copy holds up to 128, the queue 64).
    fn reread_waiting_copies(&mut self) {
        while let Some(shader) = self.copies_waiting.pop_front() {
            if self.quarantined.contains(&shader.key) {
                // Quarantined while it waited: re-read once released.
                self.held_back_copies.insert(shader.key, shader);
                continue;
            }
            if self.checks().submit(shader.reread(COPY)) == Submitted::Budget {
                tracing::debug!("the checker's queue is full: a copy's shader waits for room");
                self.copies_waiting.push_front(shader);
                return;
            }
            let copy = CopyShader {
                kind: shader.kind,
                reread: Some(shader.clone()),
                checked: None,
            };
            self.copies.insert(shader.key, copy);
        }
    }

    /// The checked form of the session's ready shaders, the connection's, the copy's and the
    /// ended connections', for the copy to keep (J-7227; it keeps those its tiers name).
    pub(crate) fn copies(&self) -> Vec<ShaderCopy> {
        let connection = self.connection.iter().map(|(key, held)| (*key, held.kind));
        let copies = self.copies.iter().map(|(key, copy)| (*key, copy.kind));
        let ended = self.ended.iter().map(|(key, kind)| (*key, *kind));
        let mut seen = std::collections::HashSet::new();
        connection
            .chain(copies)
            .chain(ended)
            .filter(|(key, _)| seen.insert(*key) && !self.quarantined.contains(key))
            .filter_map(|(key, kind)| {
                let checked = self
                    .states
                    .checked(&key)
                    .or_else(|| self.copies.get(&key)?.checked.as_ref())?;
                Some(ShaderCopy {
                    key,
                    abi: super::source::ABI_V1,
                    kind,
                    words: checked.shader.words().into(),
                    words_sha256: checked.output_sha256,
                })
            })
            .collect()
    }

    /// Whether a shader became ready since the last call (the copy is written again).
    pub(crate) fn take_readied(&mut self) -> bool {
        std::mem::take(&mut self.readied)
    }

    /// A copy's re-read came: ready, the session keeps it; refused, its effects fall back.
    fn copy_reread(&mut self, result: CheckResult) {
        match result.outcome {
            Outcome::Ready(checked) => {
                let checked = Arc::new(checked);
                if let Some(copy) = self.copies.get_mut(&result.ticket.key) {
                    copy.reread = None;
                    copy.checked = Some(Arc::clone(&checked));
                }
                self.states.seed(result.ticket.key, checked);
                self.readied = true;
                self.bump_change();
            }
            Outcome::Rejected(rejected) => {
                let copy = self.copies.remove(&result.ticket.key);
                if rejected.transient
                    && let Some(shader) = copy.and_then(|copy| copy.reread)
                {
                    tracing::info!(
                        "the checking child failed on its own at a shader of kokeWM's copy: \
                         its effects fall back until it is re-read at the next connection"
                    );
                    self.copies_retry.push(shader);
                    return;
                }
                tracing::info!(
                    reason = ?rejected.reason,
                    "a shader of kokeWM's copy is refused at its re-read: its effects fall back"
                );
            }
        }
    }

    /// Takes the checks' results delivered since the last call: the refusals to tell
    /// (`ShaderRejected`, with the keys the host sent).
    pub(crate) fn follow(&mut self) -> Vec<ShaderRejected> {
        let mut told = Vec::new();
        let results = self.inbox.take();
        if !results.is_empty() {
            self.bump_change();
            self.check_waiting_released();
            self.reread_waiting_copies();
        }
        for result in results {
            if result.ticket.generation == COPY {
                self.copy_reread(result);
                continue;
            }
            let key = result.ticket.key;
            match self.states.finish(result.ticket, result.outcome) {
                Finished::Stale => {}
                Finished::Ready(_) => {
                    tracing::debug!("a declared shader passed its checks");
                    self.readied = true;
                }
                Finished::Rejected(rejected) => {
                    tracing::debug!(reason = ?rejected.reason, "a declared shader is refused");
                    let rejected =
                        wire::rejected(policy_key(key), rejected.reason.into(), &rejected.log);
                    if let Some(held) = self.connection.get_mut(&key) {
                        held.rejected = Some(rejected.clone());
                    }
                    told.push(rejected);
                }
            }
        }
        told
    }

    /// The state of `key` on the connection.
    pub(crate) fn state(&self, key: &ShaderKey) -> State {
        self.states.state(key)
    }

    /// The kind of `key`, if the connection declared it (being checked, ready or refused).
    pub(crate) fn kind(&self, key: &ShaderKey) -> Option<ShaderKind> {
        self.connection.get(key).map(|held| held.kind)
    }

    /// What an effect naming `key` draws with now: its shader once ready; until then the one
    /// it named before (`previous`: the effect's declaration before this one, a generation
    /// back), once ready; else its fallback (m7-plan 4.7, 4.9).
    pub(crate) fn drawn_with(&self, key: &ShaderKey, previous: Option<&ShaderKey>) -> Drawn {
        let ready = |key: &ShaderKey| {
            (!self.quarantined.contains(key))
                .then(|| self.states.shader(key).cloned())
                .flatten()
        };
        match ready(key).or_else(|| previous.and_then(ready)) {
            Some(shader) => Drawn::Shader(shader),
            None => Drawn::Fallback,
        }
    }

    /// The pipeline of the ready shader `key` was refused (the helper's verdict, J-7273): the
    /// `ShaderRejected` to tell, with the key the host sent, unless the key was not ready on
    /// the connection. What names it draws its fallback from now on.
    pub(crate) fn refuse_pipeline(
        &mut self,
        key: ShaderKey,
        rejected: super::reason::Rejected,
    ) -> Option<ShaderRejected> {
        // The copy's checked words of the key are these words too: neither drawn nor copied
        // any more, even once the connection that declares the key is gone.
        let in_copy = self.copies.remove(&key).is_some();
        if self.kind(&key).is_none() && (in_copy || self.ended.contains_key(&key)) {
            // A copy's shader no host declares, or one an effect under way started with
            // (`Self::ready`): its fallback from now on, none told.
            self.states.refuse_checked(key, &rejected);
            self.bump_change();
            return None;
        }
        if !self.states.refuse_ready(key, rejected.clone()) {
            return None;
        }
        self.bump_change();
        tracing::debug!(reason = ?rejected.reason, "a declared shader's pipeline is refused");
        let told = wire::rejected(policy_key(key), rejected.reason.into(), &rejected.log);
        if let Some(held) = self.connection.get_mut(&key) {
            held.rejected = Some(told.clone());
        }
        Some(told)
    }

    /// [`Self::drawn_with`] with the key that draws and its kind: `None` for the fallback. A
    /// key the connection did not declare draws the copy's re-read shader of it, once ready
    /// (the copy's effects while no host declares: J-7227).
    pub(crate) fn drawn(
        &self,
        key: &ShaderKey,
        previous: Option<&ShaderKey>,
    ) -> Option<DrawnShader> {
        let ready = |key: &ShaderKey| self.ready(key, false);
        ready(key).or_else(|| previous.and_then(ready))
    }

    /// The ready shader of `key` alone, with its kind: `None` while it is not ready, refused
    /// or quarantined. A key the connection did not declare draws the copy's re-read shader
    /// of it; for an effect under way that `started` with it (m7-plan 4.9: it keeps the
    /// generation it started with; CXR2-2), also the session's checked shader of a key only
    /// an ended connection declared (a give-up, a disconnect).
    pub(crate) fn ready(&self, key: &ShaderKey, started: bool) -> Option<DrawnShader> {
        if self.quarantined.contains(key) {
            return None;
        }
        let (kind, shader) = match (self.kind(key), self.copies.get(key)) {
            (Some(kind), _) => (kind, self.states.shader(key)?),
            (None, Some(copy)) => (copy.kind, copy.checked.as_ref()?),
            (None, None) if started => (*self.ended.get(key)?, self.states.checked(key)?),
            (None, None) => return None,
        };
        Some(DrawnShader {
            key: *key,
            kind,
            shader: Arc::clone(shader),
        })
    }

    /// Whether neither the connection nor the copy holds a shader.
    pub(crate) fn is_empty(&self) -> bool {
        self.connection.is_empty() && self.copies.is_empty() && self.copies_waiting.is_empty()
    }

    /// Why one more key of `adding` bytes is past the connection's store, if it is.
    fn past_store(&self, adding: usize) -> Option<String> {
        let (count, bytes) = self
            .connection
            .iter()
            .filter(|(key, _)| {
                matches!(self.states.state(key), State::Checking | State::Ready)
                    || self.held_back.contains_key(key)
            })
            .fold((0, 0), |(n, b), (_, h)| (n + 1, b + h.bytes));
        if count + 1 > MAX_SHADERS {
            return Some(format!("{} shaders, over {MAX_SHADERS}", count + 1));
        }
        if bytes + adding > MAX_SHADER_STORE_BYTES {
            return Some(format!(
                "{} bytes of shaders, over {MAX_SHADER_STORE_BYTES}",
                bytes + adding
            ));
        }
        None
    }

    /// The trial records quarantine `keys` with this build from now on (and no other): the
    /// connection's keys newly in it are told `QUARANTINED` and draw their fallback; those that
    /// left it draw again (one held back since its declaration is checked now).
    pub(crate) fn follow_quarantine(
        &mut self,
        keys: impl IntoIterator<Item = ShaderKey>,
    ) -> Quarantine {
        let keys: HashSet<ShaderKey> = keys.into_iter().collect();
        let mut change = Quarantine::default();
        for key in keys.difference(&self.quarantined) {
            if let Some(held) = self.connection.get_mut(key)
                && held.rejected.is_none()
            {
                let told = quarantined(*key);
                held.rejected = Some(told.clone());
                change.told.push(told);
            }
        }
        let released: Vec<ShaderKey> = self.quarantined.difference(&keys).copied().collect();
        let changed = keys != self.quarantined;
        // The copy follows: a quarantined shader leaves it, a released one comes back.
        self.readied |= changed;
        if changed {
            self.bump_change();
        }
        self.quarantined = keys;
        for key in released {
            change.released = true;
            if let Some(held) = self.connection.get_mut(&key)
                && held
                    .rejected
                    .as_ref()
                    .is_some_and(|r| r.reason == ShaderRejection::Quarantined)
            {
                held.rejected = None;
            }
            if let Some(source) = self.held_back.remove(&key) {
                change.told.extend(self.check_released(source));
            }
            if let Some(copy) = self.held_back_copies.remove(&key) {
                self.reread_copies(std::slice::from_ref(&copy));
            }
        }
        change
    }

    /// Checks `source`, a key held back since its declaration that left the quarantine, as its
    /// declaration would have been: the refusal the session remembers of it, if any, to tell.
    fn check_released(&mut self, source: ShaderSource) -> Option<ShaderRejected> {
        let key = source.key;
        match self.states.declare(key) {
            Declared::Known | Declared::Ready(_) => None,
            Declared::Rejected(rejected) => {
                let told = wire::rejected(policy_key(key), rejected.reason.into(), &rejected.log);
                if let Some(held) = self.connection.get_mut(&key) {
                    held.rejected = Some(told.clone());
                }
                Some(told)
            }
            Declared::Check(ticket) => {
                self.released_waiting.push_back(CheckJob {
                    ticket,
                    source,
                    mode: Mode::Normalize,
                    expected: None,
                });
                self.check_waiting_released();
                None
            }
        }
    }

    /// Hands the checker the released keys' checks waiting for room in its queue, while it
    /// takes them: such a key stays declared and being checked meanwhile (CX17-5; nothing is
    /// told, the host sent it once and its effects were accepted).
    fn check_waiting_released(&mut self) {
        while let Some(job) = self.released_waiting.pop_front() {
            if self.checks().submit(job.clone()) == Submitted::Budget {
                tracing::debug!("the checker's queue is full: a released shader waits for room");
                self.released_waiting.push_front(job);
                return;
            }
        }
    }

    /// Each key the connection or the copy holds, with its state (`kokectl effects status`).
    pub(crate) fn readout(&self) -> Vec<ReadoutRow> {
        let draw_key = |shader: &CheckedShader, kind: ShaderKind| koke_render::UserDrawKey {
            shader: shader.output_sha256,
            vertex: kind.vertex(),
        };
        let connection = self.connection.iter().map(|(key, held)| {
            let state = if self.quarantined.contains(key) {
                Readout::Quarantined
            } else {
                match (self.states.state(key), self.states.shader(key)) {
                    (State::Checking, _) => Readout::Checking,
                    (State::Ready, Some(shader)) => Readout::Ready(draw_key(shader, held.kind)),
                    _ => held
                        .rejected
                        .as_ref()
                        .map_or(Readout::Checking, |r| Readout::Rejected(r.reason)),
                }
            };
            ReadoutRow {
                key: *key,
                kind: held.kind,
                state,
            }
        });
        let copies = self
            .copies
            .iter()
            .filter(|(key, _)| !self.connection.contains_key(key))
            .map(|(key, copy)| {
                let state = if self.quarantined.contains(key) {
                    Readout::Quarantined
                } else {
                    copy.checked.as_ref().map_or(Readout::Checking, |shader| {
                        Readout::Ready(draw_key(shader, copy.kind))
                    })
                };
                ReadoutRow {
                    key: *key,
                    kind: copy.kind,
                    state,
                }
            });
        connection.chain(copies).collect()
    }

    /// How many entries each of the table's maps holds (the tests' check of its bounds).
    #[cfg(test)]
    pub(crate) fn sizes(&self) -> Sizes {
        Sizes {
            connection: self.connection.len(),
            declared: self.states.declared_len(),
            checked: self.states.checked_len(),
            refused: self.states.refused_len(),
            ended: self.ended.len(),
            copies: self.copies.len() + self.copies_waiting.len() + self.copies_retry.len(),
            copy_words: (self.copies.values())
                .map(|copy| {
                    let checked = copy.checked.as_ref().map_or(0, |c| c.shader.words().len());
                    let reread = copy.reread.as_ref().map_or(0, |r| r.words.len());
                    checked + reread
                })
                .sum(),
            held_back: self.held_back.len()
                + self.held_back_copies.len()
                + self.released_waiting.len(),
            waiting: self
                .inbox
                .results
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len(),
        }
    }

    /// The keys of the copy's shaders (being re-read, ready, waiting or held back).
    #[cfg(test)]
    pub(crate) fn copy_keys(&self) -> std::collections::BTreeSet<ShaderKey> {
        (self.copies.keys().copied())
            .chain(self.copies_waiting.iter().map(|copy| copy.key))
            .chain(self.copies_retry.iter().map(|copy| copy.key))
            .chain(self.held_back_copies.keys().copied())
            .collect()
    }

    fn checks(&mut self) -> &dyn CheckQueue {
        let (start, inbox) = (&self.start, &self.inbox);
        &**self.checks.get_or_insert_with(|| start(Arc::clone(inbox)))
    }
}

/// How many entries each of the table's maps holds ([`DeclaredShaders::sizes`]).
#[cfg(test)]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Sizes {
    /// The connection's keys.
    pub(crate) connection: usize,
    /// The connection's keys in the state model.
    pub(crate) declared: usize,
    /// The session's checked shaders.
    pub(crate) checked: usize,
    /// The session's remembered refusals.
    pub(crate) refused: usize,
    /// The ended connections' keys kept for the copy.
    pub(crate) ended: usize,
    /// The copy's shaders.
    pub(crate) copies: usize,
    /// The words the copy's shaders hold (checked or being re-read).
    pub(crate) copy_words: usize,
    /// The keys held back by the quarantine.
    pub(crate) held_back: usize,
    /// The checks' results waiting for the loop.
    pub(crate) waiting: usize,
}

/// The key as the host sent it.
fn policy_key(key: ShaderKey) -> wire::ShaderKey {
    wire::ShaderKey::from_wire(&key.0).expect("a key of 32 bytes")
}

/// `ShaderRejected(QUARANTINED)` naming `key`.
fn quarantined(key: ShaderKey) -> ShaderRejected {
    wire::rejected(
        policy_key(key),
        ShaderRejection::Quarantined,
        "it was on trial when the device was lost or kokeWM went down; `kokectl effects reset` \
         tries it again",
    )
}

/// `DeclarationsRefused(SHADER, BUDGET)` naming `key`.
fn budget(key: ShaderKey, detail: String) -> RefusedDeclaration {
    RefusedDeclaration {
        kind: DeclarationKind::Shader,
        index: 0,
        detail,
        reason: Some(DeclarationRefusal::Budget),
        image: Vec::new(),
        slot: None,
        declared_id: None,
        shader: key.0.to_vec(),
    }
}

#[cfg(test)]
mod tests;
