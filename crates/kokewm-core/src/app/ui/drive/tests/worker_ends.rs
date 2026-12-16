// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (L2-1): how `State` follows the layout worker at a loop's start (`follow_layout_worker`):
//! after the worker's thread ended while a resize's job ran, the window asks the new worker and
//! its decoration lands at a later size, and the loop goes idle; after its copy of the measures
//! missed a note, every window is laid out again, once.

use std::time::Duration;

use super::loop_audit::{loop_until, one_loop, own_window};
use super::{ssd_toplevel, white};
use crate::app::ui::revision::RevisionAudit;
use crate::app::ui::revision::audit::{On, Work};
use crate::app::ui::test_support::largest::{Dress, largest};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

/// Whether window `id` shows a revision of the worker's tree laid out at `width`.
fn shows_width(fixture: &Fixture, id: WindowId, width: u32) -> bool {
    fixture.state().decoration_revision(id).is_some_and(|r| {
        r.tree().len() == koke_ui::limits::MAX_NODES && r.layout().window().width == width
    })
}

#[test]
fn a_worker_that_ended_during_a_resize_s_job_is_asked_again_and_the_loop_goes_idle() {
    let audit = RevisionAudit::begin();
    let (mut fixture, mut client, toplevel, id) = own_window(largest(Dress::Bare));
    loop_until(&mut fixture, &mut client, "the worker's tree", |f| {
        shows_width(f, id, 64)
    });
    audit.end_the_worker_s_next_job();
    client
        .attach_shm(toplevel, white(65, 48))
        .expect("a resize");
    for _ in 0..4 {
        one_loop(&mut fixture, &mut client);
        std::thread::sleep(Duration::from_millis(20));
    }
    client
        .attach_shm(toplevel, white(66, 48))
        .expect("a resize");
    loop_until(&mut fixture, &mut client, "the later size", |f| {
        shows_width(f, id, 66)
    });
    loop_until(&mut fixture, &mut client, "an idle loop", |f| {
        !f.state().ui.busy
    });
}

#[test]
fn a_copy_that_missed_a_note_lays_every_window_out_again_once() {
    let audit = RevisionAudit::begin();
    let (mut fixture, mut client, _, first) = own_window(largest(Dress::Bare));
    let second_toplevel = ssd_toplevel(&mut client, "t");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(second_toplevel, white(64, 48))
        .expect("mapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&first));
    loop_until(
        &mut fixture,
        &mut client,
        "both on the worker's tree",
        |f| ids.iter().all(|id| shows_width(f, *id, 64)) && !f.state().ui.busy,
    );
    let before = audit.did(Work::Layout, On::Worker, On::Worker);
    fixture.state().ui.runner.miss_a_note();
    loop_until(&mut fixture, &mut client, "laid out again", |f| {
        audit.did(Work::Layout, On::Worker, On::Worker) >= before + 2 && !f.state().ui.busy
    });
    for _ in 0..8 {
        one_loop(&mut fixture, &mut client);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        audit.did(Work::Layout, On::Worker, On::Worker),
        before + 2,
        "each window once"
    );
}
