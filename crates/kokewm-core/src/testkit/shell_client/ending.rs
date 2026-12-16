// SPDX-License-Identifier: GPL-3.0-or-later
//! How a recording procedure of the test client ended, as its last record says it
//! (`{"t":…,"event":"ended","how":…}`; m6-s11 3): the report tells a watch that recorded to
//! the run's end from one a lost connection, a protocol error or a kill cut short, and an IPC
//! subscriber kokeWM let read to the end from one whose stream kokeWM closed.

use std::io::Write;

use koke_ipc::Value;

use super::records::record;
use super::{Ended, ShellClientError};

/// How a recording procedure ended (the record's `how`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// `time`: its time (`--for`) was up.
    Time,
    /// `done`: what it waited for was told, or its standard input ended (a watch without
    /// `--for`).
    Done,
    /// `term`: it was told to end (SIGTERM, which kokeWM's exit sends each client it started).
    Term,
    /// `failed`: the control it watched was told `failed` (output-power).
    Failed,
    /// `error`: it failed (the connection went, a protocol error); its reason is on standard
    /// error.
    Error,
    /// `eof` (ipc-subscriber): kokeWM ended the stream.
    Eof,
    /// `quiet` (ipc-subscriber): it read nothing for a while after it began to read.
    Quiet,
}

impl How {
    /// The record's word.
    pub fn word(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Done => "done",
            Self::Term => "term",
            Self::Failed => "failed",
            Self::Error => "error",
            Self::Eof => "eof",
            Self::Quiet => "quiet",
        }
    }
}

/// What the client's outside says of a recording procedure now.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Go on.
    No,
    /// Its standard input ended: a procedure without `--for` ends.
    InputEnded,
    /// It was told to end (SIGTERM): every procedure ends. The outside says so from the moment
    /// the signal came, before anything its sender did after it is seen (the test client reads
    /// the signal where it is pending), so that a SIGTERM that came before a lost connection
    /// is told from one that came after it.
    Terminated,
}

/// The last record of a procedure that ended as `how` at `t_ms`; an IPC subscriber's carries
/// the bytes of a line it was left with, not whole (`partial_bytes`).
pub fn ended_record(t_ms: u64, how: How, partial_bytes: Option<usize>) -> String {
    let mut fields = vec![
        ("event", Value::from("ended")),
        ("how", Value::from(how.word())),
    ];
    if let Some(bytes) = partial_bytes {
        fields.push(("partial_bytes", Value::from(bytes)));
    }
    record(t_ms, &fields)
}

/// Ends a procedure that ran as `ran` (how it ended and what the client exits with, or its
/// failure): writes its last record to `out` and returns what it returns. A failure once the
/// client was told to end ([`Stop::Terminated`] when the failure is seen) is the end it was
/// told (`term`), not a failure: kokeWM's exit sends SIGTERM to the clients it started before
/// it closes their connections. A SIGTERM only after the failure (the reaper's, once kokeWM
/// died without its exit) does not make it one. A failure's record is written as far as it
/// can be; the failure is what is returned.
pub(crate) fn end(
    ran: Result<(How, Ended), ShellClientError>,
    now_ms: &mut impl FnMut() -> u64,
    stop: &mut impl FnMut() -> Stop,
    out: &mut impl Write,
) -> Result<Ended, ShellClientError> {
    let (how, ended) = match ran {
        Ok(ended) => ended,
        Err(_) if stop() == Stop::Terminated => (How::Term, Ended::Done),
        Err(e) => {
            let _ = writeln!(out, "{}", ended_record(now_ms(), How::Error, None));
            let _ = out.flush();
            return Err(e);
        }
    };
    writeln!(out, "{}", ended_record(now_ms(), how, None))?;
    out.flush()?;
    Ok(ended)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(out: &[u8]) -> Vec<String> {
        String::from_utf8(out.to_vec())
            .expect("UTF-8")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The last record says how the procedure ended, and an IPC subscriber's how many bytes of
    /// a line it was left with.
    #[test]
    fn the_last_record_says_how_it_ended() {
        assert_eq!(
            ended_record(7, How::Term, None),
            r#"{"event":"ended","how":"term","t":7}"#
        );
        assert_eq!(
            ended_record(8, How::Eof, Some(12)),
            r#"{"event":"ended","how":"eof","partial_bytes":12,"t":8}"#
        );
    }

    /// An end as asked is recorded as it came; a failure is recorded as `error` and returned;
    /// a failure once SIGTERM came (kokeWM's exit closes the connection after it) is the end
    /// the client was told, `term`, and exits as done.
    #[test]
    fn a_failure_after_the_term_is_the_end_it_was_told() {
        let mut out = Vec::new();
        let ended = end(
            Ok((How::Time, Ended::Done)),
            &mut || 5,
            &mut || Stop::No,
            &mut out,
        );
        assert_eq!(ended.expect("done"), Ended::Done);
        assert_eq!(lines(&out), [r#"{"event":"ended","how":"time","t":5}"#]);

        let gone = || ShellClientError::Connect("the connection went".into());
        let mut out = Vec::new();
        let ended = end(Err(gone()), &mut || 6, &mut || Stop::No, &mut out);
        assert!(matches!(ended, Err(ShellClientError::Connect(_))));
        assert_eq!(lines(&out), [r#"{"event":"ended","how":"error","t":6}"#]);

        // The signal came before the read saw the end.
        let mut out = Vec::new();
        let ended = end(Err(gone()), &mut || 7, &mut || Stop::Terminated, &mut out);
        assert_eq!(ended.expect("told to end"), Ended::Done);
        assert_eq!(lines(&out), [r#"{"event":"ended","how":"term","t":7}"#]);
    }

    /// A SIGTERM that comes only after the connection failed (the reaper's, once kokeWM died
    /// without its exit) is not the end the client was told: the failure is recorded as
    /// `error` and returned, so the report does not count such a watch as clean.
    #[test]
    fn a_term_after_the_connection_failed_is_not_the_end_it_was_told() {
        let gone = || ShellClientError::Connect("the connection went".into());
        let mut asked = 0;
        let mut out = Vec::new();
        let ended = end(
            Err(gone()),
            &mut || 8,
            &mut || {
                asked += 1;
                if asked > 1 {
                    Stop::Terminated
                } else {
                    Stop::No
                }
            },
            &mut out,
        );
        assert!(matches!(ended, Err(ShellClientError::Connect(_))));
        assert_eq!(lines(&out), [r#"{"event":"ended","how":"error","t":8}"#]);
    }
}
