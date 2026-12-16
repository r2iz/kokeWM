// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the shaders the effects draw with across a hot reload (m7-plan 4.9 'until the
//! pipeline is ready, the previous generation', ADR-032 decisions 8 and 16; the U decision
//! 'new shaders from the next effect', J-3413/J-3456): an effect that names a new shader keeps
//! the one it named before wanted and drawing until the new one's pipeline is built (CXR2-1),
//! and an effect under way keeps the shader it started with wanted and drawing until it ends,
//! whatever is declared after it: a reload to another shader, a batch that forgets the effect,
//! a give-up (CXR2-2, CXR3-2). The shaders are told apart by their checked words' hash (the
//! pipeline's key); the renderer's built pipelines are set by hand.

use std::collections::BTreeSet;

use koke_policy::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, Command, DeclareShader, Effect, EffectId,
    EffectShader,
};
use koke_render::{UserDrawKey, UserVertex};

use super::Hosted;
use super::tier4_shaders::{Queue, declare, hosted, look, shader};
use crate::fx::Started;
use crate::testkit::client::TestClient;

/// The checked words' hash shader `n` is told apart by.
fn output(n: u8) -> [u8; 32] {
    [n; 32]
}

/// The pipeline of a window plane's shader whose checked words hash to `output(n)`.
fn pipeline(n: u8) -> UserDrawKey {
    UserDrawKey {
        shader: output(n),
        vertex: UserVertex::Plane,
    }
}

/// The SDK's zoom sample (an open's) as effect `id`, drawing with shader `key`, its reach
/// `reach` telling generations apart.
fn opening(id: u32, key: &[u8], reach: f32) -> Command {
    let Some(Command::DeclareEffect(mut declare)) = super::tier4::sdk_samples().into_iter().next()
    else {
        unreachable!("the SDK's zoom");
    };
    declare.id = EffectId(id);
    let body = declare.body.as_mut().expect("a body");
    body.fallback = None;
    body.reach = reach;
    body.shader = Some(EffectShader {
        key: key.to_vec(),
        params: vec![0.5],
        second: None,
    });
    Command::DeclareEffect(declare)
}

/// A generation of the policy: effect 1 opens windows drawing with `key`.
fn generation(key: &[u8], reach: f32) -> Vec<Command> {
    vec![
        Command::ResetDeclarations,
        opening(1, key, reach),
        Command::SetAnimationRules(vec![AnimationRule {
            trigger: AnimationTrigger::Open,
            window_match: None,
            spec: AnimationSpec {
                effect: Effect::Zoom,
                duration_ms: 300,
                curve: None,
                params: None,
                user_effect: Some(EffectId(1)),
            },
        }]),
    ]
}

/// `sent` is declared and its check (job `job`) passes with words hashing to `output(n)`.
fn ready(hosted: &mut Hosted, queue: &Queue, sent: &DeclareShader, job: usize, n: u8) {
    declare(hosted, sent.clone());
    queue.pass_as(job, output(n));
    hosted.fixture.state_mut().follow_policy_shaders();
}

/// The renderer's frames find the pipelines of `built` built (what a loop's
/// `follow_shader_pipelines` sets once they land).
fn built(hosted: &mut Hosted, built: &[u8]) {
    hosted.fixture.state_mut().policy.built = built.iter().map(|n| pipeline(*n)).collect();
}

/// The pipelines wanted now, by their words' hash.
fn wanted(hosted: &mut Hosted) -> BTreeSet<[u8; 32]> {
    let state = hosted.fixture.state_mut();
    (state.shader_needs().iter())
        .map(|need| need.shader.output_sha256)
        .collect()
}

/// The pipeline a window drawn by effect `effect` with shader `key` draws with (`None`: its
/// fallback).
fn drawn_by(hosted: &Hosted, effect: u32, key: &[u8]) -> Option<[u8; 32]> {
    let state = hosted.fixture.state();
    state
        .shader_drawn(&look(effect, key))
        .map(|drawn| drawn.pipeline.shader)
}

/// The (effect, shader key) of every declared run under way.
fn running(hosted: &Hosted) -> BTreeSet<(u32, [u8; 32])> {
    hosted.fixture.state().fx().running_shader_keys()
}

fn key32(sent: &DeclareShader) -> [u8; 32] {
    sent.key.as_slice().try_into().expect("32 bytes")
}

/// CXR2-1: a reload names B while A's pipeline is built: until B's pipeline is built both are
/// wanted and the effect draws A (not its fallback); once B's is built, A leaves.
#[test]
fn a_reloaded_effect_keeps_its_previous_shaders_pipeline_until_the_new_one_is_built() {
    let (mut hosted, queue) = hosted(4);
    hosted.fixture.bypass_trial_markers();
    let (a, b) = (shader(41), shader(42));
    ready(&mut hosted, &queue, &a, 0, 1);
    hosted.send(generation(&a.key, 1.0));
    built(&mut hosted, &[1]);
    assert_eq!(wanted(&mut hosted), BTreeSet::from([output(1)]));
    assert_eq!(drawn_by(&hosted, 1, &a.key), Some(output(1)));

    ready(&mut hosted, &queue, &b, 1, 2);
    hosted.send(generation(&b.key, 2.0));
    assert_eq!(
        wanted(&mut hosted),
        BTreeSet::from([output(1), output(2)]),
        "A stays wanted while B's pipeline is built"
    );
    assert_eq!(
        drawn_by(&hosted, 1, &b.key),
        Some(output(1)),
        "the previous generation draws until B's pipeline is ready"
    );

    built(&mut hosted, &[1, 2]);
    assert_eq!(
        wanted(&mut hosted),
        BTreeSet::from([output(2)]),
        "A leaves once B is built"
    );
    assert_eq!(drawn_by(&hosted, 1, &b.key), Some(output(2)));
}

/// The app opening a window on effect 1 drawing A, A's pipeline built.
struct OpeningOnA {
    hosted: Hosted,
    queue: std::sync::Arc<Queue>,
    a: DeclareShader,
    window: crate::wm::WindowId,
    client: TestClient,
}

fn opening_on_a() -> OpeningOnA {
    let (mut hosted, queue) = hosted(4);
    hosted.fixture.bypass_trial_markers();
    let a = shader(43);
    ready(&mut hosted, &queue, &a, 0, 1);
    hosted.send(generation(&a.key, 1.0));
    built(&mut hosted, &[1]);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let window = hosted.corners()[0].0;
    assert!(
        matches!(
            hosted.fixture.state().fx().started(window),
            Started::Declared { effect: 1, .. }
        ),
        "the opening runs effect 1"
    );
    assert_eq!(running(&hosted), BTreeSet::from([(1, key32(&a))]));
    OpeningOnA {
        hosted,
        queue,
        a,
        window,
        client,
    }
}

/// CXR2-2, CXR3-2: a reload to B mid-opening, B checked and built: the opening under way keeps
/// A wanted and drawing until it ends; a window that opens then draws B; once the first
/// opening is gone, A leaves.
#[test]
fn an_effect_under_way_keeps_the_shader_it_started_with_across_a_reload() {
    let OpeningOnA {
        mut hosted,
        queue,
        a,
        window: first,
        mut client,
    } = opening_on_a();
    let b = shader(44);
    ready(&mut hosted, &queue, &b, 1, 2);
    hosted.send(generation(&b.key, 2.0));
    built(&mut hosted, &[1, 2]);
    assert_eq!(
        wanted(&mut hosted),
        BTreeSet::from([output(1), output(2)]),
        "the opening under way keeps A wanted"
    );
    assert_eq!(drawn_by(&hosted, 1, &a.key), Some(output(1)), "it draws A");
    assert_eq!(
        drawn_by(&hosted, 1, &b.key),
        Some(output(2)),
        "a new run draws B"
    );

    hosted.map_placed(&mut client, 400.0, 0.0);
    assert_eq!(
        running(&hosted),
        BTreeSet::from([(1, key32(&a)), (1, key32(&b))]),
        "the second window opens on B"
    );

    hosted.fixture.state_mut().fx_mut().forget(first);
    assert_eq!(running(&hosted), BTreeSet::from([(1, key32(&b))]));
    assert_eq!(
        wanted(&mut hosted),
        BTreeSet::from([output(2)]),
        "A leaves with the run that started with it"
    );
}

/// CXR2-2: a batch that forgets the effect mid-opening: the opening under way keeps A wanted
/// and drawing.
#[test]
fn an_effect_under_way_keeps_its_shader_when_a_batch_forgets_the_effect() {
    let OpeningOnA { mut hosted, a, .. } = opening_on_a();
    hosted.send(vec![Command::ResetDeclarations]);
    assert_eq!(running(&hosted), BTreeSet::from([(1, key32(&a))]));
    assert_eq!(wanted(&mut hosted), BTreeSet::from([output(1)]));
    assert_eq!(drawn_by(&hosted, 1, &a.key), Some(output(1)));
}

/// CXR2-2: a give-up mid-opening (the host's connection ends; the copy's default tier applies,
/// none here): the opening under way keeps A wanted and drawing, from the session's checked
/// shader.
#[test]
fn an_effect_under_way_keeps_its_shader_across_a_give_up() {
    let OpeningOnA { mut hosted, a, .. } = opening_on_a();
    hosted.fixture.state_mut().policy_given_up();
    assert_eq!(running(&hosted), BTreeSet::from([(1, key32(&a))]));
    assert_eq!(wanted(&mut hosted), BTreeSet::from([output(1)]));
    assert_eq!(drawn_by(&hosted, 1, &a.key), Some(output(1)));
}
