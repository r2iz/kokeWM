// SPDX-License-Identifier: GPL-3.0-or-later
//! (5) and (9): with explicit sync, a buffer's release points signal only once its holds
//! retired (Smithay's patch 2 signals them when the buffer's last copy goes).

use std::os::fd::{AsFd, OwnedFd};

use koke_gpu::testing::GpuTestEnv;
use koke_resource::census::Census;
use smithay::backend::renderer::utils::{Buffer, with_renderer_surface_state};

use super::super::{ScanoutHolds, ScanoutPlane, f};
use crate::app::explicit_sync::open_import_device;
use crate::testkit::client::{
    ClientBuffer, ClientTimeline, ClientToplevel, DmabufCreate, TestClient, TimelinePoint,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::timeline::TestTimeline;

/// A toplevel with explicit sync whose dmabufs a fake output scans out. Its acquire points
/// are signalled ahead and its buffers are readable pipes as planes, so each commit applies
/// at once.
struct Explicit {
    env: GpuTestEnv,
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    _acquire: TestTimeline,
    acquire_on: ClientTimeline,
    acquired: u64,
    writers: Vec<OwnedFd>,
    configured: bool,
    holds: ScanoutHolds,
}

impl Explicit {
    const ACQUIRE_POINTS: u64 = 16;

    fn new(test: &str) -> Self {
        let env = GpuTestEnv::new(test);
        let node = env.device().info().render_node;
        let mut fixture = Fixture::new().expect("a fixture");
        let device = open_import_device(node).expect("the render node");
        assert!(fixture.state_mut().offer_explicit_sync(device));
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("configured");
        let acquire = TestTimeline::new(node).expect("a timeline");
        acquire
            .signal(Self::ACQUIRE_POINTS)
            .expect("the client's work is done");
        let acquire_on = client
            .import_timeline(acquire.export().expect("its fd").as_fd())
            .expect("imported");
        let census: Census = fixture.state().census().clone();
        Self {
            env,
            fixture,
            client,
            toplevel,
            _acquire: acquire,
            acquire_on,
            acquired: 0,
            writers: Vec::new(),
            configured: false,
            holds: ScanoutHolds::new(&census),
        }
    }

    /// A release timeline of the client's.
    fn release_timeline(&mut self) -> (TestTimeline, ClientTimeline) {
        let timeline = TestTimeline::new(self.env.device().info().render_node).expect("a timeline");
        let imported = self
            .client
            .import_timeline(timeline.export().expect("its fd").as_fd())
            .expect("imported");
        (timeline, imported)
    }

    /// A dmabuf whose implicit fence has signalled.
    fn buffer(&mut self) -> ClientBuffer {
        let (plane, writer) = rustix::pipe::pipe().expect("a pipe");
        rustix::io::write(&writer, b"x").expect("the fence signals");
        self.writers.push(writer);
        self.client
            .create_dmabuf(plane, DmabufCreate::Immediate)
            .expect("a dmabuf")
    }

    /// Commits `buffer` with the next acquire point and `release`'s point `point`; returns
    /// Smithay's copy of the buffer the surface then shows.
    fn commit(&mut self, buffer: ClientBuffer, release: ClientTimeline, point: u64) -> Buffer {
        self.acquired += 1;
        assert!(self.acquired <= Self::ACQUIRE_POINTS);
        let acquire = TimelinePoint {
            timeline: self.acquire_on,
            point: self.acquired,
        };
        let release = TimelinePoint {
            timeline: release,
            point,
        };
        self.client
            .set_sync_points(self.toplevel, acquire, release)
            .expect("sync points");
        if self.configured {
            self.client.attach_buffer(self.toplevel, buffer)
        } else {
            self.configured = true;
            self.client
                .ack_configure_and_attach_buffer(self.toplevel, buffer)
        }
        .expect("a commit");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        let (_, record) = self
            .fixture
            .state()
            .windows()
            .iter()
            .next()
            .expect("the toplevel");
        let toplevel = record.window().toplevel().expect("a Wayland toplevel");
        with_renderer_surface_state(toplevel.wl_surface(), |s| s.buffer().cloned())
            .flatten()
            .expect("the committed buffer")
    }

    /// A frame `id` whose primary plane scans out `buffer`, queued and flipped.
    fn scan_out(&mut self, id: u64, buffer: &Buffer) {
        self.holds
            .drawn(vec![(ScanoutPlane::Primary, buffer.clone())]);
        self.holds.queued(f(id));
        self.holds.flipped(f(id));
    }

    fn finish(self) {
        let Self {
            env,
            fixture,
            client,
            holds,
            ..
        } = self;
        drop((holds, client, fixture));
        env.finish();
    }
}

/// (5) The release point of a buffer scanned out signals once the flip that replaced it is
/// seen, not when the client's next commit replaces it.
#[test]
fn a_release_point_signals_on_the_replacing_flip() {
    let mut s = Explicit::new("a_release_point_signals_on_the_replacing_flip");
    let (release_a, release_a_on) = s.release_timeline();
    let (release_b, release_b_on) = s.release_timeline();
    let (a, b) = (s.buffer(), s.buffer());
    let shown = s.commit(a, release_a_on, 1);
    s.scan_out(1, &shown);
    drop(shown);

    let shown = s.commit(b, release_b_on, 1);
    assert_eq!(release_a.signalled().expect("a query"), 0, "a is on screen");
    s.holds.drawn(vec![(ScanoutPlane::Primary, shown.clone())]);
    s.holds.queued(f(2));
    drop(shown);
    assert_eq!(
        release_a.signalled().expect("a query"),
        0,
        "not flipped yet"
    );

    s.holds.flipped(f(2));
    assert_eq!(release_a.signalled().expect("a query"), 1, "on the flip");
    assert_eq!(release_b.signalled().expect("a query"), 0, "b is on screen");
    s.finish();
}

/// (9) The same `wl_buffer` committed again with another release point is the same Smithay
/// buffer: scanned out again, both points wait until a flip replaces it for good.
#[test]
fn a_buffer_committed_again_signals_both_points_on_the_flip_that_replaces_it() {
    let mut s =
        Explicit::new("a_buffer_committed_again_signals_both_points_on_the_flip_that_replaces_it");
    let (release_a, release_a_on) = s.release_timeline();
    let (_release_b, release_b_on) = s.release_timeline();
    let (a, b) = (s.buffer(), s.buffer());
    let first = s.commit(a, release_a_on, 1);
    s.scan_out(1, &first);
    drop(first);

    let again = s.commit(a, release_a_on, 2);
    s.scan_out(2, &again);
    drop(again);
    assert_eq!(
        release_a.signalled().expect("a query"),
        0,
        "a is on screen again"
    );

    let shown = s.commit(b, release_b_on, 1);
    assert_eq!(release_a.signalled().expect("a query"), 0, "a is on screen");
    s.scan_out(3, &shown);
    drop(shown);
    assert_eq!(
        release_a.signalled().expect("a query"),
        2,
        "both commits of a, on the flip"
    );
    s.finish();
}
