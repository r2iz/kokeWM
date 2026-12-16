// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the declared shader table against a checker of the tests' own (m7-plan 4.7's refusal
//! table, the shader states, the connection's store).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use koke_policy::contract::{
    self, DeclarationKind, DeclarationRefusal, DeclareShader, ShaderRejection,
};
use koke_policy::limits::{MAX_SHADER_BYTES, MAX_SHADERS};
use koke_policy::shader::ShaderKey as WireKey;
use sha2::{Digest as _, Sha256};

use super::{CheckQueue, DeclaredShaders, Drawn, Inbox, Told};
use crate::app::shaders::checker::{CheckJob, CheckResult, CheckSink as _, Submitted, Ticket};
use crate::app::shaders::child::words_bytes;
use crate::app::shaders::reason::{Rejected, Rejection};
use crate::app::shaders::recheck::{CheckedShader, Outcome};
use crate::app::shaders::source::{Sha256Key, ShaderKey, ShaderKind};
use crate::app::shaders::state::State;
use crate::app::shaders::testdata;
use koke_render::ValidatedSpirv;

/// The tests' checker: it keeps the jobs, and the test delivers their results.
#[derive(Default)]
struct Queue {
    jobs: Mutex<Vec<CheckJob>>,
    full: AtomicBool,
    forgotten: Mutex<Vec<u64>>,
    inbox: Mutex<Option<Arc<Inbox>>>,
    started: AtomicUsize,
}

struct Fake(Arc<Queue>);

impl CheckQueue for Fake {
    fn submit(&self, job: CheckJob) -> Submitted {
        if self.0.full.load(Ordering::SeqCst) {
            return Submitted::Budget;
        }
        self.0.jobs.lock().unwrap().push(job);
        Submitted::Queued
    }

    fn forget_before(&self, generation: u64) {
        self.0.forgotten.lock().unwrap().push(generation);
    }
}

fn table() -> (DeclaredShaders, Arc<Queue>) {
    let queue = Arc::new(Queue::default());
    let q = Arc::clone(&queue);
    let shaders = DeclaredShaders::new(Box::new(move |inbox| {
        *q.inbox.lock().unwrap() = Some(inbox);
        q.started.fetch_add(1, Ordering::SeqCst);
        Box::new(Fake(Arc::clone(&q)))
    }));
    (shaders, queue)
}

impl Queue {
    fn deliver(&self, ticket: Ticket, outcome: Outcome) {
        let inbox = self.inbox.lock().unwrap().clone().expect("started");
        inbox.deliver(CheckResult { ticket, outcome });
    }

    fn jobs(&self) -> Vec<Ticket> {
        self.jobs.lock().unwrap().iter().map(|j| j.ticket).collect()
    }
}

/// A shader of `words` and `kind`, its key right.
fn shader_of(words: &[u32], kind: contract::ShaderKind) -> DeclareShader {
    let spirv: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let key = WireKey::of(1, kind.wire_value(), &spirv, &Sha256Key);
    DeclareShader {
        key: key.as_bytes().to_vec(),
        abi: 1,
        kind: Ok(kind),
        spirv,
    }
}

/// The `n`th shader of a window plane (its words need not be SPIR-V: the wire's checks
/// alone see them here).
fn nth(n: u32) -> DeclareShader {
    shader_of(
        &[0x0723_0203, 0x0001_0600, n],
        contract::ShaderKind::WindowPlane,
    )
}

fn key_of(shader: &DeclareShader) -> ShaderKey {
    ShaderKey(shader.key.clone().try_into().unwrap())
}

fn ready() -> Outcome {
    let words = testdata::plain();
    let kind = ShaderKind::WindowPlane;
    let shader =
        ValidatedSpirv::new(words.clone().into(), kind.vertex(), kind.allowance(), true).unwrap();
    Outcome::Ready(CheckedShader {
        shader,
        output_sha256: Sha256::digest(words_bytes(&words)).into(),
    })
}

fn refused(reason: Rejection) -> Outcome {
    Outcome::Rejected(Rejected::new(reason, "why"))
}

fn refusal(told: Option<Told>) -> contract::RefusedDeclaration {
    match told {
        Some(Told::Refused(refused)) => refused,
        other => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn a_declared_shader_is_checked_once_and_known_while_it_is() {
    let (mut shaders, queue) = table();
    let shader = nth(1);
    let key = key_of(&shader);
    assert_eq!(shaders.declare(shader.clone()), None);
    assert_eq!(queue.jobs(), vec![Ticket { generation: 1, key }]);
    assert_eq!(shaders.state(&key), State::Checking);
    assert_eq!(shaders.kind(&key), Some(ShaderKind::WindowPlane));
    assert!(matches!(shaders.drawn_with(&key, None), Drawn::Fallback));
    assert_eq!(shaders.declare(shader), None, "known: nothing again");
    assert_eq!(queue.jobs().len(), 1, "checked once");
    queue.deliver(Ticket { generation: 1, key }, ready());
    assert!(
        shaders.follow().is_empty(),
        "a shader that passed tells nothing"
    );
    assert_eq!(shaders.state(&key), State::Ready);
    let Drawn::Shader(drawn) = shaders.drawn_with(&key, None) else {
        panic!("ready: its shader draws");
    };
    assert_eq!(drawn.shader.vertex(), koke_render::UserVertex::Plane);
}

#[test]
fn a_refused_check_is_told_with_its_key_and_a_resend_at_once() {
    let (mut shaders, queue) = table();
    let shader = nth(2);
    let key = key_of(&shader);
    shaders.declare(shader.clone());
    queue.deliver(Ticket { generation: 1, key }, refused(Rejection::Loop));
    let told = shaders.follow();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].key, shader.key, "the key the host sent");
    assert_eq!(told[0].reason, ShaderRejection::Loop);
    assert_eq!(told[0].log, "why");
    assert_eq!(shaders.state(&key), State::Rejected);
    assert_eq!(
        shaders.kind(&key),
        Some(ShaderKind::WindowPlane),
        "still known"
    );
    shaders.connection_ended();
    match shaders.declare(shader) {
        Some(Told::Rejected(again)) => assert_eq!(again, told[0]),
        other => panic!("the same refusal at once: {other:?}"),
    }
    assert_eq!(queue.jobs().len(), 1, "no second check");
}

#[test]
fn a_wrong_wire_form_is_refused_as_invalid_naming_its_key_and_not_remembered() {
    let (mut shaders, queue) = table();
    let mut wrong = nth(3);
    wrong.abi = 2;
    for _ in 0..2 {
        let refused = refusal(shaders.declare(wrong.clone()));
        assert_eq!(refused.kind, DeclarationKind::Shader);
        assert_eq!(refused.reason, Some(DeclarationRefusal::Invalid));
        assert_eq!(refused.shader, wrong.key);
    }
    assert_eq!(shaders.state(&key_of(&wrong)), State::Absent);
    assert_eq!(queue.started.load(Ordering::SeqCst), 0, "no checker for it");
}

#[test]
fn past_the_connections_count_a_shader_is_refused_for_the_budget_until_one_goes() {
    let (mut shaders, queue) = table();
    for n in 0..MAX_SHADERS as u32 {
        assert_eq!(shaders.declare(nth(n)), None, "{n}");
    }
    let over = nth(1000);
    let refused = refusal(shaders.declare(over.clone()));
    assert_eq!(refused.reason, Some(DeclarationRefusal::Budget));
    assert_eq!(refused.shader, over.key);
    assert_eq!(
        shaders.state(&key_of(&over)),
        State::Absent,
        "not remembered"
    );
    // A refused shader holds no words: the store has room again.
    let first = queue.jobs()[0];
    queue.deliver(first, refused_outcome());
    assert_eq!(shaders.follow().len(), 1);
    assert_eq!(shaders.declare(over), None, "sent again, it is taken");
}

fn refused_outcome() -> Outcome {
    refused(Rejection::Limit)
}

#[test]
fn past_the_connections_bytes_a_shader_is_refused_for_the_budget() {
    let (mut shaders, _queue) = table();
    let large = |n: u32| {
        let mut words = vec![0_u32; MAX_SHADER_BYTES / 4];
        words[0] = 0x0723_0203;
        words[1] = n;
        shader_of(&words, contract::ShaderKind::WindowMesh)
    };
    // 17 of 960 KiB fit in 16 MiB; the 18th does not.
    for n in 0..17 {
        assert_eq!(shaders.declare(large(n)), None, "{n}");
    }
    let refused = refusal(shaders.declare(large(17)));
    assert_eq!(refused.reason, Some(DeclarationRefusal::Budget));
}

#[test]
fn a_full_checker_queue_refuses_for_the_budget_and_forgets_the_key() {
    let (mut shaders, queue) = table();
    queue.full.store(true, Ordering::SeqCst);
    let shader = nth(4);
    let refused = refusal(shaders.declare(shader.clone()));
    assert_eq!(refused.reason, Some(DeclarationRefusal::Budget));
    assert_eq!(refused.shader, shader.key);
    assert_eq!(shaders.state(&key_of(&shader)), State::Absent);
    assert_eq!(shaders.kind(&key_of(&shader)), None);
    queue.full.store(false, Ordering::SeqCst);
    assert_eq!(shaders.declare(shader), None, "sent again, it is checked");
    assert_eq!(queue.jobs().len(), 1);
}

#[test]
fn a_connections_end_drops_its_pending_results() {
    let (mut shaders, queue) = table();
    let shader = nth(5);
    let key = key_of(&shader);
    shaders.declare(shader.clone());
    let old = queue.jobs()[0];
    shaders.connection_ended();
    assert_eq!(*queue.forgotten.lock().unwrap(), vec![2]);
    assert_eq!(
        shaders.state(&key),
        State::Absent,
        "the next connection's keys"
    );
    queue.deliver(old, refused(Rejection::Loop));
    assert!(shaders.follow().is_empty(), "dropped");
    // Declared again on the new connection: checked again, its own result taken.
    shaders.declare(shader);
    let new = queue.jobs()[1];
    assert_eq!(new.generation, 2);
    queue.deliver(new, ready());
    assert!(shaders.follow().is_empty());
    assert_eq!(shaders.state(&key), State::Ready);
}

#[test]
fn until_a_shader_is_ready_the_one_named_before_draws_or_the_fallback() {
    let (mut shaders, queue) = table();
    let (a, b) = (nth(6), nth(7));
    let (ka, kb) = (key_of(&a), key_of(&b));
    shaders.declare(a);
    queue.deliver(queue.jobs()[0], ready());
    shaders.follow();
    shaders.declare(b);
    assert!(matches!(
        shaders.drawn_with(&kb, Some(&ka)),
        Drawn::Shader(_)
    ));
    assert!(matches!(shaders.drawn_with(&kb, None), Drawn::Fallback));
    queue.deliver(queue.jobs()[1], refused(Rejection::Interface));
    shaders.follow();
    assert!(
        matches!(shaders.drawn_with(&kb, None), Drawn::Fallback),
        "refused: the fallback"
    );
    let unknown = ShaderKey([9; 32]);
    assert!(matches!(
        shaders.drawn_with(&unknown, None),
        Drawn::Fallback
    ));
}

#[test]
fn the_checker_starts_at_the_first_shader_to_check_and_its_wake_is_called() {
    let (mut shaders, queue) = table();
    let woken = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&woken);
    shaders.set_wake(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(queue.started.load(Ordering::SeqCst), 0);
    shaders.declare(nth(8));
    shaders.declare(nth(9));
    assert_eq!(queue.started.load(Ordering::SeqCst), 1, "once");
    queue.deliver(queue.jobs()[0], ready());
    assert_eq!(woken.load(Ordering::SeqCst), 1);
}

/// Freeze table 1.5: a remembered refusal's key sent again is answered at once with the same
/// `ShaderRejected`, on the connection that was told it as on a later one.
#[test]
fn a_refused_key_resent_on_the_same_connection_is_answered_at_once_with_the_same_refusal() {
    let (mut shaders, queue) = table();
    let shader = nth(10);
    let key = key_of(&shader);
    shaders.declare(shader.clone());
    queue.deliver(Ticket { generation: 1, key }, refused(Rejection::Limit));
    let told = shaders.follow();
    assert_eq!(told.len(), 1);
    match shaders.declare(shader.clone()) {
        Some(Told::Rejected(again)) => assert_eq!(again, told[0]),
        other => panic!("the same refusal at once: {other:?}"),
    }
    assert_eq!(queue.jobs().len(), 1, "no second check");
    // A key being checked or ready sent again is answered by nothing (its answer is coming,
    // or there is none).
    let ready_shader = nth(11);
    shaders.declare(ready_shader.clone());
    assert_eq!(shaders.declare(ready_shader.clone()), None, "being checked");
    queue.deliver(queue.jobs()[1], ready());
    assert!(shaders.follow().is_empty());
    assert_eq!(shaders.declare(ready_shader), None, "ready");
}

/// J-7222 as choice (d) settled it (freeze table 1.5 as written): a remembered refusal is
/// answered before the connection's store is counted, so a full connection resending it is
/// told the same `ShaderRejected`, not `BUDGET`.
#[test]
fn a_full_connection_resending_a_remembered_refusal_is_told_the_refusal() {
    let (mut shaders, queue) = table();
    let refused_shader = nth(2000);
    let key = key_of(&refused_shader);
    shaders.declare(refused_shader.clone());
    queue.deliver(Ticket { generation: 1, key }, refused(Rejection::Loop));
    let told = shaders.follow();
    shaders.connection_ended();
    for n in 0..MAX_SHADERS as u32 {
        assert_eq!(shaders.declare(nth(n)), None, "{n}");
    }
    match shaders.declare(refused_shader) {
        Some(Told::Rejected(again)) => assert_eq!(again, told[0]),
        other => panic!("the remembered refusal: {other:?}"),
    }
}

/// J-7273: a refusal of a ready shader's pipeline (the helper's verdict) reaches the host as
/// `ShaderRejected` with the key it sent, and what names the shader draws its fallback.
#[test]
fn a_pipeline_refusal_is_told_with_the_original_key_and_draws_the_fallback() {
    let (mut shaders, queue) = table();
    let shader = nth(2001);
    let key = key_of(&shader);
    shaders.declare(shader.clone());
    queue.deliver(Ticket { generation: 1, key }, ready());
    shaders.follow();
    let told = shaders
        .refuse_pipeline(key, Rejected::new(Rejection::CompileBudget, "too long"))
        .expect("told once");
    assert_eq!(told.key, shader.key);
    assert_eq!(told.reason, ShaderRejection::CompileBudget);
    assert!(matches!(shaders.drawn_with(&key, None), Drawn::Fallback));
    assert!(
        shaders
            .refuse_pipeline(key, Rejected::new(Rejection::Driver, "again"))
            .is_none(),
        "once"
    );
    match shaders.declare(shader) {
        Some(Told::Rejected(again)) => assert_eq!(again, told),
        other => panic!("the same refusal at once: {other:?}"),
    }
}

/// J-7227 (m7-plan 4.7 '写しの中の SPIR-V'): the copy's shaders are re-read (no R2S, their
/// words held to the copy's hash) on the checker; once ready the copy's effects draw them by
/// the original key, a later connection's declaration of the key is ready at once, and the
/// copy keeps them. A key the copy lacks draws the fallback.
#[test]
fn the_copys_shaders_are_reread_then_drawn_by_their_original_key() {
    use crate::app::shaders::copy::ShaderCopy;
    use crate::app::shaders::protocol::Mode;
    let (mut shaders, queue) = table();
    let declared = nth(3000);
    let key = key_of(&declared);
    let Outcome::Ready(checked) = ready() else {
        unreachable!()
    };
    let copy = ShaderCopy {
        key,
        abi: 1,
        kind: ShaderKind::WindowPlane,
        words: checked.shader.words().into(),
        words_sha256: checked.output_sha256,
    };
    shaders.reread_copies(std::slice::from_ref(&copy));
    let jobs = queue.jobs.lock().unwrap().clone();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].mode, Mode::Reread);
    assert_eq!(jobs[0].expected, Some(copy.words_sha256));
    assert!(
        shaders.drawn(&key, None).is_none(),
        "until its re-read is ready"
    );
    assert!(!shaders.is_empty(), "the copy holds a shader");
    queue.deliver(jobs[0].ticket, ready());
    assert!(shaders.follow().is_empty());
    assert!(shaders.take_readied());
    let drawn = shaders.drawn(&key, None).expect("the copy's shader draws");
    assert_eq!(drawn.kind, ShaderKind::WindowPlane);
    assert_eq!(drawn.shader.output_sha256, copy.words_sha256);
    assert_eq!(shaders.copies(), vec![copy.clone()]);
    // A connection's end does not forget the copy's shaders.
    shaders.connection_ended();
    assert!(shaders.drawn(&key, None).is_some());
    assert_eq!(shaders.declare(declared), None, "ready at once");
    assert_eq!(shaders.state(&key), State::Ready);
    assert_eq!(queue.jobs().len(), 1, "no second check");
    assert!(shaders.drawn(&ShaderKey([0xee; 32]), None).is_none());
}

/// J-7335 (CP-M7-5): a shader a host declared and the session checked, handed as one of the
/// copy's after the host's connection ended (the copy's default tier names it once the host is
/// given up), draws for the copy's effects at once, as a restart's re-read would make it draw;
/// no re-read is asked (the session holds its checked words).
#[test]
fn a_dead_hosts_shader_the_copy_holds_draws_for_the_copy_without_a_reread() {
    let (mut shaders, queue) = table();
    let declared = nth(3300);
    let key = key_of(&declared);
    assert_eq!(shaders.declare(declared), None);
    queue.deliver(queue.jobs()[0], ready());
    assert!(shaders.follow().is_empty());
    let copies = shaders.copies();
    assert_eq!(copies.len(), 1);
    shaders.connection_ended();
    assert!(
        shaders.drawn(&key, None).is_none(),
        "the dead host's: nothing draws by it"
    );
    shaders.reread_copies(&copies);
    let drawn = shaders
        .drawn(&key, None)
        .expect("the copy's effects draw it");
    assert_eq!(drawn.shader.output_sha256, copies[0].words_sha256);
    assert_eq!(queue.jobs().len(), 1, "no re-read");
}

/// J-7273 for the copy's shaders: a copy's shader no host declares, refused at pipeline time
/// (the helper's verdict), draws its fallback from then on, leaves the copy, tells no host,
/// and is remembered by its rule (else every loop wants it and asks the helper again).
#[test]
fn a_copys_shader_refused_at_pipeline_time_draws_the_fallback_and_is_not_wanted_again() {
    use crate::app::shaders::copy::ShaderCopy;
    let (mut shaders, queue) = table();
    let declared = nth(3200);
    let key = key_of(&declared);
    let Outcome::Ready(checked) = ready() else {
        unreachable!()
    };
    let copy = ShaderCopy {
        key,
        abi: 1,
        kind: ShaderKind::WindowPlane,
        words: checked.shader.words().into(),
        words_sha256: checked.output_sha256,
    };
    shaders.reread_copies(std::slice::from_ref(&copy));
    let ticket = queue.jobs()[0];
    queue.deliver(ticket, ready());
    shaders.follow();
    assert!(shaders.drawn(&key, None).is_some());
    assert!(
        shaders
            .refuse_pipeline(key, Rejected::new(Rejection::Driver, "the helper died"))
            .is_none(),
        "no host declared it: none is told"
    );
    assert!(shaders.drawn(&key, None).is_none(), "the fallback");
    assert!(shaders.copies().is_empty(), "the copy does not keep it");
    match shaders.declare(declared) {
        Some(Told::Rejected(again)) => assert_eq!(again.reason, ShaderRejection::Driver),
        other => panic!("the remembered refusal: {other:?}"),
    }
}

/// J-7227: the copy keeps the ready shaders the declarations name after the host's
/// connection ended (a write due then, or the freeze at a give-up, writes the host's last
/// tiers, which still name them); no host's key draws for the next connection.
#[test]
fn the_copy_keeps_a_connections_ready_shaders_after_its_end() {
    let (mut shaders, queue) = table();
    let shader = nth(3300);
    let key = key_of(&shader);
    shaders.declare(shader);
    queue.deliver(Ticket { generation: 1, key }, ready());
    shaders.follow();
    assert_eq!(shaders.copies().len(), 1);
    shaders.connection_ended();
    let kept: Vec<ShaderKey> = shaders.copies().iter().map(|c| c.key).collect();
    assert_eq!(kept, vec![key], "still kept for the copy");
    assert!(
        shaders.drawn(&key, None).is_none(),
        "nothing leaks to drawing"
    );
}

/// CP-M7-R (J-7868): a refused pipeline of a key only an ended connection declared, which an
/// effect under way may still draw (`DeclaredShaders::ready` with `started`), is told to no
/// host, and that effect draws its fallback from then on.
#[test]
fn a_pipeline_refusal_of_an_ended_connections_key_is_told_to_no_host() {
    let (mut shaders, queue) = table();
    let shader = nth(3400);
    let key = key_of(&shader);
    shaders.declare(shader);
    queue.deliver(Ticket { generation: 1, key }, ready());
    shaders.follow();
    shaders.connection_ended();
    assert!(
        shaders.ready(&key, true).is_some(),
        "an effect under way still draws it"
    );
    assert!(
        shaders
            .refuse_pipeline(key, Rejected::new(Rejection::Driver, "the helper died"))
            .is_none(),
        "no host declares it: none told"
    );
    assert!(
        shaders.ready(&key, true).is_none(),
        "its fallback from now on"
    );
}

/// G5 (freeze table 1.5's last row): a key the trial records quarantined is refused
/// `QUARANTINED` at once, without a check, and again on a resend; the effects naming it are
/// taken (its kind is known) but draw their fallback; its release (`kokectl effects reset`)
/// checks the words it was declared with, and once ready it draws.
#[test]
fn a_quarantined_key_is_refused_at_once_until_its_release() {
    let (mut shaders, queue) = table();
    let shader = nth(4000);
    let key = key_of(&shader);
    assert!(
        shaders.follow_quarantine([key]).told.is_empty(),
        "not declared yet: nothing to tell"
    );
    let Some(Told::Rejected(told)) = shaders.declare(shader.clone()) else {
        panic!("refused at once");
    };
    assert_eq!(told.reason, ShaderRejection::Quarantined);
    assert_eq!(told.key, key.0.to_vec());
    assert!(queue.jobs().is_empty(), "no check");
    assert_eq!(shaders.kind(&key), Some(ShaderKind::WindowPlane));
    assert!(shaders.drawn(&key, None).is_none());
    assert_eq!(
        shaders.declare(shader),
        Some(Told::Rejected(told)),
        "a resend is told again"
    );
    let released = shaders.follow_quarantine([]);
    assert!(released.released);
    assert!(released.told.is_empty());
    assert_eq!(queue.jobs().len(), 1, "checked once released");
    queue.deliver(queue.jobs()[0], ready());
    assert!(shaders.follow().is_empty());
    assert!(shaders.drawn(&key, None).is_some(), "it draws again");
}

/// A device loss during its trial quarantines a ready key: the host is told `QUARANTINED`
/// once, what names it draws its fallback and the copy keeps it no more; its release brings it
/// back at once (its checked words are the session's still).
#[test]
fn a_ready_key_quarantined_is_told_once_and_drawn_no_more_until_its_release() {
    let (mut shaders, queue) = table();
    let shader = nth(4001);
    let key = key_of(&shader);
    assert_eq!(shaders.declare(shader.clone()), None);
    queue.deliver(queue.jobs()[0], ready());
    assert!(shaders.follow().is_empty());
    assert!(shaders.drawn(&key, None).is_some());
    let change = shaders.follow_quarantine([key]);
    assert!(!change.released);
    assert_eq!(change.told.len(), 1);
    assert_eq!(change.told[0].reason, ShaderRejection::Quarantined);
    assert!(shaders.drawn(&key, None).is_none());
    assert!(shaders.copies().is_empty(), "the copy keeps it no more");
    assert!(
        shaders.follow_quarantine([key]).told.is_empty(),
        "told once"
    );
    assert_eq!(
        shaders.declare(shader),
        Some(Told::Rejected(change.told[0].clone()))
    );
    assert!(shaders.follow_quarantine([]).released);
    assert!(shaders.drawn(&key, None).is_some(), "ready again at once");
    assert_eq!(queue.jobs().len(), 1, "no second check");
    assert_eq!(shaders.copies().len(), 1);
}

/// The copy's shaders obey the quarantine (m7-plan 4.7: the same original key): a quarantined
/// one is not re-read, and one re-read already draws its fallback while it is quarantined.
#[test]
fn the_copys_shaders_obey_the_quarantine() {
    use crate::app::shaders::copy::ShaderCopy;
    let (mut shaders, queue) = table();
    let copy_of = |n: u32| {
        let Outcome::Ready(checked) = ready() else {
            unreachable!()
        };
        ShaderCopy {
            key: key_of(&nth(n)),
            abi: 1,
            kind: ShaderKind::WindowPlane,
            words: checked.shader.words().into(),
            words_sha256: checked.output_sha256,
        }
    };
    let (first, second) = (copy_of(4002), copy_of(4003));
    shaders.reread_copies(std::slice::from_ref(&first));
    queue.deliver(queue.jobs()[0], ready());
    assert!(shaders.follow().is_empty());
    assert!(shaders.drawn(&first.key, None).is_some());
    let change = shaders.follow_quarantine([first.key, second.key]);
    assert!(
        change.told.is_empty(),
        "no host declared them: none is told"
    );
    assert!(shaders.drawn(&first.key, None).is_none());
    shaders.reread_copies(std::slice::from_ref(&second));
    assert_eq!(queue.jobs().len(), 1, "a quarantined copy is not re-read");
    assert!(shaders.follow_quarantine([]).released);
    assert!(shaders.drawn(&first.key, None).is_some());
}

/// A copy's shader the start found quarantined (not re-read then) is re-read once released
/// (`kokectl effects reset` with no host to declare it again: the quarantine holds until the
/// reset, m7-plan 4.7), and draws once ready.
#[test]
fn a_copys_shader_quarantined_at_the_start_is_reread_once_released() {
    use crate::app::shaders::copy::ShaderCopy;
    let (mut shaders, queue) = table();
    let Outcome::Ready(checked) = ready() else {
        unreachable!()
    };
    let copy = ShaderCopy {
        key: key_of(&nth(4004)),
        abi: 1,
        kind: ShaderKind::WindowPlane,
        words: checked.shader.words().into(),
        words_sha256: checked.output_sha256,
    };
    assert!(shaders.follow_quarantine([copy.key]).told.is_empty());
    shaders.reread_copies(std::slice::from_ref(&copy));
    assert!(queue.jobs().is_empty(), "not re-read while quarantined");
    assert!(shaders.follow_quarantine([]).released);
    assert_eq!(queue.jobs().len(), 1, "re-read once released");
    queue.deliver(queue.jobs()[0], ready());
    assert!(shaders.follow().is_empty());
    assert!(shaders.drawn(&copy.key, None).is_some(), "it draws again");
    assert_eq!(shaders.copies().len(), 1, "the copy keeps it again");
}

/// What `kokectl effects status` reads of the table (J-7231): each key the connection or the
/// copy holds, checking, ready (with the pipeline its frames look up), refused with its reason,
/// or quarantined.
#[test]
fn the_readout_tells_each_keys_state() {
    use super::Readout;
    let (mut shaders, queue) = table();
    let (checking, ready_one, refused_one, quarantined) =
        (nth(4010), nth(4011), nth(4012), nth(4013));
    for shader in [&checking, &ready_one, &refused_one] {
        assert_eq!(shaders.declare(shader.clone()), None);
    }
    let jobs = queue.jobs();
    queue.deliver(jobs[1], ready());
    queue.deliver(jobs[2], refused(Rejection::Loop));
    assert_eq!(shaders.follow().len(), 1);
    shaders.follow_quarantine([key_of(&quarantined)]);
    assert!(shaders.declare(quarantined.clone()).is_some());
    let mut rows = shaders.readout();
    rows.sort_by_key(|row| row.key);
    let mut expected = vec![
        (key_of(&checking), Readout::Checking),
        (
            key_of(&ready_one),
            Readout::Ready(koke_render::UserDrawKey {
                shader: Sha256::digest(words_bytes(&testdata::plain())).into(),
                vertex: koke_render::UserVertex::Plane,
            }),
        ),
        (
            key_of(&refused_one),
            Readout::Rejected(ShaderRejection::Loop),
        ),
        (key_of(&quarantined), Readout::Quarantined),
    ];
    expected.sort_by_key(|(key, _)| *key);
    let rows: Vec<_> = rows.into_iter().map(|row| (row.key, row.state)).collect();
    assert_eq!(rows, expected);
}

/// G6 (CX3-4): a copy's UI fill shader is re-read as an effect's is, and once
/// ready a copied UI's shader fill draws it by its original key.
#[test]
fn a_copys_ui_fill_shader_is_reread_and_drawn_by_its_original_key() {
    use crate::app::shaders::copy::ShaderCopy;
    let (mut shaders, queue) = table();
    let key = key_of(&nth(3001));
    let Outcome::Ready(checked) = ready() else {
        unreachable!()
    };
    let copy = ShaderCopy {
        key,
        abi: 1,
        kind: ShaderKind::UiFill,
        words: checked.shader.words().into(),
        words_sha256: checked.output_sha256,
    };
    shaders.reread_copies(std::slice::from_ref(&copy));
    let jobs = queue.jobs.lock().unwrap().clone();
    assert_eq!(jobs.len(), 1, "re-read");
    queue.deliver(jobs[0].ticket, ready());
    shaders.follow();
    let drawn = shaders
        .drawn(&key, None)
        .expect("the copy's fill shader draws");
    assert_eq!(drawn.kind, ShaderKind::UiFill);
}

/// The copy's shader of `key`, its words the test data's plain shader.
fn copy_of(key: ShaderKey) -> crate::app::shaders::copy::ShaderCopy {
    let Outcome::Ready(checked) = ready() else {
        unreachable!()
    };
    crate::app::shaders::copy::ShaderCopy {
        key,
        abi: 1,
        kind: ShaderKind::WindowPlane,
        words: checked.shader.words().into(),
        words_sha256: checked.output_sha256,
    }
}

/// Hot reload: each generation declares one new shader, which becomes ready; the connection's
/// store refuses for the budget past its 64, so the host reconnects then (the test's way to
/// drop keys).
fn hot_reload(shaders: &mut DeclaredShaders, queue: &Queue, first: u32, generations: u32) {
    for n in first..first + generations {
        let shader = nth(n);
        if let Some(Told::Refused(refused)) = shaders.declare(shader.clone()) {
            assert_eq!(refused.reason, Some(DeclarationRefusal::Budget), "{n}");
            shaders.connection_ended();
            assert_eq!(shaders.declare(shader.clone()), None, "{n}");
        }
        let ticket = *queue.jobs().last().expect("a check");
        assert_eq!(ticket.key, key_of(&shader));
        queue.deliver(ticket, ready());
        assert!(shaders.follow().is_empty());
    }
}

/// CP-M7-5 (J-7315, J-7189): the copy's shader keeps drawing for the copy's effects, and stays
/// in the copy and the readout, however many shaders later connections make ready (the
/// session's cache drops its oldest entries the connection does not declare, and a copy's
/// shader is one of them).
#[test]
fn a_copys_shader_outlives_the_sessions_cache_bound() {
    let (mut shaders, queue) = table();
    let key = ShaderKey([0xc0; 32]);
    let copy = copy_of(key);
    shaders.reread_copies(std::slice::from_ref(&copy));
    queue.deliver(queue.jobs()[0], ready());
    shaders.follow();
    assert!(shaders.drawn(&key, None).is_some());
    hot_reload(
        &mut shaders,
        &queue,
        50_000,
        crate::app::shaders::state::MAX_CHECKED as u32 + 8,
    );
    assert!(
        shaders.drawn(&key, None).is_some(),
        "the copy's shader still draws"
    );
    assert!(
        shaders.copies().iter().any(|c| c.key == key),
        "the copy still keeps it"
    );
    let row = shaders.readout().into_iter().find(|r| r.key == key);
    assert!(
        matches!(row.map(|r| r.state), Some(super::Readout::Ready(_))),
        "kokectl reads it ready"
    );
}

/// CP-M7-5 (J-7315, J-7316): a policy that declares and drops keys in a loop (hot reload with
/// reconnects, half its shaders refused, some by the child's own failure) leaves the table
/// bounded: the session's caches within their bounds, the connection within its store, the
/// ended connections' keys within the cache, nothing held back and no result left waiting.
#[test]
fn the_table_stays_bounded_under_a_hot_reload_loop() {
    use crate::app::shaders::state::{MAX_CHECKED, MAX_REFUSED};
    let (mut shaders, queue) = table();
    for n in 0..3_000_u32 {
        let shader = nth(60_000 + n);
        if let Some(Told::Refused(_)) = shaders.declare(shader.clone()) {
            shaders.connection_ended();
            assert_eq!(shaders.declare(shader.clone()), None, "{n}");
        }
        let ticket = *queue.jobs().last().expect("a check");
        let outcome = match n % 4 {
            0 | 1 => ready(),
            2 => refused(Rejection::Loop),
            _ => Outcome::Rejected(Rejected::transient(Rejection::UnrollBudget, "late")),
        };
        queue.deliver(ticket, outcome);
        shaders.follow();
        if n % 97 == 0 {
            shaders.connection_ended();
        }
    }
    let sizes = shaders.sizes();
    assert!(sizes.checked <= MAX_CHECKED, "{sizes:?}");
    assert!(sizes.refused <= MAX_REFUSED, "{sizes:?}");
    assert!(sizes.ended <= MAX_CHECKED, "{sizes:?}");
    assert_eq!(sizes.declared, sizes.connection, "{sizes:?}");
    assert!(sizes.connection <= 2 * MAX_SHADERS, "{sizes:?}");
    assert_eq!(sizes.held_back, 0, "{sizes:?}");
    assert_eq!(sizes.waiting, 0, "{sizes:?}");
}

/// CP-M7-5: the copy holds up to 128 shaders (both tiers' 64) but the checker's queue takes
/// 64 at a time: those it did not take at the start are re-read once it has room (after the
/// next results), not dropped for the session (and from the copy at its next write).
#[test]
fn the_copys_shaders_the_queue_did_not_take_are_reread_once_it_has_room() {
    let (mut shaders, queue) = table();
    let first = copy_of(ShaderKey([0xd0; 32]));
    let later = copy_of(ShaderKey([0xd1; 32]));
    shaders.reread_copies(std::slice::from_ref(&first));
    queue.full.store(true, Ordering::SeqCst);
    shaders.reread_copies(std::slice::from_ref(&later));
    assert_eq!(queue.jobs().len(), 1, "the queue took the first alone");
    queue.full.store(false, Ordering::SeqCst);
    queue.deliver(queue.jobs()[0], ready());
    shaders.follow();
    let keys: Vec<ShaderKey> = queue.jobs().iter().map(|t| t.key).collect();
    assert_eq!(keys, vec![first.key, later.key], "re-read once it had room");
    queue.deliver(queue.jobs()[1], ready());
    shaders.follow();
    assert!(shaders.drawn(&later.key, None).is_some());
    let mut copied: Vec<ShaderKey> = shaders.copies().iter().map(|c| c.key).collect();
    copied.sort();
    assert_eq!(copied, vec![first.key, later.key]);
}

/// CP-M7-5 (J-7316 for the copy): a copy's re-read that the checking child failed on its own
/// (its deadline: a loaded start, a stopped child) is not remembered for the session: it is
/// re-read at the next connection's change, and once ready draws and stays in the copy. A
/// refusal of the words themselves is kept as before.
#[test]
fn a_copys_reread_the_child_failed_on_its_own_is_tried_again_at_the_next_connection() {
    let (mut shaders, queue) = table();
    let late = copy_of(ShaderKey([0xe0; 32]));
    let refused_copy = copy_of(ShaderKey([0xe1; 32]));
    shaders.reread_copies(&[late.clone(), refused_copy.clone()]);
    let jobs = queue.jobs();
    queue.deliver(
        jobs[0],
        Outcome::Rejected(Rejected::transient(Rejection::UnrollBudget, "late")),
    );
    queue.deliver(jobs[1], refused(Rejection::Loop));
    shaders.follow();
    assert!(
        shaders.drawn(&late.key, None).is_none(),
        "its fallback for now"
    );
    assert_eq!(queue.jobs().len(), 2, "not at once");
    shaders.connection_ended();
    let jobs = queue.jobs();
    assert_eq!(jobs.len(), 3, "re-read at the connection's change");
    assert_eq!(jobs[2].key, late.key);
    queue.deliver(jobs[2], ready());
    shaders.follow();
    assert!(shaders.drawn(&late.key, None).is_some());
    let copied: Vec<ShaderKey> = shaders.copies().iter().map(|c| c.key).collect();
    assert_eq!(copied, vec![late.key], "the refused one is not kept");
    shaders.connection_ended();
    assert_eq!(queue.jobs().len(), 3, "a refusal is not re-read");
}

/// CX17-5: a key released from the quarantine (`kokectl effects reset`) while the checker's
/// queue is full stays declared and waits for room: once the queue takes it, it is checked,
/// and once ready it draws. Nothing is told meanwhile (no `BUDGET` later).
#[test]
fn a_released_key_the_full_queue_did_not_take_is_checked_once_it_has_room() {
    let (mut shaders, queue) = table();
    let other = nth(4100);
    assert_eq!(shaders.declare(other), None);
    let shader = nth(4101);
    let key = key_of(&shader);
    shaders.follow_quarantine([key]);
    assert!(matches!(shaders.declare(shader), Some(Told::Rejected(_))));
    queue.full.store(true, Ordering::SeqCst);
    let released = shaders.follow_quarantine([]);
    assert!(released.told.is_empty(), "{:?}", released.told);
    assert_eq!(
        shaders.kind(&key),
        Some(ShaderKind::WindowPlane),
        "still declared"
    );
    assert_eq!(shaders.state(&key), State::Checking);
    queue.full.store(false, Ordering::SeqCst);
    queue.deliver(queue.jobs()[0], ready());
    assert!(shaders.follow().is_empty());
    let jobs = queue.jobs();
    assert_eq!(jobs.len(), 2, "taken once the queue had room");
    assert_eq!(jobs[1].key, key);
    queue.deliver(jobs[1], ready());
    assert!(shaders.follow().is_empty());
    assert!(shaders.drawn(&key, None).is_some(), "it draws");
}

/// CX17-5: a connection's end drops the released keys still waiting for the queue (the next
/// connection declares its own).
#[test]
fn a_connections_end_drops_the_released_keys_waiting_for_the_queue() {
    let (mut shaders, queue) = table();
    let other = nth(4110);
    assert_eq!(shaders.declare(other), None);
    let shader = nth(4111);
    let key = key_of(&shader);
    shaders.follow_quarantine([key]);
    shaders.declare(shader.clone());
    queue.full.store(true, Ordering::SeqCst);
    shaders.follow_quarantine([]);
    shaders.connection_ended();
    queue.full.store(false, Ordering::SeqCst);
    queue.deliver(queue.jobs()[0], ready());
    shaders.follow();
    assert!(
        queue.jobs().iter().all(|t| t.key != key),
        "the old connection's key is not checked"
    );
    assert_eq!(shaders.state(&key), State::Absent);
    assert_eq!(shaders.sizes().held_back, 0);
    assert_eq!(
        shaders.declare(shader),
        None,
        "the next connection's is taken"
    );
    assert_eq!(queue.jobs().last().unwrap().key, key);
}

/// CP-M7-5 verify (J-7493's follow-up): a copy's shader the connection also declares (the
/// usual start: the copy is re-read, then the host declares the same keys) whose pipeline is
/// refused on the connection is refused for the copy too: the copy does not keep it, and once
/// the connection is gone the copy's effects do not draw it (nor ask the helper again).
#[test]
fn a_copys_shader_refused_at_pipeline_time_on_the_connection_leaves_the_copy() {
    let (mut shaders, queue) = table();
    let shader = nth(4200);
    let key = key_of(&shader);
    shaders.reread_copies(std::slice::from_ref(&copy_of(key)));
    queue.deliver(queue.jobs()[0], ready());
    shaders.follow();
    assert_eq!(shaders.declare(shader), None);
    assert_eq!(
        shaders.state(&key),
        State::Ready,
        "ready from the copy's re-read"
    );
    assert!(
        shaders
            .refuse_pipeline(key, Rejected::new(Rejection::Driver, "the helper died"))
            .is_some(),
        "told on the connection"
    );
    assert!(
        shaders.copies().iter().all(|c| c.key != key),
        "the copy does not keep a refused shader"
    );
    shaders.connection_ended();
    assert!(shaders.drawn(&key, None).is_none(), "its fallback");
    assert!(shaders.copies().iter().all(|c| c.key != key));
    assert!(
        shaders
            .readout()
            .iter()
            .all(|r| r.key != key || !matches!(r.state, super::Readout::Ready(_))),
        "kokectl does not read it ready"
    );
}

/// CP-M7-5 verify: a copy's shader waiting for room in the checker's queue that is
/// quarantined meanwhile is not re-read while quarantined (module documentation); it is
/// re-read once released.
#[test]
fn a_waiting_copys_shader_quarantined_meanwhile_is_reread_only_once_released() {
    let (mut shaders, queue) = table();
    let first = copy_of(ShaderKey([0xf0; 32]));
    let later = copy_of(ShaderKey([0xf1; 32]));
    shaders.reread_copies(std::slice::from_ref(&first));
    queue.full.store(true, Ordering::SeqCst);
    shaders.reread_copies(std::slice::from_ref(&later));
    shaders.follow_quarantine([later.key]);
    queue.full.store(false, Ordering::SeqCst);
    queue.deliver(queue.jobs()[0], ready());
    shaders.follow();
    assert_eq!(queue.jobs().len(), 1, "not re-read while quarantined");
    shaders.follow_quarantine([]);
    let jobs = queue.jobs();
    assert_eq!(jobs.len(), 2, "re-read once released");
    assert_eq!(jobs[1].key, later.key);
    queue.deliver(jobs[1], ready());
    shaders.follow();
    assert!(shaders.drawn(&later.key, None).is_some());
}

// --- The final freeze's A1 (CX17-1, J-7499) and A2 (J-7498, AU-2). ---

/// A1: the keys a connection knows (being checked, ready, refused, quarantined) are at most
/// 1,024; a new key past them is refused for the budget and changes nothing, a known one is
/// answered as before, and the next connection counts afresh.
#[test]
fn a_connection_knows_at_most_1024_shader_keys_its_refused_ones_included() {
    use super::MAX_KNOWN_SHADERS;
    let (mut shaders, queue) = table();
    for n in 0..MAX_KNOWN_SHADERS as u32 {
        assert_eq!(shaders.declare(nth(n)), None, "{n}");
        let ticket = *queue.jobs().last().expect("a check");
        queue.deliver(ticket, refused(Rejection::Loop));
        assert_eq!(shaders.follow().len(), 1, "{n}");
    }
    let before = shaders.sizes();
    let over = nth(MAX_KNOWN_SHADERS as u32);
    let refused = refusal(shaders.declare(over.clone()));
    assert_eq!(refused.kind, DeclarationKind::Shader);
    assert_eq!(refused.reason, Some(DeclarationRefusal::Budget));
    assert_eq!(refused.shader, over.key);
    assert_eq!(shaders.state(&key_of(&over)), State::Absent);
    assert_eq!(queue.jobs().len(), MAX_KNOWN_SHADERS, "not checked");
    assert_eq!(shaders.sizes(), before, "nothing changed");
    match shaders.declare(nth(7)) {
        Some(Told::Rejected(again)) => assert_eq!(again.reason, ShaderRejection::Loop),
        other => panic!("a known key is answered as before: {other:?}"),
    }
    assert!(shaders.sizes().connection <= MAX_KNOWN_SHADERS);
    shaders.connection_ended();
    assert_eq!(shaders.declare(over), None, "a fresh count");
    assert_eq!(queue.jobs().len(), MAX_KNOWN_SHADERS + 1);
}

/// A1: a key the session refused before, or one the trial records quarantined, is a new key
/// for a connection at its bound too: refused for the budget, nothing remembered.
#[test]
fn past_the_known_keys_a_remembered_or_quarantined_key_is_refused_for_the_budget() {
    use super::MAX_KNOWN_SHADERS;
    let (mut shaders, queue) = table();
    let remembered = nth(90_000);
    shaders.declare(remembered.clone());
    queue.deliver(queue.jobs()[0], refused(Rejection::Loop));
    shaders.follow();
    let quarantined = nth(90_001);
    shaders.follow_quarantine([key_of(&quarantined)]);
    shaders.connection_ended();
    for n in 0..MAX_KNOWN_SHADERS as u32 {
        shaders.declare(nth(n));
        let ticket = *queue.jobs().last().expect("a check");
        queue.deliver(ticket, refused(Rejection::Limit));
        shaders.follow();
    }
    for shader in [remembered, quarantined] {
        let refused = refusal(shaders.declare(shader.clone()));
        assert_eq!(refused.reason, Some(DeclarationRefusal::Budget));
        assert_eq!(shaders.kind(&key_of(&shader)), None, "not remembered");
    }
}

/// A2: `ResetDeclarations` (`forget_unnamed`) forgets the connection's keys the declarations
/// do not name, but those being checked; the session's knowledge stays: a key it checked is
/// ready at once when declared again, one it refused (a tool limit among them: J-7188) is
/// refused at once, a quarantined one is `QUARANTINED` at once. The copy no longer takes the
/// forgotten keys from the connection.
#[test]
fn a_reset_forgets_the_keys_no_declaration_names_but_those_being_checked() {
    let (mut shaders, queue) = table();
    let [named, unnamed, checking, looped, tool, quarantined] =
        [1, 2, 3, 4, 5, 6].map(|n| nth(70_000 + n));
    for shader in [&named, &unnamed, &checking, &looped, &tool] {
        assert_eq!(shaders.declare(shader.clone()), None);
    }
    let jobs = queue.jobs();
    queue.deliver(jobs[0], ready());
    queue.deliver(jobs[1], ready());
    queue.deliver(jobs[3], refused(Rejection::Loop));
    queue.deliver(jobs[4], refused(Rejection::UnrollBudget));
    assert_eq!(shaders.follow().len(), 2);
    shaders.follow_quarantine([key_of(&quarantined)]);
    assert!(matches!(
        shaders.declare(quarantined.clone()),
        Some(Told::Rejected(_))
    ));
    // The reset of the generation that declared them keeps them (J-7949); the next forgets.
    shaders.forget_unnamed(&std::collections::HashSet::new());
    shaders.forget_unnamed(&[key_of(&named)].into_iter().collect());
    assert_eq!(shaders.state(&key_of(&named)), State::Ready);
    assert_eq!(shaders.state(&key_of(&checking)), State::Checking);
    assert_eq!(
        shaders.kind(&key_of(&checking)),
        Some(ShaderKind::WindowPlane)
    );
    for gone in [&unnamed, &looped, &tool, &quarantined] {
        assert_eq!(shaders.state(&key_of(gone)), State::Absent);
        assert_eq!(shaders.kind(&key_of(gone)), None);
    }
    let copied: Vec<ShaderKey> = shaders.copies().iter().map(|c| c.key).collect();
    assert_eq!(
        copied,
        vec![key_of(&named)],
        "the copy's from the connection"
    );
    let checks = queue.jobs().len();
    assert_eq!(shaders.declare(unnamed.clone()), None);
    assert_eq!(shaders.state(&key_of(&unnamed)), State::Ready, "at once");
    for (gone, reason) in [
        (&looped, ShaderRejection::Loop),
        (&tool, ShaderRejection::UnrollBudget),
        (&quarantined, ShaderRejection::Quarantined),
    ] {
        match shaders.declare(gone.clone()) {
            Some(Told::Rejected(again)) => assert_eq!(again.reason, reason),
            other => panic!("refused at once: {other:?}"),
        }
    }
    assert_eq!(queue.jobs().len(), checks, "no check again");
}

/// A2's L1: a hot reload of 70 saves, each declaring one new version of a shader and naming
/// only it, never meets the connection's 64.
#[test]
fn seventy_saves_each_naming_one_new_version_never_meet_the_budget() {
    let (mut shaders, queue) = table();
    for n in 0..70 {
        let shader = nth(80_000 + n);
        assert_eq!(shaders.declare(shader.clone()), None, "save {n}");
        let ticket = *queue.jobs().last().expect("a check");
        queue.deliver(ticket, ready());
        shaders.follow();
        shaders.forget_unnamed(&[key_of(&shader)].into_iter().collect());
    }
    assert_eq!(shaders.sizes().connection, 1);
}

// --- The verification of A1 and A2 (SHADER-v): the bounds under resets, and keys forgotten
// --- while quarantined, checked or waiting for room.

/// A1 with A2: resets between rounds of 1,024 refused keys keep every map of the table bounded
/// (the connection's, the state model's, the session's refusals).
#[test]
fn rounds_of_refused_keys_between_resets_keep_the_table_bounded() {
    use super::MAX_KNOWN_SHADERS;
    use crate::app::shaders::state::MAX_REFUSED;
    let (mut shaders, queue) = table();
    for round in 0..3u32 {
        for n in 0..MAX_KNOWN_SHADERS as u32 {
            assert_eq!(shaders.declare(nth(100_000 * (round + 1) + n)), None);
            let ticket = *queue.jobs().last().expect("a check");
            queue.deliver(ticket, refused(Rejection::Loop));
            assert_eq!(shaders.follow().len(), 1);
        }
        let over = refusal(shaders.declare(nth(100_000 * (round + 1) + 99_999)));
        assert_eq!(over.reason, Some(DeclarationRefusal::Budget));
        // The round's own reset keeps them (J-7949); the next, after no declaration, forgets.
        shaders.forget_unnamed(&std::collections::HashSet::new());
        assert_eq!(shaders.sizes().connection, MAX_KNOWN_SHADERS);
        shaders.forget_unnamed(&std::collections::HashSet::new());
        let sizes = shaders.sizes();
        assert_eq!((sizes.connection, sizes.declared), (0, 0), "{sizes:?}");
        assert!(sizes.refused <= MAX_REFUSED, "{sizes:?}");
    }
}

/// A2: a key quarantined at its declaration and forgotten by a reset leaves nothing behind:
/// its release checks nothing and tells nothing; declared again, it is checked then.
#[test]
fn a_quarantined_key_forgotten_then_released_checks_nothing() {
    let (mut shaders, queue) = table();
    let held = nth(91_000);
    shaders.follow_quarantine([key_of(&held)]);
    assert!(matches!(
        shaders.declare(held.clone()),
        Some(Told::Rejected(_))
    ));
    assert_eq!(shaders.sizes().held_back, 1);
    shaders.forget_unnamed(&std::collections::HashSet::new());
    assert_eq!(
        shaders.sizes().held_back,
        1,
        "its generation's reset keeps it"
    );
    shaders.forget_unnamed(&std::collections::HashSet::new());
    assert_eq!(shaders.sizes().held_back, 0);
    let change = shaders.follow_quarantine([]);
    assert!(change.told.is_empty());
    assert!(queue.jobs().is_empty(), "nothing checked");
    assert_eq!(shaders.declare(held.clone()), None);
    assert_eq!(queue.jobs().len(), 1, "checked once declared again");
}

/// A2: a released key whose check waits for room in the checker's queue is being checked: a
/// reset keeps it, and its result lands on the connection once the queue takes it.
#[test]
fn a_released_key_waiting_for_room_survives_a_reset() {
    let (mut shaders, queue) = table();
    let held = nth(92_000);
    let other = nth(92_001);
    assert_eq!(shaders.declare(other.clone()), None);
    shaders.follow_quarantine([key_of(&held)]);
    shaders.declare(held.clone());
    queue.full.store(true, Ordering::SeqCst);
    shaders.follow_quarantine([]);
    assert_eq!(shaders.state(&key_of(&held)), State::Checking);
    shaders.forget_unnamed(&std::collections::HashSet::new());
    assert_eq!(shaders.state(&key_of(&held)), State::Checking, "kept");
    queue.full.store(false, Ordering::SeqCst);
    queue.deliver(queue.jobs()[0], ready());
    shaders.follow();
    let ticket = *queue.jobs().last().expect("the released key's check");
    assert_eq!(ticket.key, key_of(&held));
    queue.deliver(ticket, ready());
    shaders.follow();
    assert_eq!(shaders.state(&key_of(&held)), State::Ready);
    assert_eq!(shaders.kind(&key_of(&held)), Some(ShaderKind::WindowPlane));
    shaders.forget_unnamed(&std::collections::HashSet::new());
    assert_eq!(shaders.state(&key_of(&held)), State::Absent);
}

/// A2: a key being checked at a reset that names it no more lands where it was declared (the
/// connection) once its result comes, refused or ready, and the next reset forgets it.
#[test]
fn a_key_checked_across_a_reset_lands_on_the_connection_then_goes() {
    let (mut shaders, queue) = table();
    let [ok, bad] = [93_000, 93_001].map(nth);
    for shader in [&ok, &bad] {
        assert_eq!(shaders.declare(shader.clone()), None);
    }
    shaders.forget_unnamed(&std::collections::HashSet::new());
    let jobs = queue.jobs();
    queue.deliver(jobs[0], ready());
    queue.deliver(jobs[1], refused(Rejection::Loop));
    let told = shaders.follow();
    assert_eq!(told.len(), 1, "the refusal is told once");
    assert_eq!(shaders.state(&key_of(&ok)), State::Ready);
    assert_eq!(shaders.state(&key_of(&bad)), State::Rejected);
    assert_eq!(shaders.sizes().connection, 2);
    shaders.forget_unnamed(&std::collections::HashSet::new());
    assert_eq!(shaders.sizes().connection, 0);
    assert_eq!(shaders.sizes().declared, 0);
}

/// J-7949: the shaders the host declared since its reset before (a generation's opening sends
/// its shaders before its reset: a fill only a window's patch names later, or one a decoration
/// makes from a key alone, is named by no declaration of the reset's batch) are kept by the
/// reset; the next reset after no declaration of them forgets them.
#[test]
fn a_reset_keeps_the_shaders_declared_since_the_reset_before() {
    let (mut shaders, queue) = table();
    let fill = nth(94_000);
    let none = std::collections::HashSet::new();
    assert_eq!(shaders.declare(fill.clone()), None);
    queue.deliver(queue.jobs()[0], ready());
    shaders.follow();
    shaders.forget_unnamed(&none);
    assert_eq!(
        shaders.state(&key_of(&fill)),
        State::Ready,
        "its generation's"
    );
    assert_eq!(shaders.declare(fill.clone()), None, "the next opening's");
    shaders.forget_unnamed(&none);
    assert_eq!(
        shaders.state(&key_of(&fill)),
        State::Ready,
        "declared again"
    );
    shaders.forget_unnamed(&none);
    assert_eq!(
        shaders.state(&key_of(&fill)),
        State::Absent,
        "not declared since"
    );
}
