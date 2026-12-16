// SPDX-License-Identifier: GPL-3.0-or-later
//! The live dmabufs by release state, and the commits queued with one, through a compositor
//! (L2; judgment-log 135, F3): what the census and the holders line tell of who keeps the
//! buffers. And the buffers Smithay held in a queue that nothing would apply any more: those
//! of an orphaned subsurface (its wl_subsurface destroyed, its wl_surface kept; F6) and of a
//! destroyed surface's queue (F5).

use std::os::fd::OwnedFd;

use koke_resource::census::CensusSnapshot;
use koke_time::MonoTime;

use crate::app::census_keys::{
    DMABUF_ATTACHED_UNRELEASED, DMABUF_BUFFERS, DMABUF_NEVER_ATTACHED, DMABUF_RELEASED_IDLE,
};
use crate::testkit::client::{
    ClientBuffer, ClientSubsurface, ClientToplevel, DMABUF_PLANE_LEN, DmabufCreate, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;

fn plane() -> OwnedFd {
    let fd = rustix::fs::memfd_create("release-state", rustix::fs::MemfdFlags::CLOEXEC)
        .expect("a memfd");
    rustix::fs::ftruncate(&fd, DMABUF_PLANE_LEN).expect("its size");
    fd
}

fn dmabuf(client: &mut TestClient) -> ClientBuffer {
    client
        .create_dmabuf(plane(), DmabufCreate::Immediate)
        .expect("a dmabuf")
}

fn now() -> MonoTime {
    koke_time::Clock::now(&crate::app::clock::MonotonicClock)
}

/// The live buffers as the census splits them once swept: never attached, attached and
/// unreleased, released and idle.
fn split(fixture: &mut Fixture) -> [u64; 3] {
    fixture.state_mut().sweep_dmabuf_buffers(now());
    let census: CensusSnapshot = fixture.census();
    [
        DMABUF_NEVER_ATTACHED,
        DMABUF_ATTACHED_UNRELEASED,
        DMABUF_RELEASED_IDLE,
    ]
    .map(|key| census.count(key))
}

/// J-10124/J-10125: A shown, then replaced by B (Smithay releases A as the renderer state lets
/// go of it), and C never attached: A is released and idle, B attached and unreleased, C
/// never attached; the split partitions `app.dmabuf_buffers`, and destroying them all
/// leaves none.
#[test]
fn a_replaced_buffer_is_released_and_idle_a_shown_one_unreleased_a_new_one_never_attached() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    fixture.roundtrip(&mut client).expect("configured");
    let (a, b, c) = (
        dmabuf(&mut client),
        dmabuf(&mut client),
        dmabuf(&mut client),
    );
    client
        .ack_configure_and_attach_buffer(toplevel, a)
        .expect("A shown");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        split(&mut fixture),
        [2, 1, 0],
        "A attached, B and C not yet"
    );

    client.attach_buffer(toplevel, b).expect("B replaces A");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(client.is_dmabuf_released(a), "the premise: A was released");
    assert_eq!(split(&mut fixture), [1, 1, 1]);
    assert_eq!(fixture.census().count(DMABUF_BUFFERS), 3);
    for buffer in [a, b, c] {
        client.destroy_dmabuf(buffer).expect("destroyed");
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(split(&mut fixture), [0, 0, 0]);
}

/// J-10124: a synchronized subsurface commits B1, then B2 before its parent commits: both are
/// queued, unreleased. The parent's commit applies them in turn, and B2 replaces B1 before
/// B1 is ever shown (Smithay's `merge_into` releases it): B1 counts as released, B2 as
/// attached and unreleased.
#[test]
fn a_synchronized_subsurfaces_buffer_replaced_in_its_queue_counts_as_released() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client.commit(toplevel).expect("the subsurface applies");
    client
        .set_subsurface_sync(subsurface, true)
        .expect("synchronized");
    let (b1, b2) = (dmabuf(&mut client), dmabuf(&mut client));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client
        .attach_subsurface_buffer(subsurface, b1)
        .expect("B1 queued");
    client
        .attach_subsurface_buffer(subsurface, b2)
        .expect("B2 queued behind it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!client.is_dmabuf_released(b1));
    assert_eq!(split(&mut fixture), [0, 2, 0], "both queued");

    client
        .commit(toplevel)
        .expect("the parent's commit applies them");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(
        client.is_dmabuf_released(b1),
        "the premise: B1 was released"
    );
    assert!(!client.is_dmabuf_released(b2));
    assert_eq!(split(&mut fixture), [0, 1, 1]);
}

/// The holders line's `queued:` of the only client.
fn queued(fixture: &Fixture) -> String {
    holders_field(fixture, "queued")
}

/// The holders line's `NAME:` of the only client.
fn holders_field(fixture: &Fixture, name: &str) -> String {
    let ((), log) = capture(|| fixture.state().log_dmabuf_holders());
    let lines = log.lines("dmabuf holders");
    assert_eq!(lines.len(), 1, "{log:?}");
    let top = lines[0].field("top").expect("a top field").to_owned();
    let prefix = format!("{name}:");
    top.split(',')
        .find_map(|field| field.strip_prefix(prefix.as_str()))
        .unwrap_or_else(|| panic!("no {name} in {top}"))
        .to_owned()
}

/// J-10126: a commit held by its buffer's fence wait (a pipe stands in for the plane: its
/// fence signals with a byte) is queued with its dmabuf until the fence signals and it
/// applies.
#[test]
fn a_commit_held_by_its_fence_is_queued_until_it_applies() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let (read, writer) = rustix::pipe::pipe().expect("a pipe");
    let buffer = client
        .create_dmabuf(read, DmabufCreate::Immediate)
        .expect("a dmabuf");

    client
        .attach_buffer(toplevel, buffer)
        .expect("a commit that waits");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(queued(&fixture), "1");
    rustix::io::write(&writer, b"x").expect("the fence signals");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(queued(&fixture), "0");
}

/// A toplevel and a subsurface of it that showed `shown`, whose wl_subsurface the client then
/// destroyed: the subsurface is an orphan now.
fn orphan(
    fixture: &mut Fixture,
    client: &mut TestClient,
    shown: ClientBuffer,
) -> (ClientToplevel, ClientSubsurface) {
    let toplevel = fixture.map_toplevel(client).expect("a toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .attach_subsurface_buffer(subsurface, shown)
        .expect("it shows its buffer");
    client.commit(toplevel).expect("the subsurface applies");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .destroy_subsurface_role(subsurface)
        .expect("its wl_subsurface destroyed");
    (toplevel, subsurface)
}

/// F6 (J-10132): an orphaned subsurface is desynchronized, as a surface of no parent is: what
/// it commits after its wl_subsurface is destroyed applies at once, so the buffers it
/// replaces are released. A was shown, B replaced it and C replaced B: A and B are released,
/// C is the orphan's buffer.
#[test]
fn an_orphaned_subsurfaces_replaced_buffers_are_released() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (a, b, c) = (
        dmabuf(&mut client),
        dmabuf(&mut client),
        dmabuf(&mut client),
    );
    let (_, subsurface) = orphan(&mut fixture, &mut client, a);

    client
        .attach_subsurface_buffer(subsurface, b)
        .expect("B replaces A");
    client
        .attach_subsurface_buffer(subsurface, c)
        .expect("C replaces B");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let released = [a, b, c].map(|buffer| client.is_dmabuf_released(buffer));
    assert_eq!(released, [true, true, false], "A, B, C released");
    assert_eq!(split(&mut fixture), [0, 1, 2]);
    assert_eq!(queued(&fixture), "0");
}

/// judgment-log 135.7: what an orphan's tree shows (or queues) is its client's to keep,
/// unmapped (wl_subsurface.destroy only unmaps it), not a release kokeWM withholds: the
/// holders line tells it as `orphan_held`, a part of `unreleased` and `queued`. C, shown by
/// the orphan, is unreleased and held by it; destroying the orphan's wl_surface lets go of C,
/// whose wl_buffer the client keeps.
#[test]
fn an_orphans_shown_buffer_is_told_as_orphan_held() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let c = dmabuf(&mut client);
    let (_, subsurface) = orphan(&mut fixture, &mut client, c);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(split(&mut fixture), [0, 1, 0], "C shown, unreleased");
    assert_eq!(holders_field(&fixture, "orphan_held"), "1");

    client
        .destroy_subsurface_surface(subsurface)
        .expect("the orphan's wl_surface destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(client.is_dmabuf_released(c), "the premise: C released");
    assert_eq!(split(&mut fixture), [0, 0, 1]);
    assert_eq!(holders_field(&fixture, "orphan_held"), "0");
}

/// F6: a synchronized subsurface commits B1 and B2 while its parent is idle; destroying its
/// wl_subsurface desynchronizes it, which applies what it queued (wl_surface.commit: its
/// queued updates become desynchronized ones): B2 replaces B1, which is released.
#[test]
fn destroying_a_synchronized_subsurface_applies_what_it_queued() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client.commit(toplevel).expect("the subsurface applies");
    client
        .set_subsurface_sync(subsurface, true)
        .expect("synchronized");
    let (b1, b2) = (dmabuf(&mut client), dmabuf(&mut client));
    client
        .attach_subsurface_buffer(subsurface, b1)
        .expect("B1 queued");
    client
        .attach_subsurface_buffer(subsurface, b2)
        .expect("B2 queued behind it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        queued(&fixture),
        "2",
        "the premise: both wait for the parent"
    );

    client
        .destroy_subsurface_role(subsurface)
        .expect("its wl_subsurface destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(queued(&fixture), "0", "applied");
    assert!(client.is_dmabuf_released(b1));
    assert!(!client.is_dmabuf_released(b2));
    assert_eq!(split(&mut fixture), [0, 1, 1]);
}

/// F6: a surface made a subsurface again is synchronized, as every new subsurface starts:
/// its commit waits for its parent's, though the orphan it was had been desynchronized.
#[test]
fn a_surface_made_a_subsurface_again_is_synchronized() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (a, d) = (dmabuf(&mut client), dmabuf(&mut client));
    let (toplevel, subsurface) = orphan(&mut fixture, &mut client, a);
    client
        .make_subsurface_again(subsurface, toplevel)
        .expect("a subsurface again");

    client
        .attach_subsurface_buffer(subsurface, d)
        .expect("D committed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(queued(&fixture), "1", "D waits for the parent's commit");
    assert!(!client.is_dmabuf_released(a));

    client.commit(toplevel).expect("the parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(queued(&fixture), "0");
    assert!(client.is_dmabuf_released(a), "D replaced A");
}

/// F5 and F6 (plan E15): a client may destroy a subsurface's wl_surface before its
/// wl_subsurface. The surface's queue goes with it, its buffers released once each, and the
/// wl_subsurface destroyed afterwards finds no surface to apply.
#[test]
fn a_subsurfaces_surface_destroyed_first_releases_its_queue() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client.commit(toplevel).expect("the subsurface applies");
    client
        .set_subsurface_sync(subsurface, true)
        .expect("synchronized");
    let (b1, b2) = (dmabuf(&mut client), dmabuf(&mut client));
    client
        .attach_subsurface_buffer(subsurface, b1)
        .expect("B1 queued");
    client
        .attach_subsurface_buffer(subsurface, b2)
        .expect("B2 queued behind it");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client
        .destroy_subsurface_surface(subsurface)
        .expect("its wl_surface destroyed");
    client
        .destroy_subsurface_role(subsurface)
        .expect("then its wl_subsurface");
    fixture.roundtrip(&mut client).expect("still connected");

    assert_eq!(
        [b1, b2].map(|buffer| client.dmabuf_releases(buffer)),
        [1, 1]
    );
    client.commit(toplevel).expect("the parent goes on");
    fixture.roundtrip(&mut client).expect("still connected");
}

/// A dmabuf whose one plane is a pipe: its fence stays pending while `writer` lives and
/// writes nothing.
fn never_ready(client: &mut TestClient) -> (ClientBuffer, OwnedFd) {
    let (read, writer) = rustix::pipe::pipe().expect("a pipe");
    let buffer = client
        .create_dmabuf(read, DmabufCreate::Immediate)
        .expect("a dmabuf");
    (buffer, writer)
}

/// F5 (J-10131): a toplevel's commits of B and then C are held behind B's fence wait when the
/// client destroys the toplevel: the surface's queue goes with it, and B and C are released
/// once each.
#[test]
fn a_destroyed_surfaces_queued_buffers_are_released_once_each() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let ((b, _writer), c) = (never_ready(&mut client), dmabuf(&mut client));
    client
        .attach_buffer(toplevel, b)
        .expect("B waits for its fence");
    client.attach_buffer(toplevel, c).expect("C held behind it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(queued(&fixture), "2", "the premise: both held");

    client.destroy_toplevel(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!([b, c].map(|buffer| client.dmabuf_releases(buffer)), [1, 1]);
}

/// F5: a buffer the destroyed surface had queued twice is released once.
#[test]
fn a_buffer_queued_twice_is_released_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let (b, _writer) = never_ready(&mut client);
    client
        .attach_buffer(toplevel, b)
        .expect("B waits for its fence");
    client
        .attach_buffer(toplevel, b)
        .expect("B again, held behind it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(queued(&fixture), "2", "the premise: both held");

    client.destroy_toplevel(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.dmabuf_releases(b), 1);
}

/// The renderer's `Buffer` of the toplevel of the only window: what a frame in flight holds
/// of the buffer it shows.
fn shown(fixture: &Fixture) -> smithay::backend::renderer::utils::Buffer {
    let (_, record) = fixture
        .state()
        .windows()
        .iter()
        .next()
        .expect("the toplevel");
    let toplevel = record.window().toplevel().expect("a Wayland toplevel");
    smithay::backend::renderer::utils::with_renderer_surface_state(toplevel.wl_surface(), |s| {
        s.buffer().cloned()
    })
    .flatten()
    .expect("the shown buffer")
}

/// C6-1 (judgment-log 145, amending J-10211): the shown A, committed again behind the
/// never-ready N, is released once its last user lets go of it, not as its surface is
/// destroyed: while a frame (a clone of the renderer's `Buffer`) still holds A, the destroy
/// releases N alone, and A once that clone goes (patch 15 released A at the destroy, and
/// again as the clone went).
#[test]
fn a_shown_buffer_queued_again_is_released_once_its_last_user_goes() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let a = dmabuf(&mut client);
    client.attach_buffer(toplevel, a).expect("A shown");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (n, _writer) = never_ready(&mut client);
    client
        .attach_buffer(toplevel, n)
        .expect("N waits for its fence");
    client
        .attach_buffer(toplevel, a)
        .expect("A again, held behind it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(queued(&fixture), "2", "the premise: both held");
    let in_flight = shown(&fixture);

    client.destroy_toplevel(toplevel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let at_the_destroy = [n, a].map(|buffer| client.dmabuf_releases(buffer));
    drop(in_flight);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        (at_the_destroy, client.dmabuf_releases(a)),
        ([1, 0], 1),
        "([N, A] released at the destroy, A after the frame let go)"
    );
}
