// SPDX-License-Identifier: GPL-3.0-or-later
//! The bytes between kokeWM and its checking child: one request on the child's standard
//! input, one answer on its standard output. Both are of one build (`/proc/self/exe`), so
//! the form carries a version only to catch a mismatch. Integers are little-endian u32.
//!
//! - Request: `KSPVREQ1`, the mode, the kind, the ABI, the word count, the words.
//! - Answer: `KSPVANS1`, the verdict (0 accepted, else the refusal's number), the child's
//!   peak virtual memory in KiB, the words' SHA-256, the word count, the words, the log's
//!   length, the log (UTF-8).

use thiserror::Error;

use super::reason::{LOG_BYTES, Rejected, Rejection};
use koke_gpu::spirv_bounds::MAX_WORDS;

const REQUEST_MAGIC: &[u8; 8] = b"KSPVREQ1";
const ANSWER_MAGIC: &[u8; 8] = b"KSPVANS1";
const REQUEST_HEAD: usize = 8 + 4 * 4;
const ANSWER_HEAD: usize = 8 + 4 + 4 + 32 + 4;

/// The most bytes of a request: the head and the most words a shader may have.
pub(super) const MAX_REQUEST_BYTES: usize = REQUEST_HEAD + MAX_WORDS * 4;
/// The most bytes of an answer (freeze table 1.7: the child's standard output, 2 MiB).
pub(crate) const MAX_ANSWER_BYTES: usize = 2 << 20;

/// What the child does with the words.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// A declared shader: the pre checks, R2S, `spirv-val`, the post checks.
    Normalize,
    /// The words of a copy, R2S's output already: `spirv-val` and the post checks (m7-plan
    /// 4.7: a copy is not normalized again).
    Reread,
}

impl Mode {
    const fn number(self) -> u32 {
        match self {
            Self::Normalize => 1,
            Self::Reread => 2,
        }
    }
}

/// A request as the child reads it; the kind and ABI are checked by the child (a refusal,
/// not a malformed request).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub(crate) mode: Mode,
    pub(crate) kind: u32,
    pub(crate) abi: u32,
    pub(crate) words: Vec<u32>,
}

/// The bytes are not a request or an answer of this build.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("malformed {0}")]
pub(crate) struct Malformed(pub(crate) &'static str);

/// The bytes of a request.
pub(crate) fn encode_request(mode: Mode, kind: u32, abi: u32, words: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(REQUEST_HEAD + words.len() * 4);
    bytes.extend_from_slice(REQUEST_MAGIC);
    for n in [mode.number(), kind, abi, len_u32(words.len())] {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    extend_words(&mut bytes, words);
    bytes
}

/// The request in `bytes`.
pub(super) fn decode_request(bytes: &[u8]) -> Result<Request, Malformed> {
    let mut reader = Reader::new(bytes, REQUEST_MAGIC, "request")?;
    let mode = match reader.u32()? {
        1 => Mode::Normalize,
        2 => Mode::Reread,
        _ => return Err(Malformed("request (mode)")),
    };
    let (kind, abi) = (reader.u32()?, reader.u32()?);
    let words = reader.words(MAX_WORDS)?;
    reader.end()?;
    Ok(Request {
        mode,
        kind,
        abi,
        words,
    })
}

/// The child's verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Within the bounds: R2S's output (or the copy's words) and their SHA-256.
    Accepted { words: Vec<u32>, sha256: [u8; 32] },
    /// Refused.
    Rejected(Rejected),
}

/// An answer: the verdict and the child's peak virtual memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) verdict: Verdict,
    pub(crate) peak_kib: u32,
}

/// The bytes of an answer.
pub(super) fn encode_answer(answer: &Answer) -> Vec<u8> {
    let (code, words, sha256, log): (u32, &[u32], [u8; 32], &str) = match &answer.verdict {
        Verdict::Accepted { words, sha256 } => (0, words, *sha256, ""),
        Verdict::Rejected(rejected) => (rejected.reason.number(), &[], [0; 32], &rejected.log),
    };
    let mut bytes = Vec::with_capacity(ANSWER_HEAD + words.len() * 4 + 4 + log.len());
    bytes.extend_from_slice(ANSWER_MAGIC);
    bytes.extend_from_slice(&code.to_le_bytes());
    bytes.extend_from_slice(&answer.peak_kib.to_le_bytes());
    bytes.extend_from_slice(&sha256);
    bytes.extend_from_slice(&len_u32(words.len()).to_le_bytes());
    extend_words(&mut bytes, words);
    bytes.extend_from_slice(&len_u32(log.len()).to_le_bytes());
    bytes.extend_from_slice(log.as_bytes());
    bytes
}

/// The answer in `bytes`.
pub(crate) fn decode_answer(bytes: &[u8]) -> Result<Answer, Malformed> {
    if bytes.len() > MAX_ANSWER_BYTES {
        return Err(Malformed("answer (longer than 2 MiB)"));
    }
    let mut reader = Reader::new(bytes, ANSWER_MAGIC, "answer")?;
    let code = reader.u32()?;
    let peak_kib = reader.u32()?;
    let sha256: [u8; 32] = reader
        .take(32)?
        .try_into()
        .map_err(|_| Malformed("answer (hash)"))?;
    let words = reader.words(MAX_WORDS)?;
    let log_len = reader.u32()? as usize;
    if log_len > LOG_BYTES {
        return Err(Malformed("answer (log longer than 4 KiB)"));
    }
    let log = std::str::from_utf8(reader.take(log_len)?)
        .map_err(|_| Malformed("answer (log not UTF-8)"))?
        .to_owned();
    reader.end()?;
    let verdict = match code {
        0 => Verdict::Accepted { words, sha256 },
        n => {
            let reason = Rejection::from_number(n).ok_or(Malformed("answer (verdict)"))?;
            if !words.is_empty() {
                return Err(Malformed("answer (words with a refusal)"));
            }
            Verdict::Rejected(Rejected::new(reason, log))
        }
    };
    Ok(Answer { verdict, peak_kib })
}

fn len_u32(len: usize) -> u32 {
    u32::try_from(len).expect("lengths are bounded far below 4 GiB")
}

fn extend_words(bytes: &mut Vec<u8>, words: &[u32]) {
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
}

/// Reads a request or an answer front to back.
struct Reader<'a> {
    rest: &'a [u8],
    what: &'static str,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], magic: &[u8; 8], what: &'static str) -> Result<Self, Malformed> {
        let rest = bytes
            .strip_prefix(magic.as_slice())
            .ok_or(Malformed(what))?;
        Ok(Self { rest, what })
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Malformed> {
        if self.rest.len() < n {
            return Err(Malformed(self.what));
        }
        let (taken, rest) = self.rest.split_at(n);
        self.rest = rest;
        Ok(taken)
    }

    fn u32(&mut self) -> Result<u32, Malformed> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn words(&mut self, max: usize) -> Result<Vec<u32>, Malformed> {
        let count = self.u32()? as usize;
        if count > max {
            return Err(Malformed(self.what));
        }
        let bytes = self.take(count * 4)?;
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect())
    }

    fn end(&self) -> Result<(), Malformed> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(Malformed(self.what))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Answer, MAX_ANSWER_BYTES, Malformed, Mode, Request, Verdict, decode_answer, decode_request,
        encode_answer, encode_request,
    };
    use crate::app::shaders::reason::{Rejected, Rejection};

    #[test]
    fn requests_round_trip_and_refuse_extra_bytes() {
        let bytes = encode_request(Mode::Reread, 3, 1, &[0x0723_0203, 7]);
        assert_eq!(
            decode_request(&bytes),
            Ok(Request {
                mode: Mode::Reread,
                kind: 3,
                abi: 1,
                words: vec![0x0723_0203, 7],
            })
        );
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(decode_request(&longer).is_err());
        assert!(decode_request(&bytes[..bytes.len() - 1]).is_err());
        assert!(decode_request(b"KSPVREQ2").is_err());
    }

    #[test]
    fn answers_round_trip() {
        for verdict in [
            Verdict::Accepted {
                words: vec![1, 2, 3],
                sha256: [9; 32],
            },
            Verdict::Rejected(Rejected::new(Rejection::Loop, "a loop is left")),
        ] {
            let answer = Answer {
                verdict,
                peak_kib: 51_200,
            };
            assert_eq!(decode_answer(&encode_answer(&answer)), Ok(answer));
        }
    }

    #[test]
    fn answers_that_break_the_form_are_malformed() {
        let refused = encode_answer(&Answer {
            verdict: Verdict::Rejected(Rejected::new(Rejection::Form, "x")),
            peak_kib: 0,
        });
        let mut unknown = refused.clone();
        unknown[8..12].copy_from_slice(&11_u32.to_le_bytes());
        assert_eq!(decode_answer(&unknown), Err(Malformed("answer (verdict)")));
        let mut words_too = refused.clone();
        words_too[48..52].copy_from_slice(&1_u32.to_le_bytes());
        words_too.splice(52..52, [0, 0, 0, 0]);
        assert!(decode_answer(&words_too).is_err());
        assert!(decode_answer(&vec![0; MAX_ANSWER_BYTES + 1]).is_err());
        assert!(decode_answer(&refused[..refused.len() - 1]).is_err());
    }
}
