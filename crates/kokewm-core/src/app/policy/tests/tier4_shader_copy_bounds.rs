// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the copy's shaders stay bounded across a long hot reload (CXM1-1): each save declares a
//! new version of the default package's shader, its pipeline is built and the copy takes a
//! new default tier naming it; the shaders the copy holds are those its tiers, the
//! declarations and the effects under way name, not every version built in the session. The
//! copy's default tier still draws its shader after a give-up (J-7335), a failed write leaves
//! the tier on disk drawing, and an effect under way keeps the shader it started with.

use std::collections::BTreeSet;

use koke_policy::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, Command, DeclareShader, Effect, EffectId,
    EffectShader,
};

use super::Hosted;
use super::tier4_shaders::{Queue, declare, hosted_with, key_of, shader};
use crate::app::policy::remote::RemoteLimits;
use crate::app::shaders::source::ShaderKey;

/// A host of the fourth stage whose pings need no answer for the test's minutes of writes.
fn hosted() -> (Hosted, std::sync::Arc<Queue>) {
    let limits = RemoteLimits {
        ping: std::time::Duration::from_secs(3600),
        ..RemoteLimits::default()
    };
    hosted_with(4, limits)
}

/// The checked words' hash version `n` is told apart by (its pipeline's key).
fn output(n: u32) -> [u8; 32] {
    let mut output = [0xa5; 32];
    output[..4].copy_from_slice(&n.to_le_bytes());
    output
}

/// A generation of the policy: the default package's effect 1 (the SDK's zoom sample) opens
/// windows drawing with `key`.
fn generation(key: &[u8]) -> Vec<Command> {
    let Some(Command::DeclareEffect(mut declare)) = super::tier4::sdk_samples().into_iter().next()
    else {
        unreachable!("the SDK's zoom");
    };
    declare.id = EffectId(1);
    declare.default_package = true;
    let body = declare.body.as_mut().expect("a body");
    body.fallback = None;
    body.shader = Some(EffectShader {
        key: key.to_vec(),
        params: vec![0.5],
        second: None,
    });
    vec![
        Command::ResetDeclarations,
        Command::DeclareEffect(declare),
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

/// Save `n`: version `n` is declared and checked, the generation naming it sent, and its
/// pipeline built (the copy may hold it from now on).
fn save(hosted: &mut Hosted, queue: &Queue, n: u32) -> DeclareShader {
    let sent = shader(60_000 + n);
    declare(hosted, sent.clone());
    let job = queue.jobs.lock().unwrap().len() - 1;
    queue.pass_as(job, output(n));
    hosted.fixture.state_mut().follow_policy_shaders();
    hosted.send(generation(&sent.key));
    hosted.fixture.state_mut().shader_pipelines_built();
    sent
}

/// The keys of the shaders the copy holds.
fn copied(hosted: &Hosted) -> BTreeSet<ShaderKey> {
    hosted.fixture.state().policy_shaders().copy_keys()
}

/// Whether a copy's default tier effect naming `sent` draws it with no host declaring it.
fn draws(hosted: &Hosted, sent: &DeclareShader) -> bool {
    let shaders = hosted.fixture.state().policy_shaders();
    shaders.ready(&key_of(sent), false).is_some()
}

/// CXM1-1: 130 saves in one connection, each taken by the copy as a new default tier: the
/// copy holds the latest versions alone (not one per save), and after a give-up the default
/// tier's effect still draws its shader (J-7335).
#[test]
fn a_hundred_and_thirty_saves_keep_the_copys_shaders_bounded() {
    let state = tempfile::tempdir().expect("a state directory");
    let (mut hosted, queue) = hosted();
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let mut last = None;
    for n in 0..130 {
        let sent = save(&mut hosted, &queue, n);
        assert!(
            super::tier4::written(&mut hosted, u64::from(n) + 1),
            "save {n} written"
        );
        last = Some(sent);
    }
    let sizes = hosted.fixture.state().policy_shaders().sizes();
    assert!(sizes.copies <= 3, "{sizes:?}");
    let one = crate::app::shaders::testdata::plain().len();
    assert!(sizes.copy_words <= 3 * one, "{sizes:?}");
    let last = last.expect("130 saves");
    hosted.fixture.state_mut().policy_given_up();
    assert!(
        draws(&hosted, &last),
        "the copy's default tier draws its shader"
    );
}

/// CXM1-1: a write that fails leaves the default tier on disk, which draws its shader after a
/// give-up though the declarations named a newer one.
#[test]
fn a_failed_write_leaves_the_tier_on_disk_drawing() {
    use std::os::unix::fs::PermissionsExt as _;
    let state = tempfile::tempdir().expect("a state directory");
    let (mut hosted, queue) = hosted();
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let a = save(&mut hosted, &queue, 1);
    assert!(super::tier4::written(&mut hosted, 1));
    let dir = state.path().join(crate::app::declared_copy::PLACE.dir);
    let writable = std::fs::metadata(&dir)
        .expect("the copy's directory")
        .permissions();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).expect("read-only");
    let _b = save(&mut hosted, &queue, 2);
    hosted.advance(1000);
    let failed = (0..2000).any(|_| {
        hosted.advance(0);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let copy = hosted.fixture.state().policy.declared_copy.as_ref();
        copy.expect("a declared copy").counts().failed > 0
    });
    std::fs::set_permissions(&dir, writable).expect("writable again");
    assert!(failed, "the write failed");
    hosted.fixture.state_mut().policy_given_up();
    assert!(draws(&hosted, &a), "the tier on disk draws its shader");
}

/// CXM1-1: an opening under way keeps the shader it started with in the copy while the copy
/// takes newer tiers; once it is gone, a later tier's take lets the copy drop it.
#[test]
fn an_effect_under_way_keeps_its_copied_shader() {
    let state = tempfile::tempdir().expect("a state directory");
    let (mut hosted, queue) = hosted();
    hosted.fixture.bypass_trial_markers();
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let a = save(&mut hosted, &queue, 1);
    assert!(super::tier4::written(&mut hosted, 1));
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let window = hosted.corners()[0].0;
    let running = || BTreeSet::from([(1, key_of(&a).0)]);
    assert_eq!(hosted.fixture.state().fx().running_shader_keys(), running());
    let _b = save(&mut hosted, &queue, 2);
    assert!(super::tier4::written(&mut hosted, 2));
    assert_eq!(hosted.fixture.state().fx().running_shader_keys(), running());
    assert!(
        copied(&hosted).contains(&key_of(&a)),
        "the opening's shader"
    );
    hosted.fixture.state_mut().fx_mut().forget(window);
    let c = save(&mut hosted, &queue, 3);
    assert!(super::tier4::written(&mut hosted, 3));
    let copied = copied(&hosted);
    assert!(!copied.contains(&key_of(&a)), "{copied:?}");
    assert!(copied.contains(&key_of(&c)));
}

/// MF-v: an opening under way keeps the shader it started with in the copy over two saves,
/// when neither the declarations nor their previous version name it any more.
#[test]
fn an_effect_under_way_keeps_its_copied_shader_over_two_saves() {
    let state = tempfile::tempdir().expect("a state directory");
    let (mut hosted, queue) = hosted();
    hosted.fixture.bypass_trial_markers();
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let a = save(&mut hosted, &queue, 1);
    assert!(super::tier4::written(&mut hosted, 1));
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let running = || BTreeSet::from([(1, key_of(&a).0)]);
    for n in 2..=3 {
        let _ = save(&mut hosted, &queue, n);
        assert!(super::tier4::written(&mut hosted, u64::from(n)));
    }
    assert_eq!(hosted.fixture.state().fx().running_shader_keys(), running());
    assert!(
        copied(&hosted).contains(&key_of(&a)),
        "the opening's shader: {:?}",
        copied(&hosted)
    );
}
