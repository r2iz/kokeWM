// SPDX-License-Identifier: GPL-3.0-or-later
//! The bytes between kokeWM and its pipeline helper (`kokewm --make-pipeline`; m7-plan 4.7,
//! J-5560): one request on the helper's standard input, one answer in the temporary file on
//! its fd 3 (a blob may be several MB: outside the 1 MiB frames and pipes). Both ends are
//! one build (`/proc/self/exe`); the magic catches a mismatch. Integers are little-endian.
//!
//! - Request: `KPIPREQ1`, the render node (u64), the ABI, the kind, the target format, the
//!   blend (u32 each), the word count (u32), the checked words.
//! - Answer: `KPIPANS1`, the outcome (u32), the refusal's number (u32), the helper's peak
//!   resident memory in KiB (u32), the driver's identity (28 bytes), the blob's length (u64),
//!   the blob, the log's length (u32), the log (UTF-8, at most 4 KiB).

use koke_gpu::spirv_bounds::MAX_WORDS;
use koke_gpu::{Blend, CacheIdentity, ImageFormat};
use koke_render::{UserPipelineKey, UserVertex};
use thiserror::Error;

use super::reason::LOG_BYTES;

const REQUEST_MAGIC: &[u8; 8] = b"KPIPREQ1";
const ANSWER_MAGIC: &[u8; 8] = b"KPIPANS1";
const REQUEST_HEAD: usize = 8 + 8 + 5 * 4;
const ANSWER_HEAD: usize = 8 + 3 * 4 + 28 + 8;

/// The most bytes of a request: its head and the most words a shader may have.
pub(super) const MAX_REQUEST_BYTES: usize = REQUEST_HEAD + MAX_WORDS * 4;

/// The number of a render target's format in the protocol and the blob store.
pub(super) const fn format_number(format: ImageFormat) -> u32 {
    match format {
        ImageFormat::Rgba16Float => 1,
        ImageFormat::Bgra8Unorm => 2,
        ImageFormat::Rgba8Unorm => 3,
        ImageFormat::A2r10g10b10Unorm => 4,
        ImageFormat::A2b10g10r10Unorm => 5,
        ImageFormat::R8Unorm => 6,
        ImageFormat::Rgba16Unorm => 7,
    }
}

/// Every render target format the protocol names.
pub(super) const FORMATS: [ImageFormat; 5] = [
    ImageFormat::Rgba16Float,
    ImageFormat::Bgra8Unorm,
    ImageFormat::Rgba8Unorm,
    ImageFormat::A2r10g10b10Unorm,
    ImageFormat::A2b10g10r10Unorm,
];

fn format_of(number: u32) -> Option<ImageFormat> {
    FORMATS.into_iter().find(|f| format_number(*f) == number)
}

/// Every blend the protocol names.
pub(super) const BLENDS: [Blend; 6] = [
    Blend::Replace,
    Blend::PremultipliedOver,
    Blend::Add,
    Blend::Screen,
    Blend::MultiplyProduct,
    Blend::MultiplyRest,
];

/// The number of a blend in the protocol and the blob store.
pub(super) const fn blend_number(blend: Blend) -> u32 {
    match blend {
        Blend::Replace => 1,
        Blend::PremultipliedOver => 2,
        Blend::Add => 3,
        Blend::Screen => 4,
        Blend::MultiplyProduct => 5,
        Blend::MultiplyRest => 6,
    }
}

fn blend_of(number: u32) -> Option<Blend> {
    BLENDS.into_iter().find(|b| blend_number(*b) == number)
}

/// Every built-in vertex stage a user's shader is drawn with.
pub(super) const VERTICES: [UserVertex; 2] = [UserVertex::Plane, UserVertex::Mesh];

/// The number of a vertex stage in the blob store's names.
pub(super) const fn vertex_number(vertex: UserVertex) -> u32 {
    match vertex {
        UserVertex::Plane => 1,
        UserVertex::Mesh => 2,
    }
}

/// A request as the helper reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PipelineRequest {
    /// The render node's device number (`DrmNodeId::as_dev`).
    pub(crate) node: u64,
    pub(crate) abi: u32,
    /// The shader's kind (`ShaderKind::number`).
    pub(crate) kind: u32,
    pub(crate) target: ImageFormat,
    pub(crate) blend: Blend,
    pub(crate) words: Vec<u32>,
}

/// What the helper did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// It compiled the pipeline: the pipeline cache's data.
    Blob(Vec<u8>),
    /// The shader failed a check (the refusal's number, `Rejection::number`).
    Refused(u32),
    /// The driver ran out of memory compiling it (`VK_ERROR_OUT_OF_HOST_MEMORY` or of the
    /// device).
    OutOfMemory,
    /// The device did not open, or the build failed otherwise.
    Failed,
}

impl Outcome {
    const fn number(&self) -> u32 {
        match self {
            Self::Blob(_) => 0,
            Self::Refused(_) => 1,
            Self::OutOfMemory => 2,
            Self::Failed => 3,
        }
    }
}

/// The helper's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) outcome: Outcome,
    pub(crate) peak_kib: u32,
    /// The identity of the driver that compiled the blob.
    pub(crate) identity: CacheIdentity,
    pub(crate) log: String,
}

/// The bytes are not a request or an answer of this build.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("malformed pipeline helper {0}")]
pub(crate) struct Malformed(pub(crate) &'static str);

/// The request of `key` (of `kind`) with `words` for the device of `node`.
pub(crate) fn encode_request(
    node: u64,
    key: &UserPipelineKey,
    kind: u32,
    words: &[u32],
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(REQUEST_HEAD + words.len() * 4);
    bytes.extend_from_slice(REQUEST_MAGIC);
    bytes.extend_from_slice(&node.to_le_bytes());
    for n in [
        key.abi,
        kind,
        format_number(key.target),
        blend_number(key.blend),
        words.len() as u32,
    ] {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    for w in words {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes
}

/// Reads a request.
pub(crate) fn decode_request(bytes: &[u8]) -> Result<PipelineRequest, Malformed> {
    let malformed = || Malformed("request");
    if bytes.len() < REQUEST_HEAD || &bytes[..8] != REQUEST_MAGIC {
        return Err(malformed());
    }
    let node = u64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes"));
    let u32_at =
        |i: usize| u32::from_le_bytes(bytes[16 + 4 * i..20 + 4 * i].try_into().expect("4"));
    let count = u32_at(4) as usize;
    if count > MAX_WORDS || bytes.len() != REQUEST_HEAD + count * 4 {
        return Err(malformed());
    }
    Ok(PipelineRequest {
        node,
        abi: u32_at(0),
        kind: u32_at(1),
        target: format_of(u32_at(2)).ok_or_else(malformed)?,
        blend: blend_of(u32_at(3)).ok_or_else(malformed)?,
        words: bytes[REQUEST_HEAD..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect(),
    })
}

/// The bytes of `answer` (its log cut to 4 KiB).
pub(crate) fn encode_answer(answer: &Answer) -> Vec<u8> {
    let blob: &[u8] = match &answer.outcome {
        Outcome::Blob(blob) => blob,
        _ => &[],
    };
    let reason = match answer.outcome {
        Outcome::Refused(n) => n,
        _ => 0,
    };
    let mut log = answer.log.as_bytes();
    if log.len() > LOG_BYTES {
        let mut end = LOG_BYTES;
        while !answer.log.is_char_boundary(end) {
            end -= 1;
        }
        log = &log[..end];
    }
    let mut bytes = Vec::with_capacity(ANSWER_HEAD + blob.len() + 4 + log.len());
    bytes.extend_from_slice(ANSWER_MAGIC);
    for n in [answer.outcome.number(), reason, answer.peak_kib] {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    bytes.extend_from_slice(&answer.identity.to_bytes());
    bytes.extend_from_slice(&(blob.len() as u64).to_le_bytes());
    bytes.extend_from_slice(blob);
    bytes.extend_from_slice(&(log.len() as u32).to_le_bytes());
    bytes.extend_from_slice(log);
    bytes
}

/// Reads an answer.
pub(crate) fn decode_answer(bytes: &[u8]) -> Result<Answer, Malformed> {
    let malformed = || Malformed("answer");
    if bytes.len() < ANSWER_HEAD || &bytes[..8] != ANSWER_MAGIC {
        return Err(malformed());
    }
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    let (outcome, reason, peak_kib) = (u32_at(8), u32_at(12), u32_at(16));
    let id = &bytes[20..48];
    let identity = CacheIdentity {
        vendor_id: u32_at(20),
        device_id: u32_at(24),
        driver_version: u32_at(28),
        uuid: id[12..28].try_into().expect("16 bytes"),
    };
    let blob_len = usize::try_from(u64::from_le_bytes(bytes[48..56].try_into().expect("8")))
        .map_err(|_| malformed())?;
    let blob_end = ANSWER_HEAD.checked_add(blob_len).ok_or_else(malformed)?;
    let log_start = blob_end.checked_add(4).ok_or_else(malformed)?;
    if bytes.len() < log_start {
        return Err(malformed());
    }
    let log_len = u32_at(blob_end) as usize;
    if log_len > LOG_BYTES || bytes.len() != log_start + log_len {
        return Err(malformed());
    }
    let blob = &bytes[ANSWER_HEAD..blob_end];
    let outcome = match outcome {
        0 => Outcome::Blob(blob.to_vec()),
        1 => Outcome::Refused(reason),
        2 => Outcome::OutOfMemory,
        3 => Outcome::Failed,
        _ => return Err(malformed()),
    };
    if !matches!(outcome, Outcome::Blob(_)) && blob_len != 0 {
        return Err(malformed());
    }
    Ok(Answer {
        outcome,
        peak_kib,
        identity,
        log: String::from_utf8_lossy(&bytes[log_start..]).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use koke_gpu::{Blend, CacheIdentity, ImageFormat};
    use koke_render::{UserPipelineKey, UserVertex};

    use super::{Answer, Outcome, decode_answer, decode_request, encode_answer, encode_request};

    fn identity() -> CacheIdentity {
        CacheIdentity {
            vendor_id: 0x8086,
            device_id: 0x56a0,
            driver_version: 3,
            uuid: [9; 16],
        }
    }

    #[test]
    fn a_request_reads_back_whole() {
        let key = UserPipelineKey {
            abi: 1,
            words: [3; 32],
            vertex: UserVertex::Mesh,
            target: ImageFormat::A2b10g10r10Unorm,
            blend: Blend::Screen,
        };
        let bytes = encode_request(0xe280, &key, 2, &[0x0723_0203, 5, 6]);
        let request = decode_request(&bytes).expect("a request");
        assert_eq!(request.node, 0xe280);
        assert_eq!((request.abi, request.kind), (1, 2));
        assert_eq!(request.target, ImageFormat::A2b10g10r10Unorm);
        assert_eq!(request.blend, Blend::Screen);
        assert_eq!(request.words, [0x0723_0203, 5, 6]);
        assert!(decode_request(&bytes[..bytes.len() - 1]).is_err());
        let mut bad = bytes.clone();
        bad[0] ^= 1;
        assert!(decode_request(&bad).is_err());
    }

    #[test]
    fn answers_read_back_whole_and_logs_are_cut() {
        for outcome in [
            Outcome::Blob(vec![1, 2, 3, 4, 5]),
            Outcome::Refused(4),
            Outcome::OutOfMemory,
            Outcome::Failed,
        ] {
            let answer = Answer {
                outcome,
                peak_kib: 12_345,
                identity: identity(),
                log: "why".into(),
            };
            assert_eq!(decode_answer(&encode_answer(&answer)), Ok(answer));
        }
        let long = Answer {
            outcome: Outcome::Failed,
            peak_kib: 0,
            identity: identity(),
            log: "é".repeat(5_000),
        };
        let read = decode_answer(&encode_answer(&long)).expect("an answer");
        assert!(read.log.len() <= 4096 && read.log.starts_with('é'));
    }

    #[test]
    fn truncated_or_padded_answers_are_malformed() {
        let bytes = encode_answer(&Answer {
            outcome: Outcome::Blob(vec![7; 100]),
            peak_kib: 1,
            identity: identity(),
            log: String::new(),
        });
        for n in 0..bytes.len() {
            assert!(decode_answer(&bytes[..n]).is_err(), "{n} bytes");
        }
        let mut padded = bytes.clone();
        padded.push(0);
        assert!(decode_answer(&padded).is_err());
    }
}
