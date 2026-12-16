// SPDX-License-Identifier: GPL-3.0-or-later
//! `cursor-capture NAME` (m6-s11 2's s11-cursor): the pointer's cursor on the output named
//! `NAME` as a screencast's metadata mode takes it, an ext-image-copy-capture cursor session
//! (kokeWM's `CursorMode::Metadata`): its frames, each the cursor's own image. A frame whose
//! image, size or hotspot differs from the one recorded before, or that comes a second or more
//! after the last record (so that a still cursor's frames show), is a record
//! `{"t":…,"output":"DP-4","event":"cursor","size":[24,24],"hotspot":[4,4],"digest":"…"}`
//! (`digest`: FNV-1a 64 of its pixels, in hex), a failed frame one `{…,"event":"failed",
//! "reason":N}` (once a streak of one reason), the session stopped one `{…,"event":"stopped"}`.
//! S11 reads that the frames of the metadata mode show the plain cursor alone, also while a
//! cursor of the policy's replaces it on the screen.

use std::io::Write;
use std::time::Duration;

use super::{Ended, POLL, ShellClientError, json_string};

/// A frame like the one recorded last is recorded again after this long, ms.
const AGAIN_MS: u64 = 1000;

/// A frame asked for, with the size of its buffer.
type Asked = (ClientCaptureFrame, (u32, u32));
use crate::testkit::client::{CaptureFrameState, ClientCapture, ClientCaptureFrame, TestClient};

/// The arguments of `cursor-capture`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorCaptureArgs {
    /// The output's `wl_output.name`.
    pub output: String,
    /// How long it records (`--for`); without it, until its standard input ends.
    pub wait: Option<Duration>,
}

/// What a frame recorded last told.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Told {
    Cursor {
        size: (u32, u32),
        hotspot: Option<(i32, i32)>,
        digest: u64,
    },
    Failed(u32),
}

/// Records the cursor frames of `args.output` on `client` (connected, its globals bound) to
/// `out` (`now_ms` the time of each record), for `args.wait`, or until `go_on` says no more
/// without it; `Failed` once the session is stopped.
pub fn run_cursor_capture(
    client: &mut TestClient,
    args: &CursorCaptureArgs,
    mut now_ms: impl FnMut() -> u64,
    mut go_on: impl FnMut() -> bool,
    out: &mut impl Write,
) -> Result<Ended, ShellClientError> {
    let capture = client.capture_cursor(&args.output)?;
    let output = json_string(&args.output);
    let start = now_ms();
    let mut frame: Option<Asked> = None;
    let mut told: Option<(Told, u64)> = None;
    loop {
        client.roundtrip_blocking()?;
        if client.capture_stopped(capture) {
            writeln!(
                out,
                r#"{{"t":{},"output":{output},"event":"stopped"}}"#,
                now_ms()
            )?;
            out.flush()?;
            return Ok(Ended::Failed);
        }
        match frame {
            None => frame = next_frame(client, capture)?,
            Some((current, size)) => {
                let now = match client.capture_frame_state(current) {
                    Some(CaptureFrameState::Ready) => {
                        let pixels = client.capture_frame_pixels(current).unwrap_or_default();
                        let bytes = (size.0 as usize * size.1 as usize * 4).min(pixels.len());
                        Some(Told::Cursor {
                            size,
                            hotspot: client.cursor_capture_told(capture).and_then(|c| c.hotspot),
                            digest: fnv1a64(&pixels[..bytes]),
                        })
                    }
                    Some(CaptureFrameState::Failed(reason)) => Some(Told::Failed(reason)),
                    Some(CaptureFrameState::Pending) | None => None,
                };
                if let Some(now) = now {
                    client.destroy_capture_frame(current);
                    frame = None;
                    let t = now_ms();
                    let again = told.as_ref().is_none_or(|(last, at)| {
                        *last != now || (matches!(now, Told::Cursor { .. }) && t >= at + AGAIN_MS)
                    });
                    if again {
                        writeln!(out, "{}", record(t, &output, &now))?;
                        out.flush()?;
                        told = Some((now, t));
                    }
                }
            }
        }
        let waited = Duration::from_millis(now_ms().saturating_sub(start));
        match args.wait {
            Some(wait) if waited >= wait => return Ok(Ended::Done),
            None if !go_on() => return Ok(Ended::Done),
            _ => std::thread::sleep(POLL),
        }
    }
}

/// A frame of `capture` into a buffer of the size its latest `done` told, if one was told.
fn next_frame(
    client: &mut TestClient,
    capture: ClientCapture,
) -> Result<Option<Asked>, ShellClientError> {
    let Some((w, h)) = client.capture_constraints(capture).and_then(|c| c.size) else {
        return Ok(None);
    };
    let (Ok(width), Ok(height)) = (i32::try_from(w), i32::try_from(h)) else {
        return Ok(None);
    };
    let frame = client.capture_frame(capture, width, height)?;
    Ok(Some((frame, (w, h))))
}

/// The record of `told` on `output` (a JSON string) at `t_ms`.
fn record(t_ms: u64, output: &str, told: &Told) -> String {
    match told {
        Told::Cursor {
            size,
            hotspot,
            digest,
        } => {
            let hotspot = hotspot.map_or("null".to_owned(), |(x, y)| format!("[{x},{y}]"));
            format!(
                r#"{{"t":{t_ms},"output":{output},"event":"cursor","size":[{},{}],"hotspot":{hotspot},"digest":"{digest:016x}"}}"#,
                size.0, size.1
            )
        }
        Told::Failed(reason) => {
            format!(r#"{{"t":{t_ms},"output":{output},"event":"failed","reason":{reason}}}"#)
        }
    }
}

/// FNV-1a, 64 bits: a frame's pixels told apart from another's, not a checksum to trust.
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The records are JSON lines of the output's name, sizes, a hotspot, a digest and
    /// reasons.
    #[test]
    fn the_records_are_json_lines() {
        let cursor = Told::Cursor {
            size: (24, 24),
            hotspot: Some((4, 5)),
            digest: fnv1a64(b"a"),
        };
        assert_eq!(
            record(7, "\"DP-4\"", &cursor),
            r#"{"t":7,"output":"DP-4","event":"cursor","size":[24,24],"hotspot":[4,5],"digest":"af63dc4c8601ec8c"}"#
        );
        assert_eq!(
            record(8, "\"DP-4\"", &Told::Failed(2)),
            r#"{"t":8,"output":"DP-4","event":"failed","reason":2}"#
        );
    }
}
