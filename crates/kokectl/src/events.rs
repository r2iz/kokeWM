// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl events` (m6-plan 4.7, I3): kokeWM's event stream, relayed as JSON lines.
//!
//! Every line goes out as kokeWM sent it, but a snapshot in `sync_chunk`s: its chunks are
//! joined into the one `sync` line kokeWM would have sent if it fit, with the `seq` of its
//! last chunk (so `seq` skips the chunks). koke-ipc's `EventStream` checks the stream on the
//! way (`seq`, the chunks' order, the known events' shapes, a snapshot's chunks within its
//! limit of 64 MiB: CP-M6-3 G5-1) and joins the chunks; fields kokectl does not know are kept.

#[cfg(test)]
mod tests;

use std::io::{ErrorKind, Read, Write};

use koke_ipc::{EventStream, LineCodec, MAX_LINE, Received, StreamError, Value};

/// How a relay ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// kokeWM closed the stream (a line it had not ended is dropped).
    Closed,
    /// kokeWM refused the subscription: its code and reason.
    Refused(String),
    /// A line is not one of the stream, or the stream cannot be read.
    Malformed(String),
    /// What kokectl writes to is gone (its reader stopped reading).
    OutputGone,
}

/// Reads the lines of a subscription from `from` and writes each to `to`, a line at a time,
/// until the stream ends.
pub(crate) fn relay(from: impl Read, to: impl Write) -> Ended {
    relay_through(EventStream::default(), from, to)
}

/// [`relay`], checking the stream with `stream`.
fn relay_through(stream: EventStream, mut from: impl Read, mut to: impl Write) -> Ended {
    let mut lines = Lines { stream };
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = vec![0; 64 << 10];
    loop {
        let read = match from.read(&mut buf) {
            Ok(0) => return Ended::Closed,
            Ok(read) => read,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Ended::Malformed(format!("cannot read the stream: {e}")),
        };
        pending.extend_from_slice(&buf[..read]);
        let mut start = 0;
        while let Some(end) = pending[start..].iter().position(|&b| b == b'\n') {
            let line = &pending[start..start + end];
            start += end + 1;
            let out = match lines.line(line) {
                Ok(Some(out)) => out,
                Ok(None) => continue,
                Err(ended) => return ended,
            };
            let written = to
                .write_all(out.as_bytes())
                .and_then(|()| to.write_all(b"\n"))
                .and_then(|()| to.flush());
            if written.is_err() {
                return Ended::OutputGone;
            }
        }
        pending.drain(..start);
        if pending.len() >= MAX_LINE {
            return Ended::Malformed(format!("a line of more than {MAX_LINE} bytes"));
        }
    }
}

/// The lines read so far: the stream's checks, which join a snapshot's chunks.
#[derive(Debug)]
struct Lines {
    stream: EventStream,
}

impl Lines {
    /// What to write of `line` (without its `\n`): `None` for a chunk before the last.
    fn line(&mut self, line: &[u8]) -> Result<Option<String>, Ended> {
        let text = std::str::from_utf8(line)
            .map_err(|_| Ended::Malformed("a line that is not UTF-8".into()))?;
        let mut codec = LineCodec::default();
        codec.push(line);
        codec.push(b"\n");
        let value: Value = codec
            .next_value()
            .map_err(|e| Ended::Malformed(format!("a line that is not JSON: {e}")))?
            .ok_or_else(|| Ended::Malformed("an empty line".into()))?;
        let chunk = value["event"] == "sync_chunk";
        let received = self.stream.push(value).map_err(|e| match e {
            StreamError::Refused { code, message } => {
                Ended::Refused(format!("kokeWM refused ({code}): {message}"))
            }
            e => Ended::Malformed(e.to_string()),
        })?;
        match received {
            None => Ok(None),
            Some(Received::Sync { seq, revision, .. }) if chunk => {
                let fields = self.stream.take_joined().unwrap_or_default();
                let fields = fields.trim_start().strip_prefix('{').unwrap_or("}");
                let separator = if fields.trim_start().starts_with('}') {
                    ""
                } else {
                    ","
                };
                Ok(Some(format!(
                    "{{\"seq\":{seq},\"event\":\"sync\",\"revision\":{revision}{separator}{fields}"
                )))
            }
            Some(_) => Ok(Some(text.to_owned())),
        }
    }
}
