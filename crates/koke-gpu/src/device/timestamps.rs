// SPDX-License-Identifier: GPL-3.0-or-later
//! The timestamps of a device's submissions (m3-plan Z3): one query pool, holding a range of
//! queries for each submit slot. A submission resets its slot's range and writes a timestamp
//! when it begins and at each mark; once the timeline has passed its point, the device reads
//! them without waiting (they are available by then) and keeps the sections of the latest
//! submissions. The pool belongs to its device and is destroyed with it, so a device-loss
//! rebuild leaves none of the old generation (ADR-021).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use ash::vk;
use koke_resource::census::{Census, Tracked};
use koke_resource::retire::GpuPoint;

use crate::memory::census_keys;
use crate::timing::{self, Section, SubmissionTimes, TimestampClock};

/// The queries of one submission: its first timestamp and one per mark. M7's G5 marks each run
/// of a frame's user draws apart (up to 16 more marks with the common budget's 8 draws), on top
/// of a frame of many glass batches (a scene and a blur mark each); past the range, the plain
/// marks fold so that the reserved ones stay (CX15-3).
pub(crate) const QUERIES_PER_SUBMISSION: u32 = 64;
/// How many submissions' times the device keeps: a few frames of every output, read at their
/// vblank or frame done.
const KEPT: usize = 64;

/// The marks of one submission being recorded: its range and the tags marked so far.
#[derive(Debug)]
pub(crate) struct Marks {
    first: u32,
    tags: Vec<u16>,
    overflowed: bool,
    /// The queries kept for exact sections and the submission's end (CX15-3).
    reserved: u32,
    /// The tag of the latest mark skipped since the last one written: its work is in the
    /// section the next written mark ends.
    folded: Option<u16>,
}

/// A mark of a submission ([`Marks::claim`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// Ends a section; skipped while only the reserved queries are left, its work then joins
    /// the next section.
    Plain(u16),
    /// Ends an exact section, from the reserve.
    Exact(u16),
    /// Starts an exact section, from the reserve: ends the work of the plain marks skipped
    /// since the last written one, if any, as the latest of them.
    Settle,
    /// Ends the submission's work like [`Mark::Settle`], without the reserve.
    Finish,
}

impl Marks {
    /// The marks of a submission whose range starts at `first` (its first timestamp).
    pub(crate) fn new(first: u32) -> Self {
        Self {
            first,
            tags: Vec::new(),
            overflowed: false,
            reserved: 0,
            folded: None,
        }
    }

    /// Keeps `n` more queries for exact sections and the end.
    pub(crate) fn reserve(&mut self, n: u32) {
        self.reserved = self.reserved.saturating_add(n);
    }

    /// The query to write for `mark`, if it is written. A mark that does not fit the range
    /// leaves the submission's times unknown.
    pub(crate) fn claim(&mut self, mark: Mark) -> Option<u32> {
        match mark {
            Mark::Plain(tag) if self.left() > self.reserved => self.take(tag),
            Mark::Plain(tag) => {
                self.folded = Some(tag);
                None
            }
            Mark::Exact(tag) => {
                self.reserved = self.reserved.saturating_sub(1);
                self.take(tag)
            }
            Mark::Settle => {
                self.reserved = self.reserved.saturating_sub(1);
                self.take(self.folded?)
            }
            Mark::Finish => self.take(self.folded?),
        }
    }

    fn left(&self) -> u32 {
        let used = u32::try_from(self.tags.len()).unwrap_or(u32::MAX);
        (QUERIES_PER_SUBMISSION - 1).saturating_sub(used)
    }

    fn take(&mut self, tag: u16) -> Option<u32> {
        if self.left() == 0 {
            self.overflowed = true;
            return None;
        }
        self.tags.push(tag);
        self.folded = None;
        Some(self.first + u32::try_from(self.tags.len()).unwrap_or(u32::MAX))
    }
}

/// A submitted range whose timestamps are not read yet.
#[derive(Debug)]
struct Unread {
    point: GpuPoint,
    marks: Marks,
}

/// The query pool of a device and the times read from it.
pub(crate) struct Timestamps {
    pool: vk::QueryPool,
    clock: TimestampClock,
    /// The first query of each range no slot holds.
    free: RefCell<Vec<u32>>,
    unread: RefCell<Vec<Unread>>,
    /// The latest submissions' times, `None` for the ones that could not be read.
    kept: RefCell<VecDeque<(GpuPoint, Option<Vec<Section>>)>>,
    /// Set by the tests to act as a queue that writes no timestamps.
    stopped: Cell<bool>,
    _counted: Tracked,
}

impl Timestamps {
    /// The query pool for `slots` submit slots of `device`, counted in `census`.
    pub(crate) fn create(
        device: &ash::Device,
        clock: TimestampClock,
        slots: u32,
        census: &Census,
    ) -> Result<Self, vk::Result> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(slots * QUERIES_PER_SUBMISSION);
        // SAFETY: plain creation on a live device; the create info lives on this frame.
        let pool = unsafe { device.create_query_pool(&info, None) }?;
        Ok(Self {
            pool,
            clock,
            free: RefCell::new(
                (0..slots)
                    .rev()
                    .map(|i| i * QUERIES_PER_SUBMISSION)
                    .collect(),
            ),
            unread: RefCell::default(),
            kept: RefCell::default(),
            stopped: Cell::new(false),
            _counted: census.track(census_keys::QUERY_POOLS),
        })
    }

    /// Whether the submissions write timestamps.
    pub(crate) fn running(&self) -> bool {
        !self.stopped.get()
    }

    /// Makes the device act as one whose queue writes no timestamps, or not (tests only).
    #[cfg(feature = "testing")]
    pub(crate) fn set_running(&self, on: bool) {
        self.stopped.set(!on);
    }

    /// A range for a new submit slot, if one is free.
    pub(crate) fn take_range(&self) -> Option<u32> {
        self.free.borrow_mut().pop()
    }

    /// Gives back the range of a slot that was destroyed.
    pub(crate) fn free_range(&self, first: u32) {
        self.free.borrow_mut().push(first);
    }

    /// Resets the range `first` in `cb` and writes the submission's first timestamp; the
    /// marks of the submission that `cb` records. `None` while stopped.
    pub(crate) fn begin(
        &self,
        device: &ash::Device,
        cb: vk::CommandBuffer,
        first: u32,
    ) -> Option<Marks> {
        if self.stopped.get() {
            return None;
        }
        // SAFETY: `cb` is recording outside a render pass, the range lies in the pool, and
        // no submission in flight uses it: it belongs to the slot of `cb`, whose last
        // submission has completed and been read.
        unsafe { device.cmd_reset_query_pool(cb, self.pool, first, QUERIES_PER_SUBMISSION) };
        self.write(device, cb, first);
        Some(Marks::new(first))
    }

    /// Writes the timestamp of `mark` in `cb`, if it is written ([`Marks::claim`]), once all
    /// the work recorded before it is done.
    pub(crate) fn mark(
        &self,
        device: &ash::Device,
        cb: vk::CommandBuffer,
        marks: &mut Marks,
        mark: Mark,
    ) {
        if let Some(query) = marks.claim(mark) {
            self.write(device, cb, query);
        }
    }

    fn write(&self, device: &ash::Device, cb: vk::CommandBuffer, query: u32) {
        // SAFETY: `cb` is recording outside a render pass; the query was reset by this
        // command buffer and is written once.
        unsafe {
            device.cmd_write_timestamp2(
                cb,
                vk::PipelineStageFlags2::ALL_COMMANDS,
                self.pool,
                query,
            );
        }
    }

    /// The submission at `point` was accepted with `marks`.
    pub(crate) fn submitted(&self, point: GpuPoint, marks: Marks) {
        self.unread.borrow_mut().push(Unread { point, marks });
    }

    /// Reads the timestamps of the submissions at or before `completed`, without waiting.
    /// Called before their slots are reused.
    pub(crate) fn read_completed(&self, device: &ash::Device, completed: GpuPoint) {
        let done: Vec<Unread> = {
            let mut unread = self.unread.borrow_mut();
            let (done, pending) = std::mem::take(&mut *unread)
                .into_iter()
                .partition(|u| u.point <= completed);
            *unread = pending;
            done
        };
        for Unread { point, marks } in done {
            let sections = self.read(device, &marks);
            let mut kept = self.kept.borrow_mut();
            if kept.len() == KEPT {
                kept.pop_front();
            }
            kept.push_back((point, sections));
        }
    }

    fn read(&self, device: &ash::Device, marks: &Marks) -> Option<Vec<Section>> {
        if marks.overflowed || marks.tags.is_empty() {
            return None;
        }
        // A value and its availability per query.
        let mut data = vec![[0u64; 2]; marks.tags.len() + 1];
        // SAFETY: the queries lie in the pool and were written by a submission that has
        // completed; no WAIT flag, so the call does not block.
        let read = unsafe {
            device.get_query_pool_results(
                self.pool,
                marks.first,
                &mut data,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY,
            )
        };
        if let Err(e) = read {
            tracing::debug!("cannot read a submission's timestamps: {e}");
            return None;
        }
        if data.iter().any(|[_, available]| *available == 0) {
            return None;
        }
        let stamps: Vec<u64> = data.iter().map(|[value, _]| *value).collect();
        Some(timing::sections(&self.clock, &stamps, &marks.tags))
    }

    /// Forgets the timestamps not read yet (after a device loss, nothing more is read).
    pub(crate) fn forget_unread(&self) {
        self.unread.borrow_mut().clear();
    }

    /// The times of the submission at `point`, which has completed and been read; unknown if
    /// it marked nothing or is older than the kept ones.
    pub(crate) fn times(&self, point: GpuPoint) -> SubmissionTimes {
        match self.kept.borrow().iter().find(|(p, _)| *p == point) {
            Some((_, Some(sections))) => SubmissionTimes::Measured(sections.clone()),
            Some((_, None)) | None => SubmissionTimes::Unknown,
        }
    }

    /// Destroys the pool.
    ///
    /// # Safety
    /// The device is idle and the pool is not used again.
    pub(crate) unsafe fn destroy(&self, device: &ash::Device) {
        // SAFETY: the caller guarantees that no submission uses the pool.
        unsafe { device.destroy_query_pool(self.pool, None) };
    }
}

#[cfg(test)]
mod tests {
    use super::{Mark, Marks, QUERIES_PER_SUBMISSION};

    const USER: u16 = 100;

    /// CX15-3: once only the reserved queries are left, the plain marks fold into the next
    /// section, and the exact sections (each run of a frame's user draws) keep a mark before
    /// and after, and the submission one at its end (2 × 8 + 1 reserved): 8 exact sections,
    /// each after 12 plain marks, leave the submission measured with every exact section's
    /// mark, each section starting at a written mark.
    #[test]
    fn plain_marks_fold_so_that_exact_sections_keep_their_reserved_marks() {
        let mut marks = Marks::new(0);
        marks.reserve(17);
        for _ in 0..8 {
            for tag in 0..12 {
                marks.claim(Mark::Plain(tag));
            }
            marks.claim(Mark::Settle);
            assert_eq!(marks.folded, None, "the exact section starts at a mark");
            assert!(marks.claim(Mark::Exact(USER)).is_some());
        }
        for tag in 0..12 {
            marks.claim(Mark::Plain(tag));
        }
        marks.claim(Mark::Finish);
        assert!(!marks.overflowed);
        assert_eq!(marks.tags.iter().filter(|t| **t == USER).count(), 8);
        assert_eq!(marks.tags.len(), QUERIES_PER_SUBMISSION as usize - 1);
        assert_eq!(marks.folded, None, "the last section ends at a mark");
    }

    /// CP-M7-5 verify (J-7313 with CX15-3): a frame's submission as koke-render records it
    /// with user draws on layers: the queued fills' section, each layer's run after a plain
    /// Layer mark, live fills and the scene's runs, all among many glass marks. The 8 exact
    /// sections the common budget allows (each holds a draw it let through) keep their marks,
    /// each starting at a written one, and the submission stays measured.
    #[test]
    fn layer_runs_among_many_glass_marks_keep_their_exact_sections() {
        const LAYER: u16 = 50;
        let mut marks = Marks::new(0);
        marks.reserve(17);
        for tag in 0..4 {
            marks.claim(Mark::Plain(tag));
        }
        for section in 0..8 {
            for tag in 0..8 {
                marks.claim(Mark::Plain(tag));
            }
            if (1..4).contains(&section) {
                marks.claim(Mark::Plain(LAYER));
            }
            marks.claim(Mark::Settle);
            assert_eq!(marks.folded, None, "section {section} starts at a mark");
            assert!(
                marks.claim(Mark::Exact(USER)).is_some(),
                "section {section} ends at a mark"
            );
        }
        for tag in 0..4 {
            marks.claim(Mark::Plain(tag));
        }
        marks.claim(Mark::Finish);
        assert!(!marks.overflowed);
        assert_eq!(marks.tags.iter().filter(|t| **t == USER).count(), 8);
        assert_eq!(marks.folded, None);
    }

    /// Without a reserve a submission marks as before: 63 marks fit its range, and one past
    /// it leaves its times unknown.
    #[test]
    fn without_a_reserve_a_submission_past_its_range_has_unknown_times() {
        let mut marks = Marks::new(0);
        for tag in 0..63 {
            assert_eq!(marks.claim(Mark::Plain(tag)), Some(u32::from(tag) + 1));
        }
        marks.claim(Mark::Finish);
        assert!(!marks.overflowed);
        assert_eq!(marks.claim(Mark::Plain(63)), None);
        marks.claim(Mark::Finish);
        assert!(marks.overflowed);
    }
}
