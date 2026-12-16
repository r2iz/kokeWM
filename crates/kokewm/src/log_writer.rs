// SPDX-License-Identifier: GPL-3.0-or-later
//! Off-thread log writer for `kokewm`.
//!
//! Writing directly to `stderr` from the compositor's main loop stalls input and rendering
//! whenever `stderr` is backed by slow or failing storage (or a full pipe). This module
//! buffers formatted log records in a bounded in-memory queue and drains them on a dedicated
//! background thread (`kokewm-log`).
//!
//! The writer thread is started explicitly via [`LogWriter::start`] *after* `app::run` has
//! blocked the session signals (`Signals::new`) and raised `RLIMIT_NOFILE`, so no thread
//! exists during process-wide signal/limit setup. Any records logged before `start` stay in
//! the queue and are written once the thread starts (or on [`LogWriter::finish`]).
//!
//! The bound counts the records the thread has taken and not yet written with the queued
//! ones; the thread takes at most half of it at a time. When it is reached, a WARN or ERROR
//! record takes the place of the oldest queued records below WARN; any other record is
//! dropped and counted, and the thread writes how many once it catches up. A record longer
//! than half the byte bound is cut to that half as it is logged, ending in a marker that says
//! how many bytes were cut, so that one record being written leaves the other half free.
//!
//! [`LogWriter::finish`] waits a bounded time for what is queued and leaves the queue open:
//! threads that outlive it still log while the process lives. A panic writes the lines
//! logged before it ahead of its message ([`LogWriter::install_panic_flush`]), unless it
//! comes on a thread that holds one of the writer's locks.
//!
//! A [`Delivery::Direct`] writer instead writes each record on the thread that logs it, before
//! the event returns; a queued writer whose thread cannot start falls back to that.

use std::cell::Cell;
use std::collections::VecDeque;
use std::io;
use std::mem;
use std::ops::{Deref, DerefMut};
use std::panic;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use tracing::{Level, Metadata};
use tracing_subscriber::fmt::MakeWriter;

/// Maximum number of log records queued or being written before new records are dropped.
const MAX_QUEUED_RECORDS: usize = 4_096;
/// Maximum total bytes of log records queued or being written before new records are dropped.
const MAX_QUEUED_BYTES: usize = 2 * 1024 * 1024;
/// Maximum time [`LogWriter::finish`] and a panic wait for the writer thread to write the
/// queued logs, so a stalled `stderr` cannot hang compositor exit.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(1);

/// How log records reach the sink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    /// Queued, and written by the `kokewm-log` thread.
    Queued,
    /// Written by the thread that logs them, before the event returns.
    Direct,
}

type Sink = Box<dyn io::Write + Send>;

/// One formatted log record.
struct Record {
    bytes: Vec<u8>,
    /// A WARN or ERROR record: a full queue makes room for it.
    important: bool,
    /// Its place in the order of the queued records, from 1 (0 until it is queued).
    seq: u64,
}

/// Who writes the records.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WrittenBy {
    /// No one yet: they wait in the queue for the `kokewm-log` thread.
    NoOneYet,
    /// The `kokewm-log` thread, from the queue.
    Thread,
    /// The thread that logs each one, at once ([`Delivery::Direct`]): nothing is queued.
    Logger,
}

struct QueueState {
    records: VecDeque<Record>,
    queued_bytes: usize,
    /// The records the writer thread has taken from the queue and not yet written.
    in_flight_records: usize,
    in_flight_bytes: usize,
    dropped_records: u64,
    dropped_bytes: u64,
    written_by: WrittenBy,
    /// The `seq` of the newest record queued.
    last_queued: u64,
    /// The `seq` of the newest record written, or taken to be written on a caller's thread.
    last_written: u64,
    /// The callers waiting in [`Shared::wait_written`].
    flushing: usize,
}

impl QueueState {
    /// The records and bytes queued or being written.
    fn unwritten(&self) -> (usize, usize) {
        (
            self.records.len() + self.in_flight_records,
            self.queued_bytes + self.in_flight_bytes,
        )
    }

    fn count_dropped(&mut self, len: usize) {
        self.dropped_records = self.dropped_records.saturating_add(1);
        self.dropped_bytes = self.dropped_bytes.saturating_add(len as u64);
    }

    /// Moves the oldest queued records into `batch`, at most `max_records` of them and
    /// `max_bytes` bytes, one at least, and returns their bytes. Once it takes the last
    /// queued record it takes the drop count too, so the notice follows the records queued
    /// before the drops.
    fn take_into(&mut self, batch: &mut Batch, max_records: usize, max_bytes: usize) -> usize {
        let mut bytes = 0;
        while let Some(next) = self.records.front() {
            let len = next.bytes.len();
            if !batch.records.is_empty()
                && (batch.records.len() >= max_records || bytes + len > max_bytes)
            {
                break;
            }
            bytes += len;
            batch.records.extend(self.records.pop_front());
        }
        self.queued_bytes -= bytes;
        if self.records.is_empty() {
            batch.dropped_records = mem::take(&mut self.dropped_records);
            batch.dropped_bytes = mem::take(&mut self.dropped_bytes);
        }
        bytes
    }

    /// Takes every queued record, and the drop count, to be written on the calling thread.
    fn take_all(&mut self) -> Batch {
        let mut batch = Batch::default();
        self.take_into(&mut batch, usize::MAX, usize::MAX);
        self.last_written = self.last_queued;
        batch
    }
}

/// Records taken from the queue to be written, and the count of those dropped before them.
#[derive(Default)]
struct Batch {
    records: Vec<Record>,
    dropped_records: u64,
    dropped_bytes: u64,
}

impl Batch {
    /// Writes the records, then the drop notice, and empties the batch. Returns the `seq` of
    /// the last record written.
    fn write_to(&mut self, sink: &mut dyn io::Write) -> Option<u64> {
        let last = self.records.last().map(|record| record.seq);
        for record in self.records.drain(..) {
            let _ = sink.write_all(&record.bytes);
        }
        if self.dropped_records > 0 {
            let notice = drop_notice(
                mem::take(&mut self.dropped_records),
                mem::take(&mut self.dropped_bytes),
            );
            let _ = sink.write_all(notice.as_bytes());
        }
        let _ = sink.flush();
        last
    }
}

thread_local! {
    /// How many log writers' locks this thread holds.
    static LOCKS_HELD: Cell<usize> = const { Cell::new(0) };
}

/// Whether this thread holds a log writer's lock: a panic hook on it must not wait for one.
fn holds_a_log_lock() -> bool {
    LOCKS_HELD.with(|held| held.get() > 0)
}

/// A log writer's lock, held by this thread, which counts it in [`LOCKS_HELD`] from before it
/// is taken until it is let go, and over the waits on a `Condvar`.
struct Locked<'a, T> {
    guard: MutexGuard<'a, T>,
    _counted: Counted,
}

/// One count in [`LOCKS_HELD`], until dropped.
struct Counted;

impl Counted {
    fn new() -> Self {
        LOCKS_HELD.with(|held| held.set(held.get() + 1));
        Self
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        LOCKS_HELD.with(|held| held.set(held.get() - 1));
    }
}

impl<'a, T> Locked<'a, T> {
    /// Locks `mutex`, poisoned or not.
    fn new(mutex: &'a Mutex<T>) -> Self {
        let counted = Counted::new();
        Self {
            guard: mutex.lock().unwrap_or_else(PoisonError::into_inner),
            _counted: counted,
        }
    }

    /// Waits on `cond` while `waiting` holds, up to `timeout` (`None`: as long as it takes);
    /// the lock is let go meanwhile.
    fn wait_while(
        self,
        cond: &Condvar,
        timeout: Option<Duration>,
        waiting: impl FnMut(&mut T) -> bool,
    ) -> Self {
        let Self { guard, _counted } = self;
        let guard = match timeout {
            None => cond
                .wait_while(guard, waiting)
                .unwrap_or_else(PoisonError::into_inner),
            Some(timeout) => {
                cond.wait_timeout_while(guard, timeout, waiting)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
        };
        Self { guard, _counted }
    }
}

impl<T> Deref for Locked<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for Locked<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

struct Shared {
    state: Mutex<QueueState>,
    /// Wakes the writer thread when records come.
    notify: Condvar,
    /// Tells that a caller starts waiting for the writer thread, and, while one waits, that a
    /// batch was written.
    flushed: Condvar,
    /// The sink, until the writer thread takes it; a direct writer keeps it here.
    sink: Mutex<Option<Sink>>,
    max_records: usize,
    max_bytes: usize,
}

impl Shared {
    fn new(sink: Sink, delivery: Delivery, max_records: usize, max_bytes: usize) -> Self {
        Self {
            state: Mutex::new(QueueState {
                records: VecDeque::new(),
                queued_bytes: 0,
                in_flight_records: 0,
                in_flight_bytes: 0,
                dropped_records: 0,
                dropped_bytes: 0,
                written_by: match delivery {
                    Delivery::Queued => WrittenBy::NoOneYet,
                    Delivery::Direct => WrittenBy::Logger,
                },
                last_queued: 0,
                last_written: 0,
                flushing: 0,
            }),
            notify: Condvar::new(),
            flushed: Condvar::new(),
            sink: Mutex::new(Some(sink)),
            max_records,
            max_bytes,
        }
    }

    fn lock(&self) -> Locked<'_, QueueState> {
        Locked::new(&self.state)
    }

    fn lock_sink(&self) -> Locked<'_, Option<Sink>> {
        Locked::new(&self.sink)
    }

    /// The most bytes one record holds: half the byte bound, as a batch takes at most, so that
    /// a record being written leaves the other half to the records that come meanwhile.
    fn record_bytes(&self) -> usize {
        (self.max_bytes / 2).max(1)
    }

    /// Whether `len` more bytes in one more record fit with `records` and `bytes`.
    fn fits(&self, (records, bytes): (usize, usize), len: usize) -> bool {
        records < self.max_records && bytes.saturating_add(len) <= self.max_bytes
    }

    /// Enqueues `record` without ever blocking on I/O, or writes it at once when the
    /// writer is direct. If the queue is full, the record is dropped and counted so the
    /// writer thread can emit a drop notice once it catches up.
    fn push(&self, mut record: Record) {
        if record.bytes.is_empty() {
            return;
        }
        let wake = {
            let mut state = self.lock();
            if state.written_by == WrittenBy::Logger {
                drop(state);
                self.write_direct(&record.bytes);
                return;
            }
            let first_pending = state.records.is_empty() && state.dropped_records == 0;
            record.bytes.shrink_to_fit();
            let len = record.bytes.len();
            if self.make_room(&mut state, &record) {
                state.queued_bytes += len;
                state.last_queued += 1;
                record.seq = state.last_queued;
                state.records.push_back(record);
            } else {
                state.count_dropped(len);
            }
            first_pending
        };
        if wake {
            self.notify.notify_one();
        }
    }

    /// Whether `record` fits in the queue. For an important record, the oldest queued
    /// records below WARN are dropped first, as many as it needs, when dropping all of them
    /// would make it fit; the records being written stay.
    fn make_room(&self, state: &mut QueueState, record: &Record) -> bool {
        let len = record.bytes.len();
        if self.fits(state.unwritten(), len) {
            return true;
        }
        if !record.important {
            return false;
        }
        let (minor_records, minor_bytes) = state
            .records
            .iter()
            .filter(|queued| !queued.important)
            .fold((0, 0), |(n, bytes), queued| {
                (n + 1, bytes + queued.bytes.len())
            });
        let (records, bytes) = state.unwritten();
        if !self.fits((records - minor_records, bytes - minor_bytes), len) {
            return false;
        }
        while !self.fits(state.unwritten(), len) {
            let Some(oldest) = state.records.iter().position(|queued| !queued.important) else {
                return false;
            };
            if let Some(evicted) = state.records.remove(oldest) {
                state.queued_bytes -= evicted.bytes.len();
                state.count_dropped(evicted.bytes.len());
            }
        }
        true
    }

    fn write_direct(&self, bytes: &[u8]) {
        if let Some(sink) = self.lock_sink().as_mut() {
            let _ = sink.write_all(bytes);
            let _ = sink.flush();
        }
    }

    /// Makes the writer direct, after writing what is queued and then `notice`. The sink's
    /// lock is held over the switch, so a record logged meanwhile is written after them.
    fn go_direct(&self, notice: &str) {
        let mut sink = self.lock_sink();
        let mut queued = {
            let mut state = self.lock();
            state.written_by = WrittenBy::Logger;
            state.take_all()
        };
        if let Some(sink) = sink.as_mut() {
            queued.write_to(sink);
            let _ = sink.write_all(notice.as_bytes());
            let _ = sink.flush();
        }
    }

    /// Returns once the records queued so far are written: it waits up to `timeout` for the
    /// writer thread, or writes them on the calling thread while no thread was started.
    fn flush_pending(&self, timeout: Option<Duration>) {
        let written_by = self.lock().written_by;
        match written_by {
            WrittenBy::NoOneYet => self.write_queue_here(),
            WrittenBy::Thread => self.wait_written(timeout),
            WrittenBy::Logger => {}
        }
    }

    /// Writes what is queued, and the drop notice, on the calling thread, unless a writer
    /// thread has taken the sink. The sink's lock is held over it, so a thread started
    /// meanwhile writes after them.
    fn write_queue_here(&self) {
        let mut sink = self.lock_sink();
        if let Some(sink) = sink.as_mut() {
            let mut queued = self.lock().take_all();
            queued.write_to(sink);
        }
    }

    /// Waits up to `timeout` for the writer thread to write the records queued so far.
    fn wait_written(&self, timeout: Option<Duration>) {
        let mut state = self.lock();
        let target = state.last_queued;
        state.flushing += 1;
        self.flushed.notify_all();
        let mut state =
            state.wait_while(&self.flushed, timeout, |state| state.last_written < target);
        state.flushing -= 1;
    }
}

/// Ends `bytes`, the first bytes of a record `over` bytes longer, in a marker that says how
/// many bytes were cut, cutting more at a character boundary so that the whole fits in `max`
/// bytes. A record that fits stays as it is. A `max` too small for the marker leaves the
/// marker alone, longer.
fn cut_to(bytes: &mut Vec<u8>, over: usize, max: usize) {
    let len = bytes.len().saturating_add(over);
    if len <= max {
        return;
    }
    let marker = |cut: usize| format!(" [truncated {cut} bytes]\n");
    let mut keep = max.saturating_sub(marker(len).len()).min(bytes.len());
    while keep > 0 && keep < bytes.len() && (bytes[keep] & 0xc0) == 0x80 {
        keep -= 1;
    }
    let cut = len - keep;
    bytes.truncate(keep);
    bytes.extend_from_slice(marker(cut).as_bytes());
}

fn drop_notice(records: u64, bytes: u64) -> String {
    format!(
        "kokewm: log writer dropped {records} record(s) ({bytes} bytes) while the log queue was full\n"
    )
}

/// A `tracing_subscriber` `MakeWriter` that sends each formatted log record to the background
/// writer queue without blocking on `stderr`.
#[derive(Clone)]
pub(crate) struct AsyncLogMakeWriter {
    shared: Arc<Shared>,
}

impl AsyncLogMakeWriter {
    fn record(&self, important: bool) -> BufferedRecord {
        BufferedRecord {
            shared: Arc::clone(&self.shared),
            buf: Vec::new(),
            over: 0,
            important,
        }
    }
}

/// Buffers bytes for a single log event and enqueues them once the event finishes formatting.
/// It holds at most [`Shared::record_bytes`] of them.
pub(crate) struct BufferedRecord {
    shared: Arc<Shared>,
    buf: Vec<u8>,
    /// The bytes written past [`Shared::record_bytes`], which `buf` does not hold.
    over: usize,
    important: bool,
}

impl<'a> MakeWriter<'a> for AsyncLogMakeWriter {
    type Writer = BufferedRecord;

    fn make_writer(&'a self) -> Self::Writer {
        self.record(false)
    }

    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Self::Writer {
        self.record(*meta.level() <= Level::WARN)
    }
}

impl io::Write for BufferedRecord {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let room = self.shared.record_bytes().saturating_sub(self.buf.len());
        let (held, over) = buf.split_at(buf.len().min(room));
        self.buf.extend_from_slice(held);
        self.over = self.over.saturating_add(over.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for BufferedRecord {
    fn drop(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let mut bytes = mem::take(&mut self.buf);
        cut_to(&mut bytes, self.over, self.shared.record_bytes());
        self.shared.push(Record {
            bytes,
            important: self.important,
            seq: 0,
        });
    }
}

/// Lifecycle handle for the background log writer thread.
pub(crate) struct LogWriter {
    shared: Arc<Shared>,
    /// How long finishing and a panic wait for the writer thread; `None` waits until it is
    /// done.
    flush_timeout: Option<Duration>,
}

impl LogWriter {
    /// Creates a log writer targeting `stderr`. A queued one spawns no thread until
    /// [`LogWriter::start`] is called.
    pub(crate) fn stderr(delivery: Delivery) -> (AsyncLogMakeWriter, Self) {
        Self::with_limits(
            io::stderr(),
            delivery,
            MAX_QUEUED_RECORDS,
            MAX_QUEUED_BYTES,
            Some(FLUSH_TIMEOUT),
        )
    }

    fn with_limits(
        sink: impl io::Write + Send + 'static,
        delivery: Delivery,
        max_records: usize,
        max_bytes: usize,
        flush_timeout: Option<Duration>,
    ) -> (AsyncLogMakeWriter, Self) {
        let shared = Arc::new(Shared::new(
            Box::new(sink),
            delivery,
            max_records,
            max_bytes,
        ));
        let make_writer = AsyncLogMakeWriter {
            shared: Arc::clone(&shared),
        };
        let handle = Self {
            shared,
            flush_timeout,
        };
        (make_writer, handle)
    }

    /// Spawns the dedicated `kokewm-log` thread if it has not been started yet; a direct
    /// writer has none. If the thread cannot start, the writer writes what is queued and a
    /// notice, and turns direct.
    ///
    /// Must be called after `app::run` sets up `Signals` and `RLIMIT_NOFILE`.
    pub(crate) fn start(&mut self) {
        self.start_with(|body| {
            thread::Builder::new()
                .name("kokewm-log".into())
                .spawn(body)
                .map(drop)
        });
    }

    /// [`Self::start`], with the thread started by `spawn`.
    fn start_with(&mut self, spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>) {
        {
            let mut state = self.shared.lock();
            if state.written_by != WrittenBy::NoOneYet {
                return;
            }
            state.written_by = WrittenBy::Thread;
        }
        let shared = Arc::clone(&self.shared);
        if let Err(e) = spawn(Box::new(move || writer_loop(&shared))) {
            self.shared.go_direct(&format!(
                "kokewm: log writer thread could not start ({e}); logging synchronously\n"
            ));
        }
    }

    /// Returns once the records logged so far are written: it waits up to the flush timeout
    /// for the writer thread, or writes them on the calling thread while no thread was
    /// started.
    pub(crate) fn flush_pending(&self) {
        self.shared.flush_pending(self.flush_timeout);
    }

    /// Installs a panic hook that runs [`Self::flush_pending`], then the hook installed
    /// before, which writes the panic's message (the default one to fd 2 directly): the
    /// message follows the lines logged before the panic. On a thread that holds a lock of
    /// the writer, which the flush would wait for, the hook skips the flush: the message comes
    /// at once, and the lines are written later.
    pub(crate) fn install_panic_flush(&self) {
        let shared = Arc::downgrade(&self.shared);
        let timeout = self.flush_timeout;
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !holds_a_log_lock()
                && let Some(shared) = shared.upgrade()
            {
                shared.flush_pending(timeout);
            }
            previous(info);
        }));
    }

    /// Waits up to the flush timeout for the records logged so far to be written, starting
    /// the writer thread first if it was never started (e.g. when `app::run` failed before
    /// reaching `start`); dropping the handle does the same. The queue stays open: what
    /// threads still running log later is written while the process lives.
    ///
    /// The bound holds once the thread runs: if it cannot start here, what is queued is
    /// written on the calling thread, as long as the sink takes.
    pub(crate) fn finish(self) {
        drop(self);
    }

    /// Whether the queue's lock is free now: a test's sink asks it while it writes.
    #[cfg(test)]
    fn queue_lock_probe(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let shared = Arc::downgrade(&self.shared);
        move || {
            shared
                .upgrade()
                .is_none_or(|shared| shared.state.try_lock().is_ok())
        }
    }

    /// Panics on this thread with the queue's lock held, as a fault in the queue's
    /// bookkeeping would.
    #[cfg(test)]
    fn panic_holding_the_queue_lock(&self, message: &str) -> ! {
        let _state = self.shared.lock();
        panic!("{message}");
    }

    /// Blocks until a caller waits for the writer thread to write what is queued.
    #[cfg(test)]
    fn flush_wait_probe(&self) -> impl FnOnce() + Send + 'static {
        let shared = Arc::downgrade(&self.shared);
        move || {
            if let Some(shared) = shared.upgrade() {
                let state = shared.lock();
                drop(state.wait_while(&shared.flushed, None, |state| state.flushing == 0));
            }
        }
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        self.start();
        self.flush_pending();
    }
}

/// The `kokewm-log` thread: writes what is queued, a batch at a time, for as long as the
/// process lives.
fn writer_loop(shared: &Shared) {
    let Some(mut sink) = shared.lock_sink().take() else {
        return;
    };
    let mut batch = Batch::default();
    let mut written = None;
    loop {
        {
            let mut state = shared.lock();
            // The batch before is written.
            state.in_flight_records = 0;
            state.in_flight_bytes = 0;
            if let Some(seq) = written.take() {
                state.last_written = seq;
                if state.flushing > 0 {
                    shared.flushed.notify_all();
                }
            }
            let mut state = state.wait_while(&shared.notify, None, |state| {
                state.records.is_empty() && state.dropped_records == 0
            });
            // Half of each bound stays for the records that come meanwhile.
            let bytes = state.take_into(&mut batch, shared.max_records / 2, shared.max_bytes / 2);
            state.in_flight_records = batch.records.len();
            state.in_flight_bytes = bytes;
        }
        written = batch.write_to(&mut sink);
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
    use std::thread;
    use std::time::Duration;

    use tracing_subscriber::fmt;
    use tracing_subscriber::fmt::MakeWriter as _;
    use tracing_subscriber::layer::SubscriberExt as _;

    use super::{AsyncLogMakeWriter, Delivery, LogWriter};
    use crate::child_process::{is_child, run_child};

    /// What a sink was given.
    #[derive(Clone, Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Written {
        fn append(&self, bytes: &[u8]) {
            self.0.lock().unwrap().extend_from_slice(bytes);
        }

        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }

        fn lines(&self) -> Vec<String> {
            self.text().lines().map(str::to_owned).collect()
        }
    }

    /// A sink that keeps what it is given.
    struct Keep(Written);

    impl io::Write for Keep {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.append(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A gate the test opens.
    struct Gate {
        open: Mutex<bool>,
        cond: Condvar,
    }

    impl Gate {
        fn new() -> Self {
            Self {
                open: Mutex::new(false),
                cond: Condvar::new(),
            }
        }

        fn wait(&self) {
            let mut open = self.open.lock().unwrap();
            while !*open {
                open = self.cond.wait(open).unwrap();
            }
        }

        fn open(&self) {
            *self.open.lock().unwrap() = true;
            self.cond.notify_all();
        }
    }

    type Probe = Box<dyn Fn() -> bool + Send + Sync>;

    /// A sink whose writes wait for the gate, and tell `wrote` after each. Its first write
    /// tells `entered` whether the queue's lock was free then. A writer that held it over the
    /// write would block the test's logging, and so the opening of the gate: then no write
    /// waits for the gate, and the test fails instead of hanging.
    struct GatedSink {
        written: Written,
        gate: Arc<Gate>,
        entered: Option<mpsc::SyncSender<bool>>,
        queue_free: Arc<OnceLock<Probe>>,
        ungated: bool,
        wrote: mpsc::Sender<()>,
    }

    impl io::Write for GatedSink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if let Some(entered) = self.entered.take() {
                let free = self.queue_free.get().is_none_or(|probe| probe());
                self.ungated = !free;
                let _ = entered.send(free);
            }
            if !self.ungated {
                self.gate.wait();
            }
            self.written.append(buf);
            let _ = self.wrote.send(());
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A writer whose sink waits for the gate.
    struct Stalled {
        make_writer: AsyncLogMakeWriter,
        handle: LogWriter,
        gate: Arc<Gate>,
        written: Written,
        /// Whether the queue's lock was free when the sink's first write began.
        entered: mpsc::Receiver<bool>,
        /// One message per write done.
        wrote: mpsc::Receiver<()>,
    }

    /// A writer whose sink waits for the gate, not started yet.
    fn gated(max_records: usize, max_bytes: usize, flush_timeout: Option<Duration>) -> Stalled {
        let gate = Arc::new(Gate::new());
        let written = Written::default();
        let (entered_tx, entered) = mpsc::sync_channel(1);
        let (wrote_tx, wrote) = mpsc::channel();
        let queue_free = Arc::new(OnceLock::new());
        let sink = GatedSink {
            written: written.clone(),
            gate: Arc::clone(&gate),
            entered: Some(entered_tx),
            queue_free: Arc::clone(&queue_free),
            ungated: false,
            wrote: wrote_tx,
        };
        let (make_writer, handle) = LogWriter::with_limits(
            sink,
            Delivery::Queued,
            max_records,
            max_bytes,
            flush_timeout,
        );
        let _ = queue_free.set(Box::new(handle.queue_lock_probe()));
        Stalled {
            make_writer,
            handle,
            gate,
            written,
            entered,
            wrote,
        }
    }

    /// A started writer whose sink waits for the gate.
    fn stalled(max_records: usize, max_bytes: usize, flush_timeout: Option<Duration>) -> Stalled {
        let mut stalled = gated(max_records, max_bytes, flush_timeout);
        stalled.handle.start();
        stalled
    }

    /// A thread that opens `gate` once a caller of `handle` waits for the writer thread to
    /// write what is queued (`flush_pending`, the drop, finishing).
    fn open_once_a_flush_waits(handle: &LogWriter, gate: &Arc<Gate>) -> thread::JoinHandle<()> {
        let flush_waits = handle.flush_wait_probe();
        let gate = Arc::clone(gate);
        thread::spawn(move || {
            flush_waits();
            gate.open();
        })
    }

    /// A writer that keeps what it is given in `Written`, and waits for its thread to write
    /// what is queued when it finishes.
    fn keeping(
        delivery: Delivery,
        max_records: usize,
        max_bytes: usize,
    ) -> (AsyncLogMakeWriter, LogWriter, Written) {
        let written = Written::default();
        let (make_writer, handle) = LogWriter::with_limits(
            Keep(written.clone()),
            delivery,
            max_records,
            max_bytes,
            None,
        );
        (make_writer, handle, written)
    }

    /// Runs `f` with its events formatted to `make_writer` as the level and the message.
    fn logged<T>(make_writer: AsyncLogMakeWriter, f: impl FnOnce() -> T) -> T {
        let layer = fmt::layer()
            .with_writer(make_writer)
            .with_ansi(false)
            .without_time()
            .with_target(false);
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), f)
    }

    fn dropped(records: u64, bytes: u64) -> String {
        format!(
            "kokewm: log writer dropped {records} record(s) ({bytes} bytes) while the log queue was full"
        )
    }

    #[test]
    fn lines_arrive_in_the_order_they_were_logged() {
        let (make_writer, mut handle, written) = keeping(Delivery::Queued, 16, 4096);
        logged(make_writer, || {
            tracing::info!("one");
            tracing::warn!("two");
            assert_eq!(written.lines(), [""; 0], "no thread writes before start");
            handle.start();
            tracing::error!("three");
            tracing::info!("four");
        });
        handle.finish();

        assert_eq!(
            written.lines(),
            [" INFO one", " WARN two", "ERROR three", " INFO four"]
        );
    }

    #[test]
    fn a_never_started_writer_writes_its_lines_on_finish() {
        let (make_writer, handle, written) = keeping(Delivery::Queued, 16, 4096);
        logged(make_writer, || {
            tracing::error!("startup failed before threads");
        });
        handle.finish();

        assert_eq!(written.lines(), ["ERROR startup failed before threads"]);
    }

    /// Dropping the handle, as a panic's unwinding does, writes what is queued.
    #[test]
    fn dropping_a_never_started_handle_writes_what_is_queued() {
        let (make_writer, handle, written) = keeping(Delivery::Queued, 16, 4096);
        logged(make_writer, || tracing::info!("queued"));
        drop(handle);

        assert_eq!(written.lines(), [" INFO queued"]);
    }

    /// W7C-R4-10: the drop of a started handle returns once the queued lines are written.
    /// The gate opens only while the drop waits for the writer thread: a drop that did not
    /// wait would return with nothing written.
    #[test]
    fn dropping_a_started_handle_waits_for_the_queued_lines() {
        let Stalled {
            make_writer,
            handle,
            gate,
            written,
            entered,
            ..
        } = stalled(16, 4096, None);
        logged(make_writer, || {
            tracing::info!("first");
            assert!(
                entered.recv().unwrap(),
                "the queue's lock is free in a write"
            );
            tracing::info!("second");
        });
        let opener = open_once_a_flush_waits(&handle, &gate);
        drop(handle);
        let at_return = written.lines();
        gate.open();

        assert_eq!(at_return, [" INFO first", " INFO second"]);
        opener.join().expect("the gate opens");
    }

    /// The product's finish waits a bounded time: with the sink stalled it returns with the
    /// line unwritten, which the sink writes once it goes on.
    #[test]
    fn finish_returns_while_the_sink_stays_stalled() {
        let Stalled {
            make_writer,
            handle,
            gate,
            written,
            entered,
            wrote,
        } = stalled(16, 4096, Some(Duration::from_millis(50)));
        logged(make_writer, || {
            tracing::info!("stuck");
            assert!(
                entered.recv().unwrap(),
                "the queue's lock is free in a write"
            );
        });
        handle.finish();
        assert_eq!(
            written.lines(),
            [""; 0],
            "finish returned with the sink stalled"
        );

        gate.open();
        wrote.recv().expect("the sink goes on");
        assert_eq!(written.lines(), [" INFO stuck"]);
    }

    /// UB2C-4 (b): finishing leaves the queue open: a line that a thread still running logs
    /// afterwards is written.
    #[test]
    fn a_line_logged_after_finish_by_another_thread_is_written() {
        let Stalled {
            make_writer,
            handle,
            gate,
            written,
            wrote,
            ..
        } = stalled(16, 4096, None);
        gate.open();
        logged(make_writer.clone(), || tracing::info!("before"));
        handle.finish();
        thread::spawn(move || logged(make_writer, || tracing::info!("after")))
            .join()
            .expect("the thread logs");

        while written.lines().len() < 2 {
            wrote
                .recv()
                .expect("the writer thread writes the line logged after finish");
        }
        assert_eq!(written.lines(), [" INFO before", " INFO after"]);
    }

    /// UB2C-3: `flush_pending` returns once the lines logged before it are written (the panic
    /// hook then writes the panic's message after them). The gate opens only while it waits.
    #[test]
    fn flush_pending_returns_once_the_lines_logged_before_it_are_written() {
        let Stalled {
            make_writer,
            handle,
            gate,
            written,
            entered,
            ..
        } = stalled(16, 4096, None);
        logged(make_writer, || {
            tracing::info!("first");
            assert!(
                entered.recv().unwrap(),
                "the queue's lock is free in a write"
            );
            tracing::info!("second");
        });
        let opener = open_once_a_flush_waits(&handle, &gate);
        handle.flush_pending();
        let at_return = written.lines();
        gate.open();

        assert_eq!(at_return, [" INFO first", " INFO second"]);
        opener.join().expect("the gate opens");
    }

    /// UB2C-5: the lines the writer thread has taken and not yet written count in the
    /// record bound. While the first line is being written, three more fit in a bound of 4.
    #[test]
    fn queued_and_in_flight_lines_stay_within_the_record_bound() {
        let Stalled {
            make_writer,
            handle,
            gate,
            written,
            entered,
            ..
        } = stalled(4, 4096, None);
        logged(make_writer, || {
            tracing::info!("first");
            assert!(
                entered.recv().unwrap(),
                "the queue's lock is free in a write"
            );
            for i in 0..10 {
                tracing::info!("w{i}");
            }
        });
        gate.open();
        handle.finish();

        assert_eq!(
            written.lines(),
            [
                " INFO first",
                " INFO w0",
                " INFO w1",
                " INFO w2",
                dropped(7, 63).as_str()
            ]
        );
    }

    /// UB2C-5: the bytes being written count in the byte bound. " INFO first\n" is 12
    /// bytes and each " INFO wN\n" 9: three fit in 39 with the first.
    #[test]
    fn queued_and_in_flight_bytes_stay_within_the_byte_bound() {
        let Stalled {
            make_writer,
            handle,
            gate,
            written,
            entered,
            ..
        } = stalled(64, 39, None);
        logged(make_writer, || {
            tracing::info!("first");
            assert!(
                entered.recv().unwrap(),
                "the queue's lock is free in a write"
            );
            for i in 0..10 {
                tracing::info!("w{i}");
            }
        });
        gate.open();
        handle.finish();

        assert_eq!(
            written.lines(),
            [
                " INFO first",
                " INFO w0",
                " INFO w1",
                " INFO w2",
                dropped(7, 63).as_str()
            ]
        );
    }

    /// UB2C-5, W8 review m3: a line over half the byte bound is cut to that half, ending in a
    /// marker that says how many bytes were cut, instead of being dropped.
    #[test]
    fn a_line_over_the_byte_bound_arrives_cut_with_its_marker() {
        let (make_writer, handle, written) = keeping(Delivery::Queued, 16, 64);
        let long = "x".repeat(100);
        logged(make_writer, || tracing::info!("{long}"));
        handle.finish();

        let line = format!(" INFO {long}\n");
        let text = written.text();
        let (kept, marker) = text.split_once(" [truncated ").expect("a marker");
        assert!(line.starts_with(kept), "written:\n{text}");
        assert_eq!(marker, format!("{} bytes]\n", line.len() - kept.len()));
        assert!(text.len() <= 32, "written {} bytes:\n{text}", text.len());
    }

    /// W7C-R4-9, W8 review m3: a record holds at most half the byte bound of what is written
    /// to it, and counts the rest for its marker: a 3 MiB line is never held whole. Of its
    /// 3,145,728 bytes in a bound of 4096, the first 2021 arrive, then the 27 bytes of the
    /// marker.
    #[test]
    fn a_line_over_the_byte_bound_is_held_only_up_to_it() {
        let (make_writer, handle, written) = keeping(Delivery::Queued, 16, 4096);
        let mut record = make_writer.make_writer();
        io::Write::write_all(&mut record, &vec![b'x'; 3 * 1024 * 1024]).expect("a record takes it");
        assert!(record.buf.len() <= 2048, "{} bytes held", record.buf.len());
        drop(record);
        handle.finish();

        assert_eq!(
            written.text(),
            format!("{} [truncated 3143707 bytes]\n", "x".repeat(2021))
        );
    }

    /// W8 review m3: while a line cut to half the byte bound is being written, the other half
    /// stays for the lines that come meanwhile: a WARN line still fits. " INFO " and 100 x
    /// with its newline (107 bytes) arrive as their first 9 bytes and the 22 of the marker.
    #[test]
    fn a_warning_fits_while_a_line_cut_to_half_the_byte_bound_is_written() {
        let Stalled {
            make_writer,
            handle,
            gate,
            written,
            entered,
            ..
        } = stalled(16, 64, None);
        let long = "x".repeat(100);
        logged(make_writer, || {
            tracing::info!("{long}");
            assert!(
                entered.recv().unwrap(),
                "the queue's lock is free in a write"
            );
            tracing::warn!("w");
        });
        gate.open();
        handle.finish();

        let lines = written.lines();
        assert_eq!(
            lines.get(1).map(String::as_str),
            Some(" WARN w"),
            "the WARN line fits beside the long line being written: {lines:?}"
        );
        assert_eq!(lines, [" INFO xxx [truncated 98 bytes]", " WARN w"]);
    }

    /// Q-UB2 (b): on a full queue a WARN line takes the place of the oldest INFO line.
    #[test]
    fn a_warning_on_a_full_queue_replaces_the_oldest_info_line() {
        let (make_writer, handle, written) = keeping(Delivery::Queued, 3, 4096);
        logged(make_writer, || {
            tracing::info!("i1");
            tracing::info!("i2");
            tracing::info!("i3");
            tracing::warn!("w");
        });
        handle.finish();

        assert_eq!(
            written.lines(),
            [" INFO i2", " INFO i3", " WARN w", dropped(1, 9).as_str()]
        );
    }

    /// Q-UB2 (b): a WARN line takes the place of as many of the oldest INFO lines as the
    /// byte bound needs: " WARN w-needs-two\n" (18 bytes, half the bound) in a bound of 36
    /// full of 9-byte lines replaces two.
    #[test]
    fn a_warning_replaces_as_many_info_lines_as_the_byte_bound_needs() {
        let (make_writer, handle, written) = keeping(Delivery::Queued, 16, 36);
        logged(make_writer, || {
            for i in 1..=4 {
                tracing::info!("i{i}");
            }
            tracing::warn!("w-needs-two");
        });
        handle.finish();

        assert_eq!(
            written.lines(),
            [
                " INFO i3",
                " INFO i4",
                " WARN w-needs-two",
                dropped(2, 18).as_str()
            ]
        );
    }

    /// Q-UB2 (b): on a queue full of WARN and ERROR lines, a new line of any level is
    /// dropped and counted.
    #[test]
    fn a_full_queue_of_warnings_drops_new_lines() {
        let (make_writer, handle, written) = keeping(Delivery::Queued, 3, 4096);
        logged(make_writer, || {
            tracing::warn!("w1");
            tracing::error!("e2");
            tracing::warn!("w3");
            tracing::info!("i4");
            tracing::error!("e5");
        });
        handle.finish();

        assert_eq!(
            written.lines(),
            [" WARN w1", "ERROR e2", " WARN w3", dropped(2, 18).as_str()]
        );
    }

    /// Q-UB2 (b), UB2C-5: a WARN line never takes the place of the line being written.
    #[test]
    fn a_warning_never_replaces_the_line_being_written() {
        let Stalled {
            make_writer,
            handle,
            gate,
            written,
            entered,
            ..
        } = stalled(2, 4096, None);
        logged(make_writer, || {
            tracing::info!("first");
            assert!(
                entered.recv().unwrap(),
                "the queue's lock is free in a write"
            );
            tracing::info!("queued");
            tracing::warn!("w");
        });
        gate.open();
        handle.finish();

        assert_eq!(
            written.lines(),
            [" INFO first", " WARN w", dropped(1, 13).as_str()]
        );
    }

    /// J-11438 (d): the writer thread takes at most half of the bound at a time, so while a
    /// batch is stalled a WARN line still takes the place of a queued INFO line. The four
    /// lines that fill a bound of 4 before the start go two at a time: i3 makes room.
    #[test]
    fn a_warning_takes_the_place_of_a_queued_line_while_a_batch_is_stalled() {
        let Stalled {
            make_writer,
            mut handle,
            gate,
            written,
            entered,
            ..
        } = gated(4, 4096, None);
        logged(make_writer, || {
            for i in 1..=4 {
                tracing::info!("i{i}");
            }
            handle.start();
            assert!(
                entered.recv().unwrap(),
                "the queue's lock is free in a write"
            );
            tracing::warn!("w");
        });
        gate.open();
        handle.finish();

        assert_eq!(
            written.lines(),
            [
                " INFO i1",
                " INFO i2",
                " INFO i4",
                " WARN w",
                dropped(1, 9).as_str()
            ]
        );
    }

    /// UB2C-1: a direct writer writes each line before the event returns, and starts no
    /// thread.
    #[test]
    fn a_direct_writer_writes_each_line_before_the_event_returns() {
        let (make_writer, mut handle, written) = keeping(Delivery::Direct, 16, 4096);
        logged(make_writer, || {
            tracing::info!("first");
            assert_eq!(written.lines(), [" INFO first"]);
            handle.start_with(|_| panic!("a direct writer starts no thread"));
            tracing::warn!("second");
            assert_eq!(written.lines(), [" INFO first", " WARN second"]);
        });
        handle.finish();

        assert_eq!(written.lines(), [" INFO first", " WARN second"]);
    }

    /// UB2C-7: when the writer thread cannot start, the lines logged before are written, then
    /// a notice, and the lines logged after go straight to the sink.
    #[test]
    fn a_writer_whose_thread_cannot_start_writes_directly() {
        let (make_writer, mut handle, written) = keeping(Delivery::Queued, 16, 4096);
        let refused = io::Error::from(nix::errno::Errno::EAGAIN);
        let notice =
            format!("kokewm: log writer thread could not start ({refused}); logging synchronously");
        logged(make_writer, || {
            tracing::info!("before");
            handle.start_with(|_| Err(refused));
            tracing::info!("after");
            assert_eq!(
                written.lines(),
                [" INFO before", notice.as_str(), " INFO after"]
            );
        });
        handle.finish();

        assert_eq!(
            written.lines(),
            [" INFO before", notice.as_str(), " INFO after"]
        );
    }

    /// UB2C-8, UB2C-3: a panic on the thread that logged (the child's test thread) writes the
    /// lines still queued before its message, through the hook `install_panic_flush`
    /// installs over the default one; the child exits with 101, libtest's code for a failed
    /// test. The child runs without libtest's capture, so the default hook writes the message
    /// to fd 2 as in the product.
    #[test]
    fn a_panic_after_logged_lines_exits_101_with_the_lines_written() {
        let test = "a_panic_after_logged_lines_exits_101_with_the_lines_written";
        if is_child(module_path!(), test) {
            let (make_writer, handle) =
                LogWriter::with_limits(io::stderr(), Delivery::Queued, 16, 4096, None);
            handle.install_panic_flush();
            logged(make_writer, || {
                tracing::info!("first");
                tracing::warn!("second");
            });
            panic!("the child panics with its lines queued");
        }

        let ended = run_child(module_path!(), test, |_| {});

        assert_eq!(ended.code, Some(101), "{ended}");
        assert!(ended.stdout.contains(" 1 failed;"), "{ended}");
        let message = ended
            .stderr
            .strip_prefix(" INFO first\n WARN second\n")
            .unwrap_or_else(|| panic!("the lines come before the panic's message: {ended}"));
        assert!(
            message.contains("the child panics with its lines queued")
                && !message.contains(" INFO first"),
            "{ended}"
        );
    }

    /// A sink that panics when it is written to.
    struct PanickingSink;

    impl io::Write for PanickingSink {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            panic!("the sink cannot write");
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// J-12081 (i): a panic on a thread that holds the sink's lock (a sink that panics as the
    /// lines queued before any writer thread are written on the calling thread) ends the
    /// process with its message and 101: the hook does not wait for the lock its own thread
    /// holds.
    #[test]
    fn a_panic_with_the_sink_locked_ends_the_process_with_its_message() {
        let test = "a_panic_with_the_sink_locked_ends_the_process_with_its_message";
        if is_child(module_path!(), test) {
            let (make_writer, handle) =
                LogWriter::with_limits(PanickingSink, Delivery::Queued, 16, 4096, None);
            handle.install_panic_flush();
            logged(make_writer, || tracing::info!("first"));
            handle.flush_pending();
        }

        let ended = run_child(module_path!(), test, |_| {});

        assert_eq!(ended.code, Some(101), "{ended}");
        assert!(ended.stdout.contains(" 1 failed;"), "{ended}");
        assert!(ended.stderr.contains("the sink cannot write"), "{ended}");
    }

    /// J-12081 (ii): a panic on a thread that holds the queue's lock ends the process with its
    /// message and 101; the line queued before it is still written as the panic unwinds (the
    /// handle's drop), after the message.
    #[test]
    fn a_panic_with_the_queue_locked_ends_the_process_with_its_message() {
        let test = "a_panic_with_the_queue_locked_ends_the_process_with_its_message";
        if is_child(module_path!(), test) {
            let (make_writer, handle) =
                LogWriter::with_limits(io::stderr(), Delivery::Queued, 16, 4096, None);
            handle.install_panic_flush();
            logged(make_writer, || tracing::info!("first"));
            handle.panic_holding_the_queue_lock("the queue's bookkeeping failed");
        }

        let ended = run_child(module_path!(), test, |_| {});

        assert_eq!(ended.code, Some(101), "{ended}");
        assert!(ended.stdout.contains(" 1 failed;"), "{ended}");
        let after = ended
            .stderr
            .split_once("the queue's bookkeeping failed")
            .map(|(_, after)| after)
            .unwrap_or_else(|| panic!("the panic's message: {ended}"));
        assert!(
            after.lines().any(|line| line == " INFO first"),
            "the line follows the message: {ended}"
        );
    }
}
