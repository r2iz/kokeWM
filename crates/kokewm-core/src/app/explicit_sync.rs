// SPDX-License-Identifier: GPL-3.0-or-later
//! Explicit sync for client dmabufs (linux-drm-syncobj-v1): the global, and the acquire
//! points that commits wait for.
//!
//! The global is offered only on a DRM device that can wait for a timeline point in the
//! event loop (`supports_syncobj_eventfd`, which needs timeline syncobjs): the renderer's
//! render node, opened for it. A commit that attaches a dmabuf with an acquire point waits
//! for that point instead of the buffer's implicit fence (`app::implicit_sync` holds the
//! commit), so the renderer samples the buffer only after the client's work is done. Smithay
//! signals a buffer's release point when the last copy of its `Buffer` goes, and
//! `app::in_flight` keeps that copy until the GPU has finished the frames that sample it.

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;

use koke_gpu::DrmNodeId;
use smithay::backend::drm::{DrmDeviceFd, DrmNode};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::DeviceFd;
use smithay::wayland::compositor::with_states;
use smithay::wayland::drm_syncobj::{
    DrmSyncPoint, DrmSyncobjCachedState, DrmSyncobjHandler, DrmSyncobjState,
    supports_syncobj_eventfd,
};

use super::State;

impl State {
    /// Offers explicit sync (wp_linux_drm_syncobj_manager_v1), `device` importing the
    /// clients' timelines and waiting for their points, if it can wait for a timeline point;
    /// true if explicit sync is offered. Once offered, later calls keep the first device.
    pub(crate) fn offer_explicit_sync(&mut self, device: DrmDeviceFd) -> bool {
        if !supports_syncobj_eventfd(&device) {
            return false;
        }
        let present = &mut self.globals.present;
        if present.syncobj.is_none() {
            present.syncobj = Some(DrmSyncobjState::new::<Self>(&self.display, device));
        }
        true
    }

    /// Offers explicit sync on the render node `node` (the renderer's), and logs whether it
    /// did.
    pub(crate) fn offer_explicit_sync_on(&mut self, node: DrmNodeId) {
        match open_import_device(node).map(|device| self.offer_explicit_sync(device)) {
            Ok(true) => tracing::info!(?node, "explicit sync offered"),
            Ok(false) => tracing::info!(
                ?node,
                "explicit sync not offered: the device cannot wait for timeline points"
            ),
            Err(e) => tracing::warn!(%e, ?node, "explicit sync not offered"),
        }
    }
}

/// Opens the render node `node` as the device that imports the clients' timelines.
///
/// Smithay's `DrmDeviceFd` does not ask a render node for the DRM master (upstream 30eb0c8;
/// the earlier pin 928d4a9 did, and logged one WARN "Unable to become drm master" here).
pub(crate) fn open_import_device(node: DrmNodeId) -> io::Result<DrmDeviceFd> {
    let path = DrmNode::from_dev_id(node.as_dev())
        .map_err(io::Error::other)?
        .dev_path()
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let file = File::options().read(true).write(true).open(path)?;
    Ok(DrmDeviceFd::new(DeviceFd::from(OwnedFd::from(file))))
}

/// The acquire point that `surface`'s pending commit sets, if any.
pub(super) fn pending_acquire_point(surface: &WlSurface) -> Option<DrmSyncPoint> {
    with_states(surface, |states| {
        states
            .cached_state
            .get::<DrmSyncobjCachedState>()
            .pending()
            .acquire_point
            .clone()
    })
}

impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.globals.present.syncobj.as_mut()
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use rustix::fs::{MemfdFlags, memfd_create};
    use smithay::backend::drm::DrmDeviceFd;
    use smithay::utils::DeviceFd;

    use crate::testkit::fixture::Fixture;

    /// Explicit sync is offered only on a device that can wait for timeline points: an fd
    /// that is no DRM device gets no global, and clients see none.
    #[test]
    fn a_device_that_cannot_wait_for_timeline_points_offers_no_global() {
        let mut fixture = Fixture::new().expect("a fixture");
        let memfd = memfd_create("kokewm-not-a-drm-device", MemfdFlags::CLOEXEC).expect("a memfd");

        let offered = fixture
            .state_mut()
            .offer_explicit_sync(DrmDeviceFd::new(DeviceFd::from(memfd)));

        assert!(!offered);
        let mut client = fixture.connect().expect("a client");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!client.has_explicit_sync());
    }
}

/// Explicit sync with real timelines on the render node of the GPU tests: a client's
/// timelines and the compositor's import device are DRM syncobjs, which only a DRM device
/// makes. No GPU work runs.
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use std::io;
    use std::num::NonZeroU32;
    use std::os::fd::{AsFd, OwnedFd};

    use koke_gpu::testing::GpuTestEnv;
    use smithay::backend::drm::DrmDeviceFd;
    use smithay::reexports::drm::control::{Device as _, syncobj};

    use super::open_import_device;
    use crate::app::census_keys::FENCE_WAITS;
    use crate::assert_census_eq;
    use crate::testkit::client::{
        ClientTimeline, ClientToplevel, DmabufCreate, TestClient, TimelinePoint,
    };
    use crate::testkit::fixture::Fixture;
    use crate::testkit::timeline::TestTimeline;

    /// A fixture that offers explicit sync on the test device's render node.
    fn explicit_sync(env: &GpuTestEnv) -> Fixture {
        explicit_sync_with_device(env).0
    }

    /// A fixture that offers explicit sync on the test device's render node, and its import
    /// device (the same open file), whose syncobj handles a test can look at.
    fn explicit_sync_with_device(env: &GpuTestEnv) -> (Fixture, DrmDeviceFd) {
        let mut fixture = Fixture::new().expect("a fixture");
        let device = open_import_device(env.device().info().render_node).expect("the node");
        assert!(
            fixture.state_mut().offer_explicit_sync(device.clone()),
            "the render node waits for timeline points"
        );
        (fixture, device)
    }

    /// The syncobj handles that exist on the import `device`. The kernel gives an open file
    /// the lowest free handle from 1 on, so a test's few imports are among the first; a
    /// handle that does not exist fails a query with ENOENT.
    fn syncobj_handles(device: &DrmDeviceFd) -> Vec<u32> {
        (1..=16)
            .filter(|&raw| {
                let handle = syncobj::Handle::from(NonZeroU32::new(raw).expect("from 1 on"));
                match device.syncobj_timeline_query(&[handle], &mut [0], false) {
                    Ok(()) => true,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => false,
                    Err(e) => panic!("a syncobj query: {e}"),
                }
            })
            .collect()
    }

    /// A client of `fixture` with a configured toplevel.
    fn client_with_toplevel(fixture: &mut Fixture) -> (TestClient, ClientToplevel) {
        let mut client = fixture.connect().expect("a client");
        assert!(client.has_explicit_sync());
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("configured");
        (client, toplevel)
    }

    /// A timeline of `client`, and the client's handle of it.
    fn timeline(env: &GpuTestEnv, client: &mut TestClient) -> (TestTimeline, ClientTimeline) {
        let timeline = TestTimeline::new(env.device().info().render_node).expect("a timeline");
        let fd = timeline.export().expect("its fd");
        let imported = client.import_timeline(fd.as_fd()).expect("imported");
        (timeline, imported)
    }

    /// Commits a dmabuf whose plane is a pipe that never becomes readable (its implicit
    /// fence never signals) with point 1 of `acquire` and of `release`. The writer keeps
    /// the pipe open.
    fn commit_unready_buffer(
        client: &mut TestClient,
        toplevel: ClientToplevel,
        acquire: ClientTimeline,
        release: ClientTimeline,
    ) -> OwnedFd {
        let (plane, writer) = rustix::pipe::pipe().expect("a pipe");
        let buffer = client
            .create_dmabuf(plane, DmabufCreate::Immediate)
            .expect("a dmabuf");
        let first = |timeline| TimelinePoint { timeline, point: 1 };
        client
            .set_sync_points(toplevel, first(acquire), first(release))
            .expect("sync points");
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("the commit");
        writer
    }

    fn is_mapped(fixture: &Fixture) -> bool {
        let state = fixture.state();
        let mut windows = state.windows().iter();
        windows.next().is_some_and(|(id, _)| state.is_mapped(id))
    }

    /// F4: a commit whose buffer has an acquire point is held until the point signals, and
    /// only until then: the implicit fence of its buffer, which never signals, is not
    /// waited for.
    #[test]
    fn an_acquire_point_holds_the_commit_instead_of_the_implicit_fence() {
        let env =
            GpuTestEnv::new("an_acquire_point_holds_the_commit_instead_of_the_implicit_fence");
        let mut fixture = explicit_sync(&env);
        let (mut client, toplevel) = client_with_toplevel(&mut fixture);
        let (acquire, acquire_on) = timeline(&env, &mut client);
        let (release, release_on) = timeline(&env, &mut client);

        let _writer = commit_unready_buffer(&mut client, toplevel, acquire_on, release_on);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!is_mapped(&fixture), "held until the acquire point signals");
        assert_eq!(fixture.census().count(FENCE_WAITS), 1);

        acquire.signal(1).expect("the client's work is done");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(is_mapped(&fixture), "applied without the implicit fence");
        assert_eq!(fixture.census().count(FENCE_WAITS), 0);
        let released = || release.signalled().expect("a query");
        assert_eq!(released(), 0, "the buffer is shown");

        fixture.disconnect(client).expect("disconnected");
        assert_eq!(released(), 1, "released once the client is gone");
        env.finish();
    }

    /// A client that leaves while a commit waits for its acquire point ends the wait: the
    /// compositor holds nothing of it.
    #[test]
    fn a_departed_client_ends_its_acquire_wait() {
        let env = GpuTestEnv::new("a_departed_client_ends_its_acquire_wait");
        let mut fixture = explicit_sync(&env);
        let base = fixture.census();
        let (mut client, toplevel) = client_with_toplevel(&mut fixture);
        let (_acquire, acquire_on) = timeline(&env, &mut client);
        let (_release, release_on) = timeline(&env, &mut client);

        let _writer = commit_unready_buffer(&mut client, toplevel, acquire_on, release_on);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(fixture.census().count(FENCE_WAITS), 1);

        fixture.disconnect(client).expect("disconnected");
        assert_census_eq!(base, fixture.census());
        env.finish();
    }

    /// A commit still held when its client goes (here for its acquire point) never applies,
    /// and its buffer is released: its release point signals. A client that outlives its
    /// connection may wait for it (mpv quitting after kokeWM's exit, s6-media).
    #[test]
    fn a_held_commit_is_released_when_its_client_goes() {
        let env = GpuTestEnv::new("a_held_commit_is_released_when_its_client_goes");
        let mut fixture = explicit_sync(&env);
        let (mut client, toplevel) = client_with_toplevel(&mut fixture);
        let (_acquire, acquire_on) = timeline(&env, &mut client);
        let (release, release_on) = timeline(&env, &mut client);

        let _writer = commit_unready_buffer(&mut client, toplevel, acquire_on, release_on);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!is_mapped(&fixture), "held until the acquire point signals");

        fixture.disconnect(client).expect("disconnected");
        assert_eq!(release.signalled().expect("a query"), 1, "released");
        env.finish();
    }

    /// A synchronized subsurface's commit that a later commit replaced before its parent
    /// committed is released when its client goes with neither applied, as the later one is
    /// (B2-02: Smithay keeps the replaced commit's release point with the later commit
    /// instead of signalling it at once).
    #[test]
    fn a_superseded_commit_is_released_when_its_client_goes() {
        let env = GpuTestEnv::new("a_superseded_commit_is_released_when_its_client_goes");
        let mut fixture = explicit_sync(&env);
        let (mut client, toplevel) = client_with_toplevel(&mut fixture);
        let subsurface = client
            .create_subsurface(toplevel, (0, 0))
            .expect("a subsurface");
        client
            .set_subsurface_sync(subsurface, true)
            .expect("synchronized");
        let (_acquire, acquire_on) = timeline(&env, &mut client);
        let (release_b, release_b_on) = timeline(&env, &mut client);
        let (release_c, release_c_on) = timeline(&env, &mut client);

        let mut writers = Vec::new();
        for release in [release_b_on, release_c_on] {
            let (plane, writer) = rustix::pipe::pipe().expect("a pipe");
            writers.push(writer);
            let buffer = client
                .create_dmabuf(plane, DmabufCreate::Immediate)
                .expect("a dmabuf");
            let first = |timeline| TimelinePoint { timeline, point: 1 };
            client
                .set_sync_points(subsurface, first(acquire_on), first(release))
                .expect("sync points");
            client
                .attach_subsurface_buffer(subsurface, buffer)
                .expect("a subsurface commit");
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");

        fixture.disconnect(client).expect("disconnected");
        assert_eq!(release_b.signalled().expect("a query"), 1, "released");
        assert_eq!(release_c.signalled().expect("a query"), 1, "released");
        env.finish();
    }

    /// A timeline the client destroys, with no point of it set, leaves no syncobj handle on
    /// the import device (Smithay 928d4a9 kept the handle until the device closed; kokeWM's
    /// patch of it, third_party/smithay).
    #[test]
    fn a_destroyed_timeline_leaves_no_syncobj_handle() {
        let env = GpuTestEnv::new("a_destroyed_timeline_leaves_no_syncobj_handle");
        let (mut fixture, device) = explicit_sync_with_device(&env);
        let mut client = fixture.connect().expect("a client");
        let (_timeline, imported) = timeline(&env, &mut client);
        fixture.roundtrip(&mut client).expect("imported");
        let handles = syncobj_handles(&device);
        assert_eq!(handles.len(), 1, "the import is one handle: {handles:?}");

        client.destroy_timeline(imported).expect("destroyed");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            syncobj_handles(&device),
            Vec::<u32>::new(),
            "gone with the timeline"
        );
        env.finish();
    }

    /// A timeline destroyed while points on it are in use stays imported until they are
    /// done with: the release point of the buffer shown still signals when the buffer goes,
    /// and the handles go with the last points.
    #[test]
    fn a_destroyed_timeline_lives_on_in_its_points() {
        let env = GpuTestEnv::new("a_destroyed_timeline_lives_on_in_its_points");
        let (mut fixture, device) = explicit_sync_with_device(&env);
        let (mut client, toplevel) = client_with_toplevel(&mut fixture);
        let (acquire, acquire_on) = timeline(&env, &mut client);
        let (release, release_on) = timeline(&env, &mut client);
        acquire.signal(1).expect("the client's work is done");
        let _writer = commit_unready_buffer(&mut client, toplevel, acquire_on, release_on);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(is_mapped(&fixture));

        client.destroy_timeline(acquire_on).expect("destroyed");
        client.destroy_timeline(release_on).expect("destroyed");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let handles = syncobj_handles(&device);
        assert_eq!(
            handles.len(),
            2,
            "the buffer shown holds its points: {handles:?}"
        );

        fixture.disconnect(client).expect("disconnected");
        assert_eq!(release.signalled().expect("a query"), 1, "released");
        assert_eq!(
            syncobj_handles(&device),
            Vec::<u32>::new(),
            "gone with the last points"
        );
        env.finish();
    }
}
