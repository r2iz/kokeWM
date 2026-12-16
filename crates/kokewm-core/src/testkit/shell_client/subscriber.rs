// SPDX-License-Identifier: GPL-3.0-or-later
//! `ipc-subscriber` (m6-plan 7.0, 7.1 s11-events; m6-s11 3): the client subscribes to every
//! kind of kokeWM's events on its IPC socket and, when told not to read, reads nothing until
//! a file appears (kokeWM's queue for it fills and it lags), then reads everything. It
//! records each line it reads by its `seq`, its `event` (or `lagged`, or a chunk's index) and
//! its length, never what the line holds; a line that is not JSON is recorded as `invalid`.
//! Its last record says how the stream ended (`eof`: kokeWM closed it; `quiet`; `time`) and
//! how many bytes of a line it was left with, not whole (`partial_bytes`).

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use koke_ipc::{LineCodec, Request, Value};

use super::ending::{How, ended_record};
use super::records::record;
use super::{Ended, POLL, ShellClientError};

/// How long a reading subscriber reads nothing more before it ends.
const QUIET: Duration = Duration::from_secs(5);

/// The arguments of `ipc-subscriber`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubscriberArgs {
    /// It reads nothing until this file is there (`--no-read-until FILE`).
    pub read_when: Option<PathBuf>,
    /// How long it runs at most (`--for`); without it, until kokeWM ends the stream.
    pub wait: Option<Duration>,
}

/// Runs `ipc-subscriber` on `stream` (connected to kokeWM's IPC socket): subscribes, waits
/// as `args` say, then records each line it reads to `out` (`now_ms` the time of each), and
/// last how the stream ended ([`ended_record`]). `Done` when the stream ended, or it read
/// nothing for a while after it began to read, or its time was up while it read; `TimedOut`
/// when the time was up before it was let read.
pub fn run_ipc_subscriber(
    stream: UnixStream,
    args: &SubscriberArgs,
    mut now_ms: impl FnMut() -> u64,
    out: &mut impl Write,
) -> Result<Ended, ShellClientError> {
    let mut codec = LineCodec::default();
    let ran = subscribe(stream, args, &mut codec, &mut now_ms, out);
    let partial = Some(codec.partial_len());
    let (how, ended) = match ran {
        Ok(ended) => ended,
        Err(e) => {
            let _ = writeln!(out, "{}", ended_record(now_ms(), How::Error, partial));
            let _ = out.flush();
            return Err(e);
        }
    };
    writeln!(out, "{}", ended_record(now_ms(), how, partial))?;
    out.flush()?;
    Ok(ended)
}

fn subscribe(
    mut stream: UnixStream,
    args: &SubscriberArgs,
    codec: &mut LineCodec,
    now_ms: &mut impl FnMut() -> u64,
    out: &mut impl Write,
) -> Result<(How, Ended), ShellClientError> {
    let subscribe = codec
        .encode(&Request::Subscribe { events: Vec::new() })
        .map_err(|e| ShellClientError::Connect(format!("the subscription: {e}")))?;
    stream.write_all(&subscribe)?;
    let start = now_ms();
    let out_of_time = |t: u64| {
        args.wait
            .is_some_and(|wait| Duration::from_millis(t.saturating_sub(start)) >= wait)
    };
    if let Some(file) = &args.read_when {
        while !file.exists() {
            if out_of_time(now_ms()) {
                return Ok((How::Time, Ended::TimedOut));
            }
            std::thread::sleep(POLL);
        }
    }
    writeln!(
        out,
        "{}",
        record(now_ms(), &[("event", Value::from("reading"))])
    )?;
    stream.set_read_timeout(Some(POLL))?;
    let mut buf = vec![0; 64 * 1024];
    let mut last_read = now_ms();
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return Ok((How::Eof, Ended::Done)),
            Ok(n) => {
                codec.push(&buf[..n]);
                last_read = now_ms();
                record_lines(codec, last_read, out)?;
                out.flush()?;
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
        let t = now_ms();
        if out_of_time(t) {
            return Ok((How::Time, Ended::Done));
        }
        if Duration::from_millis(t.saturating_sub(last_read)) >= QUIET {
            return Ok((How::Quiet, Ended::Done));
        }
    }
}

/// Records each whole line `codec` holds.
fn record_lines(
    codec: &mut LineCodec,
    t: u64,
    out: &mut impl Write,
) -> Result<(), ShellClientError> {
    loop {
        match codec.next_value::<Value>() {
            Ok(Some(line)) => writeln!(out, "{}", line_record(t, &line))?,
            Ok(None) => return Ok(()),
            Err(_) => writeln!(out, "{}", record(t, &[("invalid", Value::from(true))]))?,
        }
    }
}

/// The record of one line of the stream: its `seq`, and its `event` with a chunk's `index`
/// and `last`, or its `lagged`, and its length.
pub(crate) fn line_record(t: u64, line: &Value) -> String {
    let mut fields = vec![("seq", line.get("seq").cloned().unwrap_or(Value::Null))];
    for key in ["event", "lagged", "index", "last"] {
        if let Some(value) = line.get(key) {
            fields.push((key, value.clone()));
        }
    }
    fields.push(("bytes", Value::from(line.to_string().len())));
    record(t, &fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line's record keeps its seq, its kind and its length, not what it holds (an
    /// app_id, an output's name).
    #[test]
    fn a_lines_record_is_its_seq_and_kind() {
        let mut codec = LineCodec::default();
        codec.push(
            br#"{"seq":2,"event":"toplevel_changed","id":"6e3f","app_id":"foot","state":["minimized"]}
{"seq":41,"lagged":37}
{"seq":42,"event":"sync_chunk","revision":4790,"index":0,"last":false,"data":"{}"}
"#,
        );
        let mut lines = Vec::new();
        while let Some(line) = codec.next_value::<Value>().expect("JSON") {
            lines.push(line_record(9, &line));
        }
        assert_eq!(
            lines,
            [
                r#"{"bytes":86,"event":"toplevel_changed","seq":2,"t":9}"#,
                r#"{"bytes":22,"lagged":37,"seq":41,"t":9}"#,
                r#"{"bytes":82,"event":"sync_chunk","index":0,"last":false,"seq":42,"t":9}"#,
            ]
        );
        assert!(lines.iter().all(|l| !l.contains("foot")));
    }

    /// The subscriber's records after it was let read from a stream `kokewm` writes and then
    /// closes (`close`) or keeps open: the last says how it ended.
    fn read_from(kokewm: &[u8], close: bool) -> Vec<Value> {
        let (client, mut server) = UnixStream::pair().expect("a socket pair");
        let kokewm = kokewm.to_vec();
        // kokeWM's side takes the subscription, writes its lines, then closes the stream or
        // keeps it past the subscriber's time.
        let side = std::thread::spawn(move || {
            let mut asked = [0; 1];
            while server.read(&mut asked).expect("the subscription") == 1 && asked[0] != b'\n' {}
            server.write_all(&kokewm).expect("kokeWM's lines");
            if !close {
                std::thread::sleep(Duration::from_secs(3));
            }
        });
        let args = SubscriberArgs {
            read_when: None,
            wait: Some(Duration::from_secs(if close { 30 } else { 1 })),
        };
        let mut out = Vec::new();
        // The monotonic clock in ms, as the example's (`Instant` is the application's alone).
        let now_ms = || {
            let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
            u64::try_from(now.tv_sec).unwrap_or(0) * 1000
                + u64::try_from(now.tv_nsec).unwrap_or(0) / 1_000_000
        };
        let ended = run_ipc_subscriber(client, &args, now_ms, &mut out).expect("it read");
        assert_eq!(ended, Ended::Done);
        side.join().expect("kokeWM's side");
        let mut codec = LineCodec::default();
        codec.push(&out);
        let mut lines = Vec::new();
        while let Some(line) = codec.next_value::<Value>().expect("JSON records") {
            lines.push(line);
        }
        lines
    }

    fn ended(lines: &[Value]) -> (Option<&str>, Option<u64>) {
        let last = lines.last().expect("a record");
        assert_eq!(last.get("event").and_then(Value::as_str), Some("ended"));
        (
            last.get("how").and_then(Value::as_str),
            last.get("partial_bytes").and_then(Value::as_u64),
        )
    }

    /// The last record says how the stream ended (CP-M6-R R4-7): kokeWM closing it is `eof`,
    /// with the bytes of a line cut in the middle; the time up is `time`, with none.
    #[test]
    fn the_last_record_says_how_the_stream_ended() {
        let whole = b"{\"seq\":1,\"event\":\"sync\"}\n";
        let lines = read_from(whole, true);
        assert_eq!(ended(&lines), (Some("eof"), Some(0)), "{lines:?}");
        assert_eq!(lines.len(), 3, "reading, the line and the end: {lines:?}");

        let cut = b"{\"seq\":1,\"event\":\"sync\"}\n{\"seq\":2,\"ev";
        let lines = read_from(cut, true);
        assert_eq!(ended(&lines), (Some("eof"), Some(12)), "{lines:?}");

        let lines = read_from(whole, false);
        assert_eq!(ended(&lines), (Some("time"), Some(0)), "{lines:?}");
    }
}
