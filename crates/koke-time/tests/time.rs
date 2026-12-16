// SPDX-License-Identifier: GPL-3.0-or-later
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_time::{Clock, ManualClock, MonoTime};
use proptest::prelude::*;

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

#[test]
fn mono_time_orders_by_offset() {
    assert!(at(1) < at(2));
    assert_eq!(at(5), at(5));
    assert_eq!(MonoTime::ORIGIN, at(0));
    assert_eq!(at(7).since_origin(), Duration::from_millis(7));
}

#[test]
fn checked_add_advances_and_detects_overflow() {
    assert_eq!(at(10).checked_add(Duration::from_millis(5)), Some(at(15)));
    let max = MonoTime::from_since_origin(Duration::MAX);
    assert_eq!(max.checked_add(Duration::from_nanos(1)), None);
}

#[test]
fn saturating_duration_since_clamps_to_zero() {
    assert_eq!(
        at(15).saturating_duration_since(at(10)),
        Duration::from_millis(5)
    );
    assert_eq!(at(10).saturating_duration_since(at(15)), Duration::ZERO);
}

#[test]
fn checked_duration_since_rejects_later_time() {
    assert_eq!(
        at(15).checked_duration_since(at(10)),
        Some(Duration::from_millis(5))
    );
    assert_eq!(at(10).checked_duration_since(at(15)), None);
}

proptest! {
    #[test]
    fn add_then_measure_round_trips(start in 0u64..1 << 40, d in 0u64..1 << 40) {
        let t = MonoTime::from_since_origin(Duration::from_nanos(start));
        let d = Duration::from_nanos(d);
        let later = t.checked_add(d).unwrap();
        prop_assert_eq!(later.saturating_duration_since(t), d);
        prop_assert!(later >= t);
    }
}

#[test]
fn manual_clock_starts_at_given_time() {
    let clock = ManualClock::new(at(100));
    assert_eq!(clock.now(), at(100));
}

#[test]
fn manual_clock_advance_accumulates() {
    let clock = ManualClock::new(at(100));
    clock.advance(Duration::from_millis(16));
    clock.advance(Duration::from_millis(1));
    assert_eq!(clock.now(), at(117));
}

#[test]
fn manual_clock_set_moves_forward_or_stays() {
    let clock = ManualClock::new(at(100));
    clock.set(at(100));
    assert_eq!(clock.now(), at(100));
    clock.set(at(250));
    assert_eq!(clock.now(), at(250));
}

#[test]
#[should_panic(expected = "backwards")]
fn manual_clock_set_to_past_panics() {
    let clock = ManualClock::new(at(100));
    clock.set(at(99));
}

#[test]
#[should_panic(expected = "overflow")]
fn manual_clock_advance_overflow_panics() {
    let clock = ManualClock::new(MonoTime::from_since_origin(Duration::MAX));
    clock.advance(Duration::from_nanos(1));
}

#[test]
fn clock_is_implemented_for_shared_handles() {
    fn read<C: Clock>(c: C) -> MonoTime {
        c.now()
    }
    let clock = ManualClock::new(at(3));
    assert_eq!(read(&clock), at(3));

    let rc = Rc::new(ManualClock::new(at(4)));
    let rc_view = Rc::clone(&rc);
    rc.advance(Duration::from_millis(1));
    assert_eq!(read(rc_view), at(5));

    let arc = Arc::new(ManualClock::new(at(6)));
    assert_eq!(read(Arc::clone(&arc)), at(6));
}

#[test]
fn clock_works_as_trait_object() {
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(at(8)));
    assert_eq!(clock.now(), at(8));
}

#[test]
fn manual_clock_is_shareable_across_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ManualClock>();
}

#[test]
fn manual_clock_stays_usable_after_rejected_move() {
    let clock = ManualClock::new(at(100));
    let rejected = std::panic::catch_unwind(|| clock.set(at(1)));
    assert!(rejected.is_err());
    assert_eq!(clock.now(), at(100));
    clock.advance(Duration::from_millis(1));
    assert_eq!(clock.now(), at(101));
}
