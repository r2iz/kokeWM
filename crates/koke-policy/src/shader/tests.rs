// SPDX-License-Identifier: GPL-3.0-or-later
use sha2::{Digest as _, Sha256};

use super::{CheckedShader, InvalidShader, KeyDigest, ShaderKey, check, rejected};
use crate::contract::{
    DeclarationKind, DeclarationRefusal, DeclareShader, ShaderKind, ShaderRejection,
};
use crate::limits;

/// The app's digest (sha2), as kokeWM wires it.
struct Sha2;

impl KeyDigest for Sha2 {
    fn sha256(&self, parts: &[&[u8]]) -> [u8; 32] {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update(part);
        }
        hash.finalize().into()
    }
}

/// The key the SDK computes: SHA-256 of the domain, abi and kind (little-endian u32 each), then
/// the words.
fn key_of(abi: u32, kind: u32, spirv: &[u8]) -> Vec<u8> {
    let mut hash = Sha256::new();
    hash.update(b"kokewm-shader-v1");
    hash.update(abi.to_le_bytes());
    hash.update(kind.to_le_bytes());
    hash.update(spirv);
    hash.finalize().to_vec()
}

fn words(n: usize) -> Vec<u8> {
    (0..n as u32)
        .flat_map(|w| (0x0723_0203 ^ w).to_le_bytes())
        .collect()
}

fn declared(kind: ShaderKind, spirv: Vec<u8>) -> DeclareShader {
    DeclareShader {
        key: key_of(1, kind.wire_value(), &spirv),
        abi: 1,
        kind: Ok(kind),
        spirv,
    }
}

#[test]
fn a_well_formed_shader_is_checked_into_its_words() {
    let shader = declared(ShaderKind::WindowPlane, words(5));
    let key = shader.key.clone();

    let CheckedShader {
        key: checked,
        abi,
        kind,
        words,
    } = check(shader, &Sha2).expect("a well-formed shader");

    assert_eq!(checked.as_bytes(), &key[..]);
    assert_eq!((abi, kind), (1, ShaderKind::WindowPlane));
    assert_eq!(words.len(), 5);
    assert_eq!(words[1], 0x0723_0203 ^ 1, "little-endian words");
}

#[test]
fn every_kind_is_taken_and_hashed_with_its_wire_value() {
    for kind in [
        ShaderKind::WindowPlane,
        ShaderKind::WindowMesh,
        ShaderKind::UiFill,
    ] {
        assert!(check(declared(kind, words(3)), &Sha2).is_ok(), "{kind:?}");
    }
    let mut mesh = declared(ShaderKind::WindowMesh, words(3));
    mesh.kind = Ok(ShaderKind::UiFill);
    assert_eq!(
        check(mesh, &Sha2).map(|_| ()).unwrap_err().why,
        InvalidShader::KeyMismatch,
        "the kind is part of the key"
    );
}

/// m7-stage4-freeze 1.5's refusal table, the wire's row: each refused as SHADER, INVALID,
/// naming the key, and the same bytes again the same way (nothing remembered).
#[test]
fn the_wire_forms_the_table_names_are_refused_naming_the_key() {
    let over = limits::MAX_SHADER_BYTES / 4 + 1;
    let mut cases: Vec<(DeclareShader, InvalidShader)> = Vec::new();
    cases.push((
        declared(ShaderKind::WindowPlane, words(over)),
        InvalidShader::TooLarge(over * 4),
    ));
    let mut ragged = declared(ShaderKind::WindowPlane, words(4));
    ragged.spirv.pop();
    ragged.key = key_of(1, 1, &ragged.spirv);
    cases.push((ragged, InvalidShader::NotWords(15)));
    let mut abi = declared(ShaderKind::WindowPlane, words(4));
    abi.abi = 2;
    abi.key = key_of(2, 1, &abi.spirv);
    cases.push((abi, InvalidShader::Abi(2)));
    let mut abi_0 = declared(ShaderKind::WindowPlane, words(4));
    abi_0.abi = 0;
    abi_0.key = key_of(0, 1, &abi_0.spirv);
    cases.push((abi_0, InvalidShader::Abi(0)));
    let mut key_bit = declared(ShaderKind::WindowMesh, words(4));
    key_bit.key[31] ^= 0x80;
    cases.push((key_bit, InvalidShader::KeyMismatch));
    let mut unknown = declared(ShaderKind::WindowPlane, words(4));
    unknown.kind = Err(9);
    unknown.key = key_of(1, 9, &unknown.spirv);
    cases.push((unknown, InvalidShader::Kind(9)));
    let mut unspecified = declared(ShaderKind::WindowPlane, words(4));
    unspecified.kind = Err(0);
    cases.push((unspecified, InvalidShader::Kind(0)));
    let mut mismatch = declared(ShaderKind::WindowPlane, words(4));
    mismatch.spirv[0] ^= 1;
    cases.push((mismatch, InvalidShader::KeyMismatch));

    for (shader, why) in cases {
        let key = shader.key.clone();
        for attempt in 0..2 {
            let refused = check(shader.clone(), &Sha2).map(|_| ()).unwrap_err();
            assert_eq!(refused.why, why, "attempt {attempt}");
            let told = refused.told();
            assert_eq!(told.kind, DeclarationKind::Shader);
            assert_eq!(told.reason, Some(DeclarationRefusal::Invalid));
            assert_eq!(told.shader, key, "{why:?} names the key");
            assert_eq!((told.index, told.declared_id), (0, None));
            assert!(!told.detail.is_empty());
        }
    }
}

#[test]
fn the_size_cap_is_inclusive() {
    let at = limits::MAX_SHADER_BYTES / 4;
    assert!(check(declared(ShaderKind::UiFill, words(at)), &Sha2).is_ok());
}

#[test]
fn a_key_of_another_length_is_refused_without_naming_it() {
    let mut shader = declared(ShaderKind::WindowPlane, words(4));
    shader.key.push(0);
    let refused = check(shader, &Sha2).map(|_| ()).unwrap_err();
    assert_eq!(refused.why, InvalidShader::KeyLength(33));
    assert!(refused.told().shader.is_empty());
}

#[test]
fn a_key_is_read_from_32_bytes_only() {
    assert!(ShaderKey::from_wire(&[7; 32]).is_some());
    assert!(ShaderKey::from_wire(&[7; 31]).is_none());
    assert_eq!(ShaderKey::from_wire(&[7; 32]).map(|k| k.0), Some([7; 32]));
}

#[test]
fn a_rejection_s_log_is_cut_to_its_cap_at_a_character() {
    let key = ShaderKey([3; 32]);
    let long = "é".repeat(limits::MAX_SHADER_LOG_BYTES);
    let told = rejected(key, ShaderRejection::Loop, &long);
    assert!(told.log.len() <= limits::MAX_SHADER_LOG_BYTES);
    assert!(told.log.len() > limits::MAX_SHADER_LOG_BYTES - 2);
    assert_eq!(
        (told.key, told.reason),
        (vec![3; 32], ShaderRejection::Loop)
    );
    assert_eq!(rejected(key, ShaderRejection::Form, "short").log, "short");
}
