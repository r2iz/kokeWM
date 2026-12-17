// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

#[test]
fn auto_hdr_revalidates_owner_and_debounces_both_edges() {
    let mut policy = Debounce::default();
    let a = Some(WindowId::from_parts(0, 0));
    let b = Some(WindowId::from_parts(0, 1));
    assert_eq!(policy.step(at(0), a, false, false), None);
    assert_eq!(policy.deadline(), Some(at(500)));
    assert_eq!(policy.step(at(499), b, false, false), None);
    assert_eq!(policy.step(at(500), b, false, false), None);
    assert_eq!(policy.step(at(999), b, false, false), Some(true));
    assert_eq!(policy.step(at(1000), None, true, false), None);
    assert_eq!(policy.step(at(1499), b, true, false), None);
    assert_eq!(policy.deadline(), None);
    assert_eq!(policy.step(at(1500), None, true, false), None);
    assert_eq!(policy.step(at(2000), None, true, false), Some(false));
}

#[test]
fn auto_hdr_failures_do_not_spin_and_lock_withdraws_immediately() {
    let mut policy = Debounce::default();
    let owner = Some(WindowId::from_parts(0, 1));
    assert_eq!(policy.step(at(0), owner, false, false), None);
    assert_eq!(policy.step(at(500), owner, false, false), Some(true));
    assert_eq!(policy.step(at(2000), owner, false, false), None);
    assert_eq!(policy.deadline(), None);
    assert_eq!(policy.step(at(2001), None, false, true), None);
    assert_eq!(policy.step(at(2002), owner, false, false), None);
    assert_eq!(policy.step(at(2502), owner, false, false), Some(true));
    assert_eq!(policy.step(at(2503), None, true, true), Some(false));
    assert_eq!(policy.step(at(2504), owner, false, false), None);
    assert_eq!(policy.deadline(), Some(at(3004)));
}

#[test]
fn auto_hdr_lock_during_an_in_flight_switch_requires_fresh_qualification() {
    let mut policy = Debounce::default();
    let owner = Some(WindowId::from_parts(0, 1));
    assert_eq!(policy.step(at(0), owner, false, false), None);
    assert_eq!(policy.step(at(500), owner, false, false), Some(true));
    policy.hold(true);
    assert_eq!(policy.step(at(600), owner, true, false), Some(false));
    assert_eq!(policy.step(at(700), owner, false, false), None);
    assert_eq!(policy.deadline(), Some(at(1200)));
}

#[test]
fn auto_hdr_stale_head_timer_cannot_address_a_replacement() {
    let mut policies = Policies::new(false);
    let head = HeadId(1);
    let other = HeadId(2);
    let owner = Some(WindowId::from_parts(1, 1));
    for id in [head, other] {
        policies
            .heads
            .entry(id)
            .or_default()
            .step(at(0), owner, false, false);
    }
    policies.forget(head);
    assert_eq!(
        policies
            .heads
            .entry(head)
            .or_default()
            .step(at(500), owner, false, false),
        None
    );
    assert_eq!(
        policies
            .heads
            .get_mut(&other)
            .unwrap()
            .step(at(500), owner, false, false),
        Some(true)
    );
}

#[test]
fn auto_hdr_late_fallback_waits_for_a_new_eligibility_episode() {
    let mut policy = Debounce::default();
    let owner = Some(WindowId::from_parts(0, 1));
    assert_eq!(policy.step(at(0), owner, false, false), None);
    assert_eq!(policy.step(at(500), owner, false, false), Some(true));
    assert_eq!(policy.step(at(600), owner, true, false), None);
    policy.hold(false);
    assert_eq!(policy.step(at(5000), owner, false, false), None);
    assert_eq!(policy.deadline(), None);
    assert_eq!(policy.step(at(5500), owner, false, false), None);
    assert_eq!(policy.step(at(5600), None, false, false), None);
    assert_eq!(policy.step(at(5700), owner, false, false), None);
    assert_eq!(policy.step(at(6200), owner, false, false), Some(true));
}

#[test]
fn auto_hdr_locked_restore_rollback_does_not_loop() {
    let mut policy = Debounce::default();
    let owner = Some(WindowId::from_parts(0, 1));
    assert_eq!(policy.step(at(0), None, true, true), Some(false));
    policy.hold(true);
    assert_eq!(policy.step(at(500), None, true, true), None);
    assert_eq!(policy.step(at(1000), None, true, true), None);
    assert_eq!(policy.deadline(), None);
    assert_eq!(policy.step(at(1500), owner, true, false), None);
    assert_eq!(policy.step(at(2000), None, true, true), Some(false));
}
