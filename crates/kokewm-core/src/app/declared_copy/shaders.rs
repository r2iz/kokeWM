// SPDX-License-Identifier: GPL-3.0-or-later
//! The declared copy's shaders (m7-plan 4.7 '写しの中の SPIR-V', 4.8; J-7227): the checked
//! form ([`ShaderCopy`]: the original key, the ABI, the kind, R2S's output words and their
//! SHA-256) of every shader the copied tiers' effects name, in a file of their own next to the
//! tiers', `<state>/declared/shaders.bin`, written by the copy's writer before the tiers.
//!
//! | Part | Bytes |
//! |---|---|
//! | the header | the magic `KDSHADR1`; the count (u32 LE) |
//! | each shader | a [`ShaderCopy`]'s bytes (`KSHCOPY1`, its key, ABI, kind, words' SHA-256, count, words) |
//!
//! At the start the shaders are read back, each checked by its hash here, and handed to the
//! checker's re-read (`spirv-val` and the post checks in a child, no R2S: `Mode::Reread`); the
//! copy's effects draw a shader once its re-read is ready, their fallback until then. A key a
//! copied effect names that the file lacks (a copy of an earlier build, a shader that did not
//! fit) leaves that effect on its fallback. The tiers' own file stays as it was (its builds
//! read it as before): a shader is never in it.

use thiserror::Error;

use crate::app::shaders::copy::{CopyError, ShaderCopy};
use crate::app::ui::last_good::file::CopyPlace;

/// Where the copy's shaders are in the state directory.
pub(crate) const PLACE: CopyPlace = CopyPlace {
    dir: "declared",
    name: "shaders.bin",
};

const MAGIC: &[u8; 8] = b"KDSHADR1";
/// The most shaders the file holds: a connection's 64, in both tiers.
pub(crate) const MAX_SHADERS: usize = 128;
/// The most bytes the file is read up to: 128 shaders of 960 KiB and their heads.
pub(crate) const MAX_FILE: u64 = 128 * (960 * 1024 + 128) + 12;

/// Why the copy's shaders are not read.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum ShadersError {
    /// Not the file's form (magic, count, length).
    #[error("not the declared copy's shaders: {0}")]
    Form(&'static str),
    /// A shader of it does not read back.
    #[error(transparent)]
    Copy(#[from] CopyError),
}

/// The file's bytes of `shaders` (at most [`MAX_SHADERS`]; past it the rest are left out).
pub(crate) fn encode(shaders: &[ShaderCopy]) -> Vec<u8> {
    let shaders = &shaders[..shaders.len().min(MAX_SHADERS)];
    let mut bytes = MAGIC.to_vec();
    let count = u32::try_from(shaders.len()).expect("at most 128");
    bytes.extend_from_slice(&count.to_le_bytes());
    for shader in shaders {
        bytes.extend(shader.encode());
    }
    bytes
}

/// The shaders of the file's `bytes`, each of its words' hash.
pub(crate) fn decode(bytes: &[u8]) -> Result<Vec<ShaderCopy>, ShadersError> {
    let head = bytes
        .get(..12)
        .ok_or(ShadersError::Form("shorter than its head"))?;
    if &head[..8] != MAGIC {
        return Err(ShadersError::Form("another magic"));
    }
    let count = u32::from_le_bytes([head[8], head[9], head[10], head[11]]) as usize;
    if count > MAX_SHADERS {
        return Err(ShadersError::Form("more shaders than a copy holds"));
    }
    let mut at = 12;
    let mut shaders = Vec::with_capacity(count);
    for _ in 0..count {
        let (shader, took) = ShaderCopy::decode(&bytes[at..])?;
        at += took;
        shaders.push(shader);
    }
    if at != bytes.len() {
        return Err(ShadersError::Form("bytes past its shaders"));
    }
    Ok(shaders)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use sha2::{Digest as _, Sha256};

    use super::{ShadersError, decode, encode};
    use crate::app::shaders::child::words_bytes;
    use crate::app::shaders::copy::{CopyError, ShaderCopy};
    use crate::app::shaders::source::{ShaderKey, ShaderKind};

    fn copy(n: u8, words: &[u32]) -> ShaderCopy {
        ShaderCopy {
            key: ShaderKey([n; 32]),
            abi: 1,
            kind: ShaderKind::WindowPlane,
            words: Arc::from(words),
            words_sha256: Sha256::digest(words_bytes(words)).into(),
        }
    }

    #[test]
    fn the_copys_shaders_read_back_as_written() {
        let shaders = vec![copy(1, &[0x0723_0203, 1, 2]), copy(2, &[0x0723_0203, 9])];
        assert_eq!(decode(&encode(&shaders)), Ok(shaders));
        assert_eq!(decode(&encode(&[])), Ok(Vec::new()));
    }

    #[test]
    fn a_broken_file_is_not_read() {
        let mut bytes = encode(&[copy(1, &[0x0723_0203, 1])]);
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert_eq!(decode(&bytes), Err(ShadersError::Copy(CopyError::Hash)));
        assert!(matches!(
            decode(b"KDSHADR0\0\0\0\0"),
            Err(ShadersError::Form(_))
        ));
        let mut longer = encode(&[]);
        longer.push(0);
        assert!(matches!(decode(&longer), Err(ShadersError::Form(_))));
    }
}
