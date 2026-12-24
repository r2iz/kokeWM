// SPDX-License-Identifier: GPL-3.0-or-later
//! Batches of window operations that wait for new window sizes (m2-plan 3.14; Wayfire's
//! transactions): a batch that changes the size of some windows (a maximize, a place with
//! a new size, a decoration switched on or off) holds its operations (the new positions
//! and the stacking) until each of those windows has committed the configure that asked
//! for its new size, or until [`TIMEOUT`] passed. The app then applies them in the dispatch
//! of that commit, so that a window's new position and its new size show in the same frame.
//! A batch that changes no size is not held here: the app applies it at once. What only counts
//! once a window took its size, however late, waits for its commit without a deadline
//! ([`Transactions::hold_until`]).
//!
//! Configures are named by their serial `S`, which only needs an order: a commit that acked
//! a newer configure also took the older one's place. What a batch holds, `O`, is the app's
//! (its window operations, and what goes with them).

use std::time::Duration;

use koke_time::MonoTime;

use super::WindowId;

/// The longest a batch waits for its windows (Wayfire's `transaction_timeout`).
pub(crate) const TIMEOUT: Duration = Duration::from_millis(100);

/// The batches that wait, oldest first.
#[derive(Debug)]
pub(crate) struct Transactions<S, O> {
    batches: Vec<Batch<S, O>>,
}

#[derive(Debug)]
struct Batch<S, O> {
    ops: Vec<O>,
    /// The windows not ready yet, each with the serial of the configure it is to commit.
    waiting: Vec<(WindowId, S)>,
    /// `None`: it waits as long as it takes ([`Transactions::hold_until`]).
    deadline: Option<MonoTime>,
}

impl<S, O> Default for Transactions<S, O> {
    fn default() -> Self {
        Self {
            batches: Vec::new(),
        }
    }
}

impl<S: PartialOrd + Copy, O> Transactions<S, O> {
    /// Holds `ops` until each window of `waiting` has committed its configure (or a newer
    /// one), or until [`TIMEOUT`] after `now`. A window named twice waits for its newer
    /// configure. With nothing to wait for, returns `ops` to apply now; else nothing.
    pub(crate) fn begin(
        &mut self,
        ops: Vec<O>,
        waiting: Vec<(WindowId, S)>,
        now: MonoTime,
    ) -> Vec<O> {
        if waiting.is_empty() {
            return ops;
        }
        let mut newest: Vec<(WindowId, S)> = Vec::with_capacity(waiting.len());
        for (id, serial) in waiting {
            match newest.iter_mut().find(|(w, _)| *w == id) {
                Some((_, s)) if serial > *s => *s = serial,
                Some(_) => {}
                None => newest.push((id, serial)),
            }
        }
        self.batches.push(Batch {
            ops,
            waiting: newest,
            deadline: Some(now.checked_add(TIMEOUT).unwrap_or(now)),
        });
        Vec::new()
    }

    /// Holds `op` until window `id` has committed the configure of `serial` (or a newer one),
    /// however long that takes, or until the window goes ([`Self::forget`]).
    pub(crate) fn hold_until(&mut self, op: O, id: WindowId, serial: S) {
        self.batches.push(Batch {
            ops: vec![op],
            waiting: vec![(id, serial)],
            deadline: None,
        });
    }

    /// Window `id` committed, having acked the configure `acked` (`None`: none since it
    /// unmapped). Returns the operations of the batches that no longer wait, oldest first.
    pub(crate) fn committed(&mut self, id: WindowId, acked: Option<S>) -> Vec<O> {
        let Some(acked) = acked else {
            return Vec::new();
        };
        self.take_ready(|w, serial| w == id && acked >= serial)
    }

    /// Window `id` went: no batch waits for it. Returns the operations of the batches that
    /// no longer wait, oldest first.
    pub(crate) fn forget(&mut self, id: WindowId) -> Vec<O> {
        self.take_ready(|w, _| w == id)
    }

    /// Returns the operations of the batches whose deadline is `now` or passed, oldest
    /// first.
    pub(crate) fn due(&mut self, now: MonoTime) -> Vec<O> {
        for batch in &mut self.batches {
            if batch.deadline.is_some_and(|deadline| deadline <= now) {
                batch.waiting.clear();
            }
        }
        self.take_ready(|_, _| false)
    }

    /// Whether a batch still waits for window `id`: until it applies, the operations it
    /// holds for that window may still come after one applied now.
    pub(crate) fn waits_for(&self, id: WindowId) -> bool {
        self.batches
            .iter()
            .any(|batch| batch.waiting.iter().any(|&(w, _)| w == id))
    }

    /// Puts what `change` makes of each held operation in its place, and drops those it makes
    /// nothing of: each batch still waits as it did and applies what it then holds. One without a
    /// deadline that holds nothing any more ends.
    pub(crate) fn rework(&mut self, mut change: impl FnMut(O) -> Option<O>) {
        for batch in &mut self.batches {
            batch.ops = std::mem::take(&mut batch.ops)
                .into_iter()
                .filter_map(&mut change)
                .collect();
        }
        self.batches
            .retain(|batch| batch.deadline.is_some() || !batch.ops.is_empty());
    }

    /// Holds `op` in the newest batch that holds an operation `with` picks, to apply with it
    /// and after what it holds. Returns `op` if no batch holds one.
    pub(crate) fn hold_with(&mut self, with: impl Fn(&O) -> bool, op: O) -> Option<O> {
        match self
            .batches
            .iter_mut()
            .rev()
            .find(|batch| batch.ops.iter().any(&with))
        {
            Some(batch) => {
                batch.ops.push(op);
                None
            }
            None => Some(op),
        }
    }

    /// Every operation the batches hold, the oldest batch's first.
    pub(crate) fn held(&self) -> impl Iterator<Item = &O> {
        self.batches.iter().flat_map(|batch| batch.ops.iter())
    }

    /// The earliest deadline of a waiting batch.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.batches.iter().filter_map(|batch| batch.deadline).min()
    }

    /// Stops waiting for the windows `done` says are ready, and takes the operations of
    /// the batches left waiting for none, oldest first.
    fn take_ready(&mut self, done: impl Fn(WindowId, S) -> bool) -> Vec<O> {
        let mut ready = Vec::new();
        self.batches.retain_mut(|batch| {
            batch.waiting.retain(|&(w, serial)| !done(w, serial));
            if batch.waiting.is_empty() {
                ready.append(&mut batch.ops);
                false
            } else {
                true
            }
        });
        ready
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_geom::{GlobalLogical, Point, Rect, Size};
    use koke_time::MonoTime;

    use super::{TIMEOUT, Transactions};
    use crate::wm::ops::WmOp;
    use crate::wm::{WindowId, WindowRegistry};

    fn windows(n: usize) -> Vec<WindowId> {
        let mut registry = WindowRegistry::new();
        (0..n).map(|_| registry.insert(())).collect()
    }

    fn place(id: WindowId, x: f64) -> WmOp {
        let rect: Rect<f64, GlobalLogical> = Rect::new(
            Point::new(x, 0.0),
            Size::new(10.0, 10.0).expect("a valid size"),
        )
        .expect("a valid rect");
        WmOp::Place(id, rect)
    }

    fn at_ms(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    #[test]
    fn a_batch_waits_until_each_window_committed_its_configure() {
        let [a, b] = windows(2)[..] else {
            unreachable!()
        };
        let mut txns = Transactions::default();
        let ops = vec![place(a, 1.0), WmOp::Raise(b), place(b, 2.0)];
        assert_eq!(txns.begin(ops.clone(), vec![(a, 5), (b, 7)], at_ms(0)), []);

        assert_eq!(txns.committed(a, Some(5)), [], "b is not ready");
        assert_eq!(txns.committed(b, Some(6)), [], "an older configure");
        assert_eq!(txns.committed(b, None), [], "no configure acked");
        assert_eq!(txns.committed(b, Some(7)), ops);
        assert_eq!(txns.deadline(), None, "nothing waits any more");
        assert_eq!(txns.committed(b, Some(8)), [], "applied once");
    }

    #[test]
    fn a_newer_configure_than_the_awaited_one_counts() {
        let [a] = windows(1)[..] else { unreachable!() };
        let mut txns = Transactions::default();
        txns.begin(vec![place(a, 1.0)], vec![(a, 5)], at_ms(0));

        assert_eq!(txns.committed(a, Some(9)), [place(a, 1.0)]);
    }

    #[test]
    fn a_batch_applies_once_its_deadline_passed() {
        let [a] = windows(1)[..] else { unreachable!() };
        let mut txns = Transactions::default();
        txns.begin(vec![place(a, 1.0)], vec![(a, 5)], at_ms(10));

        assert_eq!(txns.deadline(), at_ms(10).checked_add(TIMEOUT));
        assert_eq!(txns.due(at_ms(109)), []);
        assert_eq!(txns.due(at_ms(110)), [place(a, 1.0)]);
        assert_eq!(txns.deadline(), None);
        assert_eq!(txns.committed(a, Some(5)), [], "applied once");
    }

    #[test]
    fn nothing_to_wait_for_applies_at_once() {
        let [a] = windows(1)[..] else { unreachable!() };
        let mut txns = Transactions::<u32, WmOp>::default();

        assert_eq!(
            txns.begin(vec![WmOp::Raise(a)], Vec::new(), at_ms(0)),
            [WmOp::Raise(a)]
        );
        assert_eq!(txns.deadline(), None);
    }

    #[test]
    fn batches_that_are_ready_together_apply_oldest_first() {
        let [a, b] = windows(2)[..] else {
            unreachable!()
        };
        let mut txns = Transactions::default();
        txns.begin(vec![place(a, 1.0)], vec![(a, 5)], at_ms(0));
        txns.begin(vec![place(b, 2.0)], vec![(b, 3)], at_ms(1));
        txns.begin(vec![place(a, 3.0)], vec![(a, 6)], at_ms(2));

        assert_eq!(txns.committed(b, Some(3)), [place(b, 2.0)]);
        assert_eq!(
            txns.committed(a, Some(6)),
            [place(a, 1.0), place(a, 3.0)],
            "both of a's batches, in order"
        );
    }

    #[test]
    fn the_deadline_is_the_earliest_and_due_batches_apply_in_order() {
        let [a, b] = windows(2)[..] else {
            unreachable!()
        };
        let mut txns = Transactions::default();
        txns.begin(vec![place(a, 1.0)], vec![(a, 5)], at_ms(0));
        txns.begin(vec![place(b, 2.0)], vec![(b, 5)], at_ms(50));

        assert_eq!(txns.deadline(), Some(at_ms(100)));
        assert_eq!(txns.due(at_ms(100)), [place(a, 1.0)]);
        assert_eq!(txns.deadline(), Some(at_ms(150)));
        assert_eq!(txns.due(at_ms(500)), [place(b, 2.0)]);
    }

    #[test]
    fn a_window_that_goes_is_waited_for_no_more() {
        let [a, b] = windows(2)[..] else {
            unreachable!()
        };
        let mut txns = Transactions::default();
        txns.begin(vec![place(b, 1.0)], vec![(a, 5), (b, 5)], at_ms(0));
        txns.begin(vec![WmOp::Raise(b)], vec![(a, 6)], at_ms(0));

        assert_eq!(txns.forget(a), [WmOp::Raise(b)], "the batch of a alone");
        assert_eq!(txns.committed(b, Some(5)), [place(b, 1.0)]);
    }

    #[test]
    fn a_window_is_waited_for_until_its_batches_apply() {
        let [a, b] = windows(2)[..] else {
            unreachable!()
        };
        let mut txns = Transactions::default();
        assert!(!txns.waits_for(a), "no batch");
        txns.begin(vec![place(b, 1.0)], vec![(a, 5)], at_ms(0));

        assert!(txns.waits_for(a));
        assert!(!txns.waits_for(b), "only held for, not waited for");
        txns.committed(a, Some(5));
        assert!(!txns.waits_for(a), "applied");
    }

    /// M8 R C4-2: an operation dropped from the batches that hold it never applies; the
    /// batches still wait for their windows and apply what they hold besides.
    #[test]
    fn a_discarded_operation_never_applies_and_its_batch_still_waits() {
        let [a, b] = windows(2)[..] else {
            unreachable!()
        };
        let mut txns = Transactions::default();
        txns.begin(vec![place(a, 1.0), WmOp::Raise(a)], vec![(a, 5)], at_ms(0));
        txns.begin(vec![place(a, 2.0), place(b, 3.0)], vec![(b, 4)], at_ms(0));

        txns.rework(|op| (!matches!(op, WmOp::Place(id, _) if id == a)).then_some(op));
        assert!(txns.waits_for(a) && txns.waits_for(b), "still waiting");
        assert_eq!(txns.committed(b, Some(4)), [place(b, 3.0)]);
        assert_eq!(txns.due(at_ms(100)), [WmOp::Raise(a)]);
    }

    /// W1C-1 (C4-2's held places moved, not dropped): what an operation is reworked into
    /// applies in its place, with the batch's other operations, once the batch is done.
    #[test]
    fn a_reworked_operation_applies_in_its_place() {
        let [a, b] = windows(2)[..] else {
            unreachable!()
        };
        let mut txns = Transactions::default();
        txns.begin(vec![place(a, 1.0), WmOp::Raise(a)], vec![(a, 5)], at_ms(0));
        txns.begin(vec![place(a, 2.0), place(b, 3.0)], vec![(b, 4)], at_ms(0));

        txns.rework(|op| match op {
            WmOp::Place(id, _) if id == a => Some(place(a, 9.0)),
            op => Some(op),
        });
        assert!(txns.waits_for(a) && txns.waits_for(b), "still waiting");
        assert_eq!(txns.committed(b, Some(4)), [place(a, 9.0), place(b, 3.0)]);
        assert_eq!(txns.due(at_ms(100)), [place(a, 9.0), WmOp::Raise(a)]);
    }

    #[test]
    fn what_is_held_until_a_commit_has_no_deadline() {
        let [a, b] = windows(2)[..] else {
            unreachable!()
        };
        let mut txns = Transactions::default();
        txns.hold_until(WmOp::Raise(a), a, 5);
        assert_eq!(txns.deadline(), None);
        assert_eq!(txns.due(at_ms(60_000)), []);
        assert_eq!(txns.committed(a, Some(4)), [], "an older configure");
        assert_eq!(txns.committed(a, Some(6)), [WmOp::Raise(a)]);

        txns.hold_until(WmOp::Raise(a), a, 7);
        assert_eq!(txns.forget(a), [WmOp::Raise(a)], "it went");

        // Nothing left to hold: it does not wait on for a client that never answers.
        txns.hold_until(WmOp::Raise(a), a, 8);
        txns.hold_until(WmOp::Raise(b), b, 9);
        txns.rework(|op| (op != WmOp::Raise(a)).then_some(op));
        assert!(!txns.waits_for(a) && txns.waits_for(b));
    }

    #[test]
    fn a_window_named_twice_waits_for_its_newer_configure() {
        let [a] = windows(1)[..] else { unreachable!() };
        let mut txns = Transactions::default();
        txns.begin(vec![place(a, 1.0)], vec![(a, 5), (a, 8), (a, 6)], at_ms(0));

        assert_eq!(txns.committed(a, Some(6)), []);
        assert_eq!(txns.committed(a, Some(8)), [place(a, 1.0)]);
    }
}
