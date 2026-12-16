// SPDX-License-Identifier: GPL-3.0-or-later
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use koke_resource::retire::{CompletionSource, GpuPoint, ManualCompletion, Retirement};
use proptest::prelude::*;

#[test]
fn gpu_point_next_is_the_following_value() {
    assert_eq!(GpuPoint::ZERO.next(), GpuPoint::new(1));
    assert_eq!(GpuPoint::new(41).next().get(), 42);
    assert_eq!(GpuPoint::default(), GpuPoint::ZERO);
}

#[test]
#[should_panic(expected = "overflow")]
fn gpu_point_next_panics_on_overflow() {
    let _ = GpuPoint::new(u64::MAX).next();
}

#[test]
fn manual_completion_reports_the_latest_advance() {
    let source = ManualCompletion::new();
    assert_eq!(source.completed(), GpuPoint::ZERO);
    source.advance_to(GpuPoint::new(3));
    source.advance_to(GpuPoint::new(3));
    assert_eq!(source.completed(), GpuPoint::new(3));
    source.advance_to(GpuPoint::new(7));
    assert_eq!(source.completed(), GpuPoint::new(7));
}

#[test]
#[should_panic(expected = "backwards")]
fn manual_completion_panics_when_moved_backwards() {
    let source = ManualCompletion::new();
    source.advance_to(GpuPoint::new(5));
    source.advance_to(GpuPoint::new(4));
}

#[test]
fn new_queue_is_empty() {
    let mut queue = Retirement::<u32>::new();
    assert!(queue.is_empty());
    assert_eq!(queue.len(), 0);
    assert!(queue.take_completed(GpuPoint::new(u64::MAX)).is_empty());
}

#[test]
fn take_completed_returns_items_at_or_before_the_point() {
    let mut queue = Retirement::new();
    queue.defer(GpuPoint::new(3), "c");
    queue.defer(GpuPoint::new(1), "a");
    queue.defer(GpuPoint::new(2), "b");
    queue.defer(GpuPoint::ZERO, "z");
    assert_eq!(queue.len(), 4);

    let mut due = queue.take_completed(GpuPoint::new(2));
    due.sort_unstable();
    assert_eq!(due, ["a", "b", "z"]);
    assert_eq!(queue.len(), 1);
    assert!(queue.take_completed(GpuPoint::new(2)).is_empty());
    assert_eq!(queue.take_completed(GpuPoint::new(3)), ["c"]);
    assert!(queue.is_empty());
}

#[test]
fn take_all_empties() {
    let mut queue = Retirement::new();
    queue.defer(GpuPoint::new(9), 1);
    queue.defer(GpuPoint::new(4), 2);
    queue.defer(GpuPoint::new(u64::MAX), 3);

    let mut all = queue.take_all();
    all.sort_unstable();
    assert_eq!(all, [1, 2, 3]);
    assert!(queue.is_empty());
    assert_eq!(queue.len(), 0);
    assert!(queue.take_all().is_empty());
}

/// One step of a queue's life: defer an item at a point, or advance completion.
#[derive(Clone, Debug)]
enum Step {
    Defer(u64),
    Advance(u64),
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    prop::collection::vec(
        prop_oneof![
            3 => (0u64..64).prop_map(Step::Defer),
            1 => (0u64..8).prop_map(Step::Advance),
        ],
        0..64,
    )
}

/// Runs `steps` against a queue whose items are their defer index, checking
/// each `take_completed` against the points recorded at defer time.
/// Returns the items taken (in the order taken), each item's defer point, and the
/// queue afterwards.
fn replay(steps: &[Step]) -> (Vec<usize>, Vec<GpuPoint>, Retirement<usize>) {
    let source = ManualCompletion::new();
    let mut queue = Retirement::new();
    let mut points = Vec::new();
    let mut taken = Vec::new();
    for step in steps {
        match *step {
            Step::Defer(v) => {
                queue.defer(GpuPoint::new(v), points.len());
                points.push(GpuPoint::new(v));
            }
            Step::Advance(by) => {
                source.advance_to(GpuPoint::new(source.completed().get() + by));
                let completed = source.completed();
                let batch = queue.take_completed(completed);
                for &item in &batch {
                    assert!(points[item] <= completed, "item {item} is in the future");
                }
                taken.extend(batch);
                let due = points.iter().filter(|&&p| p <= completed).count();
                assert_eq!(taken.len(), due, "every due item is taken");
            }
        }
    }
    (taken, points, queue)
}

proptest! {
    #[test]
    fn take_completed_never_returns_future_items(steps in steps()) {
        let (taken, points, queue) = replay(&steps);
        let outstanding = points.len() - taken.len();
        prop_assert_eq!(queue.len(), outstanding);
    }

    #[test]
    fn every_item_is_eventually_returned(steps in steps()) {
        let (mut taken, points, mut queue) = replay(&steps);
        taken.extend(queue.take_completed(GpuPoint::new(u64::MAX)));
        prop_assert!(queue.is_empty());
        taken.sort_unstable();
        let all: Vec<usize> = (0..points.len()).collect();
        prop_assert_eq!(taken, all);
    }
}

type SharedQueue = RefCell<Retirement<Redefer>>;

/// An item whose `Drop` defers a follow-up item into the queue it came from,
/// as a GPU handle's `Drop` does with its raw parts.
struct Redefer {
    queue: Weak<SharedQueue>,
    then: Option<GpuPoint>,
    drops: Rc<Cell<usize>>,
}

impl Drop for Redefer {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
        if let (Some(until), Some(queue)) = (self.then.take(), self.queue.upgrade()) {
            let follow_up = Redefer {
                queue: Rc::downgrade(&queue),
                then: None,
                drops: self.drops.clone(),
            };
            queue.borrow_mut().defer(until, follow_up);
        }
    }
}

#[test]
fn drop_that_defers_again_does_not_double_borrow() {
    let q: Rc<SharedQueue> = Rc::new(RefCell::new(Retirement::new()));
    let drops = Rc::new(Cell::new(0));
    q.borrow_mut().defer(
        GpuPoint::new(1),
        Redefer {
            queue: Rc::downgrade(&q),
            then: Some(GpuPoint::new(2)),
            drops: drops.clone(),
        },
    );

    let done = q.borrow_mut().take_completed(GpuPoint::new(1));
    drop(done);
    assert_eq!(drops.get(), 1);
    assert_eq!(q.borrow().len(), 1, "the follow-up waits for its own point");

    let done = q.borrow_mut().take_completed(GpuPoint::new(2));
    drop(done);
    assert_eq!(drops.get(), 2);
    assert!(q.borrow().is_empty());
}
