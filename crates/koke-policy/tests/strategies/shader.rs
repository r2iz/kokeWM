// SPDX-License-Identifier: GPL-3.0-or-later
//! Strategies for version 4's shaders, of any shape (the wire carries what koke-policy's check
//! would refuse, and a kind this side does not know).

use koke_policy::contract::{
    DeclareShader, EffectSecond, EffectShader, ShaderKind, ShaderRejected, ShaderRejection,
};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;

use super::text;
use super::ui::number;

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    vec(any::<u8>(), 0..40)
}

pub fn declare_shader() -> impl Strategy<Value = DeclareShader> {
    let kind = prop_oneof![
        Just(Ok(ShaderKind::WindowPlane)),
        Just(Ok(ShaderKind::WindowMesh)),
        Just(Ok(ShaderKind::UiFill)),
        Just(Err(0)),
        (4..i32::MAX).prop_map(Err),
    ];
    (bytes(), any::<u32>(), kind, bytes()).prop_map(|(key, abi, kind, spirv)| DeclareShader {
        key,
        abi,
        kind,
        spirv,
    })
}

pub fn shader_rejected() -> impl Strategy<Value = ShaderRejected> {
    use ShaderRejection::*;
    let reason = proptest::sample::select(vec![
        Form,
        Invalid,
        Loop,
        Limit,
        Interface,
        UnrollBudget,
        CompileBudget,
        NoTools,
        Driver,
        Quarantined,
    ]);
    (bytes(), reason, text()).prop_map(|(key, reason, log)| ShaderRejected { key, reason, log })
}

pub fn effect_shader() -> impl Strategy<Value = EffectShader> {
    let second = prop_oneof![Just(EffectSecond::Old), Just(EffectSecond::Backdrop)];
    (bytes(), vec(number(), 0..4), option::of(second)).prop_map(|(key, params, second)| {
        EffectShader {
            key,
            params,
            second,
        }
    })
}
