// SPDX-License-Identifier: GPL-3.0-or-later
//! The copy form of a checked shader (m7-plan 4.7, CX2-6, CX3-3): what the last good
//! declarations keep of it. A shader's key hashes its declared (input) words, while the
//! copy keeps R2S's output, so the copy is not a `DeclareShader`: it holds the original
//! key, the ABI, the kind, the output words and their SHA-256. Effects, fills, trial
//! markers and quarantine go on naming the shader by the original key; the output's hash
//! keys only pipelines and blobs. Reading a copy back checks its form and its words' hash
//! here, then hands the words to a child for `spirv-val` and the post checks, without R2S
//! (its own output does not change under it again). Pure: wiring it into the declared copy
//! comes with the shaders' end to end (round 2).
//!
//! The bytes: `KSHCOPY1`, the key (32), the ABI, the kind's number, the words' SHA-256
//! (32), the word count, the words (integers little-endian u32).

use std::sync::Arc;

use sha2::{Digest as _, Sha256};
use thiserror::Error;

use super::checker::{CheckJob, Ticket};
use super::child::words_bytes;
use super::protocol::Mode;
use super::recheck::CheckedShader;
use super::source::{ShaderKey, ShaderKind, ShaderSource};
use koke_gpu::spirv_bounds::MAX_WORDS;

const MAGIC: &[u8; 8] = b"KSHCOPY1";
const HEAD: usize = 8 + 32 + 4 + 4 + 32 + 4;

/// A checked shader as the last good declarations copy it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShaderCopy {
    pub(crate) key: ShaderKey,
    pub(crate) abi: u32,
    pub(crate) kind: ShaderKind,
    pub(crate) words: Arc<[u32]>,
    pub(crate) words_sha256: [u8; 32],
}

/// A copy's bytes that cannot be read back.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum CopyError {
    /// Not the form above (too short, another version, an unknown kind, too many words).
    #[error("a shader copy of another form: {0}")]
    Form(&'static str),
    /// The words do not have the SHA-256 the copy gives.
    #[error("a shader copy whose words do not match their hash")]
    Hash,
}

impl ShaderCopy {
    /// The copy of the shader `source` declared, as checked.
    pub(crate) fn of(source: &ShaderSource, checked: &CheckedShader) -> Self {
        Self {
            key: source.key,
            abi: source.abi,
            kind: source.kind,
            words: checked.shader.words().into(),
            words_sha256: checked.output_sha256,
        }
    }

    /// Its bytes.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEAD + self.words.len() * 4);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.key.0);
        bytes.extend_from_slice(&self.abi.to_le_bytes());
        bytes.extend_from_slice(&self.kind.number().to_le_bytes());
        bytes.extend_from_slice(&self.words_sha256);
        let count = u32::try_from(self.words.len()).expect("at most 960 KiB of words");
        bytes.extend_from_slice(&count.to_le_bytes());
        bytes.extend(words_bytes(&self.words));
        bytes
    }

    /// Reads the copy at the start of `bytes`, checking its words' hash; returns it and the
    /// bytes it took.
    pub(crate) fn decode(bytes: &[u8]) -> Result<(Self, usize), CopyError> {
        let head = bytes
            .get(..HEAD)
            .ok_or(CopyError::Form("shorter than its head"))?;
        if &head[..8] != MAGIC {
            return Err(CopyError::Form("another version"));
        }
        let u32_at =
            |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let key = ShaderKey(head[8..40].try_into().expect("32 bytes"));
        let abi = u32_at(40);
        let kind = ShaderKind::from_number(u32_at(44)).ok_or(CopyError::Form("an unknown kind"))?;
        let words_sha256: [u8; 32] = head[48..80].try_into().expect("32 bytes");
        let count = u32_at(80) as usize;
        if count > MAX_WORDS {
            return Err(CopyError::Form("more than 960 KiB of words"));
        }
        let end = HEAD + count * 4;
        let body = bytes
            .get(HEAD..end)
            .ok_or(CopyError::Form("shorter than its words"))?;
        if <[u8; 32]>::from(Sha256::digest(body)) != words_sha256 {
            return Err(CopyError::Hash);
        }
        let words = body
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect();
        Ok((
            Self {
                key,
                abi,
                kind,
                words,
                words_sha256,
            },
            end,
        ))
    }

    /// The check of its re-read, answering for `generation`: `spirv-val` and the post
    /// checks in a child, no R2S, the result's words held to the copy's hash.
    pub(crate) fn reread(&self, generation: u64) -> CheckJob {
        CheckJob {
            ticket: Ticket {
                generation,
                key: self.key,
            },
            source: ShaderSource {
                key: self.key,
                abi: self.abi,
                kind: self.kind,
                words: Arc::clone(&self.words),
            },
            mode: Mode::Reread,
            expected: Some(self.words_sha256),
        }
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest as _, Sha256};

    use super::{CopyError, ShaderCopy};
    use crate::app::shaders::child::words_bytes;
    use crate::app::shaders::protocol::Mode;
    use crate::app::shaders::recheck::CheckedShader;
    use crate::app::shaders::source::{ShaderKey, ShaderKind, ShaderSource};
    use crate::app::shaders::testdata;
    use koke_render::ValidatedSpirv;

    fn copy() -> ShaderCopy {
        let declared = testdata::unrolled();
        let checked_words = testdata::plain();
        let kind = ShaderKind::WindowPlane;
        let source = ShaderSource {
            key: ShaderKey([3; 32]),
            abi: 1,
            kind,
            words: declared.into(),
        };
        let shader = ValidatedSpirv::new(
            checked_words.clone().into(),
            kind.vertex(),
            kind.allowance(),
            kind.window_image(),
        )
        .unwrap();
        ShaderCopy::of(
            &source,
            &CheckedShader {
                shader,
                output_sha256: Sha256::digest(words_bytes(&checked_words)).into(),
            },
        )
    }

    #[test]
    fn a_copy_keeps_the_original_key_and_the_output_words_and_reads_back() {
        let copy = copy();
        assert_eq!(copy.key, ShaderKey([3; 32]));
        assert_eq!(&copy.words[..], &testdata::plain()[..]);
        let mut bytes = copy.encode();
        bytes.extend_from_slice(b"next");
        assert_eq!(
            ShaderCopy::decode(&bytes),
            Ok((copy.clone(), bytes.len() - 4))
        );
    }

    #[test]
    fn a_copy_whose_words_or_form_changed_is_not_read() {
        let bytes = copy().encode();
        let mut flipped = bytes.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 1;
        assert_eq!(ShaderCopy::decode(&flipped), Err(CopyError::Hash));
        assert!(matches!(
            ShaderCopy::decode(&bytes[..bytes.len() - 1]),
            Err(CopyError::Form(_))
        ));
        let mut version = bytes.clone();
        version[7] = b'2';
        assert!(matches!(
            ShaderCopy::decode(&version),
            Err(CopyError::Form(_))
        ));
        let mut kind = bytes;
        kind[44] = 9;
        assert!(matches!(ShaderCopy::decode(&kind), Err(CopyError::Form(_))));
    }

    #[test]
    fn its_reread_validates_without_r2s_under_the_original_key() {
        let copy = copy();
        let job = copy.reread(4);
        assert_eq!(job.mode, Mode::Reread);
        assert_eq!(job.ticket.key, copy.key);
        assert_eq!(job.ticket.generation, 4);
        assert_eq!(job.expected, Some(copy.words_sha256));
        assert_eq!(&job.source.words[..], &copy.words[..]);
    }
}
