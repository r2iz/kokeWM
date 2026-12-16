// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's wrapping of a `VkPipelineCache` blob (m7-plan 4.7, J-1078 as G4 decided it):
//! the driver checks only its own header, and anv took a blob with a flipped data byte as
//! a hit (P0-3: 120/120), so kokeWM keeps each blob behind a header of its own and drops a
//! blob on any mismatch: the data's SHA-256, the driver's identity (vendorID, deviceID,
//! driverVersion, pipelineCacheUUID), kokeWM's build and the shader ABI's version.
//!
//! Form: `KPCBLOB1`, the data's SHA-256, the identity (`CacheIdentity::to_bytes`), the
//! build's length (u16) and bytes, the ABI (u32), the data's length (u64), the data.
//! Integers are little-endian.

use koke_gpu::CacheIdentity;
use sha2::{Digest as _, Sha256};
use thiserror::Error;

const MAGIC: &[u8; 8] = b"KPCBLOB1";
/// The longest build id a header holds (longer ones are cut).
const MAX_BUILD: usize = 255;
/// The most bytes of a header: the magic, the SHA-256, the identity, the build's length and
/// longest build, the ABI and the data's length.
pub(crate) const MAX_HEADER: usize = 8 + 32 + 28 + 2 + MAX_BUILD + 4 + 8;

/// What a blob must have been made for to be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlobFor {
    pub(crate) identity: CacheIdentity,
    /// kokeWM's build id (`KOKEWM_BUILD_ID`).
    pub(crate) build: String,
    pub(crate) abi: u32,
}

impl BlobFor {
    fn build_bytes(&self) -> &[u8] {
        let bytes = self.build.as_bytes();
        &bytes[..bytes.len().min(MAX_BUILD)]
    }
}

/// Why a wrapped blob is dropped.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum BlobRefused {
    #[error("not a kokeWM pipeline blob")]
    Malformed,
    #[error("a blob of another driver")]
    Identity,
    #[error("a blob of another kokeWM build")]
    Build,
    #[error("a blob of another shader ABI")]
    Abi,
    #[error("a blob whose data does not match its SHA-256")]
    Corrupt,
}

/// `data` (a pipeline cache's) behind kokeWM's header for `made_for`.
pub(crate) fn wrap(made_for: &BlobFor, data: &[u8]) -> Vec<u8> {
    let build = made_for.build_bytes();
    let mut bytes = Vec::with_capacity(8 + 32 + 28 + 2 + build.len() + 4 + 8 + data.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&Sha256::digest(data));
    bytes.extend_from_slice(&made_for.identity.to_bytes());
    bytes.extend_from_slice(&(build.len() as u16).to_le_bytes());
    bytes.extend_from_slice(build);
    bytes.extend_from_slice(&made_for.abi.to_le_bytes());
    bytes.extend_from_slice(&(data.len() as u64).to_le_bytes());
    bytes.extend_from_slice(data);
    bytes
}

/// The data of `wrapped`, if its header matches `expected` and the data its SHA-256.
pub(crate) fn unwrap<'a>(wrapped: &'a [u8], expected: &BlobFor) -> Result<&'a [u8], BlobRefused> {
    let mut rest = wrapped;
    let mut take = |n: usize| -> Result<&'a [u8], BlobRefused> {
        if rest.len() < n {
            return Err(BlobRefused::Malformed);
        }
        let (head, tail) = rest.split_at(n);
        rest = tail;
        Ok(head)
    };
    if take(8)? != MAGIC {
        return Err(BlobRefused::Malformed);
    }
    let sha256 = take(32)?;
    let identity = take(28)?;
    let build_len = u16::from_le_bytes(take(2)?.try_into().expect("2 bytes")) as usize;
    let build = take(build_len)?;
    let abi = u32::from_le_bytes(take(4)?.try_into().expect("4 bytes"));
    let len = u64::from_le_bytes(take(8)?.try_into().expect("8 bytes"));
    let data = take(usize::try_from(len).map_err(|_| BlobRefused::Malformed)?)?;
    if !rest.is_empty() {
        return Err(BlobRefused::Malformed);
    }
    if identity != expected.identity.to_bytes() {
        return Err(BlobRefused::Identity);
    }
    if build != expected.build_bytes() {
        return Err(BlobRefused::Build);
    }
    if abi != expected.abi {
        return Err(BlobRefused::Abi);
    }
    if Sha256::digest(data).as_slice() != sha256 {
        return Err(BlobRefused::Corrupt);
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use koke_gpu::CacheIdentity;

    use super::{BlobFor, BlobRefused, unwrap, wrap};

    fn made_for() -> BlobFor {
        BlobFor {
            identity: CacheIdentity {
                vendor_id: 0x8086,
                device_id: 0x56a0,
                driver_version: 109_060_101,
                uuid: [0x1e; 16],
            },
            build: "test-build".into(),
            abi: 1,
        }
    }

    #[test]
    fn a_wrapped_blob_unwraps_to_its_data() {
        let data = b"pipeline cache data".repeat(100);
        let wrapped = wrap(&made_for(), &data);
        assert_eq!(unwrap(&wrapped, &made_for()), Ok(&data[..]));
        assert_eq!(unwrap(&wrap(&made_for(), &[]), &made_for()), Ok(&[][..]));
    }

    /// P0-3: anv takes a blob with a flipped data byte as a hit; kokeWM does not.
    #[test]
    fn any_flipped_byte_is_refused() {
        let data = b"pipeline cache data".repeat(10);
        let wrapped = wrap(&made_for(), &data);
        for i in 0..wrapped.len() {
            let mut flipped = wrapped.clone();
            flipped[i] ^= 0x01;
            assert!(unwrap(&flipped, &made_for()).is_err(), "byte {i}");
        }
    }

    #[test]
    fn each_mismatch_is_named() {
        let data = [7_u8; 64];
        let wrapped = wrap(&made_for(), &data);
        let mut other = made_for();
        other.identity.driver_version += 1;
        assert_eq!(unwrap(&wrapped, &other), Err(BlobRefused::Identity));
        let mut other = made_for();
        other.identity.uuid[15] ^= 1;
        assert_eq!(unwrap(&wrapped, &other), Err(BlobRefused::Identity));
        let mut other = made_for();
        other.build = "another".into();
        assert_eq!(unwrap(&wrapped, &other), Err(BlobRefused::Build));
        let mut other = made_for();
        other.abi = 2;
        assert_eq!(unwrap(&wrapped, &other), Err(BlobRefused::Abi));
        let mut corrupt = wrapped.clone();
        *corrupt.last_mut().expect("data") ^= 0x80;
        assert_eq!(unwrap(&corrupt, &made_for()), Err(BlobRefused::Corrupt));
        assert_eq!(
            unwrap(&wrapped[..wrapped.len() - 1], &made_for()),
            Err(BlobRefused::Malformed)
        );
        let mut longer = wrapped.clone();
        longer.push(0);
        assert_eq!(unwrap(&longer, &made_for()), Err(BlobRefused::Malformed));
        assert_eq!(
            unwrap(b"KPCBLOB1", &made_for()),
            Err(BlobRefused::Malformed)
        );
    }
}
