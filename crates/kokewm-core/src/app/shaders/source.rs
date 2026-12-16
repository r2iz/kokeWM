// SPDX-License-Identifier: GPL-3.0-or-later
//! A declared shader as the checker takes it: its key, ABI, kind and words (the seam with
//! koke-policy's `CheckedShader`, which becomes this).

use std::sync::Arc;

use koke_gpu::spirv_bounds::Allowance;
use koke_render::UserVertex;

/// The only ABI version there is (m7-plan 4.7: ABI v1).
pub(crate) const ABI_V1: u32 = 1;

/// A shader's key: the SHA-256 the host computed over its ABI, kind and words (freeze
/// table 1.5). Effects, fills, trial markers and quarantine name a shader by it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ShaderKey(pub(crate) [u8; 32]);

/// What a shader is for: which built-in vertex stage it is drawn with and which bindings it
/// may sample.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ShaderKind {
    /// A window effect on a plane (`plane.vert`).
    WindowPlane,
    /// A window effect on a mesh (`mesh.vert`).
    WindowMesh,
    /// A UI node's fill (`plane.vert` over the node's cache texture; binding 1 only).
    UiFill,
}

impl ShaderKind {
    /// Its number in the checking child's request (as the contract's `ShaderKind`).
    pub(crate) const fn number(self) -> u32 {
        match self {
            Self::WindowPlane => 1,
            Self::WindowMesh => 2,
            Self::UiFill => 3,
        }
    }

    /// The kind of `number`, if it names one.
    pub(crate) fn from_number(number: u32) -> Option<Self> {
        [Self::WindowPlane, Self::WindowMesh, Self::UiFill]
            .into_iter()
            .find(|k| k.number() == number)
    }

    /// The vertex stage it is drawn with.
    pub(crate) const fn vertex(self) -> UserVertex {
        match self {
            Self::WindowPlane | Self::UiFill => UserVertex::Plane,
            Self::WindowMesh => UserVertex::Mesh,
        }
    }

    /// Whether binding 0 (the window's image or snapshot) is there to sample: not for a UI
    /// fill, which has no window image (J-5561).
    pub(crate) const fn window_image(self) -> bool {
        !matches!(self, Self::UiFill)
    }

    /// What its checks allow: `discard` (J-5451) for every kind.
    pub(crate) const fn allowance(self) -> Allowance {
        Allowance { demote: true }
    }
}

/// A declared shader to check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShaderSource {
    pub(crate) key: ShaderKey,
    pub(crate) abi: u32,
    pub(crate) kind: ShaderKind,
    pub(crate) words: Arc<[u32]>,
}

impl ShaderSource {
    /// The bytes its words take, which the checker's queue counts.
    pub(crate) fn bytes(&self) -> usize {
        self.words.len() * 4
    }
}

impl From<koke_policy::contract::ShaderKind> for ShaderKind {
    fn from(kind: koke_policy::contract::ShaderKind) -> Self {
        use koke_policy::contract::ShaderKind as Wire;
        match kind {
            Wire::WindowPlane => Self::WindowPlane,
            Wire::WindowMesh => Self::WindowMesh,
            Wire::UiFill => Self::UiFill,
        }
    }
}

/// A shader whose wire form koke-policy took is the checker's to check.
impl From<koke_policy::shader::CheckedShader> for ShaderSource {
    fn from(shader: koke_policy::shader::CheckedShader) -> Self {
        let mut key = [0; 32];
        key.copy_from_slice(shader.key.as_bytes());
        Self {
            key: ShaderKey(key),
            abi: shader.abi,
            kind: shader.kind.into(),
            words: shader.words.into(),
        }
    }
}

/// The SHA-256 the wire check computes a shader's key with (koke-policy takes no hashing crate).
pub(crate) struct Sha256Key;

impl koke_policy::shader::KeyDigest for Sha256Key {
    fn sha256(&self, parts: &[&[u8]]) -> [u8; 32] {
        use sha2::{Digest as _, Sha256};
        let mut hash = Sha256::new();
        for part in parts {
            hash.update(part);
        }
        hash.finalize().into()
    }
}

#[cfg(test)]
mod tests {
    use koke_policy::contract::{self, DeclareShader};
    use koke_policy::shader::{self, KeyDigest as _};

    use super::{Sha256Key, ShaderKind, ShaderSource};

    #[test]
    fn the_contracts_kinds_are_the_checkers_by_number() {
        for kind in [
            contract::ShaderKind::WindowPlane,
            contract::ShaderKind::WindowMesh,
            contract::ShaderKind::UiFill,
        ] {
            assert_eq!(
                ShaderKind::from(kind).number(),
                kind.wire_value(),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_shader_the_wire_check_takes_is_the_checkers_source() {
        let words = [0x0723_0203_u32, 0x0001_0600, 0, 8, 0];
        let spirv: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let key = shader::ShaderKey::of(1, 2, &spirv, &Sha256Key);
        let declared = DeclareShader {
            key: key.as_bytes().to_vec(),
            abi: 1,
            kind: Ok(contract::ShaderKind::WindowMesh),
            spirv,
        };
        let source = ShaderSource::from(shader::check(declared, &Sha256Key).expect("its form"));
        assert_eq!(source.key.0.as_slice(), key.as_bytes());
        assert_eq!(source.abi, 1);
        assert_eq!(source.kind, ShaderKind::WindowMesh);
        assert_eq!(&*source.words, &words);
    }

    #[test]
    fn the_key_digest_is_the_sha256_of_its_parts_one_after_another() {
        let abc: [u8; 32] = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ];
        assert_eq!(Sha256Key.sha256(&[b"a", b"", b"bc"]), abc);
    }
}
