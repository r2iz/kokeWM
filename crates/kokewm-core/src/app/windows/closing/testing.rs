// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU tests' rig of a close a policy's own effect runs: the SDK's samples as a host
//! declares them, a close rule that names one, and the policy's own bend of a closing window.

use std::rc::Rc;

use koke_policy::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, Curve, DeclareEffect, Effect as Built,
    EffectId, EffectInput, EffectKind, EffectOutput, EffectShader,
};

use crate::app::State;
use crate::app::policy::declarations::effects::EffectSet;
use crate::app::window_layers::bent::testing::Untimed;

/// The policy's own effect that bends.
pub(crate) const BEND: EffectId = EffectId(40);
/// The close rule for every window: `effect` over `ms`, naming `declared`.
pub(crate) fn close_rule(effect: Built, ms: u32, declared: Option<EffectId>) -> AnimationRule {
    AnimationRule {
        trigger: AnimationTrigger::Close,
        window_match: None,
        spec: AnimationSpec {
            effect,
            duration_ms: ms,
            curve: None,
            params: None,
            user_effect: declared,
        },
    }
}

/// The SDK's effect samples (zoom 1, fade 2, zap 3, squeezimize 4: the wire fixture
/// `effects-sdk`).
pub(crate) fn sdk_samples() -> Vec<DeclareEffect> {
    use koke_policy::contract::{Command, FromPolicy};
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proto/kokewm/policy/v1/testdata/tier4/effects-sdk.frames"
    );
    let mut decoder = koke_policy::wire::Decoder::default();
    decoder.push(&std::fs::read(fixture).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    commands
        .into_iter()
        .map(|command| match command {
            Command::DeclareEffect(declare) => *declare,
            other => panic!("not a declaration: {other:?}"),
        })
        .collect()
}

/// The SDK's squeezimize (sample 4) as the policy's own effect of a close and of a minimize: it
/// squeezes by its trigger's curve toward the middle of the output's bottom edge.
fn own_bend() -> DeclareEffect {
    let mut bend = sdk_samples()
        .into_iter()
        .find(|d| d.id == EffectId(4))
        .expect("the SDK's squeezimize");
    bend.id = BEND;
    let body = bend.body.as_mut().expect("its body");
    body.kinds = vec![EffectKind::Close, EffectKind::Minimize];
    body.input = EffectInput::Snapshot;
    body.atoms.clear();
    body.cases
        .retain(|case| case.mask == 1 && case.outputs.contains(&EffectOutput::Squeeze));
    assert_eq!(body.cases.len(), 1, "the case with a target");
    body.cases[0].mask = 0;
    bend
}

/// Windows of `state` close by [`own_bend`] over 5 s: held squeezed by `held` of the way, else
/// from their place into the target, linearly. The declared effects' CPU watch is off: on a busy
/// machine it would stop the effect.
pub(crate) fn close_bent(state: &mut State, held: Option<f32>) {
    close_by(state, own_bend(), held);
}

/// The same from their place into the target, drawn by the policy's `shader`.
pub(crate) fn close_bent_drawn_by(state: &mut State, shader: EffectShader) {
    let mut bend = own_bend();
    bend.body.as_mut().expect("its body").shader = Some(shader);
    close_by(state, bend, None);
}

/// Windows of `state` close turned by `radians` for 5 s, by the policy's own effect.
pub(crate) fn close_turned(state: &mut State, radians: f32) {
    let mut turn = own_bend();
    for case in &mut turn.body.as_mut().expect("its body").cases {
        for output in &mut case.outputs {
            if *output == EffectOutput::Squeeze {
                *output = EffectOutput::Rotation;
            }
        }
    }
    close_by(state, turn, Some(radians));
}

/// The ghosts of `state` that wait for their images are given their glasses' masks, as those a
/// user's shader draws are (`testkit::user_shaders`: its look is set where the app resolves it).
pub(crate) fn mask_waiting_ghosts(state: &mut State) {
    for seed in &mut state.closing.seeds {
        seed.masked = true;
    }
}

fn close_by(state: &mut State, bend: DeclareEffect, held: Option<f32>) {
    state.fx_mut().set_cpu_meter(Rc::new(Untimed));
    let effects = EffectSet::of([bend]);
    state.policy.declarations_mut().declare_effects(effects);
    state.follow_declared_effects();
    let mut rule = close_rule(Built::Unspecified, 5000, Some(BEND));
    let [from, to] = held.map_or([0.0, 1.0], |t| [t, t]);
    rule.spec.curve = Some(Curve::Lut(vec![from, to]));
    state.declare_animation_rules(vec![rule]);
}
