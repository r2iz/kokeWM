// SPDX-License-Identifier: GPL-3.0-or-later
//! What a client's held commits may hold, against the headless fixture (L2; W8 group A): the
//! queue of a synchronized subsurface whose parent never commits (G1c-sync-3), the commit
//! past the client's limit (G1c-sync-6), a destroyed subsurface's wait (G1c-sync-4), a
//! client ended outside dispatch (G1c-sync-7) and one whose waits the loop refuses (W8-R1#6),
//! a wait that ends before its source is registered (CUDK-1, in the runtime's order),
//! the time a commit waited for its fence (G1c-sync-13), also a former orphan's (W8-R1#8),
//! and a surface that takes a destroyed waiting surface's protocol id.

use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{get_children, with_states};
use wayland_client::backend::WaylandError;

use super::MAX_SYNCHRONIZED_QUEUE;
use super::client_tests::{PipeBuffer, configured, is_mapped};
use crate::app::census_keys::{CLIENTS, FENCE_WAITS, SURFACES, TOPLEVELS};
use crate::app::client::{MAX_CLIENT_COMMITS_WHILE_WAITING, MAX_TREE_COMMITS_WHILE_WAITING};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::assert_census_eq;
use crate::testkit::client::{ClientError, ClientToplevel, SeatEvent, TestClient};
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::log_capture::capture;

/// A frame of a 60 Hz output.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);

/// The interface, code and message of the protocol error that ended the client whose
/// roundtrip gave `result`.
fn protocol_error(result: Result<(), FixtureError>) -> (String, u32, String) {
    match result {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
            (e.object_interface, e.code, e.message)
        }
        other => panic!("not a protocol error: {other:?}"),
    }
}

/// The clients on `fixture`'s display, killed ones left out.
fn clients(fixture: &Fixture) -> Vec<ClientId> {
    let mut clients = Vec::new();
    fixture
        .state()
        .display
        .backend_handle()
        .with_all_clients(|client| clients.push(client));
    clients
}

/// The wl_surface of the fixture's only window.
fn only_window_surface(fixture: &Fixture) -> WlSurface {
    let state = fixture.state();
    let windows = state.windows();
    assert_eq!(windows.len(), 1, "one window");
    windows
        .iter()
        .find_map(|(_, record)| record.window().toplevel().map(|t| t.wl_surface().clone()))
        .expect("the window's surface")
}

/// G1c-sync-3 (the user's Q9 (a)): a synchronized subsurface's commits queue its states
/// until its parent commits. One whose parent never commits may queue
/// [`MAX_SYNCHRONIZED_QUEUE`] states; the next commit ends its client with `no_memory`, told
/// once in the log, and another client goes on.
#[test]
fn a_synchronized_subsurface_past_its_queue_ends_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut other = fixture.connect().expect("another client");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(parent, (0, 0))
        .expect("a subsurface");
    client
        .set_subsurface_sync(subsurface, true)
        .expect("synchronized");
    client.commit(parent).expect("the subsurface joins");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    for _ in 0..MAX_SYNCHRONIZED_QUEUE / 64 {
        for _ in 0..64 {
            client
                .commit_subsurface(subsurface)
                .expect("a commit that queues");
        }
        fixture.roundtrip(&mut client).expect("within the queue");
    }
    assert_eq!(fixture.census().count(CLIENTS), 2);

    client
        .commit_subsurface(subsurface)
        .expect("one commit too many");
    let ((), log) = capture(|| {
        assert_eq!(
            protocol_error(fixture.roundtrip(&mut client)),
            (
                "wl_display".to_owned(),
                2,
                format!(
                    "more than {MAX_SYNCHRONIZED_QUEUE} unapplied states queued on a \
                     synchronized subsurface"
                )
            )
        );
    });
    let ended =
        log.lines("a client is ended: past the queue of a synchronized subsurface (no_memory)");
    assert_eq!(ended.len(), 1, "{log:?}");
    assert_eq!(ended[0].level, tracing::Level::WARN);

    fixture
        .map_toplevel(&mut other)
        .expect("another client's window");
    drop(client);
    fixture.settle(&mut [&mut other]).expect("settled");
    assert_eq!(fixture.census().count(CLIENTS), 1);
}

/// The queue's bound is on the states queued, not on the commits: a parent's commit applies
/// its synchronized subsurface's queue, after which the subsurface may queue as many again.
#[test]
fn a_parents_commit_empties_its_synchronized_subsurfaces_queue() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(parent, (0, 0))
        .expect("a subsurface");
    client
        .set_subsurface_sync(subsurface, true)
        .expect("synchronized");
    client.commit(parent).expect("the subsurface joins");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    for round in 0..2 {
        for _ in 0..MAX_SYNCHRONIZED_QUEUE / 64 {
            for _ in 0..64 {
                client
                    .commit_subsurface(subsurface)
                    .expect("a commit that queues");
            }
            fixture
                .roundtrip(&mut client)
                .unwrap_or_else(|e| panic!("within the queue in round {round}: {e:?}"));
        }
        client.commit(parent).expect("the parent's commit");
        fixture.roundtrip(&mut client).expect("the queue applies");
    }
    assert_eq!(fixture.census().count(CLIENTS), 1);
}

/// G1c-sync-6: the commit that passes the client's limit while one of its commits waits is
/// never applied: the window it would map would take the keyboard from another client's,
/// then vanish as its client is cut.
#[test]
fn the_commit_past_the_clients_limit_is_never_applied() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut witness = fixture.connect().expect("a witness");
    fixture
        .map_toplevel(&mut witness)
        .expect("the witness's window, which takes the keyboard");
    assert!(
        witness.keyboard_focus().is_some(),
        "the premise: the witness has the keyboard"
    );
    witness.take_seat_events();
    let mut client = fixture.connect().expect("a client");
    let waiting = configured(&mut fixture, &mut client);
    let other = configured(&mut fixture, &mut client);
    let last = configured(&mut fixture, &mut client);
    let never_readable = PipeBuffer::new(&mut client);
    let unready = PipeBuffer::new(&mut client);

    client
        .ack_configure_and_attach_buffer(waiting, never_readable.buffer)
        .expect("the waiting commit");
    for _ in 0..MAX_CLIENT_COMMITS_WHILE_WAITING / MAX_TREE_COMMITS_WHILE_WAITING {
        for _ in 0..MAX_TREE_COMMITS_WHILE_WAITING {
            client.unmap(other).expect("a commit in another tree");
        }
        fixture.roundtrip(&mut client).expect("within the limit");
    }
    client
        .ack_configure_and_attach_buffer(last, unready.buffer)
        .expect("one commit too many, which would map a window");
    let (interface, code, message) = protocol_error(fixture.roundtrip(&mut client));
    assert_eq!((interface.as_str(), code), ("wl_display", 2));
    assert_eq!(
        message,
        format!(
            "more than {MAX_CLIENT_COMMITS_WHILE_WAITING} commits while one waits for a dmabuf fence"
        )
    );

    fixture.roundtrip(&mut witness).expect("the witness stays");
    let lost_keyboard = witness
        .take_seat_events()
        .iter()
        .any(|e| matches!(e, SeatEvent::KeyboardLeave { .. }));
    assert!(
        !lost_keyboard,
        "the commit past the limit was applied: its window took the keyboard"
    );
}

/// G1c-sync-4: a synchronized subsurface's commit that waits for its fence is taken along by
/// its parent's commit. Once the subsurface's wl_surface is destroyed nothing of it can
/// apply, so its wait holds its parent no longer: the parent's held commit applies, without
/// another commit to try it again, and so do its later commits. W8-R1#2: the wait ends then,
/// as none of the surfaces whose commits it held lives: the parent's later commits, past
/// [`MAX_TREE_COMMITS_WHILE_WAITING`], do not count against it (its fence never signals
/// here), and its loop source goes.
#[test]
fn a_destroyed_subsurfaces_wait_holds_its_parent_no_longer() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let output = fixture.output_id();
    let subsurface = client
        .create_subsurface(parent, (0, 0))
        .expect("a subsurface");
    client
        .set_subsurface_sync(subsurface, true)
        .expect("synchronized");
    client.commit(parent).expect("the subsurface joins");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().take_client_commit(output);

    let never_readable = PipeBuffer::new(&mut client);
    client
        .attach_subsurface_buffer(subsurface, never_readable.buffer)
        .expect("the subsurface's commit, which waits");
    client
        .request_frame(parent)
        .expect("the parent's commit, which takes it along");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(FENCE_WAITS), 1);
    assert_eq!(
        fixture.state_mut().take_client_commit(output),
        None,
        "the premise: the parent's commit is held by the subsurface's wait"
    );

    client
        .destroy_subsurface_surface(subsurface)
        .expect("the subsurface's wl_surface goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    // The retry of the held commits runs in the loop's next iteration (the processing woke it).
    fixture.settle(&mut [&mut client]).expect("settled");
    assert!(
        fixture.state_mut().take_client_commit(output).is_some(),
        "the parent's held commit applies once the subsurface is gone"
    );
    client
        .request_frame(parent)
        .expect("a later commit of the parent");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        fixture.state_mut().take_client_commit(output).is_some(),
        "the parent's later commit applies at once"
    );
    for n in 0..=MAX_TREE_COMMITS_WHILE_WAITING {
        client
            .request_frame(parent)
            .expect("a later commit of the parent");
        fixture.roundtrip(&mut client).unwrap_or_else(|e| {
            panic!("the parent's commit {n} after the destroy ended its client: {e:?}")
        });
        assert!(
            fixture.state_mut().take_client_commit(output).is_some(),
            "the parent's commit {n} after the destroy applies at once"
        );
    }
    assert_eq!(fixture.census().count(CLIENTS), 1);
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        0,
        "the wait went with its loop source"
    );
}

/// W8-R1#2's guard: two synchronized subsurfaces whose commits share one buffer's wait (its
/// implicit fence) are taken along by their parent's commit. Once one's wl_surface is
/// destroyed, the wait still holds the other's commit, so the parent's commit applies only
/// once the fence signals: a wait ends before its fence only when none of the surfaces whose
/// commits it holds lives.
#[test]
fn a_shared_wait_of_two_sync_children_holds_the_live_one() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let output = fixture.output_id();
    let first = client
        .create_subsurface(parent, (0, 0))
        .expect("a subsurface");
    let second = client
        .create_subsurface(parent, (8, 8))
        .expect("another subsurface");
    for subsurface in [first, second] {
        client
            .set_subsurface_sync(subsurface, true)
            .expect("synchronized");
    }
    client.commit(parent).expect("the subsurfaces join");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().take_client_commit(output);

    let shared = PipeBuffer::new(&mut client);
    client
        .attach_subsurface_buffer(first, shared.buffer)
        .expect("the first's commit, which waits");
    client
        .attach_subsurface_buffer(second, shared.buffer)
        .expect("the second's commit, which shares the wait");
    client
        .request_frame(parent)
        .expect("the parent's commit, which takes both along");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(FENCE_WAITS), 1, "one wait, shared");
    assert_eq!(
        fixture.state_mut().take_client_commit(output),
        None,
        "the premise: the parent's commit is held by the wait"
    );

    client
        .destroy_subsurface_surface(first)
        .expect("the first's wl_surface goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    // Until the loop owner has processed what the retry of the held commits deferred.
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        fixture.state_mut().take_client_commit(output),
        None,
        "the wait still holds the second's commit"
    );
    assert_eq!(fixture.census().count(FENCE_WAITS), 1, "the wait goes on");

    shared.signal();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        fixture.state_mut().take_client_commit(output).is_some(),
        "the parent's commit applies once the fence signalled"
    );
    assert_eq!(fixture.census().count(FENCE_WAITS), 0);
    assert_eq!(fixture.census().count(CLIENTS), 1);
}

/// One batch of `client`: a new desynchronized subsurface of `parent` commits
/// `never_readable` (a wait begins) and its wl_surface is destroyed. Then what the runtime's
/// loop iteration runs after the batch's dispatch, in its order (CUDK-1): the loop's idles
/// (the retry of the client's held commits that an earlier destroy armed), then the loop
/// owner's processing of what the dispatch deferred. Returns the clients that processing
/// ended.
fn begin_and_destroy_a_wait_in_the_runtimes_order(
    fixture: &mut Fixture,
    client: &mut TestClient,
    parent: ClientToplevel,
    never_readable: &PipeBuffer,
) -> Vec<ClientId> {
    let [id] = &clients(fixture)[..] else {
        panic!("one client");
    };
    let id = id.clone();
    let waiting = client
        .create_subsurface(parent, (0, 0))
        .expect("a desynchronized subsurface");
    client
        .attach_subsurface_buffer(waiting, never_readable.buffer)
        .expect("a commit that waits");
    client
        .destroy_subsurface_surface(waiting)
        .expect("its wl_surface goes in the same batch");
    fixture
        .dispatch_requests(client)
        .expect("the batch is dispatched");
    fixture.state_mut().retry_held_commits(vec![id]);
    let deferred = fixture.state_mut().take_deferred();
    assert_eq!(
        (deferred.readiness.len(), deferred.ended_fence_waits.len()),
        (1, 0),
        "the premise: the wait ended at the retry, before its source was registered"
    );
    fixture.process_deferred_alone(deferred)
}

/// CUDK-1 (W8-R1#2 in the runtime's order): the loop runs its idles before its owner
/// processes what the dispatch deferred. So a wait whose surface its batch made and destroyed
/// ends at the retry of the held commits, before the processing; the processing then does not
/// register its source (CP2R-C1: the wait is no longer pending), and its fds go with it,
/// instead of a source left for a fence that never signals.
#[test]
fn a_wait_that_ended_before_its_registration_leaves_no_source() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let never_readable = PipeBuffer::new(&mut client);
    fixture.roundtrip(&mut client).expect("the buffer is made");

    begin_and_destroy_a_wait_in_the_runtimes_order(
        &mut fixture,
        &mut client,
        parent,
        &never_readable,
    );
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        0,
        "the source of the wait that ended before its registration went"
    );
    assert_eq!(fixture.census().count(CLIENTS), 1);
}

/// CP2's review CP2R-C1: a wait that ended before its registration is not registered at all,
/// so a loop that would refuse its source ends no client for it (nothing waits for its fence).
#[test]
fn a_wait_ended_before_a_refused_registration_ends_no_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let never_readable = PipeBuffer::new(&mut client);
    fixture.roundtrip(&mut client).expect("the buffer is made");
    fixture.state_mut().refuse_fence_registrations(1);

    let ended = begin_and_destroy_a_wait_in_the_runtimes_order(
        &mut fixture,
        &mut client,
        parent,
        &never_readable,
    );

    assert_eq!(ended, [], "no client is ended for a wait that ended");
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(fixture.census().count(FENCE_WAITS), 0);
    assert_eq!(fixture.census().count(CLIENTS), 1);
}

/// CUDK-1's loop: a client that repeats that batch leaves no source behind, however often
/// (such waits no longer count against its limits, so nothing else would end them).
#[test]
fn waits_that_end_before_their_registration_do_not_pile_up() {
    const ROUNDS: u64 = 8;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let never_readable = PipeBuffer::new(&mut client);
    fixture.roundtrip(&mut client).expect("the buffer is made");

    for _ in 0..ROUNDS {
        begin_and_destroy_a_wait_in_the_runtimes_order(
            &mut fixture,
            &mut client,
            parent,
            &never_readable,
        );
        fixture.settle(&mut [&mut client]).expect("settled");
    }
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        0,
        "the sources left by {ROUNDS} batches that each began a wait and destroyed its surface"
    );
    assert_eq!(fixture.census().count(CLIENTS), 1);
}

/// CUDK-1 through the fixture's pump, whose rounds follow the runtime's loop iterations: a
/// client that makes a subsurface, commits a buffer that never signals on it and destroys
/// it, a batch and a roundtrip at a time, has each batch dispatched in the iteration whose
/// idles retry the held commits the batch before it left. The second batch shares the
/// first one's wait, still pending then (the same buffer); each later batch begins a wait
/// that ends before its source is registered. None of the sources stays.
#[test]
fn waits_begun_and_left_batch_by_batch_leave_no_sources() {
    const BATCHES: u64 = 8;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let never_readable = PipeBuffer::new(&mut client);
    fixture.roundtrip(&mut client).expect("the buffer is made");

    for n in 0..BATCHES {
        let waiting = client
            .create_subsurface(parent, (0, 0))
            .expect("a desynchronized subsurface");
        client
            .attach_subsurface_buffer(waiting, never_readable.buffer)
            .expect("a commit that waits");
        client
            .destroy_subsurface_surface(waiting)
            .expect("its wl_surface goes");
        fixture
            .roundtrip(&mut client)
            .unwrap_or_else(|e| panic!("batch {n}: {e:?}"));
    }
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        0,
        "the sources left by {BATCHES} batches, a roundtrip each"
    );
    assert_eq!(fixture.census().count(CLIENTS), 1);
}

/// G1c-sync-7: a client whose fence wait the loop cannot register is ended outside dispatch,
/// and let go at once: its connection, surfaces and the wait go though it sends nothing more
/// (a dispatch of all clients reaches a client only on an event of its own).
#[test]
fn a_client_ended_as_its_wait_cannot_be_registered_is_let_go_at_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let mut client = fixture.connect().expect("a client");
    let toplevel = configured(&mut fixture, &mut client);
    let never_readable = PipeBuffer::new(&mut client);
    fixture.state_mut().refuse_fence_registrations(1);
    client
        .ack_configure_and_attach_buffer(toplevel, never_readable.buffer)
        .expect("the buffer commit");
    fixture
        .dispatch_requests(&client)
        .expect("the commit is dispatched");
    fixture
        .settle(&mut [])
        .expect("settled, with nothing from the client");

    let now = fixture.census();
    for key in [CLIENTS, SURFACES, TOPLEVELS, FENCE_WAITS] {
        assert_eq!(now.count(key), base.count(key), "{}", key.name());
    }
    drop(client);
    fixture.settle(&mut []).expect("settled");
}

/// G1c-sync-7: a client ended outside dispatch stays in the display until a dispatch lets it
/// go; a fence of its that signalled before its end, whose wait the loop sees after it,
/// applies none of its commits.
#[test]
fn a_fence_seen_after_its_client_was_ended_applies_nothing() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = configured(&mut fixture, &mut client);
    let buffer = PipeBuffer::new(&mut client);
    client
        .ack_configure_and_attach_buffer(toplevel, buffer.buffer)
        .expect("a commit that waits");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(FENCE_WAITS), 1);
    let [id] = &clients(&fixture)[..] else {
        panic!("one client");
    };

    buffer.signal();
    crate::protocols::no_memory::end_client(
        &fixture.state().display,
        id,
        "ended by the test".to_owned(),
    );
    fixture.settle(&mut []).expect("settled");
    assert_eq!(fixture.state().windows().len(), 1, "not let go yet");
    assert!(
        !is_mapped(&fixture),
        "the ended client's commit was applied"
    );
}

/// W8-R1#6 (G1c-sync-7): a client whose fence wait the loop refuses is ended once, and its
/// other waits go with it at once, with no loop dispatch: the one the processing registered
/// before (its source is removed) and those after it in the same processing (never
/// registered).
#[test]
fn a_refused_fence_registration_leaves_no_wait_and_one_end() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let mut client = fixture.connect().expect("a client");
    let toplevels: Vec<_> = (0..3)
        .map(|_| configured(&mut fixture, &mut client))
        .collect();
    let buffers: Vec<_> = (0..3).map(|_| PipeBuffer::new(&mut client)).collect();
    fixture
        .roundtrip(&mut client)
        .expect("the buffers are made");
    for (toplevel, buffer) in toplevels.iter().zip(&buffers) {
        client
            .ack_configure_and_attach_buffer(*toplevel, buffer.buffer)
            .expect("a commit that waits");
    }
    fixture
        .dispatch_requests(&client)
        .expect("the commits are dispatched");
    let mut deferred = fixture.state_mut().take_deferred();
    assert_eq!(
        deferred.readiness.len(),
        3,
        "the premise: three waits of one client, processed together"
    );
    for later in &mut deferred.readiness[1..] {
        later.refused = true;
    }

    let ended = fixture.process_deferred_alone(deferred);
    assert_eq!(
        (fixture.census().count(FENCE_WAITS), ended.len()),
        (0, 1),
        "the ended client's waits and its ends"
    );
    // Let go at once by the processing, so no hang-up of its socket is waited for below.
    assert_eq!(fixture.census().count(CLIENTS), base.count(CLIENTS));
    drop(client);
    fixture.settle(&mut []).expect("settled");
    assert_census_eq!(base, fixture.census());
}

/// G1c-sync-13: the time a commit was held for its fence is the commit's own. An earlier
/// commit of the surface held by its commit timer, which applies first, waited for no
/// fence; the later commit held for its fence tells its own wait.
#[test]
fn a_commit_applied_before_one_held_for_its_fence_did_not_wait_for_it() {
    let t0 = MonotonicClock.now();
    let at = |ms: u64| -> MonoTime { t0.checked_add(Duration::from_millis(ms)).expect("a time") };
    let pin = Pin::at(t0);
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client
        .create_commit_timer(toplevel)
        .expect("a commit timer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().take_client_commit(output);

    client
        .set_commit_timestamp(toplevel, at(50).since_origin())
        .expect("a timestamp");
    client
        .request_frame(toplevel)
        .expect("a commit its timer holds");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    pin.set(at(10));
    let buffer = PipeBuffer::new(&mut client);
    client
        .attach_buffer(toplevel, buffer.buffer)
        .expect("a commit held for its fence");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(FENCE_WAITS), 1);
    assert_eq!(
        fixture.state_mut().take_client_commit(output),
        None,
        "both held"
    );

    pin.set(at(40));
    let _ = fixture
        .state_mut()
        .send_frame_callbacks(output, at(40), Some(FRAME_60));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let timed = fixture
        .state_mut()
        .take_client_commit(output)
        .expect("the timed commit applies");
    assert_eq!(timed.fence_wait, None, "it waited for no fence: {timed:?}");

    pin.set(at(70));
    buffer.signal();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let fenced = fixture
        .state_mut()
        .take_client_commit(output)
        .expect("applied once its fence signalled");
    assert_eq!(
        fenced.fence_wait,
        Some(Duration::from_millis(60)),
        "from its request: {fenced:?}"
    );
}

/// W8-R1#8 (A5 x G2): an orphan the fallback paced, made a synchronized subsurface of its
/// mapped window again, whose first commit waits for its fence and applies with its parent's:
/// its output tells the time the commit waited, from the subsurface's request, though the
/// subsurface's commit applies before its parent's (which would give the tree its pacer).
#[test]
fn a_resynced_orphans_first_commit_keeps_its_fence_wait() {
    let t0 = MonotonicClock.now();
    let at = |ms: u64| -> MonoTime { t0.checked_add(Duration::from_millis(ms)).expect("a time") };
    let pin = Pin::at(t0);
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(parent, (0, 0))
        .expect("a subsurface");
    client.commit(parent).expect("the subsurface joins");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let child = get_children(&only_window_surface(&fixture))
        .into_iter()
        .next()
        .expect("the subsurface's wl_surface");
    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().pace_waiting_orphans();

    client
        .make_subsurface_again(subsurface, parent)
        .expect("a synchronized subsurface again");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().paced_output(&child),
        None,
        "the premise: the fallback paces the former orphan, a subsurface again"
    );
    fixture.state_mut().take_client_commit(output);

    let buffer = PipeBuffer::new(&mut client);
    pin.set(at(10));
    client
        .attach_subsurface_buffer(subsurface, buffer.buffer)
        .expect("its first commit, which waits");
    client
        .request_frame(parent)
        .expect("the parent's commit, which takes it along");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(FENCE_WAITS), 1);
    assert_eq!(fixture.state_mut().take_client_commit(output), None, "held");

    pin.set(at(70));
    buffer.signal();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let commit = fixture
        .state_mut()
        .take_client_commit(output)
        .expect("applied once its fence signalled");
    assert_eq!(
        commit.fence_wait,
        Some(Duration::from_millis(60)),
        "from the subsurface's request: {commit:?}"
    );
}

/// CP2's review CP2R-C2: a wait is held by its waiting surfaces as objects, not by their
/// protocol ids. A surface that takes the id of a destroyed waiting surface in the batch the
/// retry of the held commits follows (the runtime's order, which the fixture's pump keeps)
/// does not keep the destroyed one's wait: it ends, with its source and fds.
#[test]
fn a_surface_that_takes_a_waiting_surfaces_id_does_not_hold_its_wait() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let waiting = client
        .create_subsurface(parent, (0, 0))
        .expect("a desynchronized subsurface");
    client.commit(parent).expect("the subsurface joins");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let never_readable = PipeBuffer::new(&mut client);
    client
        .attach_subsurface_buffer(waiting, never_readable.buffer)
        .expect("the waiting commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(FENCE_WAITS), 1, "it waits");
    let id = client.subsurface_protocol_id(waiting).expect("its id");
    client
        .destroy_subsurface_surface(waiting)
        .expect("its wl_surface goes");
    fixture
        .roundtrip(&mut client)
        .expect("its id is free again");
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        1,
        "the premise: the retry of the held commits has not run yet"
    );

    let _reused = client
        .create_subsurface_on_id(parent, id)
        .expect("a desynchronized subsurface")
        .expect("a new surface takes the destroyed one's id");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.settle(&mut [&mut client]).expect("settled");

    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        0,
        "the destroyed surface's wait ended"
    );
    assert_eq!(fixture.census().count(CLIENTS), 1);
}

/// G1c-sync-5's residual (W7's notes), checked: Smithay holds a transaction behind an
/// earlier held one only through surfaces that are alive (`TransactionQueue::take_ready`),
/// and a surface whose protocol id a new surface took is not (its object is gone). So the
/// new surface's commits apply at once, and kokeWM does not count them against the
/// destroyed surface's wait, which goes on while another surface's commit shares it (CUDK-2:
/// with no such surface the wait ends with the destroyed one, W8-R1#2, and nothing is left
/// to tell the two surfaces apart).
#[test]
fn a_surface_that_takes_a_destroyed_waiting_surfaces_id_is_not_held_behind_its_wait() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let parent = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let waiting = client
        .create_subsurface(parent, (0, 0))
        .expect("a desynchronized subsurface");
    let sharing = client
        .create_subsurface(parent, (8, 8))
        .expect("another desynchronized subsurface");
    client.commit(parent).expect("the subsurfaces join");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let never_readable = PipeBuffer::new(&mut client);
    client
        .attach_subsurface_buffer(waiting, never_readable.buffer)
        .expect("the waiting commit");
    client
        .attach_subsurface_buffer(sharing, never_readable.buffer)
        .expect("a commit that shares its wait");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(FENCE_WAITS), 1, "one wait, shared");
    let id = client.subsurface_protocol_id(waiting).expect("its id");
    client
        .destroy_subsurface_surface(waiting)
        .expect("its wl_surface goes");
    fixture
        .roundtrip(&mut client)
        .expect("its id is free again");
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        1,
        "the premise: the wait goes on, for the surface that shares it"
    );

    let reused = client
        .create_subsurface_on_id(parent, id)
        .expect("a desynchronized subsurface")
        .expect("a new surface takes the destroyed one's id");
    client.commit(parent).expect("the new subsurface joins");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let surface = get_children(&only_window_surface(&fixture))
        .into_iter()
        .find(|s| s.id().protocol_id() == id)
        .expect("the new surface, a child of the window");
    let applied = || with_states(&surface, crate::app::frame_loop::applied);
    let before = applied();

    let commits = 2 * MAX_TREE_COMMITS_WHILE_WAITING;
    for _ in 0..commits {
        client
            .commit_subsurface(reused)
            .expect("a commit of the new surface");
    }
    fixture.roundtrip(&mut client).expect("still connected");
    assert_eq!(applied() - before, commits, "each applies at once");
    assert_eq!(fixture.census().count(CLIENTS), 1);
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        1,
        "the shared wait goes on"
    );
}
