// SPDX-License-Identifier: GPL-3.0-or-later
//! kokewm's IPC as F1's frame uses it (m6-plan F1, 4.7; 付録 C の C-26): kokectl's requests,
//! lines as a broken or newer kokectl could write them, the census, and `kokectl events`
//! subscribers whose every line must be whole JSON in a well-formed stream, however late they
//! read.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_ipc::{EventStream, LineCodec, Received, Request, Response, StreamError, Value, reply};

use crate::deadline::poll;
use crate::kokewm::Kokewm;

/// How long kokewm may take to answer a request.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a subscriber's read waits for more before it takes what came as all there is.
const READ_WAIT: Duration = Duration::from_millis(20);
const POLL: Duration = Duration::from_millis(20);

/// kokewm's IPC socket.
pub(crate) struct Ipc {
    path: PathBuf,
}

/// The live count and the bytes of one census kind.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kind {
    pub(crate) count: u64,
    pub(crate) bytes: u64,
}

impl Ipc {
    /// The IPC socket of `kokewm`, in the session's runtime directory `runtime_dir`.
    pub(crate) fn of(runtime_dir: &Path, kokewm: &Kokewm) -> Self {
        let path =
            koke_ipc::address::socket_path(Some(runtime_dir.as_os_str()), kokewm.socket().as_ref())
                .expect("the IPC socket's path");
        Self { path }
    }

    /// kokewm's answer to `request`, as kokectl asks.
    pub(crate) fn ask(&self, request: &Request) -> Response {
        let line = LineCodec::default()
            .encode(request)
            .expect("the request is encoded");
        self.ask_line(&line)
    }

    /// kokewm's answer to `line`, sent as it is on a connection of its own.
    ///
    /// # Panics
    /// If kokewm does not answer within 15 s, or its answer is no response.
    pub(crate) fn ask_line(&self, line: &[u8]) -> Response {
        self.exchange(line).unwrap_or_else(|e| {
            panic!("{:?} over kokewm's IPC: {e}", String::from_utf8_lossy(line))
        })
    }

    fn exchange(&self, line: &[u8]) -> io::Result<Response> {
        let mut stream = UnixStream::connect(&self.path)?;
        stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
        stream.write_all(line)?;
        let mut answer = LineCodec::default();
        let mut buffer = [0; 4096];
        loop {
            if let Some(response) = answer
                .next_value::<Response>()
                .expect("kokewm's answer is a response")
            {
                return Ok(response);
            }
            let n = stream.read(&mut buffer)?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            answer.push(&buffer[..n]);
        }
    }

    /// kokewm's census, as `kokectl debug census` asks for it: each kind with live resources.
    pub(crate) fn census(&self) -> BTreeMap<String, Kind> {
        let response = self.ask(&Request::DebugCensus);
        let Response::Ok(payload) = response else {
            panic!("the census was refused: {response:?}");
        };
        reply::decode::<reply::Census>(payload)
            .expect("a census")
            .kinds
            .into_iter()
            .map(|kind| {
                let counted = Kind {
                    count: kind.count,
                    bytes: kind.bytes,
                };
                (kind.name, counted)
            })
            .collect()
    }

    /// The decorations kokewm holds, as `kokectl debug ui` asks for them.
    pub(crate) fn ui(&self) -> reply::Ui {
        let request = Request::DebugUi {
            window: None,
            text_page: None,
        };
        let response = self.ask(&request);
        let Response::Ok(payload) = response else {
            panic!("debug ui was refused: {response:?}");
        };
        reply::decode(payload).expect("the decorations")
    }

    /// The decoration of the one mapped window of app id `app_id`, if kokewm maps one.
    ///
    /// # Panics
    /// If it maps more than one.
    pub(crate) fn ui_of(&self, app_id: &str) -> Option<reply::UiWindow> {
        let mut windows = self.ui().windows.into_iter().filter(|w| w.app_id == app_id);
        let window = windows.next();
        assert!(windows.next().is_none(), "one window of {app_id}");
        window
    }

    /// The heavy effects and the outputs' blur, as `kokectl effects status` asks for them.
    pub(crate) fn effects(&self) -> reply::Effects {
        let response = self.ask(&Request::EffectsStatus);
        let Response::Ok(payload) = response else {
            panic!("effects status was refused: {response:?}");
        };
        reply::decode(payload).expect("the effects")
    }

    /// The census kind `name` (zero when nothing of it is live).
    pub(crate) fn kind(&self, name: &str) -> Kind {
        self.census().get(name).copied().unwrap_or_default()
    }

    /// A subscriber of every kind of event (`kokectl events`).
    pub(crate) fn subscribe(&self) -> Subscriber {
        let mut stream = UnixStream::connect(&self.path).expect("kokewm's IPC socket");
        let line = LineCodec::default()
            .encode(&Request::Subscribe { events: vec![] })
            .expect("a request line");
        stream.write_all(&line).expect("the subscription is sent");
        Subscriber::over(stream)
    }
}

/// A subscriber's end of the stream. It reads only when asked to, as a slow `kokectl events`
/// would: what kokewm could not write meanwhile waits in kokewm.
pub(crate) struct Subscriber {
    stream: UnixStream,
    codec: LineCodec,
    events: EventStream,
    received: Vec<Received>,
    closed: bool,
}

impl Subscriber {
    /// The subscriber reading `stream`.
    pub(crate) fn over(stream: UnixStream) -> Self {
        stream
            .set_read_timeout(Some(READ_WAIT))
            .expect("a read timeout");
        Self {
            stream,
            codec: LineCodec::default(),
            events: EventStream::default(),
            received: Vec::new(),
            closed: false,
        }
    }

    /// Reads what kokewm sent so far, until a read waits for more: every line must be whole
    /// JSON (`Malformed` otherwise) in a well-formed stream ([`EventStream`]: `seq` rises by one
    /// but at a lag, chunks in order), or kokewm's refusal of the subscription (`Refused`).
    pub(crate) fn read(&mut self) -> Result<(), StreamError> {
        let mut buffer = vec![0; 64 << 10];
        while !self.closed {
            match self.stream.read(&mut buffer) {
                Ok(0) => self.closed = true,
                Ok(n) => self.codec.push(&buffer[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
                Err(e) => panic!("the subscriber cannot read: {e}"),
            }
            self.take_lines()?;
        }
        self.take_lines()
    }

    fn take_lines(&mut self) -> Result<(), StreamError> {
        loop {
            let line = match self.codec.next_value::<Value>() {
                Ok(Some(line)) => line,
                Ok(None) => return Ok(()),
                Err(e) => return Err(StreamError::Malformed(e.to_string())),
            };
            if let Some(received) = self.events.push(line)? {
                self.received.push(received);
            }
        }
    }

    /// Reads until `done` holds of what it received.
    ///
    /// # Panics
    /// If the stream is not well-formed, or `done` does not hold within `timeout`.
    pub(crate) fn read_until(
        &mut self,
        what: &str,
        timeout: Duration,
        done: impl Fn(&[Received]) -> bool,
    ) {
        let reached = poll(timeout, POLL, || {
            if let Err(e) = self.read() {
                panic!("{what}: {e}");
            }
            done(&self.received).then_some(())
        });
        assert!(
            reached.is_some(),
            "{what} within {timeout:?}: {:?}",
            self.received
        );
    }

    /// What it received, in order.
    pub(crate) fn received(&self) -> &[Received] {
        &self.received
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::unix::net::UnixStream;

    use koke_ipc::{Received, StreamError};

    use super::Subscriber;

    /// The first line of a stream: an empty snapshot.
    const SYNC: &str = r#"{"seq":1,"event":"sync","revision":4}"#;

    /// A line split over two writes is read once whole; a line that is no JSON is a fault.
    #[test]
    fn a_subscriber_joins_a_line_split_over_writes_and_refuses_a_broken_one() {
        let (mut kokewm, end) = UnixStream::pair().expect("a socket pair");
        let mut subscriber = Subscriber::over(end);
        let (head, tail) = SYNC.split_at(20);
        kokewm.write_all(head.as_bytes()).expect("a write");
        subscriber.read().expect("a part of a line is no fault");
        assert_eq!(subscriber.received(), []);
        kokewm.write_all(tail.as_bytes()).expect("a write");
        kokewm.write_all(b"\n").expect("a write");
        subscriber.read().expect("a whole line");
        assert!(
            matches!(subscriber.received(), [Received::Sync { revision: 4, .. }]),
            "{:?}",
            subscriber.received()
        );
        kokewm.write_all(b"{\"seq\":1,\n").expect("a write");
        assert!(matches!(subscriber.read(), Err(StreamError::Malformed(_))));
    }

    /// A `seq` that skips without a lag is a fault; a lag and its snapshot are not.
    #[test]
    fn a_subscriber_takes_a_lag_and_refuses_a_gap() {
        let (mut kokewm, end) = UnixStream::pair().expect("a socket pair");
        let mut subscriber = Subscriber::over(end);
        let lines = [
            SYNC,
            r#"{"seq":5,"lagged":3}"#,
            r#"{"seq":6,"event":"sync","revision":9}"#,
        ];
        for line in lines {
            kokewm
                .write_all(format!("{line}\n").as_bytes())
                .expect("a write");
        }
        subscriber.read().expect("a lag is no fault");
        assert!(
            matches!(
                subscriber.received(),
                [
                    Received::Sync { .. },
                    Received::Lagged { lost: 3, .. },
                    Received::Sync { revision: 9, .. }
                ]
            ),
            "{:?}",
            subscriber.received()
        );
        kokewm
            .write_all(b"{\"seq\":8,\"event\":\"sync\",\"revision\":10}\n")
            .expect("a write");
        assert!(matches!(subscriber.read(), Err(StreamError::Gap { .. })));
    }
}
