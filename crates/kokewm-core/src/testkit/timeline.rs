// SPDX-License-Identifier: GPL-3.0-or-later
//! A DRM timeline syncobj as a client of explicit sync holds it: made on a render node,
//! handed to the compositor as an fd ([`TestTimeline::export`], for
//! `TestClient::import_timeline`), signalled where the client's GPU work would signal it and
//! queried for the points the compositor signalled.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use koke_gpu::DrmNodeId;
use smithay::backend::drm::DrmNode;
use smithay::reexports::drm::control::{Device as ControlDevice, syncobj};

/// A render node opened as a client opens it: no Smithay DRM type, so no SET_MASTER.
#[derive(Debug)]
struct RenderNode(File);

impl AsFd for RenderNode {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl smithay::reexports::drm::Device for RenderNode {}

impl ControlDevice for RenderNode {}

/// A timeline syncobj on a render node, destroyed on drop.
#[derive(Debug)]
pub struct TestTimeline {
    node: RenderNode,
    handle: syncobj::Handle,
}

impl TestTimeline {
    /// A new timeline (every point unsignalled) on the render node `node`.
    pub fn new(node: DrmNodeId) -> io::Result<Self> {
        let path = DrmNode::from_dev_id(node.as_dev())
            .map_err(io::Error::other)?
            .dev_path()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let node = RenderNode(File::options().read(true).write(true).open(path)?);
        let handle = node.create_syncobj(false)?;
        Ok(Self { node, handle })
    }

    /// An fd of the timeline, for the compositor to import.
    pub fn export(&self) -> io::Result<OwnedFd> {
        self.node.syncobj_to_fd(self.handle, false)
    }

    /// Signals `point` (and with it every earlier point).
    pub fn signal(&self, point: u64) -> io::Result<()> {
        self.node.syncobj_timeline_signal(&[self.handle], &[point])
    }

    /// The latest signalled point.
    pub fn signalled(&self) -> io::Result<u64> {
        let mut points = [0];
        self.node
            .syncobj_timeline_query(&[self.handle], &mut points, false)?;
        Ok(points[0])
    }
}

impl Drop for TestTimeline {
    fn drop(&mut self) {
        if let Err(e) = self.node.destroy_syncobj(self.handle) {
            tracing::warn!(%e, "cannot destroy a test timeline");
        }
    }
}
