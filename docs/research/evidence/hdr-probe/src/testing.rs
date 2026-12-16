// SPDX-License-Identifier: GPL-3.0-or-later
//! Test doubles: the recorded card1 facts, a clock the fake device moves, a fake device
//! that records every call and answers as scripted, and a shared in-memory sink.
//!
//! The fake device and the sink are bounded: a probe loop that never ends makes its test
//! panic ("runaway") instead of growing them until the machine runs out of memory.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{self, Write};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::atomic::{AtomicRequest, CommitFlags, Errno, Object, Value};
use crate::facts::recorded::parse_drm_info;
use crate::facts::{KmsFacts, ModeFacts};
use crate::hdr_metadata::BLOB_SIZE;
use crate::kms::{Clock, CommitError, Kms, KmsError, Pumped};

/// The facts of the recorded dump (`fixtures/drm_info.json`, copied from
/// `target/tmp-stage4-plan/drm_info.json`: card1 while Wayfire was the DRM master).
pub(crate) fn recorded_card1() -> KmsFacts {
    parse_drm_info(include_str!("../fixtures/drm_info.json"), "/dev/dri/card1").expect("fixture")
}

/// More than any probe logs (a --commit run logs a few kilobytes).
const MAX_LOG_BYTES: usize = 16 << 20;

/// More calls than any probe makes (a --commit run makes about 320, most of them the
/// 50 ms waits of its 14 s of images).
const MAX_CALLS: usize = 100_000;

/// A `Write` whose bytes the test can read back.
#[derive(Clone, Default)]
pub(crate) struct SharedBuf {
    bytes: Rc<RefCell<Vec<u8>>>,
    flushes: Rc<Cell<usize>>,
}

impl SharedBuf {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes.borrow()).into_owned()
    }

    pub(crate) fn flushes(&self) -> usize {
        self.flushes.get()
    }
}

impl Write for SharedBuf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut bytes = self.bytes.borrow_mut();
        if bytes.len() + buf.len() <= MAX_LOG_BYTES {
            bytes.extend_from_slice(buf);
        } else if !std::thread::panicking() {
            panic!("runaway: the probe logged {MAX_LOG_BYTES} bytes without ending");
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes.set(self.flushes.get() + 1);
        Ok(())
    }
}

/// A clock that only moves when the fake device waits.
#[derive(Clone, Default)]
pub(crate) struct FakeClock(Rc<Cell<Duration>>);

impl FakeClock {
    pub(crate) fn advance(&self, by: Duration) {
        self.0.set(self.0.get() + by);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

/// A call the probe made on the fake device.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Call {
    ModeBlob(String),
    HdrBlob([u8; BLOB_SIZE]),
    Image(u8, u16, u16),
    Commit {
        request: AtomicRequest,
        flags: CommitFlags,
        result: Result<(), CommitError>,
    },
    Read(Object, u32),
    Pump(Duration),
    Release,
}

type Answer = Box<dyn FnMut(&AtomicRequest, CommitFlags) -> Result<(), Errno>>;

/// A display device that records what the probe does. Commits succeed unless `answer`
/// says otherwise; a committed request changes the property values `read` returns; a
/// NONBLOCK commit with PAGE_FLIP_EVENT flips `crtc` after `flip_delay` (never if None).
pub(crate) struct FakeKms {
    pub(crate) calls: Vec<Call>,
    pub(crate) clock: FakeClock,
    pub(crate) flip_delay: Option<Duration>,
    crtc: u32,
    answer: Answer,
    values: HashMap<(Object, u32), u64>,
    stuck: HashMap<(Object, u32), u64>,
    pending_flip: Option<Duration>,
    signal: Option<(Duration, usize, Arc<AtomicUsize>)>,
    pause_at: Option<Duration>,
    master_lost_from: Option<usize>,
    panic_on_commit: Option<usize>,
    fail_image: Option<u8>,
    fail_pump_at: Option<Duration>,
    commits: usize,
}

impl FakeKms {
    /// A device driving `crtc` whose properties start at `values`.
    pub(crate) fn new(crtc: u32, values: &[(Object, u32, u64)]) -> Self {
        Self {
            calls: Vec::new(),
            clock: FakeClock::default(),
            flip_delay: Some(Duration::from_millis(20)),
            crtc,
            answer: Box::new(|_, _| Ok(())),
            values: values.iter().map(|&(o, p, v)| ((o, p), v)).collect(),
            stuck: HashMap::new(),
            pending_flip: None,
            signal: None,
            pause_at: None,
            master_lost_from: None,
            panic_on_commit: None,
            fail_image: None,
            fail_pump_at: None,
            commits: 0,
        }
    }

    /// Answers commits with `answer` instead of success.
    pub(crate) fn answer(
        &mut self,
        answer: impl FnMut(&AtomicRequest, CommitFlags) -> Result<(), Errno> + 'static,
    ) {
        self.answer = Box::new(answer);
    }

    /// `read` returns `value` for the property whatever is committed.
    pub(crate) fn stick(&mut self, object: Object, property_id: u32, value: u64) {
        self.stuck.insert((object, property_id), value);
    }

    /// Stores `signal` into `flag` once the clock reaches `at`, as the signal handler would.
    pub(crate) fn signal_at(&mut self, at: Duration, signal: usize, flag: Arc<AtomicUsize>) {
        self.signal = Some((at, signal, flag));
    }

    /// The seat pauses the session once the clock reaches `at`: from then on the fd is not
    /// the DRM master, and the kernel refuses every commit with EACCES.
    pub(crate) fn pause_at(&mut self, at: Duration) {
        self.pause_at = Some(at);
    }

    /// From the `n`th commit (from 0) on, the fd is not the DRM master and the kernel refuses
    /// every commit with EACCES, while the seat has not told of a pause yet: logind drops the
    /// master before it notifies the session.
    pub(crate) fn drop_master_from(&mut self, n: usize) {
        self.master_lost_from = Some(n);
    }

    /// Waiting fails once the clock reaches `at`, as when the seat's connection breaks.
    pub(crate) fn fail_pump_at(&mut self, at: Duration) {
        self.fail_pump_at = Some(at);
    }

    /// Making test image `step` fails, as when the dumb buffer cannot be allocated.
    pub(crate) fn fail_image(&mut self, step: u8) {
        self.fail_image = Some(step);
    }

    /// The `n`th commit (from 0) panics.
    pub(crate) fn panic_on_commit(&mut self, n: usize) {
        self.panic_on_commit = Some(n);
    }

    /// The commits made, with their flags and results.
    pub(crate) fn commits(&self) -> Vec<(&AtomicRequest, CommitFlags, Result<(), CommitError>)> {
        self.calls
            .iter()
            .filter_map(|c| match c {
                Call::Commit {
                    request,
                    flags,
                    result,
                } => Some((request, *flags, *result)),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn value(&self, object: Object, property_id: u32) -> Option<u64> {
        self.values.get(&(object, property_id)).copied()
    }

    fn resolve(&self, value: Value) -> Result<u64, CommitError> {
        let made = |call: &Call| match (value, call) {
            (Value::ModeBlob, Call::ModeBlob(_)) | (Value::HdrBlob, Call::HdrBlob(_)) => true,
            (Value::Image(n), Call::Image(m, _, _)) => n == *m,
            _ => false,
        };
        match value {
            Value::Raw(v) => Ok(v),
            _ if !self.calls.iter().any(made) => Err(CommitError::Unresolved(value)),
            Value::ModeBlob => Ok(1000),
            Value::HdrBlob => Ok(1001),
            Value::Image(n) => Ok(2000 + u64::from(n)),
        }
    }

    fn commit_inner(
        &mut self,
        request: &AtomicRequest,
        flags: CommitFlags,
    ) -> Result<(), CommitError> {
        let resolved = request
            .writes()
            .iter()
            .map(|w| Ok(((w.object, w.property_id), self.resolve(w.value)?)))
            .collect::<Result<Vec<_>, CommitError>>()?;
        let master_lost = self.master_lost_from.is_some_and(|n| self.commits > n);
        if master_lost || self.pause_at.is_some_and(|at| self.clock.now() >= at) {
            return Err(CommitError::Rejected(Errno::EACCES));
        }
        (self.answer)(request, flags).map_err(CommitError::Rejected)?;
        if flags.contains(CommitFlags::TEST_ONLY) {
            return Ok(());
        }
        self.values.extend(resolved);
        if flags.contains(CommitFlags::NONBLOCK | CommitFlags::PAGE_FLIP_EVENT) {
            self.pending_flip = self.flip_delay.map(|d| self.clock.now() + d);
        }
        Ok(())
    }

    /// Records `call`, or panics once the probe has made `MAX_CALLS` of them. While a panic
    /// unwinds (the guard's restore), calls past the bound are only left out.
    fn record(&mut self, call: Call) {
        if self.calls.len() < MAX_CALLS {
            self.calls.push(call);
        } else if !std::thread::panicking() {
            panic!("runaway: the probe made {MAX_CALLS} calls on the fake device without ending");
        }
    }

    fn deliver_signal(&mut self) {
        if let Some((at, signal, flag)) = &self.signal
            && self.clock.now() >= *at
        {
            flag.store(*signal, Ordering::SeqCst);
        }
    }
}

impl Kms for FakeKms {
    fn create_mode_blob(&mut self, mode: &ModeFacts) -> Result<(), KmsError> {
        self.record(Call::ModeBlob(mode.to_string()));
        Ok(())
    }

    fn create_hdr_blob(&mut self, blob: &[u8; BLOB_SIZE]) -> Result<(), KmsError> {
        self.record(Call::HdrBlob(*blob));
        Ok(())
    }

    fn create_image(&mut self, step: u8, width: u16, height: u16) -> Result<(), KmsError> {
        self.record(Call::Image(step, width, height));
        if self.fail_image == Some(step) {
            return Err(KmsError {
                operation: "create a dumb buffer",
                source: io::Error::from_raw_os_error(12),
            });
        }
        Ok(())
    }

    fn commit(&mut self, request: &AtomicRequest, flags: CommitFlags) -> Result<(), CommitError> {
        let n = self.commits;
        self.commits += 1;
        if self.panic_on_commit.take_if(|p| *p == n).is_some() {
            panic!("the fake device panics on commit {n}");
        }
        let result = self.commit_inner(request, flags);
        self.record(Call::Commit {
            request: request.clone(),
            flags,
            result,
        });
        result
    }

    fn read(&mut self, object: Object, property_id: u32) -> Result<u64, KmsError> {
        self.record(Call::Read(object, property_id));
        let key = (object, property_id);
        self.stuck
            .get(&key)
            .or(self.values.get(&key))
            .copied()
            .ok_or_else(|| KmsError {
                operation: "read",
                source: io::Error::from_raw_os_error(2),
            })
    }

    fn pump(&mut self, timeout: Duration) -> Result<Pumped, KmsError> {
        self.record(Call::Pump(timeout));
        let now = self.clock.now();
        if self.fail_pump_at.is_some_and(|at| now >= at) {
            return Err(KmsError {
                operation: "dispatch the seat's events",
                source: io::Error::from_raw_os_error(104),
            });
        }
        let step = match self.pending_flip {
            Some(due) if due <= now + timeout => due.saturating_sub(now),
            _ => timeout,
        };
        self.clock.advance(step);
        self.deliver_signal();
        let now = self.clock.now();
        let flipped = match self.pending_flip {
            Some(due) if due <= now => {
                self.pending_flip = None;
                vec![self.crtc]
            }
            _ => Vec::new(),
        };
        let session_active = self.pause_at.is_none_or(|at| now < at);
        Ok(Pumped {
            flipped,
            session_active,
        })
    }

    fn release(&mut self) {
        self.record(Call::Release);
    }
}

mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "runaway")]
    fn a_probe_that_never_stops_calling_the_fake_fails_instead_of_eating_memory() {
        let mut kms = FakeKms::new(151, &[]);
        for _ in 0..200_000 {
            let _ = kms.pump(Duration::ZERO);
        }
    }

    #[test]
    #[should_panic(expected = "runaway")]
    fn a_log_that_never_stops_growing_fails_instead_of_eating_memory() {
        let mut buf = SharedBuf::default();
        let chunk = vec![b'x'; 1 << 20];
        for _ in 0..40 {
            buf.write_all(&chunk).unwrap();
        }
    }
}
