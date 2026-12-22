// SPDX-License-Identifier: GPL-3.0-or-later
//! Access kinds, the queue and independence between connections.
use super::*;

fn v2_controls(peers: u64) -> Control {
    let mut c = Control::default();
    for n in 1..=peers {
        let peer = c.connect(100 + n as u32).unwrap();
        c.upgrade(peer).unwrap();
    }
    c
}

fn show(c: &mut Control) {
    c.visible.insert(A);
    c.activate([A]);
}

fn give(c: &mut Control, peer: u64, scope: Scope, access: Access) -> Grant {
    let grant = c.request(peer, scope, access, NOW).unwrap();
    assert_eq!(c.pending.as_ref().unwrap().0.id, grant.id);
    c.approve(NOW);
    show(c);
    grant
}

const INPUT: Access = Access::Input(SeatMode::Separate);

#[test]
fn neither_access_implies_the_other() {
    let mut c = v2_controls(1);
    let input = give(&mut c, 1, window(1), INPUT);
    assert!(c.lease(1, input.epoch, AccessKind::Input).is_ok());
    assert_eq!(
        c.lease(1, input.epoch, AccessKind::Screen).unwrap_err(),
        "access not granted"
    );
    let screen = give(&mut c, 1, window(1), Access::Screen);
    assert!(c.lease(1, screen.epoch, AccessKind::Screen).is_ok());
    assert!(c.lease(1, screen.epoch, AccessKind::Input).is_err());
    assert!(c.lease(1, input.epoch, AccessKind::Input).is_ok());
    assert_eq!(c.active.len(), 2);
}

#[test]
fn viewers_share_a_window_and_never_end_its_controller() {
    let mut c = v2_controls(3);
    give(&mut c, 1, window(1), INPUT);
    give(&mut c, 2, window(1), Access::Screen);
    give(&mut c, 3, Scope::Desktop, Access::Screen);
    assert_eq!(c.active.len(), 3);
    give(&mut c, 2, Scope::Desktop, INPUT);
    let kinds: Vec<_> = c
        .active
        .values()
        .map(|l| (l.grant.peer, l.grant.access))
        .collect();
    assert_eq!(
        kinds,
        [(2, Access::Screen), (3, Access::Screen), (2, INPUT)]
    );
}

#[test]
fn one_connection_holds_several_windows_only_after_the_upgrade() {
    let mut c = v2_controls(1);
    give(&mut c, 1, window(1), INPUT);
    give(&mut c, 1, window(2), INPUT);
    assert_eq!(c.active.len(), 2);
    give(&mut c, 1, window(2), INPUT);
    assert_eq!(c.active.len(), 2, "a renewal replaces only its own target");
    for n in 3..=8 {
        give(&mut c, 1, window(n), INPUT);
    }
    assert_eq!(
        c.request(1, window(9), INPUT, NOW).unwrap_err(),
        "grant limit"
    );
    assert!(c.request(1, window(8), INPUT, NOW).is_ok(), "a renewal");

    let mut old = controls();
    allow(&mut old, 1, window(1));
    allow(&mut old, 1, window(2));
    assert_eq!(old.active.len(), 1);
}

#[test]
fn queued_requests_do_not_disturb_the_prompt_and_start_their_deadline_when_shown() {
    let mut c = v2_controls(3);
    let first = c.request(1, window(1), INPUT, NOW).unwrap();
    let revision = c.revision;
    let second = c.request(2, window(2), INPUT, NOW).unwrap();
    assert_eq!(c.request(2, window(3), INPUT, NOW).unwrap_err(), "busy");
    assert_eq!(c.revision, revision);
    assert_eq!(c.pending.as_ref().unwrap().0.id, first.id);
    assert_eq!(c.queue.len(), 1);
    let late = NOW.checked_add(REQUEST_TTL).unwrap();
    c.expire(late);
    assert_eq!(c.pending.as_ref().unwrap().0.id, second.id);
    assert_ne!(c.revision, revision);
    c.expire(late.checked_add(REQUEST_TTL / 2).unwrap());
    assert!(c.pending.is_some());
}

#[test]
fn the_next_prompt_waits_for_presentation_and_for_the_pause_after_a_refusal() {
    let mut c = v2_controls(3);
    c.request(1, window(1), INPUT, NOW).unwrap();
    let second = c.request(2, window(2), INPUT, NOW).unwrap();
    c.approve(NOW);
    c.expire(NOW);
    assert!(c.pending.is_none(), "the approved controls come first");
    show(&mut c);
    c.expire(NOW);
    assert_eq!(c.pending.as_ref().unwrap().0.id, second.id);
    c.request(3, window(3), INPUT, NOW).unwrap();
    c.refuse(NOW);
    c.expire(NOW);
    assert!(c.pending.is_none());
    c.expire(NOW.checked_add(Duration::from_secs(3)).unwrap());
    assert_eq!(c.pending.as_ref().unwrap().0.peer, 3);
}

#[test]
fn ending_one_grant_leaves_unrelated_grants_and_requests() {
    let mut c = v2_controls(3);
    let a = give(&mut c, 1, window(1), INPUT);
    let b = give(&mut c, 2, window(2), INPUT);
    let asked = c.request(3, window(3), INPUT, NOW).unwrap();
    c.visible.insert(A);
    c.allow_from = Some(NOW);
    c.take(Some(a.id), Ending::Returned, NOW);
    assert!(c.lease(1, a.epoch, AccessKind::Input).is_err());
    assert!(c.lease(2, b.epoch, AccessKind::Input).is_ok());
    assert_eq!(c.pending.as_ref().unwrap().0.id, asked.id);
    assert!(
        c.allow_from.is_none() && c.visible.is_empty(),
        "confirm anew"
    );
    c.take(None, Ending::Returned, NOW);
    assert!(c.active.is_empty() && c.pending.is_none() && c.queue.is_empty());
}

#[test]
fn only_the_owner_sees_its_revision_move() {
    let mut c = v2_controls(2);
    let before = (c.peers[&1].revision, c.peers[&2].revision);
    let grant = give(&mut c, 1, window(1), INPUT);
    assert!(c.peers[&1].revision > before.0);
    assert_eq!(c.peers[&2].revision, before.1);
    let held = c.peers[&1].revision;
    c.take(Some(grant.id), Ending::Returned, NOW);
    assert!(c.peers[&1].revision > held);
}

#[test]
fn a_connection_withdraws_only_its_own_request_or_grant() {
    let mut c = v2_controls(2);
    let first = c.request(1, window(1), INPUT, NOW).unwrap();
    let queued = c.request(2, window(2), INPUT, NOW).unwrap();
    assert!(!c.withdraw(2, first.id, NOW));
    assert!(c.withdraw(2, queued.id, NOW));
    assert!(c.queue.is_empty());
    assert!(c.withdraw(1, first.id, NOW));
    assert!(c.pending.is_none());
}

/// Every order of a few operations keeps one controller per window.
#[test]
fn no_sequence_gives_a_window_two_controllers() {
    let scopes = [window(1), window(2), Scope::Desktop];
    for mut sequence in 0..8_u32.pow(5) {
        let mut c = v2_controls(2);
        for _ in 0..5 {
            let op = sequence % 8;
            sequence /= 8;
            match op {
                0..=5 => {
                    let peer = u64::from(op % 2) + 1;
                    let _ = c.request(peer, scopes[(op / 2) as usize], INPUT, NOW);
                }
                6 => {
                    c.approve(NOW);
                    show(&mut c);
                    c.expire(NOW);
                }
                _ => {
                    let id = c.active.keys().next().copied();
                    if id.is_some() {
                        c.take(id, Ending::Returned, NOW);
                    }
                }
            }
            let held: Vec<_> = c.active.values().map(|l| l.grant.scope).collect();
            for (n, a) in held.iter().enumerate() {
                assert!(held[n + 1..].iter().all(|b| !a.overlaps(*b)), "{held:?}");
            }
        }
    }
}

#[test]
fn requests_reserve_their_place_among_the_active_grants() {
    let mut c = v2_controls(4);
    for n in 0..15 {
        give(&mut c, 1 + n / 8, window(n as u32), Access::Screen);
    }
    let first = c.request(3, window(1), Access::Screen, NOW).unwrap();
    let second = |c: &mut Control| c.request(4, window(1), Access::Screen, NOW);
    assert_eq!(second(&mut c).unwrap_err(), "grant limit");
    assert!(c.withdraw(3, first.id, NOW));
    second(&mut c).unwrap();
    c.approve(NOW);
    show(&mut c);
    assert_eq!(c.active.len(), 16);
    assert!(c.request(3, window(1), Access::Screen, NOW).is_err());
    give(&mut c, 4, window(1), Access::Screen);
    assert_eq!(c.active.len(), 16);
}

#[test]
fn time_left_is_rounded_up_in_steps_and_never_reads_zero() {
    let left = |span: u64, ms: u64| {
        let until = deadline(NOW, Duration::from_millis(ms));
        Remaining::new(NOW, until, Duration::from_secs(span)).secs
    };
    for (ms, secs) in [
        (30_000, 30),
        (29_001, 30),
        (29_000, 29),
        (1_000, 1),
        (1, 1),
        (0, 1),
    ] {
        assert_eq!(left(30, ms), secs, "{ms} ms of a request");
    }
    for (ms, secs) in [
        (300_000, 300),
        (290_001, 300),
        (290_000, 290),
        (60_001, 70),
        (60_000, 60),
        (59_000, 59),
    ] {
        assert_eq!(left(300, ms), secs, "{ms} ms of a grant");
    }
    let half = Remaining {
        secs: 15,
        total: 30,
    };
    assert_eq!(half.fraction(), 0.5);
}
