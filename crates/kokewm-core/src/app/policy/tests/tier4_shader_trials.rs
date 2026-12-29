// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the users' shaders on trial in the app (G5's gates, m7-plan 4.7's 試用中の印 and
//! budget; freeze table 1.5's last row): a shader whose first draw a session died during
//! (its marker left, as a SIGKILL leaves it) is quarantined by the next start before any
//! declaration, refused `QUARANTINED` at once and drawn by its fallback until `kokectl effects
//! reset`; a device loss during a trial quarantines it at once and tells the host; and the user
//! watch's trip sends a shader back to its fallback until a reload or a reset. `kokectl
//! effects status` tells each shader's live state.

use std::path::Path;
use std::time::Duration;

use koke_ipc::{Request, Response, reply};
use koke_policy::contract::{Command, Event, ShaderRejection};
use koke_render::{FrameTimes, PassTimes, UserDrawKey};
use koke_resource::retire::GpuPoint;
use koke_time::Clock as _;

use super::Hosted;
use super::tier4_shaders::{declare, effect_naming, events, hosted, look, refusals, shader};
use crate::app::frame_times::SettledWork;
use crate::app::trial::{BuildId, PROVEN_AFTER, TrialPlace, TrialState, Trials};
use crate::testkit::fixture::Fixture;

const BUILD: &str = "a1b2c3d4e5f6-000000000000-111111111111";

/// The session's trial markers in `state`, as `session_trials` opens them: the first
/// session's there, or the next one's after it ended.
fn start_trials(hosted: &mut Hosted, state: &Path) {
    let trials = Trials::reopen(|| TrialPlace {
        state: Some(state),
        bypass: false,
        build: BuildId::of(BUILD, || Err(std::io::ErrorKind::NotFound.into())),
    });
    hosted.fixture.state_mut().start_effects(trials);
}

fn hex(key: &[u8]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

fn marker(state: &Path, key: &[u8]) -> std::path::PathBuf {
    state.join("trial").join(format!("user-{}", hex(key)))
}

/// `effects status` or `effects reset` as kokectl asks it.
fn ask(fixture: &mut Fixture, request: Request) -> reply::Effects {
    use crate::app::deferred::AppData;
    use crate::app::ipc::{IpcTarget, answer};
    use crate::app::output_change::{OutputChange, OutputChangeError, PowerChange};
    use crate::app::services::RestartError;
    use crate::app::supervisor::{ServiceId, SupervisorError};

    struct Asks<'a>(&'a mut crate::app::State);
    impl AppData for Asks<'_> {
        fn state_mut(&mut self) -> &mut crate::app::State {
            self.0
        }
    }
    impl IpcTarget for Asks<'_> {
        fn change_output(&mut self, _: &OutputChange) -> Result<(), OutputChangeError> {
            Err(OutputChangeError::Unsupported)
        }
        fn power_outputs(&mut self, _: &PowerChange) -> Result<(), OutputChangeError> {
            Err(OutputChangeError::Unsupported)
        }
        fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
            Err(SupervisorError::Unknown(svc).into())
        }
    }
    match answer(&mut Asks(fixture.state_mut()), request) {
        Response::Ok(value) => reply::decode(value).expect("the effects' reply"),
        other => panic!("{other:?}"),
    }
}

/// The shaders `effects status` tells: (key, state, reason, trial, reverted, pipeline).
fn shown(fixture: &mut Fixture) -> Vec<String> {
    ask(fixture, Request::EffectsStatus)
        .shaders
        .into_iter()
        .map(|s| {
            let or = |v: Option<String>| v.unwrap_or_else(|| "-".into());
            format!(
                "{} {} {} {} {} {}",
                &s.key[..4],
                s.state,
                or(s.reason),
                s.trial,
                or(s.reverted),
                or(s.pipeline)
            )
        })
        .collect()
}

/// The `ShaderRejected` reasons the host was told of `key` and has not read.
fn rejected(hosted: &mut Hosted, key: &[u8]) -> Vec<ShaderRejection> {
    events(hosted)
        .into_iter()
        .filter_map(|event| match event {
            Event::ShaderRejected(r) if r.key == key => Some(r.reason),
            _ => None,
        })
        .collect()
}

/// Declares shader `n` and an effect (id 1) naming it; the tests' checker passes it, and its
/// pipeline is built (as `follow_shader_pipelines` would land it).
fn ready_shader(hosted: &mut Hosted, queue: &super::tier4_shaders::Queue, n: u32) -> Vec<u8> {
    let sent = shader(n);
    declare(hosted, sent.clone());
    let job = queue.jobs.lock().unwrap().len() - 1;
    queue.pass(job);
    hosted.send(vec![
        Command::ResetDeclarations,
        effect_naming(1, &sent.key),
    ]);
    let state = hosted.fixture.state_mut();
    state.follow_policy_shaders();
    state.shader_pipelines_built();
    sent.key
}

/// The pipeline the effect's window draws with the shader of `key` on the fixture's output
/// now, if it does.
fn drawn_with(hosted: &mut Hosted, key: &[u8]) -> Option<UserDrawKey> {
    let output = hosted.fixture.output_id();
    hosted
        .fixture
        .state_mut()
        .user_shader_drawn(output, &look(1, key))
        .map(|drawn| drawn.pipeline)
}

/// Whether the effect's window draws with the shader of `key` on the fixture's output now.
fn draws(hosted: &mut Hosted, key: &[u8]) -> bool {
    drawn_with(hosted, key).is_some()
}

/// G5's gate (m7-plan 4.7): a session dies during a shader's trial (its first draw wrote the
/// marker; nothing proved it, as a SIGKILL leaves it); the next start settles the marker into
/// the quarantine before any declaration, `effects status` tells it, a declaration of the same
/// shader is refused `QUARANTINED` at once without a check, the effect naming it is taken and
/// draws its fallback; `effects reset` checks it again, and it draws (on trial again).
#[test]
fn a_shader_on_trial_when_the_session_died_is_quarantined_until_a_reset() {
    let dir = tempfile::tempdir().unwrap();
    let key = {
        let (mut hosted, queue) = hosted(4);
        start_trials(&mut hosted, dir.path());
        let key = ready_shader(&mut hosted, &queue, 30);
        assert!(!marker(dir.path(), &key).exists(), "no draw yet: no marker");
        assert!(draws(&mut hosted, &key));
        assert!(
            marker(dir.path(), &key).exists(),
            "its marker is written before its first draw"
        );
        key
    };
    assert!(marker(dir.path(), &key).exists(), "left behind");

    let (mut hosted, queue) = hosted(4);
    start_trials(&mut hosted, dir.path());
    assert!(!marker(dir.path(), &key).exists(), "settled at the start");
    let quarantine = std::fs::read_to_string(dir.path().join("trial/users-quarantined")).unwrap();
    assert!(quarantine.contains(&format!("user-{}", hex(&key))));
    assert_eq!(
        shown(&mut hosted.fixture),
        [format!("{} quarantined - quarantined - -", &hex(&key)[..4])],
        "before any declaration"
    );

    let sent = shader(30);
    declare(&mut hosted, sent.clone());
    assert_eq!(
        rejected(&mut hosted, &key),
        [ShaderRejection::Quarantined],
        "refused at once"
    );
    assert!(queue.jobs.lock().unwrap().is_empty(), "no check");
    hosted.send(vec![
        Command::ResetDeclarations,
        effect_naming(1, &sent.key),
    ]);
    assert!(
        refusals(&events(&mut hosted)).is_empty(),
        "the effect is taken"
    );
    hosted.fixture.state_mut().shader_pipelines_built();
    assert!(!draws(&mut hosted, &key), "its fallback");
    declare(&mut hosted, sent);
    assert_eq!(
        rejected(&mut hosted, &key),
        [ShaderRejection::Quarantined],
        "a resend is told again"
    );

    let reset = ask(&mut hosted.fixture, Request::EffectsReset { effect: None });
    assert_eq!(reset.shaders.len(), 1);
    assert_eq!(reset.shaders[0].state, "checking", "checked again");
    queue.pass(0);
    let state = hosted.fixture.state_mut();
    state.follow_policy_shaders();
    state.shader_pipelines_built();
    assert!(draws(&mut hosted, &key));
    assert!(marker(dir.path(), &key).exists(), "on trial again");
    assert_eq!(
        shown(&mut hosted.fixture),
        [format!("{} ready - trying - built", &hex(&key)[..4])]
    );
}

/// A device loss during a trial quarantines every user key on trial at once: the host is told
/// `QUARANTINED`, the windows draw their fallback, `effects status` tells it; `effects reset`
/// brings it back at once (its checked words are the session's).
#[test]
fn a_loss_during_a_trial_quarantines_the_shader_and_tells_the_host() {
    let dir = tempfile::tempdir().unwrap();
    let (mut hosted, queue) = hosted(4);
    start_trials(&mut hosted, dir.path());
    let key = ready_shader(&mut hosted, &queue, 31);
    let _ = events(&mut hosted);
    let pipeline = drawn_with(&mut hosted, &key).expect("it draws");
    let output = hosted.fixture.output_id();
    let state = hosted.fixture.state_mut();
    state.effects_submitted(output, GpuPoint::new(1), &[pipeline]);
    state.effects_device_lost();
    assert_eq!(rejected(&mut hosted, &key), [ShaderRejection::Quarantined]);
    hosted.fixture.state_mut().shader_pipelines_built();
    assert!(!draws(&mut hosted, &key));
    assert_eq!(
        shown(&mut hosted.fixture),
        [format!("{} quarantined - quarantined - -", &hex(&key)[..4])]
    );
    ask(&mut hosted.fixture, Request::EffectsReset { effect: None });
    hosted.fixture.state_mut().shader_pipelines_built();
    assert!(draws(&mut hosted, &key), "back at once");
    assert_eq!(queue.jobs.lock().unwrap().len(), 1, "no second check");
}

/// The user watch (PassKind::User's 2 ms): 24 frames of the output that drew the shader, each
/// over twice the line, send it back to its fallback for the session (`effects status` tells
/// `user` and the window `user`); a reload of the configuration brings it back, and so does
/// `effects reset`.
#[test]
fn the_user_watchs_trip_sends_the_shader_back_until_a_reload_or_a_reset() {
    let dir = tempfile::tempdir().unwrap();
    let (mut hosted, queue) = hosted(4);
    start_trials(&mut hosted, dir.path());
    let key = ready_shader(&mut hosted, &queue, 32);
    let output = hosted.fixture.output_id();
    let start = hosted.fixture.state().clock.now();
    let overrun = |hosted: &mut Hosted, from: u64, frames: u64| {
        for n in from..from + frames {
            let pipeline = drawn_with(hosted, &key).expect("it draws");
            let state = hosted.fixture.state_mut();
            state.effects_submitted(output, GpuPoint::new(n), &[pipeline]);
            state.effects_frames_settled(
                output,
                &[SettledWork {
                    point: GpuPoint::new(n),
                    t_render: start
                        .checked_add(Duration::from_millis(16 * (n - 100)))
                        .expect("a time"),
                    times: FrameTimes::Measured(PassTimes {
                        user: Some(Duration::from_micros(4_100)),
                        ..PassTimes::default()
                    }),
                }],
            );
        }
    };
    overrun(&mut hosted, 100, 12);
    let told = ask(&mut hosted.fixture, Request::EffectsStatus);
    assert!(
        told.windows
            .iter()
            .any(|w| w.pass == "user" && w.submissions == 12 && w.over == 12),
        "{:?}",
        told.windows
    );
    overrun(&mut hosted, 112, 12);
    assert!(!draws(&mut hosted, &key), "sent back");
    let told = ask(&mut hosted.fixture, Request::EffectsStatus);
    assert_eq!(told.shaders[0].reverted.as_deref(), Some("user"));
    hosted.fixture.state_mut().effects_mut().config_reloaded();
    assert!(draws(&mut hosted, &key), "a reload brings it back");
    overrun(&mut hosted, 1_000, 24);
    assert!(!draws(&mut hosted, &key));
    ask(&mut hosted.fixture, Request::EffectsReset { effect: None });
    assert!(draws(&mut hosted, &key), "a reset brings it back");
}

/// J-7397 (CP-M7-5): only a draw the frame's common budget let through is the trial's use and
/// the user watch's: a shader the budget refuses in every frame (koke-render's verdict comes
/// back through the backend empty) stays on trial however long its frames show, is never
/// proven, and its frames' overruns are not its; once a frame draws it, it is proven
/// `PROVEN_AFTER` after that frame showed.
#[test]
fn only_a_draw_the_budget_let_through_is_a_shaders_use() {
    let dir = tempfile::tempdir().unwrap();
    let (mut hosted, queue) = hosted(4);
    start_trials(&mut hosted, dir.path());
    let key = ready_shader(&mut hosted, &queue, 34);
    let output = hosted.fixture.output_id();
    let start = hosted.fixture.state().clock.now();
    let frame = |hosted: &mut Hosted, n: u64, budget_lets_it: bool| {
        let pipeline = drawn_with(hosted, &key).expect("the scene asks for it");
        let drawn = if budget_lets_it {
            vec![pipeline]
        } else {
            Vec::new()
        };
        let state = hosted.fixture.state_mut();
        state.effects_submitted(output, GpuPoint::new(n), &drawn);
        state.effects_frames_settled(
            output,
            &[SettledWork {
                point: GpuPoint::new(n),
                t_render: start
                    .checked_add(Duration::from_millis(16 * n))
                    .expect("a time"),
                times: FrameTimes::Measured(PassTimes {
                    user: Some(Duration::from_micros(4_100)),
                    ..PassTimes::default()
                }),
            }],
        );
    };
    for n in 1..=20 {
        frame(&mut hosted, n, false);
    }
    let later = start
        .checked_add(PROVEN_AFTER + Duration::from_secs(1))
        .expect("a time");
    hosted
        .fixture
        .state_mut()
        .effects_completed(GpuPoint::new(20), later);
    let trial = |hosted: &Hosted| hosted.fixture.state().effects().shader_trial(key_of(&key));
    assert_eq!(
        trial(&hosted),
        TrialState::Trying,
        "refused by the budget in every frame: on trial (its marker kept), not proven"
    );
    for n in 21..=30 {
        frame(&mut hosted, n, false);
    }
    assert!(
        draws(&mut hosted, &key),
        "not sent back: none of the overruns was its"
    );

    frame(&mut hosted, 31, true);
    hosted
        .fixture
        .state_mut()
        .effects_completed(GpuPoint::new(31), later);
    assert_eq!(trial(&hosted), TrialState::Proven, "it drew: proven");
}

fn key_of(key: &[u8]) -> [u8; 32] {
    key.try_into().expect("a key of 32 bytes")
}

/// m7-plan 4.8 (CP-M7-5): the copy holds a shader only once its pipeline was built once on this
/// machine, not after its check alone, and keeps holding it after a loss empties the
/// generation's pipelines.
#[test]
fn the_copy_holds_a_shader_once_its_pipeline_was_built() {
    let (mut hosted, queue) = hosted(4);
    let sent = shader(35);
    declare(&mut hosted, sent.clone());
    let job = queue.jobs.lock().unwrap().len() - 1;
    queue.pass(job);
    hosted.send(vec![
        Command::ResetDeclarations,
        effect_naming(1, &sent.key),
    ]);
    let state = hosted.fixture.state_mut();
    state.follow_policy_shaders();
    let held = |state: &crate::app::State| -> Vec<Vec<u8>> {
        state
            .copy_shaders()
            .iter()
            .map(|s| s.key.0.to_vec())
            .collect()
    };
    assert!(held(state).is_empty(), "checked, its pipeline not built");
    state.shader_pipelines_built();
    assert_eq!(held(state), std::slice::from_ref(&sent.key));
    state.shader_draws_lost();
    assert_eq!(held(state), [sent.key], "built once on this machine");
}

/// Without the trial directory (the fixture's session has no state directory) the users'
/// shaders stay off for the session, as the heavy effects do; `effects status` still tells the
/// shader's live state.
#[test]
fn without_the_trial_directory_no_users_shader_draws() {
    let (mut hosted, queue) = hosted(4);
    let key = ready_shader(&mut hosted, &queue, 33);
    assert!(!draws(&mut hosted, &key));
    assert_eq!(
        shown(&mut hosted.fixture),
        [format!("{} ready - untried - built", &hex(&key)[..4])]
    );
}

/// G5 × G6 (integration 2's seam): a UI fill's shader is a user's shader as an effect's is:
/// its pipeline joins the same lookup, so `effects status` tells its ready row's pipeline,
/// pending until the lookup holds it, then built.
#[test]
fn a_ui_fill_shaders_row_tells_its_pipeline() {
    use crate::app::shaders::declared::Readout;
    use koke_policy::contract::{DeclareShader, ShaderKind};
    use koke_policy::shader::ShaderKey as WireKey;

    let (mut hosted, queue) = hosted(4);
    let spirv: Vec<u8> = [0x0723_0203_u32, 0x0001_0600, 4100]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let kind = ShaderKind::UiFill;
    let key = WireKey::of(
        1,
        kind.wire_value(),
        &spirv,
        &crate::app::shaders::source::Sha256Key,
    );
    let sent = DeclareShader {
        key: key.as_bytes().to_vec(),
        abi: 1,
        kind: Ok(kind),
        spirv,
    };
    declare(&mut hosted, sent.clone());
    let job = queue.jobs.lock().unwrap().len() - 1;
    queue.pass(job);
    hosted.fixture.state_mut().follow_policy_shaders();
    let pipeline = |hosted: &mut Hosted| {
        ask(&mut hosted.fixture, Request::EffectsStatus)
            .shaders
            .into_iter()
            .map(|s| (s.state, s.pipeline))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pipeline(&mut hosted),
        [("ready".to_string(), Some("pending".to_string()))]
    );
    let state = hosted.fixture.state_mut();
    let draws: Vec<_> = state
        .policy
        .shaders
        .readout()
        .into_iter()
        .filter_map(|row| match row.state {
            Readout::Ready(draw) => Some(draw),
            _ => None,
        })
        .collect();
    state.policy.built.extend(draws);
    assert_eq!(
        pipeline(&mut hosted),
        [("ready".to_string(), Some("built".to_string()))]
    );
}

/// The submission `n` drew the shader of `key` on the fixture's output, and its frame showed
/// done (a user pass well within the watch's line).
fn drawn_frame(hosted: &mut Hosted, key: &[u8], n: u64) {
    let pipeline = drawn_with(hosted, key).expect("it draws");
    let output = hosted.fixture.output_id();
    let now = hosted.fixture.state().clock.now();
    let state = hosted.fixture.state_mut();
    state.effects_submitted(output, GpuPoint::new(n), &[pipeline]);
    state.effects_frames_settled(
        output,
        &[SettledWork {
            point: GpuPoint::new(n),
            t_render: now,
            times: FrameTimes::Measured(PassTimes {
                user: Some(Duration::from_micros(100)),
                ..PassTimes::default()
            }),
        }],
    );
}

fn trial_of(hosted: &Hosted, key: &[u8]) -> TrialState {
    hosted.fixture.state().effects().shader_trial(key_of(key))
}

/// The shader of `key` drew in submission `n`, which completed and showed, and
/// [`PROVEN_AFTER`] passed without a loss: proven, its marker in `state` gone (ADR-027
/// decision 13).
fn prove(hosted: &mut Hosted, state: &Path, key: &[u8], n: u64) {
    drawn_frame(hosted, key, n);
    let later = hosted
        .fixture
        .state()
        .clock
        .now()
        .checked_add(PROVEN_AFTER + Duration::from_secs(1))
        .expect("a time");
    hosted
        .fixture
        .state_mut()
        .effects_completed(GpuPoint::new(n), later);
    assert_eq!(trial_of(hosted, key), TrialState::Proven);
    assert!(
        !marker(state, key).exists(),
        "its marker went with the proof"
    );
}

/// Whether the quarantine record in `state` names `key`.
fn quarantined_on_disk(state: &Path, key: &[u8]) -> bool {
    std::fs::read_to_string(state.join("trial/users-quarantined"))
        .is_ok_and(|q| q.contains(&format!("user-{}", hex(key))))
}

/// F's hundred losses with a user's shader (m7-plan 4.10; ADR-027 decision 13): a shader
/// proven before the losses is not on trial, so no loss quarantines it. After each loss its
/// window draws the fallback until the new generation's pipeline lands, then the shader
/// again; the host is told nothing, it stays proven, no marker is written, nothing is
/// checked again, and the quarantine record does not name it.
///
/// Which case is which: a loss while a shader's trial is open (its marker written, not yet
/// proven) quarantines it by design (`a_loss_during_a_trial_quarantines_the_shader_and_tells_
/// the_host`, `a_loss_after_its_marker_before_its_first_submission_quarantines`); a loss
/// before its first draw or after its proof does not (this test,
/// `a_loss_before_a_shaders_first_draw_quarantines_nothing`,
/// `a_loss_after_a_shaders_proof_quarantines_nothing`).
#[test]
fn a_hundred_losses_keep_the_ready_shader_drawable_and_quarantine_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut hosted, queue) = hosted(4);
    start_trials(&mut hosted, dir.path());
    let key = ready_shader(&mut hosted, &queue, 36);
    prove(&mut hosted, dir.path(), &key, 1);
    let _ = events(&mut hosted);
    for n in 1..=100_u64 {
        hosted.fixture.state_mut().effects_device_lost();
        assert!(
            !draws(&mut hosted, &key),
            "loss {n}: the fallback until the new generation's pipeline lands"
        );
        hosted.fixture.state_mut().shader_pipelines_built();
        assert!(draws(&mut hosted, &key), "loss {n}: drawn again");
        drawn_frame(&mut hosted, &key, 1 + n);
        assert!(
            rejected(&mut hosted, &key).is_empty(),
            "loss {n}: told nothing"
        );
        assert_eq!(trial_of(&hosted, &key), TrialState::Proven, "loss {n}");
        assert!(!marker(dir.path(), &key).exists(), "loss {n}: no marker");
    }
    assert!(!quarantined_on_disk(dir.path(), &key));
    assert_eq!(queue.jobs.lock().unwrap().len(), 1, "checked once");
    assert_eq!(
        shown(&mut hosted.fixture),
        [format!("{} ready - proven - built", &hex(&key)[..4])]
    );
}

/// ADR-027 decision 13: a shader's trial opens at its first draw (its marker written before
/// it); a loss before that, its pipeline built and an effect naming it, finds no trial and
/// quarantines nothing: the host is told nothing, it is untried, and its first draw after the
/// loss writes its marker (on trial from there).
#[test]
fn a_loss_before_a_shaders_first_draw_quarantines_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut hosted, queue) = hosted(4);
    start_trials(&mut hosted, dir.path());
    let key = ready_shader(&mut hosted, &queue, 37);
    let _ = events(&mut hosted);
    hosted.fixture.state_mut().effects_device_lost();
    assert!(rejected(&mut hosted, &key).is_empty());
    assert_eq!(trial_of(&hosted, &key), TrialState::Untried);
    assert!(!marker(dir.path(), &key).exists());
    hosted.fixture.state_mut().shader_pipelines_built();
    assert!(draws(&mut hosted, &key), "its first draw");
    assert_eq!(trial_of(&hosted, &key), TrialState::Trying);
    assert!(
        marker(dir.path(), &key).exists(),
        "written before its first draw"
    );
    assert!(!quarantined_on_disk(dir.path(), &key));
}

/// ADR-027 decision 13, pinned as designed: the trial is open from its marker, written as the
/// scene that draws the shader is made, before that scene's submission; a loss in between
/// quarantines the shader (the loss came during its trial, before any proof) and tells the
/// host.
#[test]
fn a_loss_after_its_marker_before_its_first_submission_quarantines() {
    let dir = tempfile::tempdir().unwrap();
    let (mut hosted, queue) = hosted(4);
    start_trials(&mut hosted, dir.path());
    let key = ready_shader(&mut hosted, &queue, 38);
    let _ = events(&mut hosted);
    assert!(draws(&mut hosted, &key), "the scene is made");
    assert!(marker(dir.path(), &key).exists());
    hosted.fixture.state_mut().effects_device_lost();
    assert_eq!(rejected(&mut hosted, &key), [ShaderRejection::Quarantined]);
    assert_eq!(trial_of(&hosted, &key), TrialState::Quarantined);
    assert!(quarantined_on_disk(dir.path(), &key));
}

/// ADR-027 decision 13: a proven shader is no trial; a loss after its proof quarantines
/// nothing, and once the new generation's pipeline lands it draws without a new marker.
#[test]
fn a_loss_after_a_shaders_proof_quarantines_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut hosted, queue) = hosted(4);
    start_trials(&mut hosted, dir.path());
    let key = ready_shader(&mut hosted, &queue, 39);
    prove(&mut hosted, dir.path(), &key, 1);
    let _ = events(&mut hosted);
    hosted.fixture.state_mut().effects_device_lost();
    assert!(rejected(&mut hosted, &key).is_empty());
    assert_eq!(trial_of(&hosted, &key), TrialState::Proven);
    hosted.fixture.state_mut().shader_pipelines_built();
    assert!(draws(&mut hosted, &key));
    assert!(!marker(dir.path(), &key).exists(), "no new trial");
    assert!(!quarantined_on_disk(dir.path(), &key));
}

/// B4 (source A): the device loss the session records counts for the pipelines' helper (one
/// that fails across it is a transient `DRIVER`, tried again), as the rebuilt renderer's new
/// generation does.
#[test]
fn a_recorded_loss_counts_for_the_pipelines_helper() {
    let (mut hosted, _queue) = hosted(4);
    let state = hosted.fixture.state_mut();
    let before = state.policy.pipelines.losses();
    state.effects_device_lost();
    assert_eq!(state.policy.pipelines.losses(), before + 1);
}
