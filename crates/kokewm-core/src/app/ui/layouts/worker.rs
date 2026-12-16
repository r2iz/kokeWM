// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout worker as the app runs it (m7-plan C16-4): started at the start of the loop after
//! the first request found none, its copy of the text measures started from the main loop's
//! (`TextService::measure_copy`) and followed by every note of what the text worker's polls
//! learned, in order, before the jobs requested after them.
//!
//! | At a loop's start ([`WorkerRunner::follow`]) | |
//! |---|---|
//! | the notes since the last loop | sent to the worker in their order (none runs: dropped, a copy started later holds them) |
//! | a request found no worker | one starts, its copy of the measures as the main loop's are now |
//! | the worker's thread ended (a job panicked) | it starts anew, at most [`MAX_RESTARTS`] times in a session (then none runs: the trees it would build draw the emergency frame); either way what the windows waited for from it is gone ([`Followed::restarted`]); what the ended worker still held, and what the loop handed it after its end, is dropped on the worker started in its place (J-5738) |
//! | a result told that the copy missed a note (never in normal operation) | the copy starts anew from the main loop's measures, and the layouts are made again ([`Followed::remeasure`]) |
//!
//! The epoch of the last note or copy sent is the one the worker's later builds measure as
//! ([`LayoutRunner::measure_epoch`]); what the loop lets go (a result, its released revisions)
//! is dropped on the worker's thread.
//!
//! While the running worker's thread has ended (between its end and the next loop's start),
//! a request is refused (the loop asks again) and kept, with what the loop lets go, for the
//! worker started in its place; a release or a cancel has nothing to forget (the new worker
//! keeps nothing). Off the loop's thread are dropped all of it but what goes when no worker
//! starts in its place (past [`MAX_RESTARTS`], or one that cannot start: once a session) and
//! what a thread that ends between the check and the call leaves to the caller (`koke_ui`'s
//! rule).

use std::cell::{Cell, RefCell};

use koke_ui::{LayoutDone, LayoutJob, LayoutWorker, LayoutWorkerError};

use super::job::{BuiltRevision, RevisionJob};
use super::{EntityKey, LayoutRunner};
use crate::app::ui::text_cache::measure::{
    CopyNote, MeasureCopy, MeasureEpoch, MeasureNote, WorkerMeasures,
};

/// The most times an ended worker starts anew in a session (inferred).
pub(crate) const MAX_RESTARTS: u32 = 3;

/// The main loop's text measures, as the worker's copy follows them.
pub(crate) trait MeasureSource {
    /// What the polls learned since the last call, in their order.
    fn take_notes(&mut self) -> Vec<MeasureNote>;
    /// A copy of what they learned so far.
    fn copy(&self) -> MeasureCopy;
}

/// What a loop's start did to the worker.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Followed {
    /// The worker's thread had ended: one started anew (or none runs from now on), and the
    /// windows ask again for what they waited for from it.
    pub(crate) restarted: bool,
    /// The worker's copy of the measures started anew after a note it missed: the layouts
    /// are made again.
    pub(crate) remeasure: bool,
}

/// The layout worker of the jobs `J` (the table of [`self`](crate::app::ui::layouts::worker)).
pub(crate) struct WorkerRunner<J: LayoutJob<Held = WorkerMeasures, Note = CopyNote> = RevisionJob> {
    worker: Option<LayoutWorker<EntityKey, J>>,
    /// A request found no worker: one starts at the next loop's start.
    wanted: Cell<bool>,
    /// The ended workers started anew.
    restarts: u32,
    /// None runs from now on (one could not start, or ended past [`MAX_RESTARTS`]).
    stopped: bool,
    /// The restarts of the running worker's copy of the measures.
    copy_restarts: u32,
    /// A result of the running worker's copy, as restarted last, told it missed a note.
    missed: Cell<bool>,
    /// The epoch of the last note or copy the running worker was sent.
    sent: Option<MeasureEpoch>,
    /// What the loop handed the running worker after its thread ended: for the next one.
    orphans: RefCell<Vec<Box<dyn Send>>>,
}

impl<J: LayoutJob<Held = WorkerMeasures, Note = CopyNote>> Default for WorkerRunner<J> {
    fn default() -> Self {
        Self {
            worker: None,
            wanted: Cell::new(false),
            restarts: 0,
            stopped: false,
            copy_restarts: 0,
            missed: Cell::new(false),
            sent: None,
            orphans: RefCell::new(Vec::new()),
        }
    }
}

impl<J: LayoutJob<Held = WorkerMeasures, Note = CopyNote>> WorkerRunner<J> {
    /// A runner none of whose workers runs (as one that could not start).
    #[cfg(test)]
    pub(crate) fn stopped() -> Self {
        Self {
            stopped: true,
            ..Self::default()
        }
    }

    /// At a loop's start, before its requests: the worker started, or started anew, and sent
    /// the notes of `measures` (the table of [`self`](crate::app::ui::layouts::worker)).
    pub(crate) fn follow(&mut self, measures: &mut dyn MeasureSource) -> Followed {
        let notes = measures.take_notes();
        let mut followed = Followed::default();
        let mut left: Option<Box<dyn Send>> = None;
        if self.worker.as_ref().is_some_and(|w| !w.is_alive()) {
            let ended = self.worker.take().map(LayoutWorker::into_leftovers);
            let orphans = std::mem::take(&mut *self.orphans.borrow_mut());
            left = Some(Box::new((ended, orphans)));
            self.restarts += 1;
            followed.restarted = true;
            if self.restarts > MAX_RESTARTS {
                self.stopped = true;
                tracing::warn!(
                    restarts = MAX_RESTARTS,
                    "the layout worker ended again: large decorations draw the emergency frame"
                );
            } else {
                self.wanted.set(true);
                tracing::warn!(
                    restarts = self.restarts,
                    "the layout worker ended: it starts anew"
                );
            }
        }
        if self.worker.is_none() {
            if self.wanted.take() && !self.stopped {
                self.start(measures.copy());
                followed.restarted |= self.stopped;
            }
            if let (Some(left), Some(worker)) = (left, &self.worker) {
                // A worker that ended at once hands it back: here, as when none starts.
                drop(worker.discard(left));
            }
            return followed;
        }
        let Some(worker) = &self.worker else {
            return followed;
        };
        for note in notes {
            self.sent = Some(note.epoch());
            worker.note(CopyNote::Learned(note));
        }
        if self.missed.take() {
            tracing::warn!(
                "the layout worker's copy of the text measures missed a note: it starts anew"
            );
            self.copy_restarts += 1;
            let copy = measures.copy();
            self.sent = Some(copy.epoch());
            worker.note(CopyNote::Restart(copy));
            followed.remeasure = true;
        }
        followed
    }

    /// As if a result of the running worker's copy told it missed a note (L2-1: the drive's
    /// follow of it, which the copy's own miss reaches only through a lost note).
    #[cfg(test)]
    pub(crate) fn miss_a_note(&self) {
        self.missed.set(true);
    }

    fn start(&mut self, copy: MeasureCopy) {
        let epoch = copy.epoch();
        match LayoutWorker::spawn_holding(WorkerMeasures::new(copy)) {
            Ok(worker) => {
                self.worker = Some(worker);
                self.copy_restarts = 0;
                self.missed.set(false);
                self.sent = Some(epoch);
            }
            Err(e) => {
                self.stopped = true;
                tracing::warn!(%e, "cannot start the layout worker: large decorations draw the emergency frame");
            }
        }
    }

    /// The running worker.
    #[cfg(test)]
    pub(crate) fn worker(&self) -> Option<&LayoutWorker<EntityKey, J>> {
        self.worker.as_ref()
    }

    /// The running worker, if its thread has not ended.
    fn alive(&self) -> Option<&LayoutWorker<EntityKey, J>> {
        self.worker.as_ref().filter(|w| w.is_alive())
    }

    /// Drops `garbage` on the worker's thread; kept for the next worker while the running
    /// one's thread has ended; here while none runs.
    fn drop_off_loop(&self, garbage: Box<dyn Send>) {
        match (&self.worker, self.alive()) {
            (_, Some(worker)) => {
                // Its thread ended since the check (J-5820 (i)): for the next worker.
                if let Err(back) = worker.discard(garbage) {
                    self.orphans.borrow_mut().push(Box::new(back));
                }
            }
            (Some(_), None) => self.orphans.borrow_mut().push(garbage),
            (None, None) => drop(garbage),
        }
    }
}

impl<J> LayoutRunner for WorkerRunner<J>
where
    J: LayoutJob<Held = WorkerMeasures, Note = CopyNote, Done = BuiltRevision> + From<RevisionJob>,
{
    fn request(
        &self,
        key: EntityKey,
        request: u64,
        job: RevisionJob,
    ) -> Result<(), LayoutWorkerError> {
        match (&self.worker, self.alive()) {
            (_, Some(worker)) => worker.request(key, request, J::from(job)),
            // The loop asks again, of the worker started in its place.
            (Some(_), None) => {
                self.orphans.borrow_mut().push(Box::new(job));
                Err(LayoutWorkerError::Full)
            }
            // The loop asks again: the worker starts at its start.
            (None, None) => {
                self.wanted.set(true);
                Err(LayoutWorkerError::Full)
            }
        }
    }

    fn release(&self, key: &EntityKey) {
        if let Some(worker) = self.alive() {
            worker.release(key);
        }
    }

    fn cancel(&self, key: &EntityKey) {
        if let Some(worker) = self.alive() {
            worker.cancel(key);
        }
    }

    fn poll(&self) -> Vec<LayoutDone<EntityKey, BuiltRevision>> {
        let Some(worker) = &self.worker else {
            return Vec::new();
        };
        let done = worker.poll();
        if done
            .iter()
            .any(|d| d.result.missed == Some(self.copy_restarts))
        {
            self.missed.set(true);
        }
        done
    }

    fn discard(&self, done: LayoutDone<EntityKey, BuiltRevision>) {
        self.drop_off_loop(Box::new(done));
    }

    fn let_go(&self, garbage: Box<dyn Send>) {
        self.drop_off_loop(garbage);
    }

    fn measure_epoch(&self) -> Option<MeasureEpoch> {
        self.worker.as_ref().and(self.sent)
    }

    /// Whether a worker runs or will start (none: [`MAX_RESTARTS`] passed, or one could not
    /// start).
    fn running(&self) -> bool {
        !self.stopped
    }
}

#[cfg(test)]
mod tests;
