// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the app with a policy host of the fourth stage that declares shaders (m7-plan 4.7, G3;
//! freeze table 1.5's refusal table): a `DeclareShader` checked on the checker (the tests'
//! own here), its refusals told with the key the host sent, the wire's and the budget's
//! refusals, the effects that name a shader (UNKNOWN_SHADER only for a key never declared),
//! a disconnect's pending results dropped, a session of the third stage told nothing, and a
//! policy that declares no shader starting no checker (choice (d)).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use koke_policy::contract::{
    self, Command, DeclarationKind, DeclarationRefusal, DeclareShader, EffectId, EffectShader,
    Event, FromPolicy, ShaderRejection, ToPolicy,
};
use koke_policy::shader::ShaderKey as WireKey;

use super::{FakePolicy, Hosted};
use crate::app::policy::declarations::effects::DeclaredEffects as _;
use crate::app::policy::remote::RemoteLimits;
use crate::app::shaders::checker::{CheckJob, CheckResult, CheckSink as _, Submitted};
use crate::app::shaders::declared::{CheckQueue, DeclaredShaders, Inbox};
use crate::app::shaders::reason::{Rejected, Rejection};
use crate::app::shaders::recheck::Outcome;
use crate::app::shaders::source::{Sha256Key, ShaderKey};
use crate::app::shaders::state::State as ShaderState;
use crate::testkit::fixture::Fixture;

/// The tests' checker: it keeps the jobs; the test delivers their results.
#[derive(Default)]
pub(super) struct Queue {
    pub(super) jobs: Mutex<Vec<CheckJob>>,
    inbox: Mutex<Option<Arc<Inbox>>>,
    started: AtomicUsize,
}

struct Fake(Arc<Queue>);

impl CheckQueue for Fake {
    fn submit(&self, job: CheckJob) -> Submitted {
        self.0.jobs.lock().unwrap().push(job);
        Submitted::Queued
    }

    fn forget_before(&self, _: u64) {}
}

impl Queue {
    /// Check `n` passed: the test data's plain shader as its checked words.
    pub(super) fn pass(&self, n: usize) {
        use sha2::{Digest as _, Sha256};
        let words = crate::app::shaders::testdata::plain();
        let sha = Sha256::digest(crate::app::shaders::child::words_bytes(&words)).into();
        self.pass_as(n, sha);
    }

    /// Check `n` passed with the test data's plain shader as its checked words, told apart by
    /// their hash `output` (the pipeline's key: CXR2-1).
    pub(super) fn pass_as(&self, n: usize, output: [u8; 32]) {
        use crate::app::shaders::recheck::CheckedShader;
        use crate::app::shaders::source::ShaderKind;
        let ticket = self.jobs.lock().unwrap()[n].ticket;
        let words = crate::app::shaders::testdata::plain();
        let kind = ShaderKind::WindowPlane;
        let shader = koke_render::ValidatedSpirv::new(
            words.clone().into(),
            kind.vertex(),
            kind.allowance(),
            true,
        )
        .expect("within the bounds");
        let inbox = self.inbox.lock().unwrap().clone().expect("started");
        inbox.deliver(CheckResult {
            ticket,
            outcome: Outcome::Ready(CheckedShader {
                shader,
                output_sha256: output,
            }),
        });
    }

    pub(super) fn refuse(&self, n: usize, reason: Rejection) {
        let ticket = self.jobs.lock().unwrap()[n].ticket;
        let inbox = self.inbox.lock().unwrap().clone().expect("started");
        inbox.deliver(CheckResult {
            ticket,
            outcome: Outcome::Rejected(Rejected::new(reason, "the child's words")),
        });
    }
}

pub(super) fn hosted(version: u32) -> (Hosted, Arc<Queue>) {
    hosted_with(version, RemoteLimits::default())
}

/// [`hosted`] with the connection's `limits` (a test that moves the clock for minutes never
/// answers the pings).
pub(super) fn hosted_with(version: u32, limits: RemoteLimits) -> (Hosted, Arc<Queue>) {
    let mut hosted = Hosted::speaking(Fixture::new().expect("a fixture"), limits, version);
    let queue = Arc::new(Queue::default());
    let q = Arc::clone(&queue);
    hosted
        .fixture
        .state_mut()
        .set_policy_shaders(DeclaredShaders::new(Box::new(move |inbox| {
            *q.inbox.lock().unwrap() = Some(inbox);
            q.started.fetch_add(1, Ordering::SeqCst);
            Box::new(Fake(Arc::clone(&q)))
        })));
    (hosted, queue)
}

/// A window plane's shader `n` (its words need not be SPIR-V: the tests' checker reads none).
pub(super) fn shader(n: u32) -> DeclareShader {
    let kind = contract::ShaderKind::WindowPlane;
    let spirv: Vec<u8> = [0x0723_0203_u32, 0x0001_0600, n]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let key = WireKey::of(1, kind.wire_value(), &spirv, &Sha256Key);
    DeclareShader {
        key: key.as_bytes().to_vec(),
        abi: 1,
        kind: Ok(kind),
        spirv,
    }
}

pub(super) fn declare(hosted: &mut Hosted, shader: DeclareShader) {
    hosted.host.send(FromPolicy::DeclareShader(shader));
    assert!(hosted.readable());
}

pub(super) fn key_of(shader: &DeclareShader) -> ShaderKey {
    ShaderKey(shader.key.clone().try_into().unwrap())
}

/// The events kokeWM sent the host that it has not read.
pub(super) fn events(hosted: &mut Hosted) -> Vec<Event> {
    hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

pub(super) fn refusals(events: &[Event]) -> Vec<contract::RefusedDeclaration> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::DeclarationsRefused(refused) => Some(refused.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// An effect `id` the SDK's zap sample makes, its shader the one of `key`.
pub(super) fn effect_naming(id: u32, key: &[u8]) -> Command {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proto/kokewm/policy/v1/testdata/tier4/effects-sdk.frames"
    );
    let mut decoder = koke_policy::wire::Decoder::default();
    decoder.push(&std::fs::read(fixture).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    let Some(Command::DeclareEffect(mut declare)) = commands.into_iter().nth(2) else {
        unreachable!("the SDK's zap");
    };
    declare.id = EffectId(id);
    let body = declare.body.as_mut().expect("a body");
    body.fallback = None;
    body.shader = Some(EffectShader {
        key: key.to_vec(),
        params: vec![0.5],
        second: None,
    });
    Command::DeclareEffect(declare)
}

#[test]
fn a_declared_shader_is_checked_and_its_refusal_told_with_its_key_once_a_loop() {
    let (mut hosted, queue) = hosted(4);
    let sent = shader(1);
    declare(&mut hosted, sent.clone());
    assert_eq!(queue.jobs.lock().unwrap().len(), 1, "handed to the checker");
    let state = hosted
        .fixture
        .state()
        .policy_shaders()
        .state(&key_of(&sent));
    assert_eq!(state, ShaderState::Checking);
    assert!(
        events(&mut hosted).is_empty(),
        "nothing told while it is checked"
    );
    queue.refuse(0, Rejection::Loop);
    hosted.fixture.state_mut().follow_policy_shaders();
    let told = events(&mut hosted);
    let [Event::ShaderRejected(rejected)] = told.as_slice() else {
        panic!("one refusal: {told:?}");
    };
    assert_eq!(rejected.key, sent.key);
    assert_eq!(rejected.reason, ShaderRejection::Loop);
    assert_eq!(rejected.log, "the child's words");
    // Sent again: the same refusal at once, no second check.
    declare(&mut hosted, sent.clone());
    let again = events(&mut hosted);
    assert!(
        matches!(again.as_slice(), [Event::ShaderRejected(r)] if r == rejected),
        "the same refusal at once ({again:?})"
    );
    assert_eq!(queue.jobs.lock().unwrap().len(), 1);
}

#[test]
fn the_wire_form_and_the_store_are_refused_naming_the_key() {
    let (mut hosted, queue) = hosted(4);
    let mut wrong = shader(2);
    wrong.key = shader(3).key;
    declare(&mut hosted, wrong.clone());
    let refused = refusals(&events(&mut hosted));
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].kind, DeclarationKind::Shader);
    assert_eq!(refused[0].reason, Some(DeclarationRefusal::Invalid));
    assert_eq!(refused[0].shader, wrong.key);
    assert_eq!(queue.started.load(Ordering::SeqCst), 0);
    for n in 0..koke_policy::limits::MAX_SHADERS as u32 {
        declare(&mut hosted, shader(100 + n));
    }
    let over = shader(1000);
    declare(&mut hosted, over.clone());
    let refused = refusals(&events(&mut hosted));
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].reason, Some(DeclarationRefusal::Budget));
    assert_eq!(refused[0].shader, over.key);
}

#[test]
fn an_effect_naming_a_shader_never_declared_is_refused_and_one_being_checked_taken() {
    let (mut hosted, _queue) = hosted(4);
    let checking = shader(4);
    declare(&mut hosted, checking.clone());
    let never = shader(5);
    hosted.send(vec![
        Command::ResetDeclarations,
        effect_naming(1, &checking.key),
        effect_naming(2, &never.key),
    ]);
    let refused = refusals(&events(&mut hosted));
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].kind, DeclarationKind::Effect);
    assert_eq!(refused[0].reason, Some(DeclarationRefusal::UnknownShader));
    assert_eq!(refused[0].declared_id, Some(2));
    assert_eq!(refused[0].shader, never.key);
    let effects = hosted.fixture.state().policy.declarations().effects();
    assert!(
        effects.declares(EffectId(1)),
        "a key being checked is known"
    );
    assert!(!effects.declares(EffectId(2)));
}

#[test]
fn a_disconnect_drops_the_pending_results_of_its_shaders() {
    let (mut hosted, queue) = hosted(4);
    let sent = shader(6);
    declare(&mut hosted, sent.clone());
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut hosted.host, host));
    assert!(!hosted.readable());
    let _world = hosted.connect(ours);
    let _ = events(&mut hosted);
    queue.refuse(0, Rejection::Loop);
    hosted.fixture.state_mut().follow_policy_shaders();
    assert!(events(&mut hosted).is_empty(), "the old connection's");
    let state = hosted
        .fixture
        .state()
        .policy_shaders()
        .state(&key_of(&sent));
    assert_eq!(
        state,
        ShaderState::Absent,
        "the new connection declared none"
    );
}

#[test]
fn a_session_of_version_3_reads_no_shader_and_a_policy_of_none_starts_no_checker() {
    let (mut hosted, queue) = hosted(3);
    let sent = shader(7);
    declare(&mut hosted, sent.clone());
    assert!(events(&mut hosted).is_empty());
    let state = hosted
        .fixture
        .state()
        .policy_shaders()
        .state(&key_of(&sent));
    assert_eq!(state, ShaderState::Absent);
    assert_eq!(
        queue.started.load(Ordering::SeqCst),
        0,
        "no checker started"
    );
}

/// A declared effect's look as fx gives it (the shader's key; the values static then moving).
pub(super) fn look(effect: u32, key: &[u8]) -> crate::fx::ShaderLook {
    crate::fx::ShaderLook {
        key: key.try_into().expect("32 bytes"),
        effect,
        values: vec![0.5, 0.25],
        time: 0.1,
        second: None,
        drawn: None,
    }
}

/// Wave G's JOIN (m7-plan 4.7): an effect naming a shader draws its fallback while the shader
/// is checked; once it is ready the effect wants its pipeline (by the checked words' hash and
/// the scene's format and blend: J-7292) and its window's look draws with it, the values
/// packed static first.
#[test]
fn a_ready_shader_an_effect_names_is_wanted_and_draws_the_effects_window() {
    let (mut hosted, queue) = hosted(4);
    let sent = shader(10);
    declare(&mut hosted, sent.clone());
    hosted.send(vec![
        Command::ResetDeclarations,
        effect_naming(1, &sent.key),
    ]);
    let state = hosted.fixture.state_mut();
    assert!(state.shader_needs().is_empty(), "checked: nothing wanted");
    assert!(
        state.shader_drawn(&look(1, &sent.key)).is_none(),
        "the fallback"
    );
    queue.pass(0);
    state.follow_policy_shaders();
    let needs = state.shader_needs();
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].key, key_of(&sent));
    let drawn = state
        .shader_drawn(&look(1, &sent.key))
        .expect("drawn by the shader");
    assert_eq!(drawn.pipeline.shader, needs[0].shader.output_sha256);
    assert_eq!(drawn.pipeline.vertex, koke_render::UserVertex::Plane);
    assert_eq!(drawn.values.get()[..3], [0.5, 0.25, 0.0]);
}

/// m7-plan 4.9 (J-7229): a hot reload whose effect names a new shader draws the one it named
/// before until the new one is ready; a refused new one leaves the old one drawing.
#[test]
fn a_reloaded_effect_draws_its_previous_shader_until_the_new_one_is_ready() {
    let (mut hosted, queue) = hosted(4);
    let (old, new) = (shader(11), shader(12));
    declare(&mut hosted, old.clone());
    queue.pass(0);
    hosted.fixture.state_mut().follow_policy_shaders();
    hosted.send(vec![Command::ResetDeclarations, effect_naming(1, &old.key)]);
    assert_eq!(hosted.fixture.state_mut().shader_needs().len(), 1);
    declare(&mut hosted, new.clone());
    hosted.send(vec![Command::ResetDeclarations, effect_naming(1, &new.key)]);
    let state = hosted.fixture.state_mut();
    let needs = state.shader_needs();
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].key, key_of(&old), "the one before draws");
    let drawn = state
        .shader_drawn(&look(1, &new.key))
        .expect("the one before");
    assert_eq!(drawn.pipeline.shader, needs[0].shader.output_sha256);
    queue.refuse(1, Rejection::Interface);
    state.follow_policy_shaders();
    assert_eq!(
        state.shader_needs()[0].key,
        key_of(&old),
        "still the one before"
    );
}

/// A disconnect: the new connection declared nothing, so no effect's shader is wanted (its
/// pipelines leave the table at the next loop) and the windows draw their fallback; a later
/// connection's declaration of the key is ready at once (the session's cache).
#[test]
fn a_disconnect_wants_no_pipeline_until_the_key_is_declared_again() {
    let (mut hosted, queue) = hosted(4);
    let sent = shader(13);
    declare(&mut hosted, sent.clone());
    queue.pass(0);
    hosted.fixture.state_mut().follow_policy_shaders();
    hosted.send(vec![
        Command::ResetDeclarations,
        effect_naming(1, &sent.key),
    ]);
    assert_eq!(hosted.fixture.state_mut().shader_needs().len(), 1);
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut hosted.host, host));
    assert!(!hosted.readable());
    let _world = hosted.connect(ours);
    let _ = events(&mut hosted);
    let state = hosted.fixture.state_mut();
    assert!(state.shader_drawn(&look(1, &sent.key)).is_none());
    declare(&mut hosted, sent.clone());
    let state = hosted.fixture.state_mut();
    assert_eq!(
        state.policy_shaders().state(&key_of(&sent)),
        ShaderState::Ready
    );
    assert!(state.shader_drawn(&look(1, &sent.key)).is_some());
    assert_eq!(queue.jobs.lock().unwrap().len(), 1, "no second check");
}

// --- CX17-2: a shader ready while no host speaks never rewrites the copy. ---

/// Whether the copy has a write due.
fn copy_write_due(hosted: &Hosted) -> bool {
    hosted.fixture.state().declared_copy_deadline().is_some()
}

/// CX17-2: the host declared an effect naming a shader still being checked and the user handed
/// the policy over before the copy's write; the shader becomes ready meanwhile: the write due
/// holds the host's tiers (frozen at the hand-over), not kokeWM's own empty ones.
#[test]
fn a_shader_ready_while_handed_over_leaves_the_due_write_the_host_s_tiers() {
    let state = tempfile::tempdir().expect("a state directory");
    let (mut hosted, queue) = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let sent = shader(1);
    declare(&mut hosted, sent.clone());
    hosted.send(vec![
        Command::ResetDeclarations,
        effect_naming(1, &sent.key),
    ]);
    let _ = events(&mut hosted);
    assert!(copy_write_due(&hosted));
    hosted.fixture.state_mut().toggle_policy_fallback();
    queue.pass(0);
    hosted.fixture.state_mut().follow_policy_shaders();
    assert!(super::tier4::written(&mut hosted, 1), "the due write went");
    assert_eq!(
        super::tier4::next_start_effects(state.path()),
        [1],
        "the host's now tier"
    );
}

/// CX17-2: a shader the host declares while the policy is handed over and that becomes ready
/// then writes no copy (the hand-back writes what the host declared meanwhile).
#[test]
fn a_shader_ready_while_handed_over_writes_no_copy() {
    let state = tempfile::tempdir().expect("a state directory");
    let (mut hosted, queue) = hosted(4);
    hosted.fixture.state_mut().start_declared_copy(state.path());
    hosted.fixture.state_mut().toggle_policy_fallback();
    declare(&mut hosted, shader(1));
    queue.pass(0);
    hosted.fixture.state_mut().follow_policy_shaders();
    assert!(!copy_write_due(&hosted), "no write while handed over");
}

/// CX17-2: after a give-up, a shader of the copy whose re-read comes back ready writes no copy
/// (kokeWM's own declarations, an empty now tier, would replace the host's).
#[test]
fn a_copy_s_shader_ready_after_a_give_up_writes_no_copy() {
    use crate::app::shaders::copy::ShaderCopy;
    use crate::app::shaders::source::ShaderKind;
    use sha2::{Digest as _, Sha256};
    let state = tempfile::tempdir().expect("a state directory");
    let words: Arc<[u32]> = crate::app::shaders::testdata::plain().into();
    let copied = ShaderCopy {
        key: ShaderKey([7; 32]),
        abi: 1,
        kind: ShaderKind::WindowPlane,
        words_sha256: Sha256::digest(crate::app::shaders::child::words_bytes(&words)).into(),
        words,
    };
    let place = crate::app::declared_copy::shaders::PLACE;
    let dir = state.path().join(place.dir);
    std::fs::create_dir_all(&dir).expect("the copy's directory");
    std::fs::write(
        dir.join(place.name),
        crate::app::declared_copy::shaders::encode(&[copied]),
    )
    .expect("the copy's shaders");
    let (mut hosted, queue) = hosted(4);
    hosted.fixture.state_mut().policy_given_up();
    hosted.fixture.state_mut().start_declared_copy(state.path());
    assert_eq!(queue.jobs.lock().unwrap().len(), 1, "the copy's re-read");
    queue.pass(0);
    hosted.fixture.state_mut().follow_policy_shaders();
    assert!(
        hosted
            .fixture
            .state()
            .policy_shaders()
            .copies()
            .iter()
            .any(|shader| shader.key == ShaderKey([7; 32])),
        "the copy's shader is ready"
    );
    assert!(!copy_write_due(&hosted), "no write after a give-up");
}

/// A device loss while a shader is checked (m7-plan 4.10): the check runs on the checker, no
/// GPU's, so the loss leaves the shader known (an effect naming it is taken, nothing is
/// told) and its check answers after: ready, wanted, drawn once its pipeline is built.
#[test]
fn a_loss_while_a_shader_is_checked_leaves_it_known_and_ready_after() {
    let (mut hosted, queue) = hosted(4);
    let sent = shader(40);
    declare(&mut hosted, sent.clone());
    hosted.send(vec![
        Command::ResetDeclarations,
        effect_naming(1, &sent.key),
    ]);
    assert!(refusals(&events(&mut hosted)).is_empty(), "taken");
    let state = hosted.fixture.state_mut();
    state.effects_device_lost();
    assert_eq!(
        state.policy_shaders().state(&key_of(&sent)),
        ShaderState::Checking
    );
    assert!(events(&mut hosted).is_empty(), "nothing told of the loss");
    queue.pass(0);
    let state = hosted.fixture.state_mut();
    state.follow_policy_shaders();
    assert_eq!(
        state.policy_shaders().state(&key_of(&sent)),
        ShaderState::Ready
    );
    assert_eq!(state.shader_needs().len(), 1, "wanted");
    state.shader_pipelines_built();
    assert!(state.shader_drawn(&look(1, &sent.key)).is_some());
    assert!(events(&mut hosted).is_empty(), "no refusal");
    assert_eq!(queue.jobs.lock().unwrap().len(), 1, "checked once");
}

/// A declared effect that names a shader, forgotten by a batch and declared again by the next
/// (a hot reload that drops it and brings it back: fx's next revision of it), runs again on the
/// next change of its kind, as it ran before. (The default package's fade made a user's effect
/// draws with the snapshot and squeeze paths, heavy ones, so the markers are bypassed here:
/// without them the heavy paths stay off, ADR-027 decision 13.)
#[test]
fn an_effect_forgotten_and_declared_again_runs_on_its_next_change() {
    use crate::app::policy::bridge::Effect;
    use crate::app::transitions::{AnimationCurve, RuleTiming, TransitionChoice, TransitionTarget};
    use crate::wm::ops::WmOp;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = (fixture.state().windows().iter())
        .map(|(id, _)| id)
        .next()
        .expect("the window");
    let queue = Arc::new(Queue::default());
    let q = Arc::clone(&queue);
    let state = fixture.state_mut();
    state.set_policy_shaders(DeclaredShaders::new(Box::new(move |inbox| {
        *q.inbox.lock().unwrap() = Some(inbox);
        Box::new(Fake(Arc::clone(&q)))
    })));
    let sent = shader(42);
    state.declare_policy_shader(sent.clone());
    queue.pass(0);
    state.follow_policy_shaders();
    let mut fade = crate::app::effects::declared::default_package::declarations()
        .into_iter()
        .find(|d| d.id.0 == 4)
        .expect("the fade");
    fade.stands_for = None;
    let body = fade.body.as_mut().expect("a body");
    body.fallback = None;
    body.shader = Some(EffectShader {
        key: sent.key.clone(),
        params: Vec::new(),
        second: None,
    });
    let effect = Command::DeclareEffect(Box::new(fade));
    state.apply_commands(vec![Command::ResetDeclarations, effect.clone()], 4);
    // A11: the effect starts with its shader once its pipeline is built (else at once).
    state.shader_pipelines_built();
    let minimized = |fixture: &mut Fixture,
                     client: &mut crate::testkit::client::TestClient,
                     minimized: bool|
     -> usize {
        let choice = if minimized {
            TransitionChoice::UserEffect {
                effect: 4,
                otherwise: Box::new(TransitionChoice::AtOnce),
                timing: Some(RuleTiming {
                    duration: std::time::Duration::from_secs(5),
                    curve: AnimationCurve::Linear,
                }),
            }
        } else {
            TransitionChoice::AtOnce
        };
        fixture.state_mut().apply_batch(vec![
            Effect::Transition(TransitionTarget::Minimize(id), choice),
            Effect::Wm(WmOp::SetMinimized(id, minimized)),
        ]);
        fixture.roundtrip(client).expect("a roundtrip");
        let output = fixture.output_id();
        let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
        fixture.state_mut().scene_at(output, now);
        fixture.state().fx().declared_transitions()
    };
    assert_eq!(
        minimized(&mut fixture, &mut client, true),
        1,
        "the effect runs"
    );
    assert_eq!(
        minimized(&mut fixture, &mut client, false),
        0,
        "restored at once"
    );
    let state = fixture.state_mut();
    state.apply_commands(vec![Command::ResetDeclarations], 4);
    state.apply_commands(vec![Command::ResetDeclarations, effect], 4);
    state.shader_pipelines_built();
    assert_eq!(state.fx().declared_ids(), vec![4], "fx has it again");
    assert_eq!(
        minimized(&mut fixture, &mut client, true),
        1,
        "the effect runs again"
    );
}

// --- The final freeze's A1 (CX17-1, J-7499) and A2 (J-7498, AU-2). ---

/// A1's L2: a policy declaring 1,025 distinct shaders its checks refuse is told 1,024
/// `ShaderRejected` and one `DeclarationsRefused(SHADER, BUDGET)` naming the last; the
/// connection's table stays bounded; a reconnect starts a fresh count.
#[test]
fn a_policy_declaring_1025_broken_shaders_is_refused_the_last_for_the_budget() {
    let (mut hosted, queue) = hosted(4);
    let (mut rejected, mut budget) = (0, Vec::new());
    for n in 0..1025 {
        let sent = shader(20_000 + n);
        declare(&mut hosted, sent.clone());
        let checks = queue.jobs.lock().unwrap().len();
        if checks == n as usize + 1 {
            queue.refuse(n as usize, Rejection::Loop);
            hosted.fixture.state_mut().follow_policy_shaders();
        }
        for event in events(&mut hosted) {
            match event {
                Event::ShaderRejected(r) => {
                    assert_eq!(r.key, sent.key);
                    rejected += 1;
                }
                Event::DeclarationsRefused(refused) => budget.extend(refused),
                _ => {}
            }
        }
    }
    assert_eq!(rejected, 1024);
    let [over] = budget.as_slice() else {
        panic!("one budget refusal: {budget:?}");
    };
    assert_eq!(over.kind, DeclarationKind::Shader);
    assert_eq!(over.reason, Some(DeclarationRefusal::Budget));
    assert_eq!(over.shader, shader(20_000 + 1024).key);
    let sizes = hosted.fixture.state().policy_shaders().sizes();
    assert!(sizes.connection <= 1024, "{sizes:?}");
    assert!(sizes.declared <= 1024, "{sizes:?}");
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut hosted.host, host));
    assert!(!hosted.readable());
    let _world = hosted.connect(ours);
    let _ = events(&mut hosted);
    declare(&mut hosted, shader(20_000 + 1024));
    assert!(refusals(&events(&mut hosted)).is_empty(), "a fresh count");
    assert_eq!(queue.jobs.lock().unwrap().len(), 1025, "checked");
}

/// A2's L2: a hot reload of 70 saves, each declaring one new version of a shader and naming
/// only it, never meets the budget; each version draws once ready, and the store holds the
/// named version and the one before it alone (m7-plan 4.9's previous generation, J-7229).
#[test]
fn seventy_hot_reload_saves_never_meet_the_budget() {
    let (mut hosted, queue) = hosted(4);
    for n in 0..70 {
        let sent = shader(30_000 + n);
        declare(&mut hosted, sent.clone());
        queue.pass(n as usize);
        hosted.fixture.state_mut().follow_policy_shaders();
        hosted.send(vec![
            Command::ResetDeclarations,
            effect_naming(1, &sent.key),
        ]);
        let refused = refusals(&events(&mut hosted));
        assert!(refused.is_empty(), "save {n}: {refused:?}");
        let state = hosted.fixture.state_mut();
        assert!(state.policy.declarations().effects().declares(EffectId(1)));
        let needs = state.shader_needs();
        assert_eq!(needs[0].key, key_of(&sent), "save {n}: its own once ready");
    }
    let sizes = hosted.fixture.state().policy_shaders().sizes();
    assert!(sizes.connection <= 2, "{sizes:?}");
}

/// A2: a reset keeps what still draws for the declarations: the version an effect named
/// before while its new one is checked (J-7229), and an effect's shader that names none any
/// more stops counting; a key forgotten and named again is refused `UNKNOWN_SHADER` (the
/// host sends it again).
#[test]
fn a_reset_forgets_the_versions_no_declaration_draws_with() {
    let (mut hosted, queue) = hosted(4);
    let [a, b, c] = [40_001, 40_002, 40_003].map(shader);
    declare(&mut hosted, a.clone());
    queue.pass(0);
    hosted.fixture.state_mut().follow_policy_shaders();
    hosted.send(vec![Command::ResetDeclarations, effect_naming(1, &a.key)]);
    declare(&mut hosted, b.clone());
    hosted.send(vec![Command::ResetDeclarations, effect_naming(1, &b.key)]);
    let state = hosted.fixture.state_mut();
    assert_eq!(
        state.policy_shaders().state(&key_of(&a)),
        ShaderState::Ready
    );
    assert_eq!(
        state.shader_needs()[0].key,
        key_of(&a),
        "the one before draws"
    );
    queue.pass(1);
    hosted.fixture.state_mut().follow_policy_shaders();
    declare(&mut hosted, c.clone());
    queue.pass(2);
    hosted.fixture.state_mut().follow_policy_shaders();
    hosted.send(vec![Command::ResetDeclarations, effect_naming(1, &c.key)]);
    let state = hosted.fixture.state();
    assert_eq!(
        state.policy_shaders().state(&key_of(&a)),
        ShaderState::Absent
    );
    assert_eq!(
        state.policy_shaders().state(&key_of(&b)),
        ShaderState::Ready
    );
    let _ = events(&mut hosted);
    hosted.send(vec![Command::ResetDeclarations, effect_naming(1, &a.key)]);
    let refused = refusals(&events(&mut hosted));
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].reason, Some(DeclarationRefusal::UnknownShader));
    assert_eq!(refused[0].shader, a.key);
    declare(&mut hosted, a.clone());
    assert!(events(&mut hosted).is_empty());
    assert_eq!(
        hosted.fixture.state().policy_shaders().state(&key_of(&a)),
        ShaderState::Ready,
        "the session's checked words: no second check"
    );
    assert_eq!(queue.jobs.lock().unwrap().len(), 3);
}

/// The verification of A2 (SHADER-v) on the SDK's path: each save sends every shader of the
/// policy (one no effect names among them) before its batch; 70 saves, some going back to a
/// version several saves old, are never refused, and each draws its own once ready.
#[test]
fn seventy_saves_sending_every_shader_each_generation_are_never_refused() {
    let (mut hosted, queue) = hosted(4);
    let unused = shader(39_999);
    let mut checks = 0;
    for n in 0..70u32 {
        let version = if n % 10 == 9 { n - 5 } else { n };
        let sent = shader(35_000 + version);
        let before = queue.jobs.lock().unwrap().len();
        declare(&mut hosted, unused.clone());
        declare(&mut hosted, sent.clone());
        let after = queue.jobs.lock().unwrap().len();
        for job in before..after {
            queue.pass(job);
        }
        checks += after - before;
        hosted.fixture.state_mut().follow_policy_shaders();
        hosted.send(vec![
            Command::ResetDeclarations,
            effect_naming(1, &sent.key),
        ]);
        let refused = refusals(&events(&mut hosted));
        assert!(refused.is_empty(), "save {n}: {refused:?}");
        let state = hosted.fixture.state_mut();
        assert!(state.policy.declarations().effects().declares(EffectId(1)));
        assert_eq!(state.shader_needs()[0].key, key_of(&sent), "save {n}");
    }
    assert_eq!(
        checks,
        1 + 70 - 7,
        "a version gone back to is not checked again"
    );
    let sizes = hosted.fixture.state().policy_shaders().sizes();
    assert!(sizes.connection <= 3, "{sizes:?}");
}
