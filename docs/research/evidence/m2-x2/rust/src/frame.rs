//! Varint length-delimited frames (the format of prost `encode_length_delimited` and
//! Google.Protobuf `WriteDelimitedTo`) with a cap on the body size.

/// Largest frame body accepted by default (1 MiB, m2-plan 4.3).
pub const DEFAULT_MAX_FRAME: usize = 1 << 20;

/// Why a byte stream cannot be split into frames.
#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The length prefix announces more than the cap (or is too long to be under it).
    TooLarge,
}

/// Splits a byte stream that arrives in arbitrary chunks into frame bodies.
pub struct FrameDecoder {
    buf: Vec<u8>,
    start: usize,
    max: usize,
}

impl FrameDecoder {
    /// A decoder that rejects bodies longer than `max` bytes.
    pub fn new(max: usize) -> Self {
        Self {
            buf: Vec::new(),
            start: 0,
            max,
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

    /// The next complete frame body, or `None` while more bytes are needed.
    pub fn next_frame(&mut self) -> Result<Option<&[u8]>, FrameError> {
        let pending = &self.buf[self.start..];
        let Some((prefix, len)) = read_prefix(pending, self.max)? else {
            return Ok(None);
        };
        if pending.len() < prefix + len {
            return Ok(None);
        }
        let body = self.start + prefix..self.start + prefix + len;
        self.start = body.end;
        Ok(Some(&self.buf[body]))
    }
}

/// Reads a varint length prefix: `(prefix bytes, body length)`, or `None` if it is incomplete.
/// A prefix still running after the bytes needed to express `max` is over the cap.
fn read_prefix(bytes: &[u8], max: usize) -> Result<Option<(usize, usize)>, FrameError> {
    let max_prefix = (usize::BITS - max.leading_zeros()).div_ceil(7).max(1) as usize;
    let mut len: u64 = 0;
    for (i, &b) in bytes.iter().take(max_prefix).enumerate() {
        len |= u64::from(b & 0x7F) << (7 * i);
        if b & 0x80 == 0 {
            return match usize::try_from(len) {
                Ok(len) if len <= max => Ok(Some((i + 1, len))),
                _ => Err(FrameError::TooLarge),
            };
        }
    }
    if bytes.len() >= max_prefix {
        Err(FrameError::TooLarge)
    } else {
        Ok(None)
    }
}

/// Appends `msg` to `out` as one frame.
pub fn encode_frame<M: prost::Message>(msg: &M, out: &mut Vec<u8>) {
    msg.encode_length_delimited(out)
        .expect("a Vec grows to fit any message");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{FromPolicy, Hello, Ping, ToPolicy, from_policy, to_policy};
    use prost::Message;

    fn hello() -> FromPolicy {
        FromPolicy {
            msg: Some(from_policy::Msg::Hello(Hello {
                protocol_version: 1,
                host_name: "x2".into(),
            })),
        }
    }

    fn ping(nonce: u64) -> ToPolicy {
        ToPolicy {
            msg: Some(to_policy::Msg::Ping(Ping { nonce })),
        }
    }

    #[test]
    fn golden_ping_frame_matches_the_bytes_the_csharp_test_decodes() {
        let mut out = Vec::new();
        encode_frame(&ping(300), &mut out);
        assert_eq!(out, [0x05, 0x1A, 0x03, 0x08, 0xAC, 0x02]);
    }

    #[test]
    fn a_frame_round_trips() {
        let mut bytes = Vec::new();
        encode_frame(&hello(), &mut bytes);
        let mut d = FrameDecoder::new(DEFAULT_MAX_FRAME);
        d.push(&bytes);
        let body = d.next_frame().unwrap().unwrap();
        assert_eq!(FromPolicy::decode(body).unwrap(), hello());
        assert_eq!(d.next_frame(), Ok(None));
    }

    #[test]
    fn a_frame_split_into_single_bytes_completes_on_the_last_byte() {
        let mut bytes = Vec::new();
        encode_frame(&hello(), &mut bytes);
        let mut d = FrameDecoder::new(DEFAULT_MAX_FRAME);
        for (i, b) in bytes.iter().enumerate() {
            d.push(std::slice::from_ref(b));
            let got = d.next_frame().unwrap().map(<[u8]>::to_vec);
            if i + 1 < bytes.len() {
                assert_eq!(
                    got,
                    None,
                    "complete after {} of {} bytes",
                    i + 1,
                    bytes.len()
                );
            } else {
                assert_eq!(FromPolicy::decode(&got.unwrap()[..]).unwrap(), hello());
            }
        }
    }

    #[test]
    fn two_frames_in_one_chunk_come_out_in_order() {
        let mut bytes = Vec::new();
        encode_frame(&ping(1), &mut bytes);
        encode_frame(&ping(2), &mut bytes);
        let mut d = FrameDecoder::new(DEFAULT_MAX_FRAME);
        d.push(&bytes);
        let first = ToPolicy::decode(d.next_frame().unwrap().unwrap()).unwrap();
        let second = ToPolicy::decode(d.next_frame().unwrap().unwrap()).unwrap();
        assert_eq!((first, second), (ping(1), ping(2)));
        assert_eq!(d.next_frame(), Ok(None));
    }

    #[test]
    fn an_empty_message_is_a_zero_length_frame() {
        let mut bytes = Vec::new();
        encode_frame(&ToPolicy { msg: None }, &mut bytes);
        assert_eq!(bytes, [0x00]);
        let mut d = FrameDecoder::new(DEFAULT_MAX_FRAME);
        d.push(&bytes);
        assert_eq!(d.next_frame(), Ok(Some(&[][..])));
    }

    #[test]
    fn a_body_of_exactly_the_cap_is_accepted() {
        let mut d = FrameDecoder::new(300);
        d.push(&[0xAC, 0x02]);
        assert_eq!(d.next_frame(), Ok(None));
        d.push(&[7; 300]);
        assert_eq!(d.next_frame().unwrap().map(<[u8]>::len), Some(300));
    }

    #[test]
    fn an_announced_length_over_the_cap_fails_before_the_body_arrives() {
        let mut d = FrameDecoder::new(300);
        d.push(&[0xAD, 0x02]); // 301
        assert_eq!(d.next_frame(), Err(FrameError::TooLarge));
    }

    #[test]
    fn a_prefix_too_long_for_the_cap_fails_without_waiting_for_its_end() {
        let mut d = FrameDecoder::new(DEFAULT_MAX_FRAME);
        d.push(&[0xFF, 0xFF]);
        assert_eq!(d.next_frame(), Ok(None));
        d.push(&[0xFF]);
        assert_eq!(d.next_frame(), Err(FrameError::TooLarge));
    }
}
