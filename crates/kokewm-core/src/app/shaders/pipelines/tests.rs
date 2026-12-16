// SPDX-License-Identifier: GPL-3.0-or-later
//! L1/L2: the declared shaders' pipelines against a helper queue and a generation table of
//! the tests' own (m7-plan 4.7, 4.10; J-7273, J-7274, J-7288).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use koke_render::{
    BuildFailed, Finished, Requested, UserDrawKey, UserPipelineKey, UserVertex, ValidatedSpirv,
};
use sha2::{Digest as _, Sha256};

use super::{
    BlobMaker, GenerationTable, MadeInbox, MakerFor, Need, ShaderPipelines, of_draw, pipeline_key,
};
use crate::app::shaders::child::words_bytes;
use crate::app::shaders::pipeline_maker::{Made, MadeSink as _, MakeJob, Submitted};
use crate::app::shaders::reason::{Rejected, Rejection};
use crate::app::shaders::recheck::CheckedShader;
use crate::app::shaders::source::{ShaderKey, ShaderKind};
use crate::app::shaders::testdata;

#[derive(Default)]
struct Helper {
    jobs: Mutex<Vec<MakeJob>>,
    inbox: Mutex<Option<Arc<MadeInbox>>>,
    started: Mutex<Vec<MakerFor>>,
}

struct FakeMaker(Arc<Helper>);

impl BlobMaker for FakeMaker {
    fn submit(&self, job: MakeJob) -> Submitted {
        self.0.jobs.lock().unwrap().push(job);
        Submitted::Queued
    }
}

impl Helper {
    fn deliver(&self, key: UserPipelineKey, made: Made) {
        let inbox = self.inbox.lock().unwrap().clone().expect("started");
        inbox.deliver(key, made);
    }

    fn jobs(&self) -> Vec<MakeJob> {
        self.jobs.lock().unwrap().clone()
    }
}

#[derive(Default)]
struct Table {
    requested: Vec<UserPipelineKey>,
    building: HashSet<UserPipelineKey>,
    ready: HashSet<UserPipelineKey>,
    finished: Vec<Finished>,
    forgotten: Vec<UserPipelineKey>,
    blobs: HashMap<UserPipelineKey, Vec<u8>>,
}

impl GenerationTable for Table {
    fn request(&mut self, key: UserPipelineKey, _: ValidatedSpirv, blob: Arc<[u8]>) -> Requested {
        if self.building.contains(&key) || self.ready.contains(&key) {
            return Requested::Known;
        }
        self.requested.push(key);
        self.building.insert(key);
        self.blobs.insert(key, blob.to_vec());
        Requested::Queued
    }

    fn poll(&mut self) -> Vec<Finished> {
        std::mem::take(&mut self.finished)
    }

    fn is_ready(&self, key: &UserPipelineKey) -> bool {
        self.ready.contains(key)
    }

    fn forget(&mut self, key: &UserPipelineKey) {
        self.forgotten.push(*key);
        self.building.remove(key);
        self.ready.remove(key);
    }
}

impl Table {
    fn built(&mut self, key: UserPipelineKey) {
        self.building.remove(&key);
        self.ready.insert(key);
        self.finished.push(Finished {
            key,
            outcome: Ok(()),
        });
    }

    fn failed(&mut self, key: UserPipelineKey, why: BuildFailed) {
        self.building.remove(&key);
        self.finished.push(Finished {
            key,
            outcome: Err(why),
        });
    }
}

const FOR: MakerFor = MakerFor {
    driver: koke_gpu::CacheIdentity {
        vendor_id: 0x8086,
        device_id: 0x56a0,
        driver_version: 1,
        uuid: [1; 16],
    },
    node: 7,
};

fn pipelines() -> (ShaderPipelines, Arc<Helper>) {
    let helper = Arc::new(Helper::default());
    let h = Arc::clone(&helper);
    let pipelines = ShaderPipelines::new(Box::new(move |made_for, _place, inbox| {
        *h.inbox.lock().unwrap() = Some(inbox);
        h.started.lock().unwrap().push(made_for);
        Box::new(FakeMaker(Arc::clone(&h)))
    }));
    (pipelines, helper)
}

fn checked() -> Arc<CheckedShader> {
    let words = testdata::plain();
    let kind = ShaderKind::WindowPlane;
    let shader =
        ValidatedSpirv::new(words.clone().into(), kind.vertex(), kind.allowance(), true).unwrap();
    Arc::new(CheckedShader {
        shader,
        output_sha256: Sha256::digest(words_bytes(&words)).into(),
    })
}

fn need(n: u8) -> Need {
    Need {
        key: ShaderKey([n; 32]),
        kind: ShaderKind::WindowPlane,
        shader: checked(),
    }
}

fn the_key() -> UserPipelineKey {
    pipeline_key(checked().output_sha256, ShaderKind::WindowPlane)
}

/// The chain: a wanted pipeline without a blob goes to the helper; its blob goes to the
/// table; once built, the frame's key finds it (J-7292's map), and the change is reported.
#[test]
fn a_wanted_pipeline_is_made_then_built_then_found_by_the_frames_key() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    assert!(helper.started.lock().unwrap().is_empty());
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(
        *helper.started.lock().unwrap(),
        vec![FOR],
        "started at the first"
    );
    let jobs = helper.jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].key, the_key());
    assert_eq!(jobs[0].node, 7);
    assert!(!jobs[0].fresh);
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(helper.jobs().len(), 1, "asked once while it is made");
    helper.deliver(the_key(), Made::Blob(b"blob".to_vec().into()));
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(table.requested, vec![the_key()]);
    let draw = UserDrawKey {
        shader: checked().output_sha256,
        vertex: UserVertex::Plane,
    };
    assert_eq!(of_draw(&draw), the_key());
    assert!(!pipelines.is_ready(&table, &draw));
    table.built(the_key());
    assert!(pipelines.follow(&mut table, 0, FOR).changed);
    assert!(pipelines.is_ready(&table, &draw));
    let wanted = pipelines.wanted(&draw).expect("wanted");
    assert_eq!(wanted.instructions, checked().shader.checked().instructions);
    assert_eq!(wanted.samples, checked().shader.checked().samples);
}

/// A policy that declares no shader (or whose effects name none) starts no helper.
#[test]
fn nothing_wanted_starts_no_helper() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([]);
    for _ in 0..3 {
        pipelines.follow(&mut table, 0, FOR);
    }
    assert!(helper.started.lock().unwrap().is_empty());
    assert!(table.requested.is_empty());
}

/// J-7273: the helper's verdict reaches every shader of those words by its original key.
#[test]
fn the_helpers_refusal_comes_back_by_the_original_keys() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1), need(2)]);
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(helper.jobs().len(), 1, "one pipeline for the same words");
    helper.deliver(
        the_key(),
        Made::Rejected(Rejected::new(Rejection::CompileBudget, "too long")),
    );
    let followed = pipelines.follow(&mut table, 0, FOR);
    let mut keys: Vec<ShaderKey> = followed.refused.iter().map(|(k, _)| *k).collect();
    keys.sort();
    assert_eq!(keys, vec![ShaderKey([1; 32]), ShaderKey([2; 32])]);
    assert!(
        followed
            .refused
            .iter()
            .all(|(_, r)| r.reason == Rejection::CompileBudget)
    );
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(helper.jobs().len(), 1, "not asked again");
    assert!(table.requested.is_empty());
}

/// J-7274 as choice (d) settled it: `NotInBlob` goes back to the helper once (a fresh job),
/// then the shader is refused as `DRIVER`.
#[test]
fn a_blob_lacking_its_pipeline_is_made_again_once_then_refused_as_driver() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    helper.deliver(the_key(), Made::Blob(b"one".to_vec().into()));
    pipelines.follow(&mut table, 0, FOR);
    table.failed(the_key(), BuildFailed::NotInBlob);
    let followed = pipelines.follow(&mut table, 0, FOR);
    assert!(followed.refused.is_empty());
    let jobs = helper.jobs();
    assert_eq!(jobs.len(), 2);
    assert!(jobs[1].fresh, "made again past the kept blob");
    helper.deliver(the_key(), Made::Blob(b"two".to_vec().into()));
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(table.blobs[&the_key()], b"two");
    table.failed(the_key(), BuildFailed::NotInBlob);
    let followed = pipelines.follow(&mut table, 0, FOR);
    assert_eq!(followed.refused.len(), 1);
    assert_eq!(followed.refused[0].1.reason, Rejection::Driver);
    assert_eq!(helper.jobs().len(), 2, "no third helper");
}

/// ADR-021, m7-plan 4.10: a rebuilt renderer's table starts empty; the wanted pipelines are
/// asked for again from the blobs the store keeps, without a helper. A loss during a build
/// asks again.
#[test]
fn a_rebuilt_generation_asks_again_from_the_kept_blobs_without_a_helper() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    helper.deliver(the_key(), Made::Blob(b"blob".to_vec().into()));
    pipelines.follow(&mut table, 0, FOR);
    table.built(the_key());
    pipelines.follow(&mut table, 0, FOR);
    let mut rebuilt = Table::default();
    assert!(pipelines.follow(&mut rebuilt, 1, FOR).changed);
    // CX16-3: the main thread holds no blob the table took; the helper's queue hands back the
    // one its store keeps (no helper runs for a job that is not fresh).
    let jobs = helper.jobs();
    assert_eq!(jobs.len(), 2, "asked of the helper's queue again");
    assert!(!jobs[1].fresh, "from the kept blob");
    helper.deliver(the_key(), Made::Blob(b"blob".to_vec().into()));
    pipelines.follow(&mut rebuilt, 1, FOR);
    assert_eq!(rebuilt.requested, vec![the_key()]);
    rebuilt.failed(the_key(), BuildFailed::Lost);
    pipelines.follow(&mut rebuilt, 1, FOR);
    let mut next = Table::default();
    pipelines.follow(&mut next, 2, FOR);
    assert!(!helper.jobs()[2].fresh);
    helper.deliver(the_key(), Made::Blob(b"blob".to_vec().into()));
    pipelines.follow(&mut next, 2, FOR);
    assert_eq!(next.requested, vec![the_key()]);
}

/// CX16-3: once the table took a blob (queued or known), the main thread holds it no more:
/// the store's memory cap is what bounds the blobs in memory.
#[test]
fn a_blob_the_table_took_is_not_held_on_the_main_thread() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    let blob: Arc<[u8]> = b"blob".to_vec().into();
    helper.deliver(the_key(), Made::Blob(Arc::clone(&blob)));
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(table.requested, vec![the_key()], "queued");
    assert_eq!(Arc::strong_count(&blob), 1, "the test's alone");
}

/// A pipeline no effect wants any more is forgotten in the table, its blob dropped; a late
/// blob for a key no longer wanted is dropped.
#[test]
fn an_unwanted_pipeline_is_forgotten_and_a_late_blob_dropped() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    helper.deliver(the_key(), Made::Blob(b"blob".to_vec().into()));
    pipelines.follow(&mut table, 0, FOR);
    pipelines.set_wanted([]);
    assert!(pipelines.follow(&mut table, 0, FOR).changed);
    assert_eq!(table.forgotten, vec![the_key()]);
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(helper.jobs().len(), 2, "its blob was dropped: made again");
    pipelines.set_wanted([]);
    helper.deliver(the_key(), Made::Blob(b"late".to_vec().into()));
    pipelines.follow(&mut table, 0, FOR);
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(helper.jobs().len(), 3, "the late blob was not kept");
}

/// A device of another driver gets a helper queue of its own (blobs are per driver).
#[test]
fn another_driver_starts_another_helper_queue() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    let other = MakerFor { node: 8, ..FOR };
    // A blob of the old driver that comes after the switch is dropped with its inbox.
    let old_inbox = helper.inbox.lock().unwrap().clone().unwrap();
    let mut rebuilt = Table::default();
    pipelines.follow(&mut rebuilt, 1, other);
    old_inbox.deliver(the_key(), Made::Blob(b"old".to_vec().into()));
    pipelines.follow(&mut rebuilt, 1, other);
    assert_eq!(*helper.started.lock().unwrap(), vec![FOR, other]);
    assert!(
        rebuilt.requested.is_empty(),
        "the old driver's blob is not used"
    );
    assert_eq!(helper.jobs().last().unwrap().node, 8);
}

/// AU-3: `kokectl effects reset` forgets the records of the shaders past the helper's budget
/// in the state directory the helper keeps them in.
#[test]
fn a_reset_forgets_the_compile_budgets_records() {
    use crate::app::shaders::compile_budget::CompileBudget;
    let (mut pipelines, _helper) = pipelines();
    assert!(
        pipelines.forget_compile_budget().is_none(),
        "no state directory"
    );
    let state = tempfile::tempdir().unwrap();
    CompileBudget::new(Some(state.path())).remember(&[3; 32], &FOR.driver);
    pipelines.set_place(super::MakerPlace {
        state: Some(state.path().to_owned()),
        build: "b".into(),
    });
    pipelines
        .forget_compile_budget()
        .expect("a thread")
        .join()
        .unwrap();
    assert!(!CompileBudget::new(Some(state.path())).is_over(&[3; 32], &FOR.driver));
}

/// The frame's key of the tests' one pipeline.
fn the_draw() -> UserDrawKey {
    UserDrawKey {
        shader: checked().output_sha256,
        vertex: UserVertex::Plane,
    }
}

/// F's hundred losses (ADR-021, m7-plan 4.10): a hundred rebuilt generations, each table
/// empty, each asked again from the blob the helper's queue keeps (a job that is not fresh:
/// no helper runs) and built; nothing piles up on the main thread across them: no blob held
/// once its table took it, nothing left on its way to the helper or made again, one wanted
/// pipeline for its two shaders, one helper queue started.
#[test]
fn a_hundred_rebuilds_ask_each_new_table_from_the_kept_blob() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1), need(2)]);
    pipelines.follow(&mut table, 0, FOR);
    helper.deliver(the_key(), Made::Blob(b"blob".to_vec().into()));
    pipelines.follow(&mut table, 0, FOR);
    table.built(the_key());
    pipelines.follow(&mut table, 0, FOR);
    assert!(pipelines.is_ready(&table, &the_draw()));
    let kept: Arc<[u8]> = b"kept".to_vec().into();
    for generation in 1..=100_u64 {
        let mut rebuilt = Table::default();
        let followed = pipelines.follow(&mut rebuilt, generation, FOR);
        assert!(
            followed.changed,
            "generation {generation}: the lookup changes"
        );
        assert!(followed.refused.is_empty(), "generation {generation}");
        assert!(
            !pipelines.is_ready(&rebuilt, &the_draw()),
            "generation {generation}: the fallback until it is built"
        );
        let jobs = helper.jobs();
        assert_eq!(
            jobs.len() as u64,
            generation + 1,
            "generation {generation}: asked of the helper's queue once"
        );
        assert!(
            !jobs.last().expect("a job").fresh,
            "generation {generation}: from the kept blob"
        );
        pipelines.follow(&mut rebuilt, generation, FOR);
        assert_eq!(
            helper.jobs().len() as u64,
            generation + 1,
            "not asked twice"
        );
        helper.deliver(the_key(), Made::Blob(Arc::clone(&kept)));
        pipelines.follow(&mut rebuilt, generation, FOR);
        assert_eq!(
            rebuilt.requested,
            vec![the_key()],
            "generation {generation}"
        );
        rebuilt.built(the_key());
        assert!(pipelines.follow(&mut rebuilt, generation, FOR).changed);
        assert!(
            pipelines.is_ready(&rebuilt, &the_draw()),
            "generation {generation}: built again"
        );
        assert!(
            pipelines.blobs.is_empty(),
            "generation {generation}: no blob held"
        );
        assert_eq!(
            Arc::strong_count(&kept),
            1,
            "generation {generation}: the test's alone"
        );
        assert!(pipelines.making.is_empty(), "generation {generation}");
        assert!(pipelines.remade.is_empty(), "generation {generation}");
        assert!(pipelines.unwanted.is_empty(), "generation {generation}");
        assert_eq!(pipelines.requested.len(), 1, "generation {generation}");
        assert_eq!(pipelines.wanted.len(), 1, "generation {generation}");
        assert_eq!(pipelines.wanted[&the_key()].shaders.len(), 2);
    }
    assert_eq!(
        *helper.started.lock().unwrap(),
        vec![FOR],
        "one helper queue"
    );
}

/// A helper's answer that comes after the renderer's generation changed lands in the new
/// generation's table (the only one the loop hands over), never in the old one, and the job
/// on its way is not asked again meanwhile; so does an answer that came before the switch and
/// waited in the inbox.
#[test]
fn a_helper_job_in_flight_across_a_rebuild_lands_in_the_new_table() {
    let (mut pipelines, helper) = pipelines();
    let mut old = Table::default();
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut old, 0, FOR);
    assert_eq!(helper.jobs().len(), 1);
    let mut new = Table::default();
    assert!(pipelines.follow(&mut new, 1, FOR).changed);
    assert_eq!(helper.jobs().len(), 1, "on its way: not asked again");
    helper.deliver(the_key(), Made::Blob(b"late".to_vec().into()));
    pipelines.follow(&mut new, 1, FOR);
    assert!(old.requested.is_empty(), "not the old table");
    assert_eq!(new.requested, vec![the_key()]);
    assert_eq!(new.blobs[&the_key()], b"late");
    new.built(the_key());
    pipelines.follow(&mut new, 1, FOR);
    assert!(pipelines.is_ready(&new, &the_draw()));

    // Lost again: the next table asks the queue; its answer waits in the inbox while the
    // generation changes once more.
    let mut lost = Table::default();
    pipelines.follow(&mut lost, 2, FOR);
    assert_eq!(helper.jobs().len(), 2);
    helper.deliver(the_key(), Made::Blob(b"waited".to_vec().into()));
    let mut last = Table::default();
    pipelines.follow(&mut last, 3, FOR);
    assert!(lost.requested.is_empty(), "not the table it was asked for");
    assert_eq!(last.requested, vec![the_key()]);
    assert_eq!(last.blobs[&the_key()], b"waited");
    assert_eq!(helper.jobs().len(), 2, "no job more");
    assert!(pipelines.making.is_empty() && pipelines.blobs.is_empty());
}

/// B4 (source A): a transient refusal of the helper (it failed across a device loss) is
/// neither told nor held against the shaders: the pipeline is asked for again, and a blob
/// that comes then goes to the table.
#[test]
fn a_transient_helper_failure_is_asked_again_and_not_refused() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(helper.jobs().len(), 1);
    helper.deliver(
        the_key(),
        Made::Rejected(Rejected::transient(Rejection::Driver, "across a loss")),
    );
    let followed = pipelines.follow(&mut table, 0, FOR);
    assert!(followed.refused.is_empty(), "{:?}", followed.refused);
    assert_eq!(helper.jobs().len(), 2, "asked for again");
    helper.deliver(the_key(), Made::Blob(b"blob".to_vec().into()));
    pipelines.follow(&mut table, 0, FOR);
    assert_eq!(table.requested, vec![the_key()]);
}

/// B4: the losses the helper's failures are read against count a device loss the app records
/// and each switch of the renderer's generation (not the first generation seen).
#[test]
fn a_loss_and_a_generation_switch_are_counted_for_the_helper() {
    let (mut pipelines, helper) = pipelines();
    let mut table = Table::default();
    pipelines.set_wanted([need(1)]);
    pipelines.follow(&mut table, 0, FOR);
    let inbox = helper.inbox.lock().unwrap().clone().expect("started");
    assert_eq!(inbox.losses(), 0);
    pipelines.device_lost();
    assert_eq!(inbox.losses(), 1);
    pipelines.follow(&mut table, 1, FOR);
    assert_eq!(inbox.losses(), 2);
    pipelines.follow(&mut table, 1, FOR);
    assert_eq!(inbox.losses(), 2, "the same generation");
}
