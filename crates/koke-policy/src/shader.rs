// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's shaders as kokeWM takes their wire form (version 4; m7-plan 4.7;
//! m7-stage4-freeze 1.5's refusal table, its first row): a `DeclareShader` is [`check`]ed into
//! a [`CheckedShader`] (its key, ABI, kind and words) for kokeWM's checker, or refused as
//! `DeclarationsRefused(SHADER, INVALID)` naming its key. Nothing is remembered: the same bytes
//! again are refused the same way.
//!
//! | Refused when | Why |
//! |---|---|
//! | the key is not [`SHADER_KEY_BYTES`] | [`InvalidShader::KeyLength`] (the refusal names no key) |
//! | the words are over [`MAX_SHADER_BYTES`] | [`InvalidShader::TooLarge`] |
//! | the bytes are not whole words | [`InvalidShader::NotWords`] |
//! | the ABI is not [`SHADER_ABI`] | [`InvalidShader::Abi`] |
//! | the kind is UNSPECIFIED or one this side does not know | [`InvalidShader::Kind`] |
//! | the key is not the SHA-256 of the domain, ABI, kind and words | [`InvalidShader::KeyMismatch`] |
//!
//! The connection's counts and bytes (64 shaders, 16 MiB) and the checker's queue are the
//! app's (`DeclarationsRefused(SHADER, BUDGET)`): a shader is a message of its own, not part of
//! a batch, and its store spans the connection. The hash is the app's digest ([`KeyDigest`]):
//! koke-policy takes no hashing crate.

use crate::contract::{
    DeclarationKind, DeclarationRefusal, DeclareShader, RefusedDeclaration, ShaderKind,
    ShaderRejected, ShaderRejection,
};
use crate::limits::{MAX_SHADER_BYTES, MAX_SHADER_LOG_BYTES, SHADER_ABI, SHADER_KEY_BYTES};

/// What a shader's key hashes first (m7-stage4-freeze 1.5).
pub const KEY_DOMAIN: &[u8] = b"kokewm-shader-v1";

/// SHA-256, which the app gives the check (kokeWM's `sha2`).
pub trait KeyDigest {
    /// The SHA-256 of `parts`, one after another.
    fn sha256(&self, parts: &[&[u8]]) -> [u8; 32];
}

/// A shader's key: the SHA-256 of [`KEY_DOMAIN`], its ABI and kind (each a little-endian u32),
/// then its words as the wire has them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShaderKey(pub(crate) [u8; 32]);

impl ShaderKey {
    /// The key of the wire's `bytes`; `None` unless they are [`SHADER_KEY_BYTES`].
    pub fn from_wire(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }

    /// The key of a shader of `abi`, kind `kind` (its wire value) and `spirv`.
    pub fn of(abi: u32, kind: u32, spirv: &[u8], digest: &impl KeyDigest) -> Self {
        Self(digest.sha256(&[KEY_DOMAIN, &abi.to_le_bytes(), &kind.to_le_bytes(), spirv]))
    }

    /// The key as the wire has it.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// A shader whose wire form is kokeWM's: what kokeWM's checker takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedShader {
    /// Its key, which the declarations name it by.
    pub key: ShaderKey,
    /// Its ABI version.
    pub abi: u32,
    /// What it is for.
    pub kind: ShaderKind,
    /// Its SPIR-V words.
    pub words: Vec<u32>,
}

/// Why kokeWM refused a `DeclareShader`'s wire form.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidShader {
    /// Its key is not of [`SHADER_KEY_BYTES`].
    #[error("a key of {0} bytes, not {SHADER_KEY_BYTES}")]
    KeyLength(usize),
    /// Its words are over [`MAX_SHADER_BYTES`].
    #[error("{0} bytes of SPIR-V, over {MAX_SHADER_BYTES}")]
    TooLarge(usize),
    /// Its bytes are not whole words.
    #[error("{0} bytes of SPIR-V, not whole words")]
    NotWords(usize),
    /// Its ABI is not [`SHADER_ABI`].
    #[error("ABI {0}, not {SHADER_ABI}")]
    Abi(u32),
    /// Its kind is UNSPECIFIED or one this kokeWM does not know.
    #[error("kind {0}, no kind of a shader")]
    Kind(i32),
    /// Its key is not the hash of what it holds.
    #[error("a key that is not the hash of its ABI, kind and words")]
    KeyMismatch,
}

/// A `DeclareShader` refused for its wire form, with the key it came with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderRefused {
    /// The key it came with (named in the refusal when it is [`SHADER_KEY_BYTES`]).
    pub key: Vec<u8>,
    /// Why.
    pub why: InvalidShader,
}

impl ShaderRefused {
    /// The refusal as kokeWM tells the policy of it: kind SHADER, INVALID, naming the key.
    pub fn told(&self) -> RefusedDeclaration {
        RefusedDeclaration {
            kind: DeclarationKind::Shader,
            index: 0,
            detail: self.why.to_string(),
            reason: Some(DeclarationRefusal::Invalid),
            image: Vec::new(),
            slot: None,
            declared_id: None,
            shader: if self.key.len() == SHADER_KEY_BYTES {
                self.key.clone()
            } else {
                Vec::new()
            },
        }
    }
}

/// Checks the wire form of `shader` (the refusal table's first row) with `digest`.
pub fn check(
    shader: DeclareShader,
    digest: &impl KeyDigest,
) -> Result<CheckedShader, ShaderRefused> {
    let DeclareShader {
        key,
        abi,
        kind,
        spirv,
    } = shader;
    let refused = |key: Vec<u8>, why| Err(ShaderRefused { key, why });
    let Some(wire_key) = ShaderKey::from_wire(&key) else {
        let length = key.len();
        return refused(key, InvalidShader::KeyLength(length));
    };
    if spirv.len() > MAX_SHADER_BYTES {
        return refused(key, InvalidShader::TooLarge(spirv.len()));
    }
    if spirv.len() % 4 != 0 {
        return refused(key, InvalidShader::NotWords(spirv.len()));
    }
    if abi != SHADER_ABI {
        return refused(key, InvalidShader::Abi(abi));
    }
    let kind = match kind {
        Ok(kind) => kind,
        Err(value) => return refused(key, InvalidShader::Kind(value)),
    };
    if ShaderKey::of(abi, kind.wire_value(), &spirv, digest) != wire_key {
        return refused(key, InvalidShader::KeyMismatch);
    }
    let words = spirv
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect();
    Ok(CheckedShader {
        key: wire_key,
        abi,
        kind,
        words,
    })
}

/// The `ShaderRejected` kokeWM tells of `key`, its `log` cut to [`MAX_SHADER_LOG_BYTES`] at a
/// character's boundary.
pub fn rejected(key: ShaderKey, reason: ShaderRejection, log: &str) -> ShaderRejected {
    let mut end = log.len().min(MAX_SHADER_LOG_BYTES);
    while !log.is_char_boundary(end) {
        end -= 1;
    }
    ShaderRejected {
        key: key.0.to_vec(),
        reason,
        log: log[..end].to_owned(),
    }
}

#[cfg(test)]
mod tests;
