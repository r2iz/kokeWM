// SPDX-License-Identifier: GPL-3.0-or-later
//! A [`TestClient`]'s explicit sync (linux-drm-syncobj-v1): the timelines it imports and the
//! acquire and release points it sets on its surfaces' commits. The timelines themselves are
//! DRM syncobjs the test holds (`testkit::timeline`).

use std::os::fd::BorrowedFd;

use wayland_client::delegate_noop;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::linux_drm_syncobj::v1::client::wp_linux_drm_syncobj_manager_v1::WpLinuxDrmSyncobjManagerV1;
use wayland_protocols::wp::linux_drm_syncobj::v1::client::wp_linux_drm_syncobj_surface_v1::WpLinuxDrmSyncobjSurfaceV1;
use wayland_protocols::wp::linux_drm_syncobj::v1::client::wp_linux_drm_syncobj_timeline_v1::WpLinuxDrmSyncobjTimelineV1;

use super::{ClientError, ClientSurface, Events, TestClient};

/// The global's name.
const MANAGER: &str = "wp_linux_drm_syncobj_manager_v1";

/// A timeline a [`TestClient`] imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientTimeline(usize);

/// A point on an imported timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelinePoint {
    /// The timeline.
    pub timeline: ClientTimeline,
    /// The point on it.
    pub point: u64,
}

/// The client's syncobj manager, its imported timelines and its surfaces' syncobj objects.
#[derive(Default)]
pub(super) struct SyncobjObjects {
    pub(super) manager: Option<WpLinuxDrmSyncobjManagerV1>,
    timelines: Vec<WpLinuxDrmSyncobjTimelineV1>,
    surfaces: Vec<(WlSurface, WpLinuxDrmSyncobjSurfaceV1)>,
}

impl TestClient {
    /// Imports the DRM timeline syncobj `fd` (`import_timeline`).
    pub fn import_timeline(&mut self, fd: BorrowedFd<'_>) -> Result<ClientTimeline, ClientError> {
        let qh = self.queue.handle();
        let syncobj = &mut self.events.syncobj;
        let manager = syncobj
            .manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal(MANAGER))?;
        syncobj.timelines.push(manager.import_timeline(fd, &qh, ()));
        Ok(ClientTimeline(syncobj.timelines.len() - 1))
    }

    /// Destroys the imported `timeline` (`wp_linux_drm_syncobj_timeline_v1.destroy`); the
    /// points already set on it stay set.
    pub fn destroy_timeline(&mut self, timeline: ClientTimeline) -> Result<(), ClientError> {
        self.events
            .syncobj
            .timelines
            .get(timeline.0)
            .ok_or(ClientError::UnknownTimeline)?
            .destroy();
        Ok(())
    }

    /// Sets the acquire and release points of `surface`'s next commit (which the test
    /// makes), making its syncobj surface object first if it has none.
    pub fn set_sync_points(
        &mut self,
        surface: impl Into<ClientSurface>,
        acquire: TimelinePoint,
        release: TimelinePoint,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let syncobj = &mut self.events.syncobj;
        let timeline = |p: TimelinePoint| {
            syncobj
                .timelines
                .get(p.timeline.0)
                .cloned()
                .ok_or(ClientError::UnknownTimeline)
        };
        let (acquire_timeline, release_timeline) = (timeline(acquire)?, timeline(release)?);
        let object = match syncobj.surfaces.iter().find(|(s, _)| *s == surface) {
            Some((_, object)) => object.clone(),
            None => {
                let manager = syncobj
                    .manager
                    .as_ref()
                    .ok_or(ClientError::MissingGlobal(MANAGER))?;
                let object = manager.get_surface(&surface, &qh, ());
                syncobj.surfaces.push((surface, object.clone()));
                object
            }
        };
        let split = |point: u64| ((point >> 32) as u32, point as u32);
        let ((acquire_hi, acquire_lo), (release_hi, release_lo)) =
            (split(acquire.point), split(release.point));
        object.set_acquire_point(&acquire_timeline, acquire_hi, acquire_lo);
        object.set_release_point(&release_timeline, release_hi, release_lo);
        Ok(())
    }

    /// True if the compositor offers explicit sync.
    pub fn has_explicit_sync(&self) -> bool {
        self.events.syncobj.manager.is_some()
    }
}

delegate_noop!(Events: ignore WpLinuxDrmSyncobjManagerV1);
delegate_noop!(Events: ignore WpLinuxDrmSyncobjTimelineV1);
delegate_noop!(Events: ignore WpLinuxDrmSyncobjSurfaceV1);
