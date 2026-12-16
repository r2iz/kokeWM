// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: a declared effect's start when its user shader cannot draw (A11, the user's answer of
//! 2026-11-16 to CXR3-1; m7-stage4-freeze 1.2's `EffectBody.fallback`). (a) At the start the
//! app tells fx whether the effect's shader can draw now; if not (its check pending, its
//! pipeline not built in this generation, refused, quarantined, sent back by the user watch,
//! or its trial would not let it draw) the effect's `fallback` runs instead, and with no
//! fallback the change is at once. The choice holds for the whole run. (b) A quarantine or a
//! send-back while the effect runs keeps the same effect running, drawn without its shader.
//! The shaders are told apart by their checked words' hash; the renderer's built pipelines are
//! set by hand.

use std::time::Duration;

use koke_policy::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, Command, DeclareShader, Effect, EffectId,
    EffectShader,
};
use koke_render::{FrameTimes, PassTimes, UserDrawKey, UserVertex};
use koke_resource::retire::GpuPoint;
use koke_time::Clock as _;

use super::Hosted;
use super::tier4_shaders::{Queue, declare, hosted, look, shader};
use crate::app::frame_times::SettledWork;
use crate::app::shaders::reason::{Rejected, Rejection};
use crate::app::shaders::source::ShaderKey;
use crate::app::trial::{TrialPlace, Trials};
use crate::fx::Started;
use crate::testkit::client::TestClient;
use crate::wm::WindowId;

/// The effect the rule of OPEN names: it draws with the test's shader.
const SHADED: u32 = 1;
/// Its fallback, which names no shader.
const FALLBACK: u32 = 2;

/// The checked words' hash the test's shader is told apart by.
const OUTPUT: [u8; 32] = [7; 32];

/// The pipeline of the test's shader (a window plane's).
fn pipeline() -> UserDrawKey {
    UserDrawKey {
        shader: OUTPUT,
        vertex: UserVertex::Plane,
    }
}

/// The SDK's zoom sample (an open's) as effect `id`, drawing with the shader of `key` (none:
/// kokeWM's own drawing) and falling back to `fallback`.
fn opening(id: u32, key: Option<&[u8]>, fallback: Option<u32>) -> Command {
    let Some(Command::DeclareEffect(mut declare)) = super::tier4::sdk_samples().into_iter().next()
    else {
        unreachable!("the SDK's zoom");
    };
    declare.id = EffectId(id);
    let body = declare.body.as_mut().expect("a body");
    body.fallback = fallback.map(EffectId);
    body.shader = key.map(|key| EffectShader {
        key: key.to_vec(),
        params: vec![0.5],
        second: None,
    });
    Command::DeclareEffect(declare)
}

/// The policy's declarations: effect [`FALLBACK`] (no shader), then effect [`SHADED`] drawing
/// with `key`, falling back to it if `fallback`; the rule of OPEN names [`SHADED`].
fn declarations(key: &[u8], fallback: bool) -> Vec<Command> {
    vec![
        Command::ResetDeclarations,
        opening(FALLBACK, None, None),
        opening(SHADED, Some(key), fallback.then_some(FALLBACK)),
        Command::SetAnimationRules(vec![AnimationRule {
            trigger: AnimationTrigger::Open,
            window_match: None,
            spec: AnimationSpec {
                effect: Effect::Zoom,
                duration_ms: 300,
                curve: None,
                params: None,
                user_effect: Some(EffectId(SHADED)),
            },
        }]),
    ]
}

/// A host of the fourth stage that declared the test's shader (its check pending) and the
/// effects naming it, with the trial markers bypassed, and a client to open windows with.
struct Session {
    hosted: Hosted,
    queue: std::sync::Arc<Queue>,
    shader: DeclareShader,
    client: TestClient,
    opened: usize,
}

impl Session {
    fn new(fallback: bool) -> Self {
        let (mut hosted, queue) = hosted(4);
        hosted.fixture.bypass_trial_markers();
        let shader = shader(61);
        declare(&mut hosted, shader.clone());
        hosted.send(declarations(&shader.key, fallback));
        let client = hosted.fixture.connect().expect("a client");
        Self {
            hosted,
            queue,
            shader,
            client,
            opened: 0,
        }
    }

    /// The test's shader passes its check.
    fn ready(&mut self) -> &mut Self {
        self.queue.pass_as(0, OUTPUT);
        self.hosted.fixture.state_mut().follow_policy_shaders();
        self
    }

    /// The renderer's frames find the test's shader's pipeline built (what a loop's
    /// `follow_shader_pipelines` sets once it lands).
    fn built(&mut self) -> &mut Self {
        self.hosted.fixture.state_mut().policy.built = [pipeline()].into();
        self
    }

    fn key(&self) -> [u8; 32] {
        self.shader.key.as_slice().try_into().expect("32 bytes")
    }

    /// Opens a window: the window and what its opening started.
    fn open(&mut self) -> (WindowId, Started) {
        let x = 300.0 * self.opened as f64;
        self.opened += 1;
        self.hosted.map_placed(&mut self.client, x, 0.0);
        let (window, _) = (self.hosted.corners().into_iter())
            .find(|(_, at)| at.x() == x)
            .expect("the window opened");
        (window, self.started(window))
    }

    fn started(&self, window: WindowId) -> Started {
        self.hosted.fixture.state().fx().started(window)
    }

    /// The pipeline a window effect `effect` draws with the test's shader draws with now, if
    /// it does (`None`: the window is drawn without the shader).
    fn drawn(&self, effect: u32) -> Option<UserDrawKey> {
        let state = self.hosted.fixture.state();
        (state.shader_drawn(&look(effect, &self.shader.key))).map(|drawn| drawn.pipeline)
    }

    /// The user watch's trip: 24 frames of the fixture's output that drew the shader, each
    /// over twice its 2 ms line, send it back for the session.
    fn sent_back(&mut self) {
        let output = self.hosted.fixture.output_id();
        let start = self.hosted.fixture.state().clock.now();
        let look = look(SHADED, &self.shader.key);
        for n in 0..24 {
            let state = self.hosted.fixture.state_mut();
            let drawn = state.user_shader_drawn(output, &look).expect("it draws");
            state.effects_submitted(output, GpuPoint::new(100 + n), &[drawn.pipeline]);
            state.effects_frames_settled(
                output,
                &[SettledWork {
                    point: GpuPoint::new(100 + n),
                    t_render: start
                        .checked_add(Duration::from_millis(16 * n))
                        .expect("a time"),
                    times: FrameTimes::Measured(PassTimes {
                        user: Some(Duration::from_micros(4_100)),
                        ..PassTimes::default()
                    }),
                }],
            );
        }
        let state = self.hosted.fixture.state();
        assert!(state.effects().shader_sent_back(self.key()));
    }

    /// The table quarantines the test's shader (as the trial records' quarantine reaches it).
    fn quarantined(&mut self) {
        let key = ShaderKey(self.key());
        let state = self.hosted.fixture.state_mut();
        let _ = state.policy.shaders.follow_quarantine([key]);
    }
}

/// Whether `started` is a run of declared effect `effect` (any revision).
fn runs(started: Started, effect: u32) -> bool {
    matches!(started, Started::Declared { effect: e, .. } if e == effect)
}

/// A11 (a): an opening while the shader is checked runs the fallback; once the shader is
/// ready and its pipeline built, the next opening runs the shaded effect and the first one
/// goes on with its fallback (the start decides once).
#[test]
fn a_start_while_its_shader_is_checked_runs_its_fallback_for_the_whole_run() {
    let mut s = Session::new(true);
    let (first, started) = s.open();
    assert!(runs(started, FALLBACK), "{started:?}");
    assert!(
        s.hosted
            .fixture
            .state()
            .fx()
            .running_shader_keys()
            .is_empty(),
        "the fallback draws no user's shader"
    );
    s.ready().built();
    let (_, started) = s.open();
    assert!(runs(started, SHADED), "{started:?}");
    assert_eq!(s.drawn(SHADED), Some(pipeline()));
    assert!(
        runs(s.started(first), FALLBACK),
        "the first opening keeps its fallback"
    );
}

/// A11 (a): with no fallback declared, a start whose shader cannot draw is at once; so is one
/// whose fallback's own shader cannot draw either.
#[test]
fn without_a_fallback_that_can_draw_a_start_whose_shader_cannot_draw_is_at_once() {
    let mut s = Session::new(false);
    let (_, started) = s.open();
    assert_eq!(started, Started::AtOnce);

    let mut s = Session::new(true);
    let key = s.shader.key.clone();
    s.hosted.send(vec![
        Command::ResetDeclarations,
        opening(FALLBACK, Some(&key), None),
        opening(SHADED, Some(&key), Some(FALLBACK)),
        declarations(&key, true).pop().expect("the rule"),
    ]);
    let (_, started) = s.open();
    assert_eq!(
        started,
        Started::AtOnce,
        "the fallback's shader is checked too"
    );
}

/// A11 (a): a ready shader whose pipeline is not built in this generation (being made, or
/// after a loss until the rebuilt renderer's land) runs the fallback at the start.
#[test]
fn a_start_before_its_pipeline_is_built_runs_its_fallback() {
    let mut s = Session::new(true);
    s.ready();
    let (_, started) = s.open();
    assert!(runs(started, FALLBACK), "{started:?}");
    s.built();
    let (_, started) = s.open();
    assert!(runs(started, SHADED), "{started:?}");
    s.hosted.fixture.state_mut().shader_draws_lost();
    let (_, started) = s.open();
    assert!(runs(started, FALLBACK), "after a loss: {started:?}");
}

/// A11 (a): a shader refused (here its pipeline: the helper's `DRIVER`) runs the fallback at
/// the start.
#[test]
fn a_start_with_a_refused_shader_runs_its_fallback() {
    let mut s = Session::new(true);
    s.ready().built();
    let key = ShaderKey(s.key());
    let state = s.hosted.fixture.state_mut();
    let told = (state.policy.shaders).refuse_pipeline(key, Rejected::new(Rejection::Driver, "-"));
    assert!(told.is_some(), "the host is told");
    let (_, started) = s.open();
    assert!(runs(started, FALLBACK), "{started:?}");
}

/// A11 (a): a quarantined shader runs the fallback at the start.
#[test]
fn a_start_with_a_quarantined_shader_runs_its_fallback() {
    let mut s = Session::new(true);
    s.ready().built();
    s.quarantined();
    let (_, started) = s.open();
    assert!(runs(started, FALLBACK), "{started:?}");
}

/// A11 (a): a shader the user watch sent back (its 2 ms line) runs the fallback at the start.
#[test]
fn a_start_with_a_shader_the_user_watch_sent_back_runs_its_fallback() {
    let mut s = Session::new(true);
    s.ready().built();
    s.sent_back();
    let (_, started) = s.open();
    assert!(runs(started, FALLBACK), "{started:?}");
}

/// A11 (a): a shader whose trial would not let it draw (no trial directory this session: no
/// user's shader draws) runs the fallback at the start, and its marker is not written.
#[test]
fn a_start_whose_trial_would_not_admit_its_shader_runs_its_fallback() {
    let mut s = Session::new(true);
    s.hosted
        .fixture
        .state_mut()
        .start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: false,
            build: None,
        }));
    s.ready().built();
    let (_, started) = s.open();
    assert!(runs(started, FALLBACK), "{started:?}");
}

/// A11 (b): a quarantine while the shaded effect runs keeps that effect running, drawn
/// without its shader (not its fallback), and keeps its shader its run's.
#[test]
fn a_quarantine_during_the_run_draws_the_same_effect_without_its_shader() {
    let mut s = Session::new(true);
    s.ready().built();
    let (window, started) = s.open();
    assert!(runs(started, SHADED), "{started:?}");
    s.quarantined();
    assert!(runs(s.started(window), SHADED), "the same effect runs on");
    assert_eq!(s.drawn(SHADED), None, "drawn without the shader");
    assert_eq!(
        s.hosted.fixture.state().fx().running_shader_keys(),
        [(SHADED, s.key())].into()
    );
}

/// A11 (b): the user watch's send-back while the shaded effect runs keeps that effect running,
/// drawn without its shader.
#[test]
fn a_send_back_during_the_run_draws_the_same_effect_without_its_shader() {
    let mut s = Session::new(true);
    s.ready().built();
    let (window, started) = s.open();
    assert!(runs(started, SHADED), "{started:?}");
    s.sent_back();
    assert!(runs(s.started(window), SHADED), "the same effect runs on");
    let output = s.hosted.fixture.output_id();
    let look = look(SHADED, &s.shader.key);
    let state = s.hosted.fixture.state_mut();
    assert_eq!(
        state.user_shader_drawn(output, &look),
        None,
        "drawn without the shader"
    );
}

/// The session after a hot reload: effect [`SHADED`] drew with the test's shader (ready, its
/// pipeline built, the loop followed it), then the policy named a second shader (its check
/// pending) in its place; the loop has followed the new name. The second shader.
fn reloaded(s: &mut Session) -> DeclareShader {
    s.ready().built();
    s.hosted.fixture.state_mut().shader_pipelines_built();
    let second = shader(62);
    declare(&mut s.hosted, second.clone());
    s.hosted.send(declarations(&second.key, true));
    s.hosted.fixture.state_mut().shader_pipelines_built();
    second
}

/// The pipeline effect [`SHADED`] naming `key` draws with now, if it does.
fn drawn_naming(s: &Session, key: &[u8]) -> Option<UserDrawKey> {
    let state = s.hosted.fixture.state();
    (state.shader_drawn(&look(SHADED, key))).map(|drawn| drawn.pipeline)
}

/// A11 (a) with J-7229: after a hot reload, a start while the new shader is checked runs the
/// effect itself, which draws with the shader it named before (ready, pipeline built), as the
/// frames do; not its fallback.
#[test]
fn a_start_after_a_hot_reload_draws_the_shader_named_before() {
    let mut s = Session::new(true);
    let second = reloaded(&mut s);
    let (_, started) = s.open();
    assert!(runs(started, SHADED), "{started:?}");
    assert_eq!(drawn_naming(&s, &second.key), Some(pipeline()));
}

/// A11 (a) with J-7398: after a hot reload whose new shader is refused (its pipeline: the
/// helper's `DRIVER`) or quarantined, a start runs the effect itself, drawing with the shader
/// it named before, not its fallback (the freeze's 1.5 row and writing-shaders 7 say so).
#[test]
fn a_start_after_a_refused_or_quarantined_hot_reload_draws_the_shader_named_before() {
    const SECOND_OUTPUT: [u8; 32] = [8; 32];
    for quarantine in [false, true] {
        let mut s = Session::new(true);
        let second = reloaded(&mut s);
        let key = ShaderKey(second.key.as_slice().try_into().expect("32 bytes"));
        if quarantine {
            let state = s.hosted.fixture.state_mut();
            let _ = state.policy.shaders.follow_quarantine([key]);
        } else {
            s.queue.pass_as(1, SECOND_OUTPUT);
            let state = s.hosted.fixture.state_mut();
            state.follow_policy_shaders();
            let told =
                (state.policy.shaders).refuse_pipeline(key, Rejected::new(Rejection::Driver, "-"));
            assert!(told.is_some(), "the host is told");
            state.shader_pipelines_built();
        }
        let (_, started) = s.open();
        assert!(
            runs(started, SHADED),
            "quarantine {quarantine}: {started:?}"
        );
        assert_eq!(drawn_naming(&s, &second.key), Some(pipeline()));
    }
}

/// A11 (a) and (b): each start decides for itself: a quarantine after one window's opening
/// started with the shader leaves that run its effect, and the next opening runs the fallback.
#[test]
fn each_start_decides_once_for_its_own_run() {
    let mut s = Session::new(true);
    s.ready().built();
    let (first, started) = s.open();
    assert!(runs(started, SHADED), "{started:?}");
    s.quarantined();
    let (_, started) = s.open();
    assert!(runs(started, FALLBACK), "{started:?}");
    assert!(runs(s.started(first), SHADED), "the first run goes on");
}
