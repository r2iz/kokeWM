// SPDX-License-Identifier: GPL-3.0-or-later
//! Frames: a message's body prefixed by its length as a varint, the format of prost's
//! `encode_length_delimited` and Google.Protobuf's `WriteDelimitedTo`.
//!
//! The decoder reads the prefix itself: prost's `decode_length_delimiter` does not tell an
//! incomplete prefix from an invalid one, and a prefix too long for the cap is refused at
//! its last possible byte (the third for 1 MiB) instead of after ten.

use prost::Message;

use super::{WireError, WireMessage, refusals};
use crate::contract::ToPolicy;

/// The largest body a frame may have by default: 1 MiB (m2-plan 4.3).
pub const MAX_FRAME: usize = 1 << 20;

/// Splits a byte stream, read in pieces of any size, into messages.
///
/// After [`WireError::TooLarge`] the stream cannot be split any further (the decoder
/// keeps refusing it): close the connection. A frame refused for its content is consumed,
/// and the next one decodes.
#[derive(Debug)]
pub struct Decoder {
    max: usize,
    buf: Vec<u8>,
    /// Where the bytes not consumed yet start in `buf`.
    start: usize,
}

impl Decoder {
    /// A decoder that refuses bodies over `max` bytes.
    pub fn new(max: usize) -> Self {
        Self {
            max,
            buf: Vec::new(),
            start: 0,
        }
    }

    /// Appends bytes read from the stream.
    pub fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// The next message, or `None` until the bytes of a whole frame were pushed.
    pub fn next_message<M: WireMessage>(&mut self) -> Result<Option<M>, WireError> {
        let Some(body) = self.next_body()? else {
            return Ok(None);
        };
        M::decode_body(body).map(Some)
    }

    /// The next frame's body, consumed, or `None` while it is incomplete.
    fn next_body(&mut self) -> Result<Option<&[u8]>, WireError> {
        let pending = &self.buf[self.start..];
        let Some((prefix, len)) = read_prefix(pending, self.max)? else {
            return Ok(None);
        };
        if pending.len() - prefix < len {
            return Ok(None);
        }
        let body = self.start + prefix..self.start + prefix + len;
        self.start = body.end;
        Ok(Some(&self.buf[body]))
    }
}

impl Default for Decoder {
    /// A decoder with the cap of [`MAX_FRAME`].
    fn default() -> Self {
        Self::new(MAX_FRAME)
    }
}

/// Reads a varint length prefix: `(prefix bytes, body length)`, or `None` while it is
/// incomplete. A prefix that goes on past the bytes `max` needs is over the cap.
fn read_prefix(bytes: &[u8], max: usize) -> Result<Option<(usize, usize)>, WireError> {
    let max_prefix = (usize::BITS - max.leading_zeros()).div_ceil(7).max(1) as usize;
    let mut len: u64 = 0;
    for (i, &byte) in bytes.iter().take(max_prefix).enumerate() {
        len |= u64::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return match usize::try_from(len) {
                Ok(len) if len <= max => Ok(Some((i + 1, len))),
                _ => Err(WireError::TooLarge { max }),
            };
        }
    }
    if bytes.len() >= max_prefix {
        Err(WireError::TooLarge { max })
    } else {
        Ok(None)
    }
}

/// Writes messages as frames, one buffer per frame (to write at once).
#[derive(Debug)]
pub struct Encoder {
    max: usize,
}

impl Encoder {
    /// An encoder that refuses bodies over `max` bytes.
    pub fn new(max: usize) -> Self {
        Self { max }
    }

    /// `msg` as one frame.
    pub fn encode<M: WireMessage>(&self, msg: M) -> Result<Vec<u8>, WireError> {
        msg.encode_frame(self.max)
    }

    /// `msg` as kokeWM sends it to the policy, whole frames one after the other: one frame, but
    /// as many as it takes for refused declarations, and with fewer of kokeWM's words on
    /// refusals past what a policy is to read at once (`policy.proto`'s `DeclarationsRefused`
    /// and `BindingsRefused`).
    pub fn frames(&self, msg: ToPolicy) -> Result<Vec<u8>, WireError> {
        let mut frames = Vec::new();
        for msg in refusals::fitted(msg.into(), self.max) {
            frames.extend(encode(&msg, self.max)?);
        }
        Ok(frames)
    }
}

impl Default for Encoder {
    /// An encoder with the cap of [`MAX_FRAME`].
    fn default() -> Self {
        Self::new(MAX_FRAME)
    }
}

/// `msg` as one frame of a body at most `max` bytes long.
pub(super) fn encode(msg: &impl Message, max: usize) -> Result<Vec<u8>, WireError> {
    let len = msg.encoded_len();
    if len > max {
        return Err(WireError::TooLarge { max });
    }
    let mut frame = Vec::with_capacity(prost::length_delimiter_len(len) + len);
    msg.encode_length_delimited(&mut frame)
        .expect("a Vec grows to fit any message");
    Ok(frame)
}

/// The prost message in `body`.
pub(super) fn decode<M: Message + Default>(body: &[u8]) -> Result<M, WireError> {
    M::decode(body).map_err(|e| WireError::Malformed(Box::new(e)))
}

#[cfg(test)]
mod tests {
    use super::{Decoder, MAX_FRAME, WireError};

    #[test]
    fn a_body_of_exactly_the_cap_is_accepted() {
        let mut decoder = Decoder::new(300);
        decoder.push(&[0xAC, 0x02]); // 300
        assert!(matches!(decoder.next_body(), Ok(None)));
        decoder.push(&[7; 299]);
        assert!(matches!(decoder.next_body(), Ok(None)));
        decoder.push(&[7]);
        assert_eq!(decoder.next_body().unwrap().map(<[u8]>::len), Some(300));
        assert!(matches!(decoder.next_body(), Ok(None)));
    }

    #[test]
    fn an_empty_body_is_a_frame() {
        let mut decoder = Decoder::default();
        decoder.push(&[0x00, 0x00]);
        assert_eq!(decoder.next_body().unwrap(), Some(&[][..]));
        assert_eq!(decoder.next_body().unwrap(), Some(&[][..]));
        assert!(matches!(decoder.next_body(), Ok(None)));
    }

    #[test]
    fn the_largest_length_under_a_mebibyte_takes_three_prefix_bytes() {
        let mut decoder = Decoder::default();
        decoder.push(&[0x80, 0x80, 0x40]); // 1 << 20
        assert!(matches!(decoder.next_body(), Ok(None)));
        let mut decoder = Decoder::default();
        decoder.push(&[0x81, 0x80, 0x40]); // (1 << 20) + 1
        assert!(matches!(
            decoder.next_body(),
            Err(WireError::TooLarge { max: MAX_FRAME })
        ));
    }

    #[test]
    fn a_refused_prefix_stays_refused() {
        let mut decoder = Decoder::new(10);
        decoder.push(&[0x0B]);
        assert!(decoder.next_body().is_err());
        decoder.push(&[0; 11]);
        assert!(decoder.next_body().is_err());
    }

    #[test]
    fn consumed_frames_are_dropped_from_the_buffer() {
        let mut decoder = Decoder::default();
        decoder.push(&[0x01, 0xAA, 0x01]);
        assert_eq!(decoder.next_body().unwrap(), Some(&[0xAA][..]));
        decoder.push(&[0xBB]);
        assert_eq!(decoder.buf, [0x01, 0xBB]);
        assert_eq!(decoder.next_body().unwrap(), Some(&[0xBB][..]));
    }
}
