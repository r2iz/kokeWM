// SPDX-License-Identifier: GPL-3.0-or-later
//! JSON lines: one JSON value per line, ended by `\n`, in both directions.

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The longest line, without its `\n`, a [`LineCodec`] takes by default: 1 MiB (m2-plan
/// 4.9).
pub const MAX_LINE: usize = 1 << 20;

/// A line could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    /// A line is longer than the cap. The stream cannot be split any further: close it.
    #[error("a line is longer than {max} bytes")]
    TooLong {
        /// The cap.
        max: usize,
    },
    /// A line, or a payload, is not the JSON expected (not JSON, not UTF-8, another shape).
    #[error("not the JSON expected: {0}")]
    Malformed(#[source] serde_json::Error),
    /// A value cannot be written as JSON (a map with keys that are not strings).
    #[error("cannot write the value as JSON: {0}")]
    Encode(#[source] serde_json::Error),
}

/// Splits a byte stream, read in pieces of any size, into JSON values, one per line, and
/// writes values as lines.
///
/// Lines of only white space are skipped, and a `\r` before the `\n` is allowed. A line
/// that is not the JSON expected is consumed, and the next one decodes. After
/// [`IpcError::TooLong`] the codec keeps refusing the stream: close the connection.
#[derive(Debug)]
pub struct LineCodec {
    max: usize,
    buf: Vec<u8>,
    /// Where the bytes not consumed yet start in `buf`.
    start: usize,
    /// How many bytes from `start` on are known to hold no `\n`.
    scanned: usize,
    /// A line went over the cap.
    overflowed: bool,
}

impl LineCodec {
    /// A codec that refuses lines over `max` bytes.
    pub fn new(max: usize) -> Self {
        Self {
            max,
            buf: Vec::new(),
            start: 0,
            scanned: 0,
            overflowed: false,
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

    /// The next line as a `T`, or `None` until a whole line has been pushed.
    pub fn next_value<T: DeserializeOwned>(&mut self) -> Result<Option<T>, IpcError> {
        while let Some(line) = self.next_line()? {
            if !line.iter().all(u8::is_ascii_whitespace) {
                return serde_json::from_slice(line)
                    .map(Some)
                    .map_err(IpcError::Malformed);
            }
        }
        Ok(None)
    }

    /// `value` as one line, `\n` included.
    pub fn encode(&self, value: &impl Serialize) -> Result<Vec<u8>, IpcError> {
        let mut line = Vec::with_capacity(128);
        self.encode_into(value, &mut line)?;
        Ok(line)
    }

    /// Appends `value` to `out` as one line, `\n` included; after an error `out` is as it was.
    pub fn encode_into(&self, value: &impl Serialize, out: &mut Vec<u8>) -> Result<(), IpcError> {
        let start = out.len();
        let written = serde_json::to_writer(&mut *out, value).map_err(IpcError::Encode);
        let fits = written.and_then(|()| {
            if out.len() - start > self.max {
                return Err(IpcError::TooLong { max: self.max });
            }
            Ok(())
        });
        match fits {
            Ok(()) => out.push(b'\n'),
            Err(_) => out.truncate(start),
        }
        fits
    }

    /// The next whole line, consumed, without its `\n` (and a `\r` before it, which counts
    /// towards the cap), or `None` while it is incomplete.
    fn next_line(&mut self) -> Result<Option<&[u8]>, IpcError> {
        let too_long = IpcError::TooLong { max: self.max };
        if self.overflowed {
            return Err(too_long);
        }
        let pending = &self.buf[self.start..];
        let Some(end) = pending[self.scanned..].iter().position(|&b| b == b'\n') else {
            self.scanned = pending.len();
            if pending.len() > self.max {
                self.overflowed = true;
                return Err(too_long);
            }
            return Ok(None);
        };
        let end = self.scanned + end;
        let line = self.start..self.start + end;
        self.start = line.end + 1;
        self.scanned = 0;
        if line.len() > self.max {
            self.overflowed = true;
            return Err(too_long);
        }
        let line = &self.buf[line];
        Ok(Some(line.strip_suffix(b"\r").unwrap_or(line)))
    }

    /// How many bytes pushed are not consumed yet: those of a line not whole, once
    /// [`Self::next_value`] has returned `None` (a stream that ended in the middle of a line).
    pub fn partial_len(&self) -> usize {
        self.buf.len() - self.start
    }

    /// The bytes kept for lines not decoded yet.
    #[cfg(test)]
    fn buffered(&self) -> usize {
        self.buf.len()
    }
}

impl Default for LineCodec {
    /// A codec with the cap of [`MAX_LINE`].
    fn default() -> Self {
        Self::new(MAX_LINE)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{Value, json};

    use super::{IpcError, LineCodec, MAX_LINE};
    use crate::Request;

    #[test]
    fn a_line_split_over_many_reads_decodes_once_whole() {
        let line = b"{\"request\":\"output_scale\",\"output\":\"DP-2\",\"scale\":1.5}\n";
        for split in 1..line.len() {
            let mut codec = LineCodec::default();
            codec.push(&line[..split]);
            assert!(
                matches!(codec.next_value::<Request>(), Ok(None)),
                "at {split}"
            );
            codec.push(&line[split..]);
            assert_eq!(
                codec.next_value::<Request>().unwrap(),
                Some(Request::OutputScale {
                    output: "DP-2".into(),
                    scale: 1.5,
                    save: false
                })
            );
            assert!(matches!(codec.next_value::<Request>(), Ok(None)));
        }
    }

    #[test]
    fn byte_by_byte_reads_of_several_lines_decode_in_order() {
        let mut codec = LineCodec::default();
        let mut decoded = Vec::new();
        for &byte in b"{\"request\":\"version\"}\n{\"request\":\"outputs\"}\r\n" {
            codec.push(&[byte]);
            while let Some(request) = codec.next_value::<Request>().unwrap() {
                decoded.push(request);
            }
        }
        assert_eq!(decoded, [Request::Version, Request::Outputs]);
    }

    #[test]
    fn blank_lines_are_skipped() {
        let mut codec = LineCodec::default();
        codec.push(b"\n  \r\n\t\n{\"request\":\"version\"}\n\n");
        assert_eq!(
            codec.next_value::<Request>().unwrap(),
            Some(Request::Version)
        );
        assert!(matches!(codec.next_value::<Request>(), Ok(None)));
    }

    #[test]
    fn garbage_is_refused_line_by_line_and_the_next_line_decodes() {
        let mut codec = LineCodec::default();
        codec.push(b"not json\n{\"request\":\"reboot\"}\n\xff\xfe\n{\"request\":");
        codec.push(b"\"version\"}\n");
        for _ in 0..3 {
            assert!(matches!(
                codec.next_value::<Request>(),
                Err(IpcError::Malformed(_))
            ));
        }
        assert_eq!(
            codec.next_value::<Request>().unwrap(),
            Some(Request::Version)
        );
    }

    #[test]
    fn a_line_of_exactly_the_cap_is_accepted() {
        let mut codec = LineCodec::new(10);
        codec.push(b"\"12345678\"");
        assert!(matches!(codec.next_value::<Value>(), Ok(None)));
        codec.push(b"\n");
        assert_eq!(
            codec.next_value::<Value>().unwrap(),
            Some(json!("12345678"))
        );
    }

    #[test]
    fn a_line_over_the_cap_is_refused_before_its_end_and_stays_refused() {
        let mut codec = LineCodec::new(10);
        codec.push(b"\"123456789");
        assert!(matches!(codec.next_value::<Value>(), Ok(None)));
        codec.push(b"0");
        assert!(matches!(
            codec.next_value::<Value>(),
            Err(IpcError::TooLong { max: 10 })
        ));
        codec.push(b"\n\"ok\"\n");
        assert!(matches!(
            codec.next_value::<Value>(),
            Err(IpcError::TooLong { max: 10 })
        ));
    }

    #[test]
    fn a_whole_line_over_the_cap_is_refused() {
        let mut codec = LineCodec::new(4);
        codec.push(b"\"ok\"\n\"long\"\n");
        assert_eq!(codec.next_value::<Value>().unwrap(), Some(json!("ok")));
        assert!(matches!(
            codec.next_value::<Value>(),
            Err(IpcError::TooLong { max: 4 })
        ));
    }

    #[test]
    fn the_default_cap_is_a_mebibyte() {
        let mut codec = LineCodec::default();
        let mut line = vec![b' '; MAX_LINE - 2];
        line.insert(0, b'1');
        line.push(b'2');
        codec.push(&line);
        assert!(matches!(codec.next_value::<Value>(), Ok(None)));
        codec.push(b"\n");
        assert!(matches!(
            codec.next_value::<Value>(),
            Err(IpcError::Malformed(_))
        ));
        codec.push(&line);
        codec.push(b"3");
        assert!(matches!(
            codec.next_value::<Value>(),
            Err(IpcError::TooLong { max: MAX_LINE })
        ));
    }

    #[test]
    fn encode_writes_one_line_that_decodes_back() {
        let codec = LineCodec::default();
        let request = Request::OutputScale {
            output: "line\nbreak".into(),
            scale: 1.25,
            save: true,
        };
        let line = codec.encode(&request).unwrap();
        assert_eq!(line.iter().filter(|&&b| b == b'\n').count(), 1);
        assert_eq!(line.last(), Some(&b'\n'));
        let mut decoder = LineCodec::default();
        decoder.push(&line);
        assert_eq!(decoder.next_value::<Request>().unwrap(), Some(request));
    }

    #[test]
    fn encode_refuses_values_over_the_cap_or_not_json() {
        let codec = LineCodec::new(8);
        assert!(codec.encode(&"1234567").is_err());
        assert_eq!(codec.encode(&"123456").unwrap(), b"\"123456\"\n");
        assert!(matches!(
            codec.encode(&BTreeMap::from([((1, 2), 3)])),
            Err(IpcError::Encode(_))
        ));
    }

    #[test]
    fn encode_into_appends_a_line_and_leaves_nothing_of_a_refused_one() {
        let codec = LineCodec::new(8);
        let mut out = b"\"before\"\n".to_vec();
        codec.encode_into(&"123456", &mut out).unwrap();
        assert_eq!(out, b"\"before\"\n\"123456\"\n");
        assert!(matches!(
            codec.encode_into(&"1234567", &mut out),
            Err(IpcError::TooLong { max: 8 })
        ));
        // Refused after its `{`.
        assert!(matches!(
            codec.encode_into(&BTreeMap::from([((1, 2), 3)]), &mut out),
            Err(IpcError::Encode(_))
        ));
        assert_eq!(out, b"\"before\"\n\"123456\"\n");
    }

    #[test]
    fn consumed_lines_are_dropped_from_the_buffer() {
        let mut codec = LineCodec::default();
        for _ in 0..10_000 {
            codec.push(b"{\"request\":\"version\"}\n");
            assert_eq!(
                codec.next_value::<Request>().unwrap(),
                Some(Request::Version)
            );
        }
        assert!(codec.buffered() < 64, "{} bytes kept", codec.buffered());
    }

    /// The bytes of a line not whole yet are told (a stream that ended in the middle of one).
    #[test]
    fn the_bytes_of_a_line_not_whole_are_told() {
        let mut codec = LineCodec::default();
        assert_eq!(codec.partial_len(), 0);
        codec.push(b"{\"request\":\"version\"}\n{\"requ");
        assert_eq!(
            codec.next_value::<Request>().unwrap(),
            Some(Request::Version)
        );
        assert_eq!(codec.next_value::<Request>().unwrap(), None);
        assert_eq!(codec.partial_len(), 6);
        codec.push(b"est\":\"version\"}\n");
        assert_eq!(
            codec.next_value::<Request>().unwrap(),
            Some(Request::Version)
        );
        assert_eq!(codec.partial_len(), 0);
    }
}
