// SPDX-License-Identifier: GPL-3.0-or-later
//! What one subscriber is sent, a line at a time (m6-plan 3 の 43, 4.7).

use std::collections::VecDeque;
use std::sync::Arc;

use crate::event::{KindSet, Snapshot};
use crate::{IpcError, MAX_LINE};

/// How much a [`SubscriberQueue`] holds and how long its lines are.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct QueueLimits {
    /// The bytes of the lines of events not yet begun (`seq` included) past which the queue
    /// drops them and lags; also the cap of the events held back behind a snapshot in
    /// progress.
    pub queued: usize,
    /// The longest line, `\n` included: a snapshot longer than one goes in chunks.
    pub line: usize,
    /// The longest chunk line, `\n` included.
    pub chunk: usize,
}

impl Default for QueueLimits {
    /// 1 MiB of events, lines of [`MAX_LINE`], chunks of 256 KiB (m6-plan 3 の 43).
    fn default() -> Self {
        Self {
            queued: 1 << 20,
            line: MAX_LINE,
            chunk: 256 << 10,
        }
    }
}

/// The immutable copy of a snapshot: its JSON object, written once, and where its chunks
/// start. The subscribers that sync from the same state share it; each makes its lines from it
/// as its socket takes them.
#[derive(Debug)]
pub(crate) struct SyncCopy {
    revision: u64,
    body: Box<str>,
    /// Where each chunk starts in `body`; empty when the snapshot goes in one line.
    chunks: Vec<usize>,
}

impl SyncCopy {
    /// The copy of `snapshot`'s `kinds` at `revision`, cut for lines within `limits`.
    pub(crate) fn new(
        revision: u64,
        snapshot: &Snapshot,
        kinds: KindSet,
        limits: &QueueLimits,
    ) -> Result<Self, IpcError> {
        let body = snapshot.to_json(kinds).map_err(IpcError::Encode)?;
        let longest = sync_head(u64::MAX, revision).len() + body.len() + 2;
        let chunks = if longest <= limits.line {
            Vec::new()
        } else {
            let head = chunk_head(u64::MAX, revision, usize::MAX, false).len() + "\"\"}\n".len();
            let room = limits.chunk.saturating_sub(head);
            // The costliest character a chunk's data escapes takes 6 bytes (`\u001f`).
            assert!(room >= 6, "chunks of {} bytes hold no data", limits.chunk);
            chunk_starts(&body, room)
        };
        Ok(Self {
            revision,
            body: body.into_boxed_str(),
            chunks,
        })
    }

    /// The bytes it holds.
    pub(crate) fn len(&self) -> usize {
        self.body.len()
    }

    /// How many lines it goes in.
    pub(crate) fn lines(&self) -> usize {
        self.chunks.len().max(1)
    }

    /// Line `index` of it, numbered `seq`.
    fn line(&self, index: usize, seq: u64) -> Box<[u8]> {
        let mut line;
        if self.chunks.is_empty() {
            line = sync_head(seq, self.revision).into_bytes();
            let fields = self.body.strip_prefix('{').expect("a JSON object");
            if fields != "}" {
                line.push(b',');
            }
            line.extend_from_slice(fields.as_bytes());
        } else {
            let start = self.chunks[index];
            let end = self
                .chunks
                .get(index + 1)
                .copied()
                .unwrap_or(self.body.len());
            let last = index + 1 == self.chunks.len();
            line = chunk_head(seq, self.revision, index, last).into_bytes();
            serde_json::to_writer(&mut line, &self.body[start..end]).expect("a string is JSON");
            line.push(b'}');
        }
        line.push(b'\n');
        line.into_boxed_slice()
    }
}

/// The start of a snapshot's line, before its fields.
fn sync_head(seq: u64, revision: u64) -> String {
    format!("{{\"seq\":{seq},\"event\":\"sync\",\"revision\":{revision}")
}

/// The start of a chunk's line, before its data.
fn chunk_head(seq: u64, revision: u64, index: usize, last: bool) -> String {
    format!(
        "{{\"seq\":{seq},\"event\":\"sync_chunk\",\"revision\":{revision},\"index\":{index},\
         \"last\":{last},\"data\":"
    )
}

/// Where the chunks of `body` start: each holds as many whole characters as fit `room` bytes
/// once escaped as a JSON string.
fn chunk_starts(body: &str, room: usize) -> Vec<usize> {
    let mut starts = vec![0];
    let mut used = 0;
    for (at, c) in body.char_indices() {
        let cost = match c {
            '"' | '\\' => 2,
            c if u32::from(c) < 0x20 => 6,
            c => c.len_utf8(),
        };
        if used + cost > room {
            starts.push(at);
            used = 0;
        }
        used += cost;
    }
    starts
}

/// The longest line an event of `body` (its JSON object) goes in.
pub(crate) fn longest_event_line(body: &[u8]) -> usize {
    event_head(u64::MAX).len() + body.len()
}

/// The start of an event's line, before the fields of its object.
fn event_head(seq: u64) -> String {
    format!("{{\"seq\":{seq},")
}

/// The length of the line of event `seq` of `body`, `\n` included: what the queue counts of
/// it (CP-M6-1 C2-02).
fn event_line_len(seq: u64, body: &[u8]) -> usize {
    // `{"seq":` and `,` around the digits, the body without its `{`, and the `\n`.
    "{\"seq\":,".len() + decimal_digits(seq) + body.len()
}

/// How many decimal digits `n` takes.
fn decimal_digits(n: u64) -> usize {
    n.checked_ilog10().map_or(1, |log| log as usize + 1)
}

/// Where a [`SubscriberQueue`] is in its stream.
#[derive(Debug)]
enum Phase {
    /// Before its first snapshot: nothing is owed yet.
    Start,
    /// Events go out as they come.
    Live,
    /// It dropped the events it held; the line in mid-send is finished before the lag.
    FinishLine,
    /// It waits for a snapshot; the `lagged` line goes before it.
    Lagged,
    /// A snapshot goes out from `copy`, a line at a time; the events after it wait in the
    /// queue. `relag`: they overflowed, so a lag and a new snapshot follow this one.
    Sync {
        copy: Arc<SyncCopy>,
        first_seq: u64,
        next_line: usize,
        relag: bool,
    },
}

/// The lines one subscriber is sent: a snapshot, then events, every line whole and numbered
/// by `seq`.
///
/// The app writes what [`next_write`](Self::next_write) offers and tells
/// [`wrote`](Self::wrote) how much the socket took. A subscriber that does not read is never cut
/// off: once the events it was not sent pass [`QueueLimits::queued`] they are dropped, the line
/// in mid-send is finished, and a `lagged` line and a new snapshot follow (`Live → FinishLine →
/// Lagged → Sync → Live`). A snapshot is never abandoned midway: events that overflow while it
/// goes out lag after its last line.
#[derive(Debug)]
pub struct SubscriberQueue {
    limits: QueueLimits,
    phase: Phase,
    /// The line in mid-send and how much of it was written.
    sending: Option<(Box<[u8]>, usize)>,
    /// The events not begun, with their `seq`.
    queued: VecDeque<(u64, Arc<[u8]>)>,
    queued_bytes: usize,
    next_seq: u64,
    /// The events dropped since the last `lagged` line.
    lost: u64,
}

impl SubscriberQueue {
    /// A queue that waits for its first snapshot.
    pub(crate) fn new(limits: QueueLimits) -> Self {
        Self {
            limits,
            phase: Phase::Start,
            sending: None,
            queued: VecDeque::new(),
            queued_bytes: 0,
            next_seq: 1,
            lost: 0,
        }
    }

    /// Adds an event, `body` its JSON object (`{"event":…}`).
    pub(crate) fn push(&mut self, body: &Arc<[u8]>) {
        let queues = match self.phase {
            // Nothing is owed before the first snapshot, which holds the change.
            Phase::Start => return,
            Phase::Live | Phase::Sync { relag: false, .. } => true,
            Phase::FinishLine | Phase::Lagged | Phase::Sync { relag: true, .. } => false,
        };
        let seq = self.next_seq;
        self.next_seq += 1;
        if !queues {
            self.lost += 1;
            return;
        }
        self.queued.push_back((seq, body.clone()));
        self.queued_bytes += event_line_len(seq, body);
        if self.queued_bytes > self.limits.queued {
            self.lost += self.queued.len() as u64;
            self.queued.clear();
            self.queued_bytes = 0;
            match &mut self.phase {
                Phase::Sync { relag, .. } => *relag = true,
                phase if self.sending.is_some() => *phase = Phase::FinishLine,
                phase => *phase = Phase::Lagged,
            }
        }
    }

    /// The bytes to write next: the rest of the line in mid-send, or the next line. Empty when
    /// nothing is to be sent now.
    pub fn next_write(&mut self) -> &[u8] {
        if self.sending.is_none() {
            self.sending = self.next_line().map(|line| (line, 0));
        }
        self.sending.as_ref().map_or(&[], |(line, at)| &line[*at..])
    }

    /// The next line to begin, if one is due.
    fn next_line(&mut self) -> Option<Box<[u8]>> {
        match &mut self.phase {
            Phase::Sync {
                copy,
                first_seq,
                next_line,
                relag,
            } => {
                let line = copy.line(*next_line, *first_seq + *next_line as u64);
                *next_line += 1;
                if *next_line == copy.lines() {
                    self.phase = if *relag {
                        Phase::FinishLine
                    } else {
                        Phase::Live
                    };
                }
                Some(line)
            }
            Phase::Live => {
                let (seq, body) = self.queued.pop_front()?;
                self.queued_bytes -= event_line_len(seq, &body);
                let mut line = event_head(seq).into_bytes();
                line.extend_from_slice(body.strip_prefix(b"{").expect("a JSON object"));
                line.push(b'\n');
                Some(line.into_boxed_slice())
            }
            Phase::Start | Phase::FinishLine | Phase::Lagged => None,
        }
    }

    /// The socket took `n` bytes of what [`next_write`](Self::next_write) offered.
    ///
    /// # Panics
    ///
    /// If `n` is more than it offered.
    pub fn wrote(&mut self, n: usize) {
        let offered = self
            .sending
            .as_ref()
            .map_or(0, |(line, at)| line.len() - at);
        assert!(n <= offered, "wrote {n} bytes, {offered} offered");
        let Some((line, at)) = &mut self.sending else {
            return;
        };
        *at += n;
        if *at == line.len() {
            self.sending = None;
            if matches!(self.phase, Phase::FinishLine) {
                self.phase = Phase::Lagged;
            }
        }
    }

    /// Whether it waits for a snapshot: its first, or one after it lagged.
    pub fn needs_resync(&self) -> bool {
        matches!(self.phase, Phase::Start | Phase::Lagged)
    }

    /// Starts sending `copy`, after a `lagged` line unless it is the first.
    ///
    /// # Panics
    ///
    /// Unless it [needs a resync](Self::needs_resync).
    pub(crate) fn start_sync(&mut self, copy: Arc<SyncCopy>) {
        assert!(self.needs_resync(), "a snapshot is not due");
        debug_assert!(self.sending.is_none() && self.queued.is_empty());
        if matches!(self.phase, Phase::Lagged) {
            let line = format!("{{\"seq\":{},\"lagged\":{}}}\n", self.next_seq, self.lost);
            self.sending = Some((line.into_bytes().into_boxed_slice(), 0));
            self.next_seq += 1;
            self.lost = 0;
        }
        let first_seq = self.next_seq;
        self.next_seq += copy.lines() as u64;
        self.phase = Phase::Sync {
            copy,
            first_seq,
            next_line: 0,
            relag: false,
        };
    }

    /// The bytes it holds of its own: the line in mid-send and the lines of the events queued.
    /// The snapshot it sends is shared and not counted.
    pub fn bytes(&self) -> usize {
        self.sending.as_ref().map_or(0, |(line, _)| line.len()) + self.queued_bytes
    }

    /// The snapshot it sends now.
    pub(crate) fn copy(&self) -> Option<&Arc<SyncCopy>> {
        match &self.phase {
            Phase::Sync { copy, .. } => Some(copy),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use serde_json::Value;

    use super::{QueueLimits, SubscriberQueue, SyncCopy};
    use crate::event::{
        CaptureState, Event, EventKind, KindSet, Snapshot, ToplevelChange, ToplevelInfo,
    };
    use crate::{EventStream, LineCodec, Received};

    /// The JSON object of `event`, as the queue takes it.
    pub(crate) fn body(event: &Event) -> Arc<[u8]> {
        serde_json::to_vec(event).unwrap().into()
    }

    /// An event of about 100 bytes.
    pub(crate) fn change(n: u64) -> Arc<[u8]> {
        body(&Event::ToplevelChanged(ToplevelChange {
            id: format!("toplevel-{n:08}"),
            app_id: None,
            output: None,
            state: Some(vec!["activated".into(), "maximized".into()]),
        }))
    }

    /// A snapshot of `toplevels` toplevels whose app_ids need escaping and are not ASCII.
    pub(crate) fn snapshot(toplevels: usize) -> Snapshot {
        Snapshot {
            toplevels: Some(
                (0..toplevels)
                    .map(|i| ToplevelInfo {
                        id: format!("{i:016x}"),
                        app_id: format!("app \"{i}\" \\ 日本語の窓 ✓ {}", "x".repeat(i % 7)),
                        output: Some("DP-2".into()),
                        state: vec!["activated".into()],
                    })
                    .collect(),
            ),
            capture: Some(CaptureState {
                active: true,
                sessions: 2,
            }),
            ..Snapshot::default()
        }
    }

    pub(crate) fn copy(revision: u64, snapshot: &Snapshot, limits: &QueueLimits) -> Arc<SyncCopy> {
        Arc::new(SyncCopy::new(revision, snapshot, KindSet::picked(&[]), limits).unwrap())
    }

    /// The client's end: every line it reads must be whole JSON, and [`EventStream`] checks
    /// `seq` and the chunks.
    pub(crate) struct Client {
        codec: LineCodec,
        stream: EventStream,
        pub(crate) lines: Vec<Value>,
        pub(crate) received: Vec<Received>,
    }

    impl Client {
        pub(crate) fn new() -> Self {
            Self {
                codec: LineCodec::default(),
                stream: EventStream::default(),
                lines: Vec::new(),
                received: Vec::new(),
            }
        }

        /// Takes at most `room` bytes from `queue`, as a socket that takes that much would,
        /// and reads them: how many it took.
        pub(crate) fn read(&mut self, queue: &mut SubscriberQueue, room: usize) -> usize {
            let mut taken = 0;
            while taken < room {
                let bytes = queue.next_write();
                if bytes.is_empty() {
                    break;
                }
                let n = bytes.len().min(room - taken);
                self.codec.push(&bytes[..n]);
                queue.wrote(n);
                taken += n;
            }
            while let Some(line) = self.codec.next_value::<Value>().expect("whole JSON lines") {
                assert!(line["seq"].is_u64(), "a line without seq: {line}");
                self.lines.push(line.clone());
                if let Some(received) = self.stream.push(line).expect("a well-formed stream") {
                    self.received.push(received);
                }
            }
            taken
        }

        pub(crate) fn read_all(&mut self, queue: &mut SubscriberQueue) {
            while self.read(queue, usize::MAX) > 0 {}
        }

        pub(crate) fn syncs(&self) -> Vec<&Snapshot> {
            self.received
                .iter()
                .filter_map(|r| match r {
                    Received::Sync { snapshot, .. } => Some(snapshot),
                    _ => None,
                })
                .collect()
        }

        pub(crate) fn lags(&self) -> Vec<u64> {
            self.received
                .iter()
                .filter_map(|r| match r {
                    Received::Lagged { lost, .. } => Some(*lost),
                    _ => None,
                })
                .collect()
        }

        pub(crate) fn events(&self) -> usize {
            self.received
                .iter()
                .filter(|r| matches!(r, Received::Event { .. }))
                .count()
        }
    }

    fn small() -> QueueLimits {
        QueueLimits {
            queued: 1000,
            line: 4096,
            chunk: 1024,
        }
    }

    fn synced(limits: QueueLimits) -> (SubscriberQueue, Client) {
        let mut queue = SubscriberQueue::new(limits);
        queue.start_sync(copy(1, &Snapshot::default(), &limits));
        let mut client = Client::new();
        client.read_all(&mut queue);
        (queue, client)
    }

    #[test]
    fn the_first_line_is_a_snapshot_at_seq_one_and_earlier_events_take_no_seq() {
        let mut queue = SubscriberQueue::new(small());
        assert!(queue.needs_resync());
        queue.push(&change(0));
        queue.push(&change(1));
        assert!(queue.next_write().is_empty());
        let snapshot = snapshot(2);
        queue.start_sync(copy(4711, &snapshot, &small()));
        assert!(!queue.needs_resync());
        queue.push(&change(2));
        let mut client = Client::new();
        client.read_all(&mut queue);
        let seqs: Vec<u64> = client
            .lines
            .iter()
            .map(|l| l["seq"].as_u64().unwrap())
            .collect();
        assert_eq!(seqs, [1, 2]);
        assert_eq!(client.lines[0]["event"], "sync");
        assert_eq!(client.lines[0]["revision"], 4711);
        assert_eq!(client.syncs(), [&snapshot]);
        assert_eq!(client.lags(), [0u64; 0]);
    }

    #[test]
    fn a_line_in_mid_send_is_finished_before_the_lag() {
        let (mut queue, mut client) = synced(small());
        for n in 0..3 {
            queue.push(&change(n));
        }
        // The socket takes half of the first event.
        let half = queue.next_write().len() / 2;
        assert_eq!(client.read(&mut queue, half), half);
        // The rest overflow: those not begun are dropped, the begun one is kept.
        for n in 3..20 {
            queue.push(&change(n));
        }
        assert!(queue.bytes() < small().queued);
        assert!(!queue.needs_resync(), "the line in mid-send goes first");
        client.read_all(&mut queue);
        assert_eq!(client.events(), 1, "the begun line arrived whole");
        assert!(queue.needs_resync());
        queue.start_sync(copy(9, &snapshot(1), &small()));
        client.read_all(&mut queue);
        // seq 1 sync, 2 the finished event, 3..=21 dropped (19), 22 lagged, 23 sync.
        let seqs: Vec<u64> = client
            .lines
            .iter()
            .map(|l| l["seq"].as_u64().unwrap())
            .collect();
        assert_eq!(seqs, [1, 2, 22, 23]);
        assert_eq!(client.lags(), [19]);
        assert_eq!(client.syncs().len(), 2);
    }

    #[test]
    fn an_overflow_with_no_line_in_mid_send_lags_at_once() {
        let (mut queue, mut client) = synced(small());
        for n in 0..20 {
            queue.push(&change(n));
        }
        assert!(queue.needs_resync());
        assert_eq!(queue.bytes(), 0);
        assert!(queue.next_write().is_empty());
        queue.start_sync(copy(2, &snapshot(1), &small()));
        client.read_all(&mut queue);
        assert_eq!(client.lags(), [20]);
    }

    #[test]
    fn events_while_it_waits_count_in_the_lag() {
        let (mut queue, mut client) = synced(small());
        for n in 0..20 {
            queue.push(&change(n));
        }
        for n in 20..25 {
            queue.push(&change(n));
        }
        queue.start_sync(copy(2, &snapshot(1), &small()));
        queue.push(&change(25));
        client.read_all(&mut queue);
        let seqs: Vec<u64> = client
            .lines
            .iter()
            .map(|l| l["seq"].as_u64().unwrap())
            .collect();
        assert_eq!(seqs, [1, 27, 28, 29]);
        assert_eq!(client.lags(), [25]);
        assert_eq!(client.events(), 1);
    }

    #[test]
    fn lags_in_a_row_each_tell_their_own_count() {
        let (mut queue, mut client) = synced(small());
        for round in 0..3u64 {
            for n in 0..(15 + round) {
                queue.push(&change(n));
            }
            client.read_all(&mut queue);
            assert!(queue.needs_resync());
            queue.start_sync(copy(round + 2, &snapshot(1), &small()));
            client.read_all(&mut queue);
        }
        assert_eq!(client.lags(), [15, 16, 17]);
        assert_eq!(client.syncs().len(), 4);
    }

    #[test]
    fn a_snapshot_over_the_line_goes_in_chunks_within_the_cap() {
        let limits = small();
        let snapshot = snapshot(40);
        let copy = copy(77, &snapshot, &limits);
        assert!(copy.len() > limits.line);
        assert!(copy.lines() > 1);
        let mut queue = SubscriberQueue::new(limits);
        queue.start_sync(copy.clone());
        let mut client = Client::new();
        // A byte at a time: chunk boundaries never depend on the socket.
        while client.read(&mut queue, 1) > 0 {}
        assert_eq!(client.lines.len(), copy.lines());
        for (index, line) in client.lines.iter().enumerate() {
            assert_eq!(line["event"], "sync_chunk");
            assert_eq!(line["revision"], 77);
            assert_eq!(line["index"], index);
            assert_eq!(line["last"], index + 1 == copy.lines());
            assert_eq!(line["seq"], index + 1);
            let bytes = serde_json::to_vec(line).unwrap().len() + 1;
            assert!(bytes <= limits.chunk, "a chunk line of {bytes} bytes");
        }
        assert_eq!(client.syncs(), [&snapshot]);
    }

    #[test]
    fn a_snapshot_that_fits_a_line_goes_in_one() {
        let limits = small();
        let snapshot = snapshot(3);
        let copy = copy(5, &snapshot, &limits);
        assert_eq!(copy.lines(), 1);
        let mut queue = SubscriberQueue::new(limits);
        queue.start_sync(copy);
        let mut client = Client::new();
        client.read_all(&mut queue);
        assert_eq!(client.lines.len(), 1);
        assert_eq!(client.lines[0]["event"], "sync");
        assert_eq!(client.syncs(), [&snapshot]);
    }

    #[test]
    fn an_empty_snapshot_is_one_line() {
        let mut queue = SubscriberQueue::new(small());
        queue.start_sync(copy(3, &Snapshot::default(), &small()));
        let mut client = Client::new();
        client.read_all(&mut queue);
        assert_eq!(
            client.lines,
            [serde_json::json!({"seq": 1, "event": "sync", "revision": 3})]
        );
    }

    #[test]
    fn chunks_are_made_as_the_socket_takes_them() {
        let limits = QueueLimits::default();
        let copy = copy(1, &snapshot(30_000), &limits);
        assert!(copy.len() > 2 << 20, "{} bytes", copy.len());
        let mut queue = SubscriberQueue::new(limits);
        queue.start_sync(copy);
        let mut client = Client::new();
        while client.read(&mut queue, 100 << 10) > 0 {
            assert!(
                queue.bytes() <= limits.chunk,
                "{} bytes held",
                queue.bytes()
            );
        }
        assert_eq!(client.syncs().len(), 1);
    }

    /// m6-plan 4.7's row of CP-M6-0: a snapshot of 1.5 MiB, a slow reader and changes that go
    /// on: the snapshot ends, and the subscriber goes live without lagging again.
    #[test]
    fn a_large_snapshot_with_a_slow_reader_and_ongoing_changes_ends() {
        let limits = QueueLimits::default();
        let snapshot = snapshot(14_500);
        let copy = copy(1, &snapshot, &limits);
        assert!(
            (3 << 19..2 << 20).contains(&copy.len()),
            "{} bytes",
            copy.len()
        );
        let mut queue = SubscriberQueue::new(limits);
        queue.start_sync(copy);
        let mut client = Client::new();
        for n in 0..2_000 {
            queue.push(&change(n));
            client.read(&mut queue, 8 << 10);
        }
        client.read_all(&mut queue);
        assert_eq!(client.syncs(), [&snapshot]);
        assert_eq!(client.lags(), [0u64; 0]);
        assert_eq!(client.events(), 2_000);
        assert!(!queue.needs_resync());
        assert_eq!(queue.bytes(), 0);
    }

    /// The events behind a snapshot overflow: the snapshot still ends whole, then a lag and a
    /// new snapshot; once the changes stop, the subscriber is live.
    #[test]
    fn an_overflow_behind_a_snapshot_lags_after_it_ends() {
        let limits = small();
        let first = snapshot(40);
        let mut queue = SubscriberQueue::new(limits);
        queue.start_sync(copy(1, &first, &limits));
        let mut client = Client::new();
        for n in 0..100 {
            queue.push(&change(n));
            client.read(&mut queue, 32);
        }
        assert!(!queue.needs_resync(), "the snapshot is not abandoned");
        client.read_all(&mut queue);
        assert_eq!(client.syncs(), [&first]);
        assert!(queue.needs_resync());
        let second = snapshot(41);
        queue.start_sync(copy(2, &second, &limits));
        client.read_all(&mut queue);
        assert_eq!(client.syncs(), [&first, &second]);
        assert_eq!(client.lags().len(), 1);
        assert_eq!(client.events() as u64 + client.lags()[0], 100);
        assert!(!queue.needs_resync());
        assert!(queue.next_write().is_empty());
    }

    /// Any mix of events, reads of any size and snapshots: every line whole JSON, `seq` up by
    /// one but at a `lagged` line, which tells the gap (the client's [`EventStream`] checks).
    #[test]
    fn seq_rises_by_one_but_at_a_lag_whatever_the_socket_takes() {
        for seed in 1..=20u64 {
            let limits = small();
            let mut queue = SubscriberQueue::new(limits);
            let mut client = Client::new();
            let mut rng = seed;
            let mut revision = 0;
            for _ in 0..3_000 {
                rng = rng
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let pick = rng >> 33;
                match pick % 4 {
                    0 | 1 => queue.push(&change(pick)),
                    2 => {
                        client.read(&mut queue, (pick % 300) as usize);
                    }
                    _ => {
                        if queue.needs_resync() {
                            revision += 1;
                            let toplevels = (pick % 50) as usize;
                            queue.start_sync(copy(revision, &snapshot(toplevels), &limits));
                        }
                    }
                }
            }
            client.read_all(&mut queue);
            assert!(!client.syncs().is_empty(), "seed {seed}");
        }
    }

    /// CP-M6-1 C2-02: what it holds is counted as the lines go out, `seq` included.
    #[test]
    fn it_holds_the_line_in_mid_send_and_the_queued_events() {
        let (mut queue, _) = synced(small());
        assert_eq!(queue.bytes(), 0);
        let one = change(0);
        // The snapshot was line 1: these are lines 2 and 3.
        let line = one.len() + "{\"seq\":2,".len();
        queue.push(&one);
        queue.push(&one);
        assert_eq!(queue.bytes(), 2 * line);
        assert_eq!(queue.next_write().len(), line);
        assert_eq!(queue.bytes(), 2 * line);
        assert!(queue.copy().is_none());
    }

    /// CP-M6-1 C2-02: the cap of the queued events is on their lines, `seq` included, not on
    /// their bodies alone.
    #[test]
    fn the_queue_cap_counts_whole_lines() {
        let one = change(0);
        let line = one.len() + "{\"seq\":2,".len();
        // Five bodies fit the cap; five lines do not, four do.
        let limits = QueueLimits {
            queued: 5 * one.len() + 20,
            ..small()
        };
        assert!(4 * line <= limits.queued && 5 * line > limits.queued);
        let (mut queue, mut client) = synced(limits);
        for _ in 0..4 {
            queue.push(&one);
        }
        assert!(!queue.needs_resync(), "four lines fit");
        queue.push(&one);
        assert!(queue.needs_resync(), "five lines do not");
        queue.start_sync(copy(2, &Snapshot::default(), &limits));
        client.read_all(&mut queue);
        assert_eq!(client.lags(), [5]);
    }

    #[test]
    fn a_kind_set_picks_the_fields_of_the_copy() {
        let limits = small();
        let snapshot = snapshot(1);
        let copy = SyncCopy::new(
            1,
            &snapshot,
            KindSet::picked(&[EventKind::Capture]),
            &limits,
        )
        .unwrap();
        let mut queue = SubscriberQueue::new(limits);
        queue.start_sync(Arc::new(copy));
        let mut client = Client::new();
        client.read_all(&mut queue);
        assert_eq!(
            client.syncs(),
            [&Snapshot {
                capture: snapshot.capture.clone(),
                ..Snapshot::default()
            }]
        );
    }

    #[test]
    #[should_panic(expected = "offered")]
    fn writing_more_than_offered_is_a_bug() {
        let (mut queue, _) = synced(small());
        queue.push(&change(0));
        let n = queue.next_write().len();
        queue.wrote(n + 1);
    }
}
