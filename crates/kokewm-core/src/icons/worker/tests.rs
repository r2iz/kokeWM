// SPDX-License-Identifier: GPL-3.0-or-later
use super::{IconRequest, Inbox, MAX_REQUESTS};

#[test]
fn theme_change_discards_running_pending_and_unread_work() {
    let mut inbox = Inbox::new(Some("Old".into()));
    inbox.request(1, IconRequest::default().into()).unwrap();
    let (unread, _, _) = inbox.begin().unwrap();
    assert!(inbox.finish(unread, None));
    inbox.request(2, IconRequest::default().into()).unwrap();
    let (running, _, _) = inbox.begin().unwrap();
    inbox.request(3, IconRequest::default().into()).unwrap();

    inbox.reload_theme(Some("New".into()));
    assert!(inbox.completed.is_empty());
    assert!(inbox.begin().is_none());
    let new_id = inbox.request(2, IconRequest::default().into()).unwrap();
    assert!(!inbox.finish(running, None));
    let (current, _, theme) = inbox.begin().unwrap();
    assert_eq!(theme.as_deref(), Some("New"));
    assert_ne!(running.generation, current.generation);
    assert!(inbox.finish(current, None));
    assert_eq!(inbox.completed.pop_front().unwrap().request_id, new_id);
}

#[test]
fn inbox_bounds_the_queue_and_keeps_only_the_latest_request_per_slot() {
    let mut inbox = Inbox::new(None);
    for slot in 0..MAX_REQUESTS as u64 {
        inbox.request(slot, IconRequest::default().into()).unwrap();
    }
    let (running, _, _) = inbox.begin().unwrap();
    assert!(
        inbox
            .request(u64::MAX, IconRequest::default().into())
            .is_none()
    );
    let replacement = inbox
        .request(running.slot, IconRequest::default().into())
        .unwrap();
    assert!(!inbox.finish(running, None));

    while let Some((ticket, _, _)) = inbox.begin() {
        assert!(inbox.finish(ticket, None));
    }
    assert_eq!(inbox.completed.len(), MAX_REQUESTS);
    assert!(
        inbox
            .request(u64::MAX, IconRequest::default().into())
            .is_none()
    );
    assert_eq!(inbox.completed.back().unwrap().request_id, replacement);
    inbox.cancel(running.slot);
    assert!(
        inbox
            .completed
            .iter()
            .all(|result| result.slot != running.slot)
    );
    assert!(
        inbox
            .request(u64::MAX, IconRequest::default().into())
            .is_some()
    );
}
