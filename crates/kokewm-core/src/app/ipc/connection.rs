// SPDX-License-Identifier: GPL-3.0-or-later
//! One IPC connection: requests in, answers out, in order, within the caps, a budget's
//! worth at a time; or, once its client subscribed (m6-plan 3 の 42), a stream of events,
//! which [`Handler::subscribe`]'s side writes, and whose client's input is read only to see
//! it go.

use std::io::{self, ErrorKind, Read};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;

use koke_ipc::event::EventKind;
use koke_ipc::{ErrorCode, IpcError, LineCodec, MAX_LINE, Request, Response};
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::net::SendFlags;

/// How much one read takes.
const READ_CHUNK: usize = 16 << 10;

/// How much one [`Connection::serve`] does at most before it returns to the event loop
/// (both above 0).
#[derive(Copy, Clone, Debug)]
pub(super) struct Budget {
    /// The requests it answers (a line that is not a request counts).
    pub(super) requests: usize,
    /// The bytes it reads (lines of white space, which are not answered, count).
    pub(super) bytes: usize,
}

/// Whether a connection goes on after it was served.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Status {
    /// Serve it again when its socket is ready.
    Open,
    /// Serve it again soon, though its socket may tell nothing new: it spent its budget, and
    /// requests or input may be left.
    Busy,
    /// Drop it: the client went away, sent a line over the cap, or does not read its
    /// answers.
    Closed,
}

/// What a connection's requests ask of the compositor.
pub(super) trait Handler {
    /// The answer to `request` (never a [`Request::Subscribe`]).
    fn answer(&mut self, request: Request) -> Response;

    /// Makes the connection a subscriber of `kinds` (none: every kind), or the error answer
    /// that refuses it.
    fn subscribe(&mut self, kinds: &[EventKind]) -> Result<(), Response>;
}

/// A connection that answers each request with a function takes no subscription.
impl<F: FnMut(Request) -> Response> Handler for F {
    fn answer(&mut self, request: Request) -> Response {
        self(request)
    }

    fn subscribe(&mut self, _kinds: &[EventKind]) -> Result<(), Response> {
        Err(Response::error(
            ErrorCode::Unsupported,
            "this connection streams no events",
        ))
    }
}

/// What a connection carries.
#[derive(Debug, PartialEq, Eq)]
enum Mode {
    /// Requests and their answers.
    Requests,
    /// A subscription was asked: it starts once the answers before it are written, and the
    /// requests after it wait.
    Asked(Vec<EventKind>),
    /// Events: what the client sends is read and dropped.
    Streams,
}

/// What one client sent and was not answered yet, and the answers it did not read yet.
#[derive(Debug)]
pub(super) struct Connection {
    codec: LineCodec,
    /// The answers not written yet, in order.
    out: Vec<u8>,
    output_cap: usize,
    budget: Budget,
    /// The client sends nothing more.
    read_closed: bool,
    mode: Mode,
}

impl Connection {
    /// A connection that takes lines of at most `line_max` bytes, keeps at most
    /// `output_cap` bytes of answers its client did not read, and does at most `budget` in
    /// one [`Self::serve`].
    pub(super) fn new(line_max: usize, output_cap: usize, budget: Budget) -> Self {
        Self {
            codec: LineCodec::new(line_max),
            out: Vec::new(),
            output_cap,
            budget,
            read_closed: false,
            mode: Mode::Requests,
        }
    }

    /// Whether it streams events (its client subscribed).
    pub(super) fn streams(&self) -> bool {
        self.mode == Mode::Streams
    }

    /// Reads what `stream` has, answers each whole request with `handler` in order, and
    /// writes the answers until done or the socket would block, within the connection's
    /// budget: once it answered or read that much, it returns [`Status::Busy`] and leaves the
    /// rest to the next call. A line that is not a request is answered `bad_request`; a line
    /// over the cap is answered so and closes the connection.
    ///
    /// A [`Request::Subscribe`] is asked of `handler` once the answers before it are written:
    /// taken, the connection [streams](Self::streams) from then on (what its client sent after
    /// it is dropped); refused, its error is the answer and the requests go on. A streaming
    /// connection only reads (within the budget) to see its client go: it closes once its
    /// client hung up, not when its client merely ends its requests and still reads.
    ///
    /// A connection this closes is shut down, so that its client sees the end at once: the
    /// socket outlives the caller's drop while a child that kokeWM starts holds a copy of it
    /// between its fork and its exec (which closes it).
    pub(super) fn serve(&mut self, stream: &UnixStream, handler: &mut impl Handler) -> Status {
        let status = self.exchange(stream, handler);
        if status == Status::Closed {
            // Fails only for a client that is gone already.
            let _gone = stream.shutdown(Shutdown::Both);
        }
        status
    }

    /// The reads, answers and writes of [`Self::serve`]: whether the connection goes on.
    fn exchange(&mut self, stream: &UnixStream, answer: &mut impl Handler) -> Status {
        if self.mode == Mode::Streams {
            return self.drain(stream);
        }
        let mut answered = 0;
        let mut read = 0;
        // What the last call left in the codec comes first.
        if self.answer_all(stream, answer, &mut answered) == Status::Closed {
            return Status::Closed;
        }
        let mut buf = [0; READ_CHUNK];
        let mut reader = stream;
        while self.mode == Mode::Requests
            && !self.read_closed
            && answered < self.budget.requests
            && read < self.budget.bytes
        {
            let room = (self.budget.bytes - read).min(READ_CHUNK);
            match reader.read(&mut buf[..room]) {
                Ok(0) => self.read_closed = true,
                Ok(n) => {
                    read += n;
                    self.codec.push(&buf[..n]);
                    if self.answer_all(stream, answer, &mut answered) == Status::Closed {
                        return Status::Closed;
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Status::Closed,
            }
        }
        let spent = answered >= self.budget.requests || read >= self.budget.bytes;
        if self.flush(stream).is_err() {
            return Status::Closed;
        }
        if let Mode::Asked(kinds) = &self.mode
            && self.out.is_empty()
        {
            return match answer.subscribe(kinds) {
                Ok(()) => {
                    self.mode = Mode::Streams;
                    self.codec = LineCodec::default();
                    // What the client sent after it is read (and dropped) next.
                    Status::Busy
                }
                Err(refusal) => {
                    self.mode = Mode::Requests;
                    self.queue(&refusal);
                    // The requests after it are answered next.
                    if self.flush(stream).is_err() {
                        Status::Closed
                    } else {
                        Status::Busy
                    }
                }
            };
        }
        if spent {
            Status::Busy
        } else if self.read_closed && self.out.is_empty() && self.mode == Mode::Requests {
            Status::Closed
        } else {
            Status::Open
        }
    }

    /// The reads of a streaming connection: its client's input is dropped, within the budget.
    fn drain(&mut self, stream: &UnixStream) -> Status {
        let mut buf = [0; READ_CHUNK];
        let mut reader = stream;
        let mut read = 0;
        while !self.read_closed && read < self.budget.bytes {
            let room = (self.budget.bytes - read).min(READ_CHUNK);
            match reader.read(&mut buf[..room]) {
                Ok(0) => self.read_closed = true,
                Ok(n) => read += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Status::Closed,
            }
        }
        if self.read_closed && hung_up(stream) {
            Status::Closed
        } else if read >= self.budget.bytes {
            Status::Busy
        } else {
            Status::Open
        }
    }

    /// Answers the whole requests read so far, until `answered` reaches the budget.
    fn answer_all(
        &mut self,
        stream: &UnixStream,
        answer: &mut impl Handler,
        answered: &mut usize,
    ) -> Status {
        while *answered < self.budget.requests && self.mode == Mode::Requests {
            let response = match self.codec.next_value::<Request>() {
                Ok(Some(Request::Subscribe { events })) => {
                    *answered += 1;
                    self.mode = Mode::Asked(events);
                    break;
                }
                Ok(Some(request)) => answer.answer(request),
                Ok(None) => break,
                Err(e @ IpcError::TooLong { .. }) => {
                    self.queue(&Response::error(ErrorCode::BadRequest, e.to_string()));
                    let _ = self.flush(stream);
                    return Status::Closed;
                }
                Err(e) => Response::error(ErrorCode::BadRequest, e.to_string()),
            };
            *answered += 1;
            self.queue(&response);
            if self.out.len() > self.output_cap
                && (self.flush(stream).is_err() || self.out.len() > self.output_cap)
            {
                tracing::warn!("an IPC client does not read its answers; cut off");
                return Status::Closed;
            }
        }
        Status::Open
    }

    /// Appends `response` to the answers to write, as a line of at most [`MAX_LINE`] bytes
    /// (what a client takes). One too long is replaced by a `failed` error.
    fn queue(&mut self, response: &Response) {
        let encoder = LineCodec::new(MAX_LINE);
        let line = encoder.encode(response).unwrap_or_else(|e| {
            let failed = Response::error(ErrorCode::Failed, format!("cannot send the answer: {e}"));
            encoder
                .encode(&failed)
                .expect("an error message fits on a line")
        });
        self.out.extend_from_slice(&line);
    }

    /// Writes the answers until done or the socket would block. An error means the client
    /// went away.
    fn flush(&mut self, stream: &UnixStream) -> io::Result<()> {
        while !self.out.is_empty() {
            match rustix::net::send(stream, &self.out, SendFlags::NOSIGNAL) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(rustix::io::Errno::AGAIN) => return Ok(()),
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

/// Whether the client of `stream` hung up: it neither sends nor reads any more (a client
/// that only ended its requests still reads).
fn hung_up(stream: &UnixStream) -> bool {
    let mut fds = [PollFd::new(stream, PollFlags::empty())];
    match rustix::event::poll(&mut fds, Some(&Timespec::default())) {
        Ok(_) => fds[0].revents().intersects(PollFlags::HUP | PollFlags::ERR),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{ErrorKind, Read, Write};
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;

    use koke_ipc::event::EventKind;
    use koke_ipc::{ErrorCode, LineCodec, Request, Response};
    use rustix::net::RecvFlags;

    use super::{Budget, Connection, Handler, Status};

    /// A budget the tests that are not about it do not reach.
    const ROOMY: Budget = Budget {
        requests: 1 << 20,
        bytes: 1 << 30,
    };

    /// A connected pair: the server's end (non-blocking) and the client's.
    fn pair() -> (UnixStream, UnixStream) {
        let (server, client) = UnixStream::pair().expect("a socket pair");
        server.set_nonblocking(true).expect("a non-blocking socket");
        client.set_nonblocking(true).expect("a non-blocking socket");
        (server, client)
    }

    fn line(request: &Request) -> Vec<u8> {
        LineCodec::default()
            .encode(request)
            .expect("a request line")
    }

    /// Answers every request with its own debug text.
    fn echo(request: Request) -> Response {
        Response::ok(&format!("{request:?}"))
    }

    /// The answers the client can read now, and whether the server closed.
    fn read_answers(client: &mut UnixStream) -> (Vec<Response>, bool) {
        read_answers_into(client, &mut LineCodec::default())
    }

    /// Like `read_answers`, with the client's codec, which keeps a line read in part.
    fn read_answers_into(client: &mut UnixStream, codec: &mut LineCodec) -> (Vec<Response>, bool) {
        let mut buf = [0; 4096];
        let closed = loop {
            match client.read(&mut buf) {
                Ok(0) => break true,
                Ok(n) => codec.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break false,
                Err(e) if e.kind() == ErrorKind::ConnectionReset => break true,
                Err(e) => panic!("the client cannot read: {e}"),
            }
        };
        let mut answers = Vec::new();
        while let Some(answer) = codec.next_value::<Response>().expect("answer lines") {
            answers.push(answer);
        }
        (answers, closed)
    }

    #[test]
    fn requests_are_answered_in_order() {
        let (server, mut client) = pair();
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        client.write_all(&line(&Request::Version)).unwrap();
        client.write_all(&line(&Request::Outputs)).unwrap();

        assert_eq!(connection.serve(&server, &mut echo), Status::Open);

        let (answers, closed) = read_answers(&mut client);
        assert_eq!(answers, [echo(Request::Version), echo(Request::Outputs)]);
        assert!(!closed);
    }

    #[test]
    fn a_request_split_over_reads_is_answered_once_whole() {
        let (server, mut client) = pair();
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        let request = line(&Request::DebugCensus);
        let (head, tail) = request.split_at(7);
        let mut asked = 0;

        client.write_all(head).unwrap();
        assert_eq!(
            connection.serve(&server, &mut |r| {
                asked += 1;
                echo(r)
            }),
            Status::Open
        );
        assert_eq!(asked, 0);
        client.write_all(tail).unwrap();
        assert_eq!(
            connection.serve(&server, &mut |r| {
                asked += 1;
                echo(r)
            }),
            Status::Open
        );

        assert_eq!(asked, 1);
        assert_eq!(read_answers(&mut client).0, [echo(Request::DebugCensus)]);
    }

    #[test]
    fn garbage_is_answered_bad_request_and_the_connection_goes_on() {
        let (server, mut client) = pair();
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        client
            .write_all(b"garbage\n{\"request\":\"reboot\"}\n")
            .unwrap();
        client.write_all(&line(&Request::Version)).unwrap();

        assert_eq!(connection.serve(&server, &mut echo), Status::Open);

        let (answers, closed) = read_answers(&mut client);
        let codes: Vec<Option<ErrorCode>> = answers
            .iter()
            .map(|a| match a {
                Response::Error { code, .. } => Some(*code),
                Response::Ok(_) => None,
            })
            .collect();
        assert_eq!(
            codes,
            [
                Some(ErrorCode::BadRequest),
                Some(ErrorCode::BadRequest),
                None
            ]
        );
        assert_eq!(answers[2], echo(Request::Version));
        assert!(!closed);
    }

    #[test]
    fn a_line_over_the_cap_is_answered_and_closes_the_connection() {
        let (server, mut client) = pair();
        let mut connection = Connection::new(64, 1 << 20, ROOMY);
        client.write_all(&[b'x'; 65]).unwrap();

        assert_eq!(connection.serve(&server, &mut echo), Status::Closed);

        let (answers, _) = read_answers(&mut client);
        assert!(
            matches!(
                answers.as_slice(),
                [Response::Error {
                    code: ErrorCode::BadRequest,
                    ..
                }]
            ),
            "{answers:?}"
        );
    }

    #[test]
    fn the_end_of_the_requests_closes_once_they_are_answered() {
        let (server, mut client) = pair();
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        client.write_all(&line(&Request::Version)).unwrap();
        client.shutdown(Shutdown::Write).unwrap();

        assert_eq!(connection.serve(&server, &mut echo), Status::Closed);
        drop(server);

        assert_eq!(
            read_answers(&mut client),
            (vec![echo(Request::Version)], true)
        );
    }

    /// The server's end of `pair` with the smallest send buffer the kernel allows (a few
    /// KiB), so that answers back up after a few lines.
    fn small_send_buffer(server: &UnixStream) {
        rustix::net::sockopt::set_socket_send_buffer_size(server, 1)
            .expect("a smaller send buffer");
    }

    /// An answer of 1 KiB.
    fn big(_: Request) -> Response {
        Response::ok(&"x".repeat(1024))
    }

    #[test]
    fn a_client_that_does_not_read_is_cut_off() {
        let (server, mut client) = pair();
        small_send_buffer(&server);
        let mut connection = Connection::new(1 << 20, 16 << 10, ROOMY);
        for _ in 0..200 {
            client.write_all(&line(&Request::Version)).unwrap();
        }

        assert_eq!(connection.serve(&server, &mut big), Status::Closed);
        drop(server);

        let (answers, closed) = read_answers(&mut client);
        assert!(closed);
        assert!(answers.len() < 200, "{} answers", answers.len());
    }

    #[test]
    fn a_client_that_reads_is_served_past_the_socket_buffer() {
        let (server, mut client) = pair();
        small_send_buffer(&server);
        let mut connection = Connection::new(1 << 20, 64 << 10, ROOMY);
        for _ in 0..40 {
            client.write_all(&line(&Request::Version)).unwrap();
        }
        client.shutdown(Shutdown::Write).unwrap();

        let mut codec = LineCodec::default();
        let mut answers = Vec::new();
        let mut status = Status::Open;
        for _ in 0..100 {
            status = connection.serve(&server, &mut big);
            answers.extend(read_answers_into(&mut client, &mut codec).0);
            if status == Status::Closed {
                break;
            }
        }

        assert_eq!(status, Status::Closed);
        drop(server);
        answers.extend(read_answers_into(&mut client, &mut codec).0);
        assert_eq!(answers.len(), 40);
        assert!(answers.iter().all(|a| *a == big(Request::Version)));
    }

    /// A connection that closes is shut down: its client sees the end even while another
    /// copy of the socket lives on, as one does in a child that kokeWM starts, between its
    /// fork and its exec.
    #[test]
    fn a_closed_connection_ends_for_its_client_while_a_copy_lives() {
        let (server, mut client) = pair();
        let copy = server.try_clone().expect("a copy of the socket");
        let mut connection = Connection::new(64, 1 << 20, ROOMY);
        client.write_all(&[b'x'; 65]).unwrap();

        assert_eq!(connection.serve(&server, &mut echo), Status::Closed);
        drop(server);

        assert!(read_answers(&mut client).1, "the client sees the end");
        drop(copy);
    }

    #[test]
    fn a_client_that_went_away_closes_the_connection() {
        let (server, client) = pair();
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        drop(client);

        assert_eq!(connection.serve(&server, &mut echo), Status::Closed);
    }

    /// The `i`th request of a client of the budget's tests: two kinds in turn, so that the
    /// order of the answers shows.
    fn nth_request(i: usize) -> Request {
        if i.is_multiple_of(2) {
            Request::Version
        } else {
            Request::Outputs
        }
    }

    #[test]
    fn one_serve_answers_at_most_the_request_budget() {
        let (server, mut client) = pair();
        let budget = Budget {
            requests: 16,
            bytes: 1 << 30,
        };
        let mut connection = Connection::new(1 << 20, 1 << 20, budget);
        let requests: Vec<Request> = (0..200).map(nth_request).collect();
        for request in &requests {
            client.write_all(&line(request)).unwrap();
        }
        let mut codec = LineCodec::default();
        let mut answers = Vec::new();
        let mut asked = 0;

        let mut status = Status::Busy;
        let mut serves = 0;
        while status == Status::Busy && serves < 100 {
            let before = asked;
            status = connection.serve(&server, &mut |r| {
                asked += 1;
                echo(r)
            });
            serves += 1;
            assert!(
                asked - before <= budget.requests,
                "{} answers in one serve",
                asked - before
            );
            if serves == 1 {
                assert_eq!(status, Status::Busy, "requests are left after the first");
            }
            answers.extend(read_answers_into(&mut client, &mut codec).0);
        }

        assert_eq!(status, Status::Open);
        let expected: Vec<Response> = requests.into_iter().map(echo).collect();
        assert_eq!(answers, expected);
    }

    /// Lines of white space are read and never answered: only the bytes read bound what a
    /// client sending them takes of the loop.
    #[test]
    fn blank_lines_count_against_the_read_budget() {
        let (server, mut client) = pair();
        let budget = Budget {
            requests: 1 << 20,
            bytes: 16 << 10,
        };
        let mut connection = Connection::new(1 << 20, 1 << 20, budget);
        client.write_all(&[b'\n'; 48 << 10]).unwrap();
        let peek = |server: &UnixStream| {
            let mut byte = [0; 1];
            rustix::net::recv(server, &mut byte, RecvFlags::PEEK | RecvFlags::DONTWAIT)
                .map(|(read, _)| read)
        };

        let status = connection.serve(&server, &mut echo);

        assert_eq!(peek(&server), Ok(1), "input is left for the next serve");
        assert_eq!(status, Status::Busy);
        let mut serves = 1;
        while connection.serve(&server, &mut echo) == Status::Busy {
            serves += 1;
            assert!(serves < 10, "the input does not run out");
        }
        assert_eq!(peek(&server), Err(rustix::io::Errno::AGAIN));
        assert_eq!(read_answers(&mut client), (vec![], false));
    }

    /// Answers as `echo` (as `big` if `big`), and takes a subscription unless `refuse`,
    /// recording the kinds of each subscription asked.
    #[derive(Default)]
    struct Subscribing {
        refuse: bool,
        /// Answers of 1 KiB.
        big: bool,
        asked: Vec<Vec<EventKind>>,
        answered: usize,
    }

    impl Handler for Subscribing {
        fn answer(&mut self, request: Request) -> Response {
            self.answered += 1;
            if self.big {
                big(request)
            } else {
                echo(request)
            }
        }

        fn subscribe(&mut self, kinds: &[EventKind]) -> Result<(), Response> {
            self.asked.push(kinds.to_vec());
            if self.refuse {
                Err(Response::error(ErrorCode::Refused, "16 subscribers"))
            } else {
                Ok(())
            }
        }
    }

    fn subscribe(kinds: &[EventKind]) -> Vec<u8> {
        line(&Request::Subscribe {
            events: kinds.to_vec(),
        })
    }

    /// m6-plan 3 の 42: a subscription turns the connection into a stream: no answer, and
    /// what its client sends after it is read and dropped.
    #[test]
    fn a_subscription_turns_the_connection_into_a_stream() {
        let (server, mut client) = pair();
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        let mut handler = Subscribing::default();
        client.write_all(&subscribe(&[EventKind::Capture])).unwrap();
        client.write_all(&line(&Request::Version)).unwrap();

        // Served again soon: what came after the subscription is read next.
        assert_eq!(connection.serve(&server, &mut handler), Status::Busy);
        assert!(connection.streams());
        assert_eq!(handler.asked, [vec![EventKind::Capture]]);
        client.write_all(&line(&Request::Outputs)).unwrap();
        assert_eq!(connection.serve(&server, &mut handler), Status::Open);

        assert_eq!(
            handler.answered, 0,
            "nothing after the subscription is answered"
        );
        assert_eq!(read_answers(&mut client), (vec![], false));
    }

    /// A refused subscription is an error answer, and the connection stays one of requests.
    #[test]
    fn a_refused_subscription_is_answered_and_requests_go_on() {
        let (server, mut client) = pair();
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        let mut handler = Subscribing {
            refuse: true,
            ..Subscribing::default()
        };
        client.write_all(&subscribe(&[])).unwrap();
        client.write_all(&line(&Request::Version)).unwrap();

        let mut answers = Vec::new();
        for _ in 0..4 {
            connection.serve(&server, &mut handler);
            answers.extend(read_answers(&mut client).0);
        }

        assert!(!connection.streams());
        assert_eq!(answers.len(), 2, "{answers:?}");
        assert!(matches!(
            answers[0],
            Response::Error {
                code: ErrorCode::Refused,
                ..
            }
        ));
        assert_eq!(answers[1], echo(Request::Version));
    }

    /// The answers to the requests before a subscription are written whole before it starts:
    /// no stream line can come between them.
    #[test]
    fn a_subscription_waits_for_the_answers_before_it() {
        let (server, mut client) = pair();
        small_send_buffer(&server);
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        let mut handler = Subscribing {
            big: true,
            ..Subscribing::default()
        };
        for _ in 0..20 {
            client.write_all(&line(&Request::Version)).unwrap();
        }
        client.write_all(&subscribe(&[])).unwrap();

        // The answers are not all written: the subscription waits.
        assert_eq!(connection.serve(&server, &mut handler), Status::Open);
        assert_eq!(handler.answered, 20);
        assert!(!connection.streams() && handler.asked.is_empty());
        let mut codec = LineCodec::default();
        let mut answers = Vec::new();
        for _ in 0..100 {
            answers.extend(read_answers_into(&mut client, &mut codec).0);
            connection.serve(&server, &mut handler);
            if connection.streams() {
                break;
            }
        }
        answers.extend(read_answers_into(&mut client, &mut codec).0);

        assert!(connection.streams());
        assert_eq!(answers.len(), 20);
        assert_eq!(handler.asked.len(), 1);
    }

    /// A subscriber's client that ends its requests and still reads keeps its stream; one
    /// that goes away closes it.
    #[test]
    fn a_streaming_connection_closes_when_its_client_goes() {
        let (server, mut client) = pair();
        let mut connection = Connection::new(1 << 20, 1 << 20, ROOMY);
        let mut handler = Subscribing::default();
        client.write_all(&subscribe(&[])).unwrap();
        assert_eq!(connection.serve(&server, &mut handler), Status::Busy);
        assert_eq!(connection.serve(&server, &mut handler), Status::Open);

        client.shutdown(Shutdown::Write).unwrap();
        assert_eq!(connection.serve(&server, &mut handler), Status::Open);
        assert_eq!(connection.serve(&server, &mut handler), Status::Open);
        drop(client);
        assert_eq!(connection.serve(&server, &mut handler), Status::Closed);
    }

    /// What the client of a stream sends is read within the budget, as a request
    /// connection's is.
    #[test]
    fn a_streaming_connection_reads_within_the_budget() {
        let (server, mut client) = pair();
        let budget = Budget {
            requests: 1 << 20,
            bytes: 16 << 10,
        };
        let mut connection = Connection::new(1 << 20, 1 << 20, budget);
        let mut handler = Subscribing::default();
        client.write_all(&subscribe(&[])).unwrap();
        client.write_all(&[b'x'; 48 << 10]).unwrap();

        assert_eq!(connection.serve(&server, &mut handler), Status::Busy);
        let mut serves = 1;
        while connection.serve(&server, &mut handler) == Status::Busy {
            serves += 1;
            assert!(serves < 10, "the input does not run out");
        }
        assert!(serves >= 3, "{serves} serves");
        assert!(connection.streams());
    }
}
