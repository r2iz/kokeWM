// SPDX-License-Identifier: GPL-3.0-or-later
//! L1 (m7-plan 7's "the copies' reads and writes"): the declared copy written and read back,
//! its own file beside M6's, a write stopped mid-way, the overflow, tiers that restore on
//! their own, the default tier's condition, the emergency path and the WARNs said once.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_policy::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, DeclareEffect, Effect, EffectId, EffectInput,
};
use koke_time::{Clock as _, ManualClock, MonoTime};

use super::format::{self, Tiers, encode_tier};
use super::source::{BuiltIns, EffectSource};
use super::tier::{MarkAndSnapshot, Tier, TierKind};
use super::writer::{Done, Job, Kept, TierOutcome, Writer, Writes};
use super::{DeclaredCopy, DeclaredSource, Limits, PLACE, RestoredTiers};
use crate::app::policy::declarations::effects::tests::effect;
use crate::app::policy::declarations::effects::{DeclaredEffects as _, EffectSet, ShapeOnly};
use crate::app::policy::declarations::overviews::{OverviewSet, ShapeOnly as OverviewShapeOnly};
use crate::app::policy::declarations::simulations::tests::simulation;
use crate::app::policy::declarations::simulations::{
    ShapeOnly as SimulationShapeOnly, SimulationSet,
};
use crate::app::ui::last_good::file::CopyFile;
use crate::testkit::log_capture::capture;

/// What kokeWM warns once a (tier, generation) of a tier past the cap.
const OVERFLOW: &str =
    "a tier of the policy's declarations is past the copy's cap: the copy keeps the one before";
/// What kokeWM warns once of a fourth stage's batch without the default package.
const NO_DEFAULT: &str = "the policy declares no default package and kokeWM's copy holds no \
                          default tier: without a host, kokeWM's effects run at once (declare \
                          the default package; warned once)";
/// The WARN of a batch that leaves the default package's effects but none of its overview
/// modes (J-6911).
const NO_DEFAULT_MODES: &str = "the policy declares no overview mode of the default package and \
                                kokeWM's copy holds no default tier: without a host, no overview \
                                mode opens (declare the default package; warned once)";

// --- What the tests share. ---

/// The default package's effect `id`, standing for `stands_for`.
pub(crate) fn default_effect(id: u32, stands_for: Effect) -> DeclareEffect {
    DeclareEffect {
        default_package: true,
        stands_for: Some(stands_for),
        ..effect(id, 0.0)
    }
}

fn with_fallback(mut declare: DeclareEffect, fallback: u32) -> DeclareEffect {
    if let Some(body) = &mut declare.body {
        body.fallback = Some(EffectId(fallback));
    }
    declare
}

fn rule(trigger: AnimationTrigger, user_effect: Option<u32>) -> AnimationRule {
    AnimationRule {
        trigger,
        window_match: None,
        spec: AnimationSpec {
            effect: Effect::Fade,
            duration_ms: 200,
            curve: None,
            params: None,
            user_effect: user_effect.map(EffectId),
        },
    }
}

/// The policy's rules and effects.
#[derive(Clone, Default)]
struct Policy {
    rules: Vec<AnimationRule>,
    effects: EffectSet,
    simulations: SimulationSet,
    overviews: OverviewSet,
    generation: u64,
    /// The checked form of the shaders that are ready (the declared table's).
    shaders: Vec<crate::app::shaders::copy::ShaderCopy>,
    /// The keys of the shaders the UI's fills name.
    ui_shaders: Vec<[u8; 32]>,
}

impl Policy {
    fn of(rules: Vec<AnimationRule>, effects: Vec<DeclareEffect>) -> Self {
        Self {
            rules,
            effects: EffectSet::of(effects),
            simulations: SimulationSet::default(),
            overviews: OverviewSet::default(),
            generation: 1,
            shaders: Vec::new(),
            ui_shaders: Vec::new(),
        }
    }

    fn source(&self) -> DeclaredSource<'_> {
        DeclaredSource {
            rules: &self.rules,
            effects: &self.effects,
            simulations: &self.simulations,
            overviews: &self.overviews,
            generation: self.generation,
            shaders: &self.shaders,
            ui_shaders: &self.ui_shaders,
        }
    }
}

/// A default package of two effects (fade, zoom), a user's effect, and rules naming each.
fn user_and_default() -> Policy {
    Policy::of(
        vec![
            rule(AnimationTrigger::Close, Some(1)),
            rule(AnimationTrigger::Minimize, Some(9)),
            rule(AnimationTrigger::Open, None),
        ],
        vec![
            default_effect(1, Effect::Fade),
            default_effect(2, Effect::Zoom),
            effect(9, 3.0),
        ],
    )
}

/// The writes, run when the test tells them to.
#[derive(Default)]
struct Manual {
    writer: Option<Writer>,
    jobs: Vec<Job>,
    done: Vec<Done>,
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Manual>>);

impl Writes for Shared {
    fn send(&mut self, job: Job) -> bool {
        self.0.borrow_mut().jobs.push(job);
        true
    }

    fn done(&mut self) -> Option<Done> {
        let mut manual = self.0.borrow_mut();
        (!manual.done.is_empty()).then(|| manual.done.remove(0))
    }
}

impl Shared {
    fn run(&self) -> usize {
        let mut manual = self.0.borrow_mut();
        let jobs = std::mem::take(&mut manual.jobs);
        let n = jobs.len();
        for job in jobs {
            let done = manual.writer.as_mut().expect("a writer").write(job);
            manual.done.push(done);
        }
        n
    }
}

struct Copy {
    copy: DeclaredCopy,
    restored: RestoredTiers,
    writes: Shared,
    clock: ManualClock,
}

fn state_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("a directory for the test")
}

fn open_with(state: Option<&Path>, limits: Limits) -> Copy {
    let writes = Shared::default();
    let handle = writes.clone();
    let (copy, restored) = DeclaredCopy::open_with(
        state,
        limits,
        &ShapeOnly,
        super::Checks {
            simulations: &SimulationShapeOnly,
            overviews: &OverviewShapeOnly,
        },
        Box::new(MarkAndSnapshot),
        move |w| {
            handle.0.borrow_mut().writer = Some(w);
            Box::new(handle)
        },
    );
    Copy {
        copy,
        restored,
        writes,
        clock: ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(10))),
    }
}

fn open(state: &Path) -> Copy {
    open_with(Some(state), Limits::PLAN)
}

impl Copy {
    /// The policy's batch changed: written a second later, the write run.
    fn write(&mut self, policy: &Policy) -> Option<Arc<Tier>> {
        self.copy.changed(self.clock.now());
        self.clock.advance(Duration::from_secs(1));
        let now = self.clock.now();
        assert!(self.copy.poll(now, policy.source()).is_none());
        assert_eq!(self.writes.run(), 1, "one write");
        self.copy.poll(now, policy.source())
    }
}

fn restored_of(policy: &Policy) -> (tempfile::TempDir, RestoredTiers) {
    let state = state_dir();
    let mut copy = open(state.path());
    copy.write(policy);
    drop(copy);
    let again = open(state.path());
    (state, again.restored)
}

fn ids(set: &EffectSet) -> Vec<u32> {
    set.iter().map(|e| e.id.0).collect()
}

fn file_bytes(state: &Path) -> Vec<u8> {
    std::fs::read(state.join(PLACE.dir).join(PLACE.name)).expect("the declared copy")
}

// --- The tests. ---

/// The copy's round trip: the now tier is the policy's rules and effects as they were, the
/// default tier the default package's effects and the rules that name them.
#[test]
fn the_copy_round_trips_its_tiers() {
    let policy = user_and_default();
    let (_state, restored) = restored_of(&policy);
    let now = restored.now.expect("the now tier");
    assert_eq!(now, Tier::now_of(&policy.rules, &policy.effects));
    let default = restored.default.expect("the default tier");
    assert_eq!(ids(&default.effects), [1, 2]);
    assert_eq!(default.rules, [rule(AnimationTrigger::Close, Some(1))]);
    assert_eq!(
        RestoredTiers {
            now: Some(now),
            default: Some(default),
            shaders: Vec::new(),
        }
        .start(),
        "declared"
    );
}

/// The set of `effects` once a batch forgot `forgotten`, which the others fall back to: each
/// held as their reference alone (J-6112, J-6116).
fn forgetting(effects: Vec<DeclareEffect>, forgotten: u32) -> EffectSet {
    let forget = koke_policy::effect::EffectChange::Declare {
        index: 0,
        declare: Box::new(DeclareEffect {
            body: None,
            ..effect(forgotten, 0.0)
        }),
    };
    EffectSet::of(effects).apply(&[forget], &ShapeOnly).set
}

/// J-6112, J-6116: an effect the policy's set holds as a reference alone (a fallback the
/// policy forgot) is one in each tier of the copy too: read back, it is still held (what
/// falls back to it runs as it did) and still not chosen (a rule that names it takes its
/// built-in effect).
#[test]
fn a_reference_held_alone_round_trips_as_one() {
    let effects = forgetting(
        vec![
            default_effect(3, Effect::Fade),
            with_fallback(default_effect(2, Effect::Zoom), 3),
            with_fallback(effect(9, 1.0), 3),
        ],
        3,
    );
    let policy = Policy {
        simulations: SimulationSet::default(),
        rules: vec![
            rule(AnimationTrigger::Close, Some(3)),
            rule(AnimationTrigger::Open, Some(2)),
        ],
        effects,
        overviews: OverviewSet::default(),
        generation: 1,
        shaders: Vec::new(),
        ui_shaders: Vec::new(),
    };
    let (_state, restored) = restored_of(&policy);
    let now = restored.now.expect("the now tier");
    assert_eq!(now, Tier::now_of(&policy.rules, &policy.effects));
    assert_eq!(ids(&now.effects), [2, 3, 9]);
    assert!(!now.effects.declares(EffectId(3)));
    let default = restored.default.expect("the default tier");
    assert_eq!(ids(&default.effects), [2, 3]);
    assert!(default.effects.declares(EffectId(2)));
    assert!(!default.effects.declares(EffectId(3)));
    assert_eq!(default.rules, [rule(AnimationTrigger::Open, Some(2))]);
}

/// A chain of references alone (the policy's 2 falls back to 3, which falls back to 4; the
/// policy forgot 3 and 4) is read back as written: the file's forgets, a second batch, leave
/// both as references (CP-M7-2's checker, J-6363).
#[test]
fn a_chain_of_references_alone_round_trips() {
    let forget = |id: u32| koke_policy::effect::EffectChange::Declare {
        index: 0,
        declare: Box::new(DeclareEffect {
            body: None,
            ..effect(id, 0.0)
        }),
    };
    let effects = EffectSet::of([
        with_fallback(effect(2, 1.0), 3),
        with_fallback(effect(3, 1.0), 4),
        effect(4, 1.0),
    ])
    .apply(&[forget(3), forget(4)], &ShapeOnly)
    .set;
    assert_eq!(ids(&effects), [2, 3, 4]);
    let policy = Policy {
        rules: vec![rule(AnimationTrigger::Close, Some(2))],
        effects,
        simulations: SimulationSet::default(),
        overviews: OverviewSet::default(),
        generation: 1,
        shaders: Vec::new(),
        ui_shaders: Vec::new(),
    };
    let (_state, restored) = restored_of(&policy);
    let now = restored.now.expect("the now tier");
    assert_eq!(now, Tier::now_of(&policy.rules, &policy.effects));
    assert!(now.effects.declares(EffectId(2)));
    assert!(!now.effects.declares(EffectId(3)));
    assert!(!now.effects.declares(EffectId(4)));
}

/// A default package left with its references alone (each effect the policy declared of it
/// forgotten) makes no default tier.
#[test]
fn a_default_package_of_references_alone_makes_no_default_tier() {
    let effects = forgetting(
        vec![
            default_effect(3, Effect::Fade),
            with_fallback(effect(9, 1.0), 3),
        ],
        3,
    );
    assert!(Tier::default_of(&[], &effects, &MarkAndSnapshot).is_none());
}

/// The written default tier is the copy's from then on (kokeWM's own declarations fall back
/// to it), and a write of the same tiers again sends nothing.
#[test]
fn a_written_default_tier_is_taken_and_the_same_tiers_are_not_written_again() {
    let state = state_dir();
    let mut copy = open(state.path());
    let policy = user_and_default();
    let taken = copy.write(&policy).expect("a default tier written");
    assert_eq!(ids(&taken.effects), [1, 2]);
    assert_eq!(
        copy.copy.default_tier().map(|t| ids(&t.effects)),
        Some(vec![1, 2])
    );
    copy.copy.changed(copy.clock.now());
    copy.clock.advance(Duration::from_secs(1));
    assert!(copy.copy.poll(copy.clock.now(), policy.source()).is_none());
    assert_eq!(copy.writes.run(), 0, "the same tiers: no job");
}

/// The declared copy is a file of its own (`<state>/declared/last-good.bin`, magic KOKEDCLG,
/// the contract's stage 4): M6's reader refuses its bytes at the magic, and it makes nothing
/// in M6's directory.
#[test]
fn an_m7_copy_is_a_file_of_its_own_that_m6_s_reader_refuses() {
    let (state, _) = restored_of(&user_and_default());
    let bytes = file_bytes(state.path());
    assert_eq!(&bytes[..8], b"KOKEDCLG");
    assert!(matches!(
        crate::app::ui::last_good::format::stages(&bytes),
        Err(crate::app::ui::last_good::format::FormatError::NotACopy)
    ));
    assert!(!state.path().join("ui").exists(), "nothing of M6's");
}

/// A copy of another format, stage or digest, or cut short, is not read (WARN), and kokeWM
/// starts on the emergency path; M6's copy's bytes in the declared place are not read either.
#[test]
fn a_broken_copy_is_not_read() {
    let (state, _) = restored_of(&user_and_default());
    let path = state.path().join(PLACE.dir).join(PLACE.name);
    let good = std::fs::read(&path).expect("the copy");
    let m6 = crate::app::ui::last_good::format::file(None, None);
    let mut digest = good.clone();
    let last = digest.len() - 1;
    digest[last] ^= 1;
    let mut stage = good.clone();
    stage[12] = 3;
    // A later build's format (F: a downgrade after an upgrade that changed it).
    let mut format = good.clone();
    format[8..12].copy_from_slice(&(format::FORMAT + 1).to_le_bytes());
    for broken in [digest, stage, format, good[..good.len() - 1].to_vec(), m6] {
        std::fs::write(&path, &broken).expect("written");
        let copy = open(state.path());
        assert_eq!(copy.restored, RestoredTiers::default());
        assert_eq!(copy.restored.start(), "emergency");
        assert_eq!(copy.copy.counts().unusable, 1);
    }
}

/// A write stopped between its temporary file and its rename (kokeWM gone in the middle of
/// it) leaves the copy before it, which the next open reads.
#[test]
fn a_write_stopped_before_its_rename_leaves_the_copy_before_it() {
    let policy = user_and_default();
    let (state, before) = restored_of(&policy);
    let file = CopyFile::open_at(state.path(), PLACE).expect("a writable directory");
    file.before_the_next_rename(|| panic!("kokeWM is gone"));
    let mut writer = Writer::new(file, Limits::PLAN.file_bytes, None, None);
    let other = Policy::of(Vec::new(), vec![effect(5, 1.0)]);
    let job = Job {
        number: 1,
        generation: 2,
        now: Arc::new(Tier::now_of(&other.rules, &other.effects)),
        default: None,
        shaders: Arc::from([]),
    };
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| writer.write(job)));
    assert!(stopped.is_err(), "the write stopped");
    let again = open(state.path());
    assert_eq!(again.restored, before);
}

/// 4.8's overflow (J-5565): the default tier goes first; a now tier that does not fit with it
/// is not written and the file keeps the one before; a default tier that does not fit alone
/// leaves the whole file as it was.
#[test]
fn a_tier_past_the_cap_keeps_the_one_before() {
    let state = state_dir();
    let small = Policy::of(
        vec![rule(AnimationTrigger::Close, Some(1))],
        vec![default_effect(1, Effect::Fade), effect(9, 1.0)],
    );
    let frames = |p: &Policy| {
        let now = Tier::now_of(&p.rules, &p.effects);
        let (default, _) =
            Tier::default_of(&p.rules, &p.effects, &MarkAndSnapshot).expect("a default tier");
        (
            encode_tier(&now.rules, now.effects.iter()).expect("framed"),
            encode_tier(&default.rules, default.effects.iter()).expect("framed"),
        )
    };
    let (now_frames, default_frames) = frames(&small);
    let fits = format::file_len(Tiers {
        stage: format::STAGE_4,
        now: Some(&now_frames),
        default: Some(&default_frames),
    });
    let limits = Limits {
        file_bytes: fits,
        coalesce: Duration::from_secs(1),
    };
    let mut copy = open_with(Some(state.path()), limits);
    copy.write(&small);
    let written = file_bytes(state.path());

    // A bigger user's effect: the now tier does not fit, the default tier is the same.
    let mut big_now = small.clone();
    big_now.effects = EffectSet::of([
        default_effect(1, Effect::Fade),
        effect(9, 1.0),
        effect(10, 1.0),
    ]);
    big_now.generation = 2;
    copy.write(&big_now);
    assert_eq!(file_bytes(state.path()), written, "the file as it was");
    assert_eq!(copy.copy.counts().too_large, 1);

    // A bigger default tier that does not fit alone: nothing written either.
    let mut big_default = small.clone();
    big_default.effects = EffectSet::of([
        default_effect(1, Effect::Fade),
        default_effect(2, Effect::Zoom),
        default_effect(3, Effect::Zap),
        effect(9, 1.0),
    ]);
    big_default.generation = 3;
    let mut writer_only = open_with(
        Some(state.path()),
        Limits {
            file_bytes: format::file_len(Tiers {
                stage: format::STAGE_4,
                now: None,
                default: Some(&default_frames),
            }),
            coalesce: Duration::from_secs(1),
        },
    );
    writer_only.write(&big_default);
    assert_eq!(file_bytes(state.path()), written, "the file as it was");
    assert_eq!(writer_only.copy.counts().too_large, 1);
    let again = open(state.path());
    assert_eq!(
        again.restored.now,
        Some(Tier::now_of(&small.rules, &small.effects))
    );
}

/// The writer's outcomes of a default tier past the cap alone: the now tier is not written.
#[test]
fn a_default_tier_past_the_cap_alone_writes_nothing() {
    let state = state_dir();
    let file = CopyFile::open_at(state.path(), PLACE).expect("a writable directory");
    let mut writer = Writer::new(file, 64, None, None);
    let policy = user_and_default();
    let (default, _) =
        Tier::default_of(&policy.rules, &policy.effects, &MarkAndSnapshot).expect("a tier");
    let done = writer.write(Job {
        number: 1,
        generation: 1,
        now: Arc::new(Tier::default()),
        default: Some(Arc::new(default)),
        shaders: Arc::from([]),
    });
    assert_eq!(done.default, TierOutcome::TooLarge);
    assert_eq!(done.now, TierOutcome::Unchanged);
    assert!(done.written.is_none());
    assert!(!state.path().join(PLACE.dir).join(PLACE.name).exists());
}

/// The overflow is warned of once a (tier, generation): the same generation again says
/// nothing, the next one says it again.
#[test]
fn the_overflow_is_warned_once_a_tier_and_generation() {
    let state = state_dir();
    let tiny = Limits {
        file_bytes: format::HEADER as u64 + 16,
        coalesce: Duration::from_secs(1),
    };
    let mut copy = open_with(Some(state.path()), tiny);
    let mut policy = Policy::of(Vec::new(), vec![effect(9, 1.0)]);
    let ((), log) = capture(|| {
        copy.write(&policy);
        policy.effects = EffectSet::of([effect(9, 2.0)]);
        copy.write(&policy);
        policy.generation = 2;
        policy.effects = EffectSet::of([effect(9, 3.0)]);
        copy.write(&policy);
    });
    let warned: Vec<_> = log
        .lines(OVERFLOW)
        .iter()
        .map(|line| line.field("generation").map(str::to_owned))
        .collect();
    assert_eq!(warned, [Some("1".to_owned()), Some("2".to_owned())]);
}

/// CX3-4: the default tier restores on its own: an effect of the default package that falls
/// back to the user's effect is not in it, nor one that falls back to that one, nor a rule
/// that names either; a closing effect that does not draw from the snapshot does not hold the
/// condition.
#[test]
fn the_default_tier_restores_on_its_own() {
    let mut live_close = default_effect(4, Effect::Zap);
    if let Some(body) = &mut live_close.body {
        body.input = EffectInput::Window;
    }
    let policy = Policy::of(
        vec![
            rule(AnimationTrigger::Close, Some(2)),
            rule(AnimationTrigger::Minimize, Some(1)),
        ],
        vec![
            default_effect(1, Effect::Fade),
            with_fallback(default_effect(2, Effect::Zoom), 9),
            with_fallback(default_effect(3, Effect::Squeezimize), 2),
            live_close,
            effect(9, 1.0),
        ],
    );
    let (tier, refused) =
        Tier::default_of(&policy.rules, &policy.effects, &MarkAndSnapshot).expect("a tier");
    assert_eq!(ids(&tier.effects), [1]);
    assert_eq!(tier.rules, [rule(AnimationTrigger::Minimize, Some(1))]);
    assert!(tier.effects.references_closed());
    assert_eq!(refused.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [4]);
    let (_state, restored) = restored_of(&policy);
    assert_eq!(restored.default.map(|t| ids(&t.effects)), Some(vec![1]));
}

/// 4.8 (poison): a default package none of whose effects holds the condition (or restores on
/// its own) makes no default tier: the copy keeps the default tier before it, in the file
/// and as kokeWM's own, and the effects do not fall to the emergency path for it.
#[test]
fn a_default_package_that_holds_no_condition_keeps_the_default_tier_before() {
    let state = state_dir();
    let mut copy = open(state.path());
    let good = user_and_default();
    copy.write(&good).expect("a default tier written");
    let mut live_close = default_effect(1, Effect::Fade);
    if let Some(body) = &mut live_close.body {
        body.input = EffectInput::Window;
    }
    let mut poisoned = Policy::of(
        vec![rule(AnimationTrigger::Close, Some(1))],
        vec![
            live_close,
            with_fallback(default_effect(2, Effect::Zoom), 9),
            effect(9, 3.0),
        ],
    );
    poisoned.generation = 2;
    assert!(
        Tier::default_of(&poisoned.rules, &poisoned.effects, &MarkAndSnapshot).is_none(),
        "no default tier of nothing"
    );
    copy.write(&poisoned);
    assert_eq!(
        copy.copy.default_tier().map(|t| ids(&t.effects)),
        Some(vec![1, 2])
    );
    let none = EffectSet::default();
    assert_eq!(
        EffectSource::of(&none, copy.copy.default_tier().map(|t| &t.effects)).name(),
        "default"
    );
    drop(copy);
    let again = open(state.path());
    assert_eq!(
        again.restored.default.map(|t| ids(&t.effects)),
        Some(vec![1, 2])
    );
}

/// A tier read back whose effect falls back to one it does not hold is not used (each tier is
/// a unit that restores on its own): the other tier is.
#[test]
fn a_tier_read_back_that_does_not_restore_on_its_own_is_not_used() {
    let state = state_dir();
    let file = CopyFile::open_at(state.path(), PLACE).expect("a writable directory");
    let broken = encode_tier(&[], [&with_fallback(effect(5, 1.0), 6)]).expect("framed");
    let good = encode_tier(&[], [&default_effect(1, Effect::Fade)]).expect("framed");
    file.write(&format::file(Tiers {
        stage: format::STAGE_4,
        now: Some(&broken),
        default: Some(&good),
    }))
    .expect("written");
    let copy = open(state.path());
    assert!(copy.restored.now.is_none());
    assert_eq!(
        copy.restored.default.map(|t| ids(&t.effects)),
        Some(vec![1])
    );
    assert_eq!(copy.copy.counts().unusable, 1);
}

/// A default tier read back with an effect that does not hold the condition is not used.
#[test]
fn a_default_tier_read_back_that_does_not_hold_the_condition_is_not_used() {
    let state = state_dir();
    let file = CopyFile::open_at(state.path(), PLACE).expect("a writable directory");
    let tier = encode_tier(&[], [&effect(5, 1.0)]).expect("framed");
    file.write(&format::file(Tiers {
        stage: format::STAGE_4,
        now: None,
        default: Some(&tier),
    }))
    .expect("written");
    let copy = open(state.path());
    assert!(copy.restored.default.is_none());
}

/// J-5683: nothing copied yet (the first start): kokeWM starts on the emergency path, where
/// every transition is at once whatever the rules chose; a default tier, or the policy's set,
/// is the source once there is one.
#[test]
fn the_emergency_path_with_no_copy_is_at_once() {
    let state = state_dir();
    let copy = open(state.path());
    assert_eq!(copy.restored.start(), "emergency");
    let none = EffectSet::default();
    let source = EffectSource::of(&none, copy.copy.default_tier().map(|t| &t.effects));
    assert_eq!(source, EffectSource::Emergency);
    assert!(source.set().is_none());
    assert!(source.at_once(BuiltIns::Retired));
    assert!(
        !source.at_once(BuiltIns::StandIn),
        "the built-ins stand in until PARITY retires them"
    );

    let policy = user_and_default();
    let (_state, restored) = restored_of(&policy);
    let default = restored.default.expect("a default tier");
    let from_default = EffectSource::of(&none, Some(&default.effects));
    assert_eq!(from_default.name(), "default");
    assert!(!from_default.at_once(BuiltIns::Retired));
    assert_eq!(
        EffectSource::of(&policy.effects, Some(&default.effects)).name(),
        "declared"
    );
}

/// No state directory, or one kokeWM may not write in: no copy, nothing read or written.
#[test]
fn without_a_writable_state_directory_there_is_no_copy() {
    let mut copy = open_with(None, Limits::PLAN);
    assert!(copy.copy.counts().disabled);
    copy.copy.changed(copy.clock.now());
    assert_eq!(copy.copy.deadline(), None);
    assert_eq!(copy.restored.start(), "emergency");
}

/// 12 の 16's (a) (J-5570, J-5685): a fourth stage's batch that leaves no effect of the
/// default package, while the copy holds no default tier, is warned of once a kokeWM; with a
/// default tier, or the default package declared, it is not. O4's stage 3 (J-6911): a batch
/// whose effects are the default package's but whose overview modes hold none of its mark is
/// warned of too (its modes would not open without a host).
#[test]
fn a_batch_without_the_default_package_is_warned_of_once() {
    let state = state_dir();
    let mut copy = open(state.path());
    let users = EffectSet::of([effect(9, 1.0)]);
    let defaults = with_overviews();
    let ((), log) = capture(|| {
        assert!(copy.copy.warn_no_default_tier(&users, &defaults.overviews));
        assert!(!copy.copy.warn_no_default_tier(&users, &defaults.overviews));
        assert!(
            !copy
                .copy
                .warn_no_default_tier(&EffectSet::default(), &OverviewSet::default())
        );
    });
    assert_eq!(log.lines(NO_DEFAULT).len(), 1);

    let mut fresh = open(state_dir().path());
    assert!(
        !fresh
            .copy
            .warn_no_default_tier(&defaults.effects, &defaults.overviews)
    );
    let (state, _) = restored_of(&user_and_default());
    let mut with_default = open(state.path());
    assert!(
        !with_default
            .copy
            .warn_no_default_tier(&users, &OverviewSet::default())
    );

    let users_modes = {
        let mut modes = crate::app::overview::modes::sample::modes();
        modes.truncate(1);
        OverviewSet::of(modes.into_iter().map(Arc::new))
    };
    let mut modes_only = open(state_dir().path());
    let ((), log) = capture(|| {
        assert!(
            modes_only
                .copy
                .warn_no_default_tier(&defaults.effects, &users_modes),
            "the default package's effects without its overview modes"
        );
    });
    assert_eq!(log.lines(NO_DEFAULT_MODES).len(), 1);
}

/// J-6310's recommendation with J-6365 (a): a batch without the default package that comes
/// while the copy's write of a default tier is in flight (sent, not ended), or while the due
/// write has seen one ([`super::DeclaredCopy::see`]), is not warned of: the copy holds that
/// default tier once the write ends. One written without a default tier warns as before.
#[test]
fn a_default_tier_on_its_way_to_the_copy_is_not_warned_of_as_missing() {
    let users = EffectSet::of([effect(9, 1.0)]);
    let no_modes = OverviewSet::default();
    let mut copy = open(state_dir().path());
    copy.copy.changed(copy.clock.now());
    copy.clock.advance(Duration::from_secs(1));
    assert!(
        copy.copy
            .poll(copy.clock.now(), user_and_default().source())
            .is_none()
    );
    assert!(
        !copy.copy.warn_no_default_tier(&users, &no_modes),
        "in flight"
    );

    let mut seen = open(state_dir().path());
    seen.copy.changed(seen.clock.now());
    seen.copy.see(user_and_default().source());
    assert!(!seen.copy.warn_no_default_tier(&users, &no_modes), "seen");

    let without = Policy::of(Vec::new(), vec![effect(9, 1.0)]);
    let mut none = open(state_dir().path());
    none.copy.changed(none.clock.now());
    none.copy.see(without.source());
    none.clock.advance(Duration::from_secs(1));
    assert!(none.copy.poll(none.clock.now(), without.source()).is_none());
    assert!(
        none.copy.warn_no_default_tier(&users, &no_modes),
        "no default tier sent"
    );
}

/// The writer's tier kinds are what the file's bytes say.
#[test]
fn the_tier_kinds_are_the_file_s_bytes() {
    for kind in [TierKind::Now, TierKind::Default] {
        assert_eq!(TierKind::of_byte(kind.byte()), Some(kind));
    }
    assert_eq!(TierKind::of_byte(3), None);
    let _ = Kept::new(Tier::default(), Vec::new());
}

/// m7-plan 4.8 (written as M6's copy is): the copy's directory is the user's alone (`0700`)
/// and its file too (`0600`), and no temporary file is left beside it.
#[test]
fn the_copy_is_the_user_s_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let state = state_dir();
    let mut copy = open(state.path());
    copy.write(&user_and_default());
    let dir = state.path().join(PLACE.dir);
    let mode = |path: &Path| {
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join(PLACE.name)), 0o600);
    let names: Vec<_> = std::fs::read_dir(&dir)
        .expect("the directory")
        .map(|e| e.expect("an entry").file_name())
        .collect();
    assert_eq!(names, [std::ffi::OsString::from(PLACE.name)]);
}

/// A write a crash cut short leaves a temporary file: the next open removes those of
/// processes that are gone from the declared copy's directory, and leaves a live process's
/// and M6's directory alone (the frozen M6 tree may share the state directory).
#[test]
fn the_temporary_files_of_gone_processes_are_removed_from_the_copy_s_directory_alone() {
    let state = state_dir();
    let dir = state.path().join(PLACE.dir);
    let ui = state.path().join("ui");
    std::fs::create_dir_all(&dir).expect("made");
    std::fs::create_dir_all(&ui).expect("made");
    let gone = ".last-good.bin.4294967294.tmp";
    let alive = ".last-good.bin.1.tmp";
    for path in [dir.join(gone), dir.join(alive), ui.join(gone)] {
        std::fs::write(path, b"cut short").expect("written");
    }
    let copy = open(state.path());
    assert_eq!(copy.restored, RestoredTiers::default());
    assert!(!dir.join(gone).exists(), "a gone process's");
    assert!(dir.join(alive).exists(), "a live process's");
    assert!(ui.join(gone).exists(), "M6's directory is M6's");
}

// --- The simulations and their rules (S3, S4). ---

/// The default package's simulation `id` (its mark).
fn default_simulation(id: u32) -> koke_policy::contract::DeclareSimulation {
    koke_policy::contract::DeclareSimulation {
        default_package: true,
        ..simulation(id, 512.0)
    }
}

fn simulation_rule(
    app_id: Option<&str>,
    choice: koke_policy::contract::SimulationChoice,
    enabled_by_config: Option<&str>,
) -> koke_policy::contract::SimulationRule {
    koke_policy::contract::SimulationRule {
        window_match: app_id.map(|app_id| koke_policy::contract::WindowMatch {
            app_id: app_id.into(),
            roles: Vec::new(),
        }),
        choice,
        enabled_by_config: enabled_by_config.map(Into::into),
    }
}

/// [`user_and_default`] with the default package's simulation 1, a user's simulation 2, and
/// rules of each and of nothing.
fn with_simulations() -> Policy {
    use koke_policy::contract::{SimulationChoice as Choice, SimulationId};
    let mut policy = user_and_default();
    policy.simulations = SimulationSet::of(
        [
            Arc::new(default_simulation(1)),
            Arc::new(simulation(2, 30.0)),
        ],
        vec![
            simulation_rule(Some("foot"), Choice::Simulation(SimulationId(2)), None),
            simulation_rule(Some("mpv"), Choice::None, None),
            simulation_rule(
                None,
                Choice::Simulation(SimulationId(1)),
                Some("effects.wobbly.enabled"),
            ),
        ],
    );
    policy
}

/// The tiers carry the simulations and their rules (m7-stage4-freeze 3, CX3-4): the now tier
/// the policy's whole set; the default tier the default package's simulations and the rules
/// whose choice it holds (a rule of the user's simulation is not in it, a rule of nothing
/// is), each tier a unit that restores on its own.
#[test]
fn the_tiers_carry_the_simulations_and_their_rules() {
    use koke_policy::contract::{SimulationChoice as Choice, SimulationId};
    let policy = with_simulations();
    let (_state, restored) = restored_of(&policy);
    let now = restored.now.expect("the now tier");
    assert_eq!(now.simulations, policy.simulations);
    let default = restored.default.expect("the default tier");
    let ids: Vec<u32> = default.simulations.iter().map(|s| s.id.0).collect();
    assert_eq!(ids, [1]);
    assert_eq!(
        default.simulations.rules(),
        [
            simulation_rule(Some("mpv"), Choice::None, None),
            simulation_rule(
                None,
                Choice::Simulation(SimulationId(1)),
                Some("effects.wobbly.enabled")
            ),
        ]
    );
}

/// A copy the M7 builds before the simulations wrote (96a03825: a tier of the rules and the
/// effects alone) reads as it did, with no simulation; and a tier with no simulation and no
/// rule of one is framed as that build framed it, byte for byte, so that it reads one too.
#[test]
fn a_copy_of_the_format_before_the_simulations_reads_as_before() {
    let state = state_dir();
    let policy = user_and_default();
    let file = CopyFile::open_at(state.path(), PLACE).expect("a writable directory");
    let now = encode_tier(&policy.rules, policy.effects.iter()).expect("framed");
    file.write(&format::file(Tiers {
        stage: format::STAGE_4,
        now: Some(&now),
        default: None,
    }))
    .expect("written");
    let restored = open(state.path()).restored.now.expect("the now tier");
    assert_eq!(restored, Tier::now_of(&policy.rules, &policy.effects));
    assert!(restored.simulations.is_empty());

    let state = state_dir();
    let mut copy = open(state.path());
    copy.write(&policy);
    let bytes = file_bytes(state.path());
    let tiers = format::tiers(&bytes).expect("the tiers");
    assert_eq!(tiers.now, Some(now.as_slice()), "the earlier frames");
    assert!(
        format::encode_simulations(&SimulationSet::default())
            .expect("framed")
            .is_empty()
    );
}

/// A default tier read back holding a simulation without the default package's mark is not
/// used; one whose simulation the check refuses is not used either.
#[test]
fn a_default_tier_s_simulation_must_be_the_default_package_s() {
    let state = state_dir();
    let file = CopyFile::open_at(state.path(), PLACE).expect("a writable directory");
    let mut tier = encode_tier(&[], [&default_effect(1, Effect::Fade)]).expect("framed");
    tier.extend(
        format::encode_simulations(&SimulationSet::of(
            [Arc::new(simulation(2, 1.0))],
            Vec::new(),
        ))
        .expect("framed"),
    );
    file.write(&format::file(Tiers {
        stage: format::STAGE_4,
        now: None,
        default: Some(&tier),
    }))
    .expect("written");
    let copy = open(state.path());
    assert!(copy.restored.default.is_none());
}

/// Each part of the default tier keeps the one before when the policy's batch leaves none of
/// it: a policy of the default package's mark on its simulations alone (its own `Wobbly`,
/// no default effect: J-6435) keeps the default effects before, and one of default effects
/// alone keeps the default simulations before, so that neither falls to its emergency path
/// (at once, no wobble) for the other.
#[test]
fn each_part_of_the_default_tier_keeps_the_one_before() {
    use koke_policy::contract::{SimulationChoice as Choice, SimulationId};
    let state = state_dir();
    let mut copy = open(state.path());
    copy.write(&with_simulations())
        .expect("a default tier written");
    let simulations_alone = Policy {
        rules: Vec::new(),
        effects: EffectSet::of([effect(9, 3.0)]),
        simulations: SimulationSet::of(
            [Arc::new(default_simulation(5))],
            vec![simulation_rule(
                None,
                Choice::Simulation(SimulationId(5)),
                None,
            )],
        ),
        overviews: OverviewSet::default(),
        generation: 2,
        shaders: Vec::new(),
        ui_shaders: Vec::new(),
    };
    copy.write(&simulations_alone)
        .expect("a default tier written");
    let tier = copy.copy.default_tier().expect("a default tier");
    assert_eq!(ids(&tier.effects), [1, 2], "the default effects before");
    let simulations: Vec<u32> = tier.simulations.iter().map(|s| s.id.0).collect();
    assert_eq!(simulations, [5], "the new default simulations");
    let effects_alone = Policy {
        generation: 3,
        shaders: Vec::new(),
        ..user_and_default()
    };
    // The same default tier as the one written: not written again.
    assert!(copy.write(&effects_alone).is_none());
    let tier = copy.copy.default_tier().expect("a default tier");
    let simulations: Vec<u32> = tier.simulations.iter().map(|s| s.id.0).collect();
    assert_eq!(simulations, [5], "the default simulations before");
}

/// CX8-6 (CX3-4: each tier restores on its own): the default tier's simulation part kept from
/// before beside a new effects part keeps only the rules whose choice the new tier holds (a
/// rule of an effect the new part dropped is not written), and a default tier read back with
/// a simulation rule of an effect it does not hold is not closed.
#[test]
fn a_kept_simulation_part_keeps_only_the_rules_the_new_tier_holds() {
    use koke_policy::contract::{SimulationChoice as Choice, SimulationId};

    use super::format::TierCommands;
    use super::tier::UnusableTier;

    let state = state_dir();
    let mut copy = open(state.path());
    let earlier = Policy {
        rules: Vec::new(),
        effects: EffectSet::of([default_effect(10, Effect::Fade)]),
        simulations: SimulationSet::of(
            [Arc::new(default_simulation(1))],
            vec![
                simulation_rule(Some("foot"), Choice::Effect(EffectId(10)), None),
                simulation_rule(None, Choice::Simulation(SimulationId(1)), None),
            ],
        ),
        overviews: OverviewSet::default(),
        generation: 1,
        shaders: Vec::new(),
        ui_shaders: Vec::new(),
    };
    copy.write(&earlier).expect("a default tier written");
    let tier = copy.copy.default_tier().expect("a default tier");
    assert_eq!(tier.simulations.rules().len(), 2, "both rules closed");
    let effects_alone = Policy {
        rules: Vec::new(),
        effects: EffectSet::of([default_effect(20, Effect::Zoom)]),
        simulations: SimulationSet::default(),
        overviews: OverviewSet::default(),
        generation: 2,
        shaders: Vec::new(),
        ui_shaders: Vec::new(),
    };
    copy.write(&effects_alone).expect("a default tier written");
    let tier = copy.copy.default_tier().expect("a default tier");
    assert_eq!(ids(&tier.effects), [20], "the new effects part");
    assert_eq!(
        tier.simulations.rules(),
        [simulation_rule(
            None,
            Choice::Simulation(SimulationId(1)),
            None
        )],
        "the kept simulation part's rules the new tier holds"
    );

    let read = Tier::check(
        TierCommands {
            rules: Vec::new(),
            effects: vec![default_effect(20, Effect::Zoom)],
            simulations: vec![default_simulation(1)],
            simulation_rules: Some(vec![simulation_rule(
                None,
                Choice::Effect(EffectId(10)),
                None,
            )]),
            overviews: Vec::new(),
        },
        TierKind::Default,
        format::STAGE_4,
        &ShapeOnly,
        &SimulationShapeOnly,
        &OverviewShapeOnly,
        &MarkAndSnapshot,
    );
    assert!(
        matches!(read, Err(UnusableTier::NotClosed)),
        "a default tier with a rule of an effect it does not hold: {read:?}"
    );
}

/// The sample's overview modes (O1): mode 1 of the default package's mark, mode 3 a user's,
/// beside [`user_and_default`].
fn with_overviews() -> Policy {
    use crate::app::overview::modes::sample;
    let mut modes = sample::modes();
    modes[0].default_package = true;
    let mut policy = user_and_default();
    policy.overviews = OverviewSet::of([Arc::new(modes[0].clone()), Arc::new(modes[2].clone())]);
    policy
}

fn mode_ids(set: &OverviewSet) -> Vec<u32> {
    set.iter().map(|m| m.id.0).collect()
}

/// m7-stage4-freeze 3 (O1): the now tier carries the policy's whole set of overview modes, the
/// default tier the modes of the default package's mark; both read back as written.
#[test]
fn the_tiers_carry_the_overview_modes() {
    let policy = with_overviews();
    let (_state, restored) = restored_of(&policy);
    let now = restored.now.expect("the now tier");
    assert_eq!(now.overviews, policy.overviews);
    let default = restored.default.expect("the default tier");
    assert_eq!(mode_ids(&default.overviews), [1]);
    assert_eq!(ids(&default.effects), [1, 2], "the effects' part as before");
}

/// Every sample mode is copied and restored through the checks kokeWM reads a tier with (the
/// scene model's: `SceneChecks`), each in both tiers when it is the default package's.
#[test]
fn every_sample_mode_is_copied_and_restored_through_the_scene_s_checks() {
    use crate::app::overview::modes::contract::SceneChecks;
    use crate::app::overview::modes::sample;
    let modes: Vec<_> = sample::modes()
        .into_iter()
        .map(|mut m| {
            m.default_package = true;
            Arc::new(m)
        })
        .collect();
    let policy = Policy {
        overviews: OverviewSet::of(modes),
        ..Policy::default()
    };
    let state = state_dir();
    let mut copy = open(state.path());
    copy.write(&policy).expect("a default tier written");
    drop(copy);
    let writes = Shared::default();
    let (_, restored) = DeclaredCopy::open_with(
        Some(state.path()),
        Limits::PLAN,
        &ShapeOnly,
        super::Checks {
            simulations: &SimulationShapeOnly,
            overviews: &SceneChecks,
        },
        Box::new(MarkAndSnapshot),
        move |w| {
            writes.0.borrow_mut().writer = Some(w);
            Box::new(writes)
        },
    );
    let now = restored.now.expect("the now tier");
    assert_eq!(now.overviews, policy.overviews);
    let default = restored.default.expect("the default tier");
    assert_eq!(default.overviews, policy.overviews);
}

/// A default tier read back holding an overview mode without the default package's mark is
/// not used; nor is one whose mode the check refuses.
#[test]
fn a_default_tier_s_overview_mode_must_be_the_default_package_s() {
    use super::tier::UnusableTier;
    use crate::app::overview::modes::contract::SceneChecks;
    use crate::app::overview::modes::sample;
    let mode = sample::modes().remove(0);
    let commands = |mode: koke_policy::contract::DeclareOverview| super::format::TierCommands {
        overviews: vec![mode],
        ..Default::default()
    };
    let read = |mode, kind| {
        Tier::check(
            commands(mode),
            kind,
            format::STAGE_4,
            &ShapeOnly,
            &SimulationShapeOnly,
            &SceneChecks,
            &MarkAndSnapshot,
        )
    };
    assert!(matches!(
        read(mode.clone(), TierKind::Default),
        Err(UnusableTier::NotDefaultOverview)
    ));
    assert!(
        read(mode.clone(), TierKind::Now).is_ok(),
        "a now tier holds any"
    );
    let mut broken = mode;
    broken.default_package = true;
    broken
        .body
        .as_mut()
        .and_then(|b| b.frame.as_mut())
        .expect("a frame")
        .code = b"KIR1 not a program".to_vec();
    assert!(matches!(
        read(broken, TierKind::Default),
        Err(UnusableTier::Refused(_))
    ));
}

/// The default tier's overview part keeps the one before when the policy's batch leaves no
/// mode of the default package's mark (as the effects' and simulations' parts do), and a tier
/// of no mode is framed as before the modes (J-6495's way: an older M7 build reads it).
#[test]
fn the_default_tier_s_overview_part_keeps_the_one_before() {
    let state = state_dir();
    let mut copy = open(state.path());
    copy.write(&with_overviews())
        .expect("a default tier written");
    let effects_alone = Policy {
        effects: EffectSet::of([default_effect(7, Effect::Zoom)]),
        generation: 2,
        shaders: Vec::new(),
        ..Policy::default()
    };
    copy.write(&effects_alone).expect("a default tier written");
    let tier = copy.copy.default_tier().expect("a default tier");
    assert_eq!(ids(&tier.effects), [7], "the new effects part");
    assert_eq!(mode_ids(&tier.overviews), [1], "the overview part before");
    assert!(
        format::encode_overviews(&OverviewSet::default())
            .expect("framed")
            .is_empty()
    );
}

// --- The default tier's condition on the overview modes (O4; m7-plan 4.8; J-6684). ---

/// The sample's mode 1 of the default package's mark, its frame replaced by one whose node's
/// w is OPEN: on the near plane while the mode is closed (the condition's first fixed state).
fn unsound_mode() -> koke_policy::contract::DeclareOverview {
    use koke_policy::contract::{IrProgram, IrSymbol, OverviewSymbol};

    use crate::app::overview::declared::check::ENTRY;
    use crate::app::overview::modes::sample;
    use crate::fx::declared::kir::Kir;
    let mut mode = sample::modes().remove(0);
    mode.id = koke_policy::contract::OverviewModeId(7);
    mode.default_package = true;
    let mut kir = Kir::new(11, 1);
    let open = kir.input(0);
    let mut regs: Vec<u16> = [1000.0, 0.0, 0.0, 0.0, 500.0, 0.0, 0.0, 0.0]
        .into_iter()
        .map(|v| kir.constant(v))
        .collect();
    regs.push(open);
    regs.extend([1.0, 1.0].into_iter().map(|v| kir.constant(v)));
    for (slot, reg) in regs.into_iter().enumerate() {
        kir.store(u16::try_from(slot).expect("a slot"), reg);
    }
    let body = mode.body.as_mut().expect("a body");
    body.frame = Some(IrProgram {
        code: kir.bytes(ENTRY),
        inputs: vec![IrSymbol::Overview(OverviewSymbol::Open)],
    });
    body.mode_values.clear();
    body.item_values.clear();
    mode
}

/// m7-plan 4.8: a default package's mode that does not hold the condition (its frame does not
/// project at a fixed state) is not kept in the default tier, warned of once; the others are.
#[test]
fn a_default_package_s_mode_that_does_not_hold_the_condition_is_not_kept() {
    let mut policy = with_overviews();
    let mut set: Vec<_> = policy.overviews.shared().cloned().collect();
    set.push(Arc::new(unsound_mode()));
    policy.overviews = OverviewSet::of(set);
    let state = state_dir();
    let mut copy = open(state.path());
    let (tier, log) = capture(|| copy.write(&policy));
    let tier = tier.expect("a default tier written");
    assert_eq!(mode_ids(&tier.overviews), [1], "mode 7 is not kept");
    let warned = |log: &crate::testkit::log_capture::CapturedLog| {
        (log.at_or_above(tracing::Level::WARN).into_iter())
            .filter(|e| {
                e.message
                    .contains("does not hold the default tier's condition")
            })
            .count()
    };
    assert_eq!(warned(&log), 1);
    policy.overviews = OverviewSet::of([Arc::new(unsound_mode())]);
    policy.generation += 1;
    let (_, again) = capture(|| copy.write(&policy));
    assert_eq!(warned(&again), 0, "once a mode and revision");
    let tier = copy.copy.default_tier().expect("a default tier");
    assert_eq!(mode_ids(&tier.overviews), [1], "the overview part before");
}

/// A default tier read back whose mode does not hold the condition is not used (a now tier
/// holds it).
#[test]
fn a_default_tier_read_back_whose_mode_does_not_hold_the_condition_is_not_used() {
    use super::tier::UnusableTier;
    use crate::app::overview::modes::contract::SceneChecks;
    let commands = || super::format::TierCommands {
        overviews: vec![unsound_mode()],
        ..Default::default()
    };
    let read = |kind| {
        Tier::check(
            commands(),
            kind,
            format::STAGE_4,
            &ShapeOnly,
            &SimulationShapeOnly,
            &SceneChecks,
            &MarkAndSnapshot,
        )
    };
    assert!(
        matches!(
            read(TierKind::Default),
            Err(UnusableTier::NotSoundOverview(_))
        ),
        "{:?}",
        read(TierKind::Default)
    );
    assert!(read(TierKind::Now).is_ok());
}

/// J-7227 (m7-plan 4.7 '写しの中の SPIR-V', 4.8): the copy keeps the checked form of the
/// shaders its tiers' effects name (R2S's output under the original key), in its shaders'
/// file, and reads them back at the start; a ready shader no copied effect names is not
/// kept, and the tiers' own file holds no shader.
#[test]
fn the_copy_keeps_the_shaders_its_effects_name() {
    use crate::app::shaders::copy::ShaderCopy;
    use crate::app::shaders::source::{ShaderKey, ShaderKind};
    use sha2::{Digest as _, Sha256};
    let copy = |n: u8| {
        let words: Arc<[u32]> = Arc::from([0x0723_0203, u32::from(n), 7]);
        ShaderCopy {
            key: ShaderKey([n; 32]),
            abi: 1,
            kind: ShaderKind::WindowPlane,
            words_sha256: Sha256::digest(crate::app::shaders::child::words_bytes(&words)).into(),
            words,
        }
    };
    let mut named = effect(9, 0.0);
    if let Some(body) = &mut named.body {
        body.shader = Some(koke_policy::contract::EffectShader {
            key: vec![1; 32],
            params: Vec::new(),
            second: None,
        });
    }
    let mut policy = Policy::of(Vec::new(), vec![named]);
    policy.shaders = vec![copy(1), copy(2)];
    let state = state_dir();
    let mut written = open(state.path());
    written.write(&policy);
    drop(written);
    let again = open(state.path());
    assert_eq!(again.restored.shaders, vec![copy(1)]);
    let tiers = file_bytes(state.path());
    assert!(
        !tiers.windows(8).any(|w| w == b"KSHCOPY1"),
        "the tiers' file holds no shader"
    );
}

/// m7-plan 4.8's default tier condition for shaders (CP-M7-5): a default package's effect that
/// names a shader is kept in the default tier only once the copy holds the shader (the app
/// hands it those whose check passed and whose pipeline was built once on this machine); until
/// then the default tier leaves the effect out (its references would not close), while the
/// now tier names it.
#[test]
fn the_default_tier_keeps_a_shaders_effect_only_once_the_shader_is_held() {
    use crate::app::shaders::copy::ShaderCopy;
    use crate::app::shaders::source::{ShaderKey, ShaderKind};
    use sha2::{Digest as _, Sha256};
    let words: Arc<[u32]> = Arc::from([0x0723_0203, 1, 7]);
    let held = ShaderCopy {
        key: ShaderKey([1; 32]),
        abi: 1,
        kind: ShaderKind::WindowPlane,
        words_sha256: Sha256::digest(crate::app::shaders::child::words_bytes(&words)).into(),
        words,
    };
    let mut named = default_effect(1, Effect::Fade);
    if let Some(body) = &mut named.body {
        body.shader = Some(koke_policy::contract::EffectShader {
            key: vec![1; 32],
            params: Vec::new(),
            second: None,
        });
    }
    let mut policy = Policy::of(
        vec![
            rule(AnimationTrigger::Close, Some(1)),
            rule(AnimationTrigger::Open, Some(2)),
        ],
        vec![named, default_effect(2, Effect::Zoom)],
    );
    let state = state_dir();
    let mut written = open(state.path());
    let tier = written.write(&policy).expect("a default tier");
    assert_eq!(ids(&tier.effects), [2], "its shader is not held yet");
    assert_eq!(tier.rules, [rule(AnimationTrigger::Open, Some(2))]);
    policy.shaders = vec![held];
    policy.generation += 1;
    let tier = written.write(&policy).expect("a new default tier");
    assert_eq!(ids(&tier.effects), [1, 2], "held: the effect joins it");
}

/// G6 (CX3-4): the copy keeps the shaders the policy's UI fills name too (a UI fill's key,
/// its kind), so that a UI restored with a shader fill resolves its shader from the copy's by
/// the original key; one neither names is not kept.
#[test]
fn the_copy_keeps_the_shaders_the_ui_fills_name() {
    use crate::app::shaders::copy::ShaderCopy;
    use crate::app::shaders::source::{ShaderKey, ShaderKind};
    use sha2::{Digest as _, Sha256};
    let copy = |n: u8| {
        let words: Arc<[u32]> = Arc::from([0x0723_0203, u32::from(n), 7]);
        ShaderCopy {
            key: ShaderKey([n; 32]),
            abi: 1,
            kind: ShaderKind::UiFill,
            words_sha256: Sha256::digest(crate::app::shaders::child::words_bytes(&words)).into(),
            words,
        }
    };
    let mut policy = Policy::of(Vec::new(), vec![effect(9, 0.0)]);
    policy.shaders = vec![copy(3), copy(4)];
    policy.ui_shaders = vec![[4; 32]];
    let state = state_dir();
    let mut written = open(state.path());
    written.write(&policy);
    drop(written);
    let again = open(state.path());
    assert_eq!(again.restored.shaders, vec![copy(4)]);
}

// --- CX17-3: the shaders' file keeps what the tiers left on disk name. ---

fn plane_copy(n: u8) -> crate::app::shaders::copy::ShaderCopy {
    use crate::app::shaders::copy::ShaderCopy;
    use crate::app::shaders::source::{ShaderKey, ShaderKind};
    use sha2::{Digest as _, Sha256};
    let words: Arc<[u32]> = Arc::from([0x0723_0203, u32::from(n), 7]);
    ShaderCopy {
        key: ShaderKey([n; 32]),
        abi: 1,
        kind: ShaderKind::WindowPlane,
        words_sha256: Sha256::digest(crate::app::shaders::child::words_bytes(&words)).into(),
        words,
    }
}

/// The user's effect `id`, drawn with the shader of key `[n; 32]`.
fn shader_effect(id: u32, n: u8) -> DeclareEffect {
    let mut named = effect(id, 0.0);
    if let Some(body) = &mut named.body {
        body.shader = Some(koke_policy::contract::EffectShader {
            key: vec![n; 32],
            params: Vec::new(),
            second: None,
        });
    }
    named
}

/// The keys of the shaders in the copy's shaders' file.
fn shader_file_keys(state: &Path) -> Vec<u8> {
    let path = state
        .join(super::shaders::PLACE.dir)
        .join(super::shaders::PLACE.name);
    let bytes = std::fs::read(path).expect("the copy's shaders");
    super::shaders::decode(&bytes)
        .expect("they read back")
        .iter()
        .map(|shader| shader.key.0[0])
        .collect()
}

/// A writer of `cap` bytes with its shaders' file, which first wrote a now tier naming shader
/// A (key `[1; 32]`).
fn writer_with_shader_a(state: &Path, cap: u64) -> Writer {
    let file = CopyFile::open_at(state, PLACE).expect("a writable directory");
    let shaders = CopyFile::open_at(state, super::shaders::PLACE).expect("a writable directory");
    let mut writer = Writer::new(file, cap, None, None).with_shaders(shaders, &[]);
    let done = writer.write(Job {
        number: 1,
        generation: 1,
        now: Arc::new(Tier::now_of(&[], &EffectSet::of([shader_effect(9, 1)]))),
        default: None,
        shaders: Arc::from([plane_copy(1)]),
    });
    assert_eq!(done.now, TierOutcome::Written);
    assert_eq!(shader_file_keys(state), [1]);
    writer
}

/// The cap that holds the now tier naming shader A alone.
fn cap_of_shader_a() -> u64 {
    let now = Tier::now_of(&[], &EffectSet::of([shader_effect(9, 1)]));
    let frames = encode_tier(&now.rules, now.effects.iter()).expect("framed");
    format::file_len(Tiers {
        stage: format::STAGE_4,
        now: Some(&frames),
        default: None,
    })
}

/// CX17-3: a job whose default tier is past the cap leaves the tiers on disk as they were, so
/// the shaders' file keeps the shaders they name (A) beside the job's (B).
#[test]
fn a_default_tier_past_the_cap_keeps_the_shaders_the_tiers_on_disk_name() {
    let state = state_dir();
    let mut writer = writer_with_shader_a(state.path(), cap_of_shader_a());
    let defaults = EffectSet::of((1..=6).map(|id| default_effect(id, Effect::Fade)));
    let (default, _) = Tier::default_of(&[], &defaults, &MarkAndSnapshot).expect("a tier");
    let done = writer.write(Job {
        number: 2,
        generation: 2,
        now: Arc::new(Tier::now_of(&[], &EffectSet::of([shader_effect(9, 2)]))),
        default: Some(Arc::new(default)),
        shaders: Arc::from([plane_copy(2)]),
    });
    assert_eq!(done.default, TierOutcome::TooLarge);
    let mut keys = shader_file_keys(state.path());
    keys.sort_unstable();
    assert_eq!(keys, [1, 2], "A is still named by the tiers on disk");
}

/// CX17-3: a now tier past the cap keeps the now tier before, and its shader with it.
#[test]
fn a_now_tier_past_the_cap_keeps_the_shaders_the_tier_before_names() {
    let state = state_dir();
    let mut writer = writer_with_shader_a(state.path(), cap_of_shader_a());
    let big = EffectSet::of([shader_effect(9, 2), effect(10, 1.0), effect(11, 1.0)]);
    let done = writer.write(Job {
        number: 2,
        generation: 2,
        now: Arc::new(Tier::now_of(&[], &big)),
        default: None,
        shaders: Arc::from([plane_copy(2)]),
    });
    assert_eq!(done.now, TierOutcome::TooLarge);
    assert!(shader_file_keys(state.path()).contains(&1));
}

/// CX17-3: a failed write of the tiers leaves the tiers before on disk, and their shader in the
/// shaders' file; a later job, once the new tiers are on disk, leaves A out.
#[test]
fn a_failed_tier_write_keeps_the_shaders_the_tiers_before_name() {
    let state = state_dir();
    let mut writer = writer_with_shader_a(state.path(), Limits::PLAN.file_bytes);
    // The tiers' file cannot be replaced: a directory stands in its place.
    let tiers = state.path().join(PLACE.dir).join(PLACE.name);
    std::fs::remove_file(&tiers).expect("the tiers' file");
    std::fs::create_dir(&tiers).expect("a directory in its place");
    std::fs::write(tiers.join("in-the-way"), b"").expect("a file in it");
    let only_b = || Arc::new(Tier::now_of(&[], &EffectSet::of([shader_effect(9, 2)])));
    let done = writer.write(Job {
        number: 2,
        generation: 2,
        now: only_b(),
        default: None,
        shaders: Arc::from([plane_copy(2)]),
    });
    assert!(
        matches!(done.written, Some(Err(_))),
        "the tiers' write failed"
    );
    assert!(shader_file_keys(state.path()).contains(&1));

    std::fs::remove_dir_all(&tiers).expect("the directory");
    let done = writer.write(Job {
        number: 3,
        generation: 3,
        now: only_b(),
        default: None,
        shaders: Arc::from([plane_copy(2)]),
    });
    assert_eq!(done.now, TierOutcome::Written);
    let done = writer.write(Job {
        number: 4,
        generation: 4,
        now: Arc::new(Tier::now_of(
            &[],
            &EffectSet::of([shader_effect(9, 2), effect(10, 1.0)]),
        )),
        default: None,
        shaders: Arc::from([plane_copy(2)]),
    });
    assert_eq!(done.now, TierOutcome::Written);
    assert_eq!(shader_file_keys(state.path()), [2], "A is left out at last");
}

/// G2-5: a failed write of the shaders' file writes no tier either (the job ends as a failed
/// write), so that the tiers on disk never name a shader the file lacks; once the file can be
/// written, the same declarations bring the tier and its shader back.
#[test]
fn a_failed_shaders_write_writes_no_tier() {
    let state = state_dir();
    let mut writer = writer_with_shader_a(state.path(), Limits::PLAN.file_bytes);
    let tiers_of_a = file_bytes(state.path());
    // The shaders' file cannot be replaced: a directory stands in its place.
    let shaders = state
        .path()
        .join(super::shaders::PLACE.dir)
        .join(super::shaders::PLACE.name);
    std::fs::remove_file(&shaders).expect("the shaders' file");
    std::fs::create_dir(&shaders).expect("a directory in its place");
    std::fs::write(shaders.join("in-the-way"), b"").expect("a file in it");
    let only_b = || Arc::new(Tier::now_of(&[], &EffectSet::of([shader_effect(9, 2)])));
    let done = writer.write(Job {
        number: 2,
        generation: 2,
        now: only_b(),
        default: None,
        shaders: Arc::from([plane_copy(2)]),
    });
    assert!(
        matches!(done.written, Some(Err(_))),
        "the shaders' write failed: {:?}",
        done.written
    );
    assert_eq!(
        (done.now, done.default),
        (TierOutcome::Unchanged, TierOutcome::Unchanged)
    );
    assert!(
        file_bytes(state.path()) == tiers_of_a,
        "the tiers on disk still name A alone"
    );

    std::fs::remove_dir_all(&shaders).expect("the directory");
    let done = writer.write(Job {
        number: 3,
        generation: 3,
        now: only_b(),
        default: None,
        shaders: Arc::from([plane_copy(2)]),
    });
    assert_eq!(done.now, TierOutcome::Written);
    assert!(matches!(done.written, Some(Ok(_))));
    drop(writer);
    let again = open(state.path());
    let now = again.restored.now.expect("the now tier");
    assert_eq!(now.shader_keys().collect::<Vec<_>>(), [[2; 32]], "B's tier");
    assert!(
        again.restored.shaders.contains(&plane_copy(2)),
        "B's shader with it"
    );
}

/// AU-6: the copy reads its source's tiers (and so the ready shaders' words) only for a write
/// that is due and not frozen; the app gathers the shaders only then.
#[test]
fn the_copy_reads_its_source_only_for_a_due_write() {
    let state = state_dir();
    let mut copy = open(state.path());
    let policy = user_and_default();
    let start = copy.clock.now();
    assert!(!copy.copy.reads_source(start), "nothing due");
    copy.copy.changed(start);
    assert!(!copy.copy.reads_source(start), "due a second later");
    copy.clock.advance(Duration::from_secs(1));
    let due = copy.clock.now();
    assert!(copy.copy.reads_source(due));
    copy.copy.freeze(policy.source());
    assert!(!copy.copy.reads_source(due), "frozen: the tiers are kept");
    assert!(copy.copy.poll(due, policy.source()).is_none());
    assert!(!copy.copy.reads_source(due), "sent");
}

// --- The golden copy of format 1 (F: a change that breaks the copy's schema shows here). ---

/// What the tree that added it wrote for [`golden_policy`] (`KOKE_REGEN=1` writes it where it
/// is missing).
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/app/declared_copy/testdata/format-1.bin"
);

/// The golden copy's policy: [`user_and_default`] with [`with_simulations`]'s simulations and
/// rules and [`with_overviews`]'s modes.
fn golden_policy() -> Policy {
    let mut policy = with_simulations();
    policy.overviews = with_overviews().overviews;
    policy
}

/// F (m7-plan 4.8: the next build reads the copy an earlier build of format 1 left): the
/// golden copy of format 1 is read whole, both tiers as today's build writes them for the same
/// policy. A failure means a copy the user's kokeWM left would no longer be read (the
/// emergency path at the next start): a change of the tiers' messages needs a new FORMAT, not
/// a new golden file. A change of the tests' sample declarations fails here too (regenerate
/// then, and say why in the commit).
///
/// Regenerating (delete the file, then `KOKE_REGEN=1`, which writes only a missing file) is only
/// for a commit that changes nothing but [`golden_policy`]'s sample helpers and [`GOLDEN`], with
/// the reason in its message; review that its diff touches no copy code, `format` or contract
/// message, since in a commit that does, this failure is fixed with a new FORMAT instead.
#[test]
fn the_golden_copy_of_format_1_is_read_whole() {
    let path = Path::new(GOLDEN);
    if std::env::var_os("KOKE_REGEN").is_some_and(|v| v == "1") && !path.exists() {
        let (state, _) = restored_of(&golden_policy());
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("made");
        std::fs::write(path, file_bytes(state.path())).expect("written");
    }
    let golden = std::fs::read(path).expect("the golden copy");
    assert_eq!(&golden[..8], format::MAGIC);
    assert_eq!(golden[8..12], 1u32.to_le_bytes(), "format 1");

    let state = state_dir();
    let dir = state.path().join(PLACE.dir);
    std::fs::create_dir_all(&dir).expect("made");
    std::fs::write(dir.join(PLACE.name), &golden).expect("written");
    let read = open(state.path());
    assert_eq!(read.copy.counts().unusable, 0);
    let (_today, written) = restored_of(&golden_policy());
    assert_eq!(read.restored, written, "as today's build writes it");

    let now = read.restored.now.as_ref().expect("the now tier");
    let default = read.restored.default.as_ref().expect("the default tier");
    let simulations = |t: &Tier| t.simulations.iter().map(|s| s.id.0).collect::<Vec<_>>();
    assert_eq!(
        (
            ids(&now.effects),
            simulations(now),
            mode_ids(&now.overviews)
        ),
        (vec![1, 2, 9], vec![1, 2], vec![1, 3])
    );
    assert_eq!(
        (
            ids(&default.effects),
            simulations(default),
            mode_ids(&default.overviews)
        ),
        (vec![1, 2], vec![1], vec![1])
    );
}

// --- Stage 5 (m8-stage5-freeze 3; J-8418). ---

/// The default package's expo (`overview-default`'s mode of the grid of groups, no drag) with
/// M8's drop: the window lifted from a workspace's tile sent to the one under the pointer.
fn expo_that_sends() -> koke_policy::contract::DeclareOverview {
    use crate::app::overview::modes::sample;
    use koke_policy::contract::{
        OverviewAction, OverviewInput, OverviewSend, OverviewSendTarget, OverviewSendWindow,
        OverviewSource, OverviewTrigger, OverviewView,
    };
    let mut expo = (sample::default_modes().into_iter())
        .find(|m| {
            m.body
                .as_ref()
                .is_some_and(|b| b.source == OverviewSource::GroupGrid && b.drag.is_none())
        })
        .expect("the default package's expo");
    let body = expo.body.as_mut().expect("a body");
    let tile = (body.nodes.iter())
        .position(|n| n.view == OverviewView::Group && n.for_each)
        .expect("a workspace's tile");
    body.inputs.push(OverviewInput {
        on: OverviewTrigger::Drop(u32::try_from(tile).expect("a place")),
        action: Some(OverviewAction::SendWindow(OverviewSend {
            window: Some(OverviewSendWindow::Dragged),
            to: Some(OverviewSendTarget::UnderPointer),
            follow: false,
        })),
    });
    koke_policy::overview::check(expo).expect("the shape of a mode of version 5")
}

fn with_a_send() -> Policy {
    let mut policy = user_and_default();
    policy.overviews = OverviewSet::of([Arc::new(expo_that_sends())]);
    policy
}

/// The stage the copy's header names.
fn stage_of(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[12..16].try_into().expect("4 bytes"))
}

/// m8-stage5-freeze 3 (J-8418): a tier that holds a part of stage 5 (an overview mode's drop or
/// send) makes the copy's header stage 5; kokeWM reads it back as a batch of version 5, the
/// drop carried, through the shape's checks and the scene's (whose mode runs without it until
/// the sends land).
#[test]
fn a_tier_with_a_drop_or_a_send_is_written_as_stage_5_and_read_back() {
    use crate::app::overview::modes::contract::SceneChecks;
    let policy = with_a_send();
    let (state, restored) = restored_of(&policy);
    assert_eq!(stage_of(&file_bytes(state.path())), 5);
    let now = restored.now.expect("the now tier");
    assert_eq!(now.overviews, policy.overviews, "the drop carried");
    let default = restored.default.expect("the default tier");
    assert_eq!(default.overviews, policy.overviews);

    let writes = Shared::default();
    let (_, scene) = DeclaredCopy::open_with(
        Some(state.path()),
        Limits::PLAN,
        &ShapeOnly,
        super::Checks {
            simulations: &SimulationShapeOnly,
            overviews: &SceneChecks,
        },
        Box::new(MarkAndSnapshot),
        move |w| {
            writes.0.borrow_mut().writer = Some(w);
            Box::new(writes)
        },
    );
    assert_eq!(scene.now.expect("the now tier").overviews, policy.overviews);
}

/// m8-stage5-freeze 3 (J-8418): a copy whose tiers hold no part of stage 5 is stage 4's, byte
/// for byte what M7's build writes (the golden copy of format 1), so that M7 reads it after a
/// rollback.
#[test]
fn a_copy_without_a_part_of_stage_5_is_stage_4_s_bytes() {
    let (state, _) = restored_of(&golden_policy());
    let bytes = file_bytes(state.path());
    assert_eq!(stage_of(&bytes), 4);
    assert!(
        bytes == std::fs::read(GOLDEN).expect("the golden copy"),
        "the bytes M7's build writes"
    );
}

/// m8-stage5-freeze 3: kokeWM reads a copy of stage 4 or 5 alone, and checks its tiers as a
/// batch of the header's stage: a header of stage 6 is not read, and a header of stage 4 over a
/// part of stage 5 makes its tiers unusable (`NotInVersion`); neither is restored.
#[test]
fn a_copy_of_another_stage_or_a_stage_4_header_over_stage_5_is_not_used() {
    let (state, _) = restored_of(&with_a_send());
    let bytes = file_bytes(state.path());
    for stage in [6u32, 4] {
        let mut changed = bytes.clone();
        changed[12..16].copy_from_slice(&stage.to_le_bytes());
        let other = state_dir();
        let dir = other.path().join(PLACE.dir);
        std::fs::create_dir_all(&dir).expect("made");
        std::fs::write(dir.join(PLACE.name), &changed).expect("written");
        let read = open(other.path());
        assert_eq!(read.copy.counts().unusable, 1, "stage {stage}");
        assert_eq!(
            (read.restored.now.is_none(), read.restored.default.is_none()),
            (true, true),
            "stage {stage}"
        );
    }
}

// --- G2-11: the header's stage is of the tiers the file holds, each on its own. ---

/// [`expo_that_sends`] alone: a set of modes of stage 5.
fn sends() -> OverviewSet {
    OverviewSet::of([Arc::new(expo_that_sends())])
}

/// [`user_and_default`]'s now tier, holding the overview `modes`.
fn now_tier(modes: OverviewSet) -> Tier {
    let policy = user_and_default();
    Tier::now_of(&policy.rules, &policy.effects).with_overviews(modes)
}

/// The default tier of the default package's effects 1 to `n`, holding the overview `modes`.
fn default_tier(n: u32, modes: OverviewSet) -> Tier {
    let effects = EffectSet::of((1..=n).map(|id| default_effect(id, Effect::Fade)));
    let (tier, _) = Tier::default_of(&[], &effects, &MarkAndSnapshot).expect("a default tier");
    tier.with_overviews(modes)
}

/// Job `number` of the tiers `now` and `default`, without shaders.
fn tiers_job(number: u64, now: &Tier, default: Option<&Tier>) -> Job {
    Job {
        number,
        generation: number,
        now: Arc::new(now.clone()),
        default: default.map(|tier| Arc::new(tier.clone())),
        shaders: Arc::from([]),
    }
}

/// A writer of `cap` bytes of the copy in `state`, which holds nothing yet.
fn writer_at(state: &Path, cap: u64) -> Writer {
    let file = CopyFile::open_at(state, PLACE).expect("a writable directory");
    Writer::new(file, cap, None, None)
}

/// G2-11 (a): only the now tier holds a part of stage 5: the copy is stage 5's, and both tiers
/// read back, the now tier's send with it.
#[test]
fn a_now_tier_alone_with_a_send_makes_the_copy_stage_5() {
    let state = state_dir();
    let mut writer = writer_at(state.path(), Limits::PLAN.file_bytes);
    let done = writer.write(tiers_job(
        1,
        &now_tier(sends()),
        Some(&default_tier(2, OverviewSet::default())),
    ));
    assert_eq!(
        (done.now, done.default),
        (TierOutcome::Written, TierOutcome::Written)
    );
    assert_eq!(stage_of(&file_bytes(state.path())), 5);
    let again = open(state.path());
    assert_eq!(again.restored.now.expect("the now tier").overviews, sends());
    let default = again.restored.default.expect("the default tier");
    assert_eq!(
        (ids(&default.effects), default.overviews.len()),
        (vec![1, 2], 0)
    );
}

/// G2-11 (b): only the default tier holds a part of stage 5: the copy is stage 5's, and the
/// default tier reads back with its send.
#[test]
fn a_default_tier_alone_with_a_send_makes_the_copy_stage_5() {
    let state = state_dir();
    let mut writer = writer_at(state.path(), Limits::PLAN.file_bytes);
    let done = writer.write(tiers_job(
        1,
        &now_tier(OverviewSet::default()),
        Some(&default_tier(2, sends())),
    ));
    assert_eq!(
        (done.now, done.default),
        (TierOutcome::Written, TierOutcome::Written)
    );
    assert_eq!(stage_of(&file_bytes(state.path())), 5);
    let again = open(state.path());
    assert_eq!(again.copy.counts().unusable, 0);
    assert_eq!(again.restored.now.expect("the now tier").overviews.len(), 0);
    let default = again.restored.default.expect("the default tier");
    assert_eq!(default.overviews, sends());
}

/// G2-11 (c): a now tier of stage 5 that no longer fits beside a new default tier is dropped
/// (both cannot be kept): the copy of the default tier alone, of stage 4, is stage 4's.
#[test]
fn a_now_tier_of_stage_5_dropped_for_its_default_tier_leaves_the_copy_stage_4() {
    let now = now_tier(sends());
    let (small, large) = (
        default_tier(1, OverviewSet::default()),
        default_tier(6, OverviewSet::default()),
    );
    // The cap: one byte short of the stage 5 now tier beside the large default tier.
    let probe = state_dir();
    let both = match writer_at(probe.path(), u64::MAX)
        .write(tiers_job(1, &now, Some(&large)))
        .written
    {
        Some(Ok(len)) => len,
        other => panic!("the probe's write: {other:?}"),
    };
    let state = state_dir();
    let mut writer = writer_at(state.path(), both - 1);
    let done = writer.write(tiers_job(1, &now, Some(&small)));
    assert_eq!(
        (done.now, done.default),
        (TierOutcome::Written, TierOutcome::Written),
        "both fit"
    );
    assert_eq!(stage_of(&file_bytes(state.path())), 5);

    let done = writer.write(tiers_job(2, &now, Some(&large)));
    assert_eq!(
        (done.now, done.default),
        (TierOutcome::Unchanged, TierOutcome::Written)
    );
    assert_eq!(
        stage_of(&file_bytes(state.path())),
        4,
        "the dropped now tier's stage is not the copy's"
    );
    let again = open(state.path());
    assert!(again.restored.now.is_none(), "the now tier dropped");
    let default = again.restored.default.expect("the default tier");
    assert_eq!(ids(&default.effects), [1, 2, 3, 4, 5, 6]);
}
