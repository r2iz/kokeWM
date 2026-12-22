// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU nodes under /dev/dri: which render node to open (pure), and the device path of
//! the display GPU's primary node.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use koke_gpu::DrmNodeId;
use smithay::backend::drm::DrmNode;

use super::error::TtyError;

/// The file-name prefix of render nodes; the minor number follows it.
const RENDER_NODE_PREFIX: &str = "renderD";

/// The render nodes among `names` (entries of /dev/dri), lowest minor first.
pub(crate) fn render_nodes(names: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let minor = |name: &OsString| {
        name.to_str()?
            .strip_prefix(RENDER_NODE_PREFIX)?
            .parse::<u32>()
            .ok()
    };
    let mut nodes: Vec<(u32, OsString)> = names
        .into_iter()
        .filter_map(|name| Some((minor(&name)?, name)))
        .collect();
    nodes.sort_by_key(|&(minor, _)| minor);
    nodes.into_iter().map(|(_, name)| name).collect()
}

pub(crate) fn select_render_node(
    dri: &Path,
    requested: Option<&Path>,
) -> io::Result<Option<OsString>> {
    let names =
        std::fs::read_dir(dri)?.filter_map(|entry| entry.ok().map(|entry| entry.file_name()));
    Ok(render_nodes(names)
        .into_iter()
        .find(|name| requested.is_none_or(|path| path == dri.join(name))))
}

pub(crate) fn session_render_node() -> io::Result<Option<DrmNodeId>> {
    let dri = Path::new("/dev/dri");
    let requested = std::env::var_os("KOKE_GPU_NODE").map(PathBuf::from);
    select_render_node(dri, requested.as_deref())?
        .map(|name| DrmNodeId::from_path(&dri.join(name)))
        .transpose()
}

/// The device path of `node` (`DrmNode::from_dev_id(..).dev_path()`, as `app::nested`
/// finds the render node). Fails with [`TtyError::NodePath`]: Smithay's
/// `CreateDrmNodeError` as an `io::Error`, or `NotFound` when there is no device path.
pub(crate) fn node_path(node: DrmNodeId) -> Result<PathBuf, TtyError> {
    let path_error = |source| TtyError::NodePath { node, source };
    DrmNode::from_dev_id(node.as_dev())
        .map_err(|e| path_error(io::Error::other(e)))?
        .dev_path()
        .ok_or_else(|| path_error(io::Error::from(io::ErrorKind::NotFound)))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::io;
    use std::os::unix::ffi::OsStringExt;

    use koke_gpu::DrmNodeId;

    use super::*;

    fn names(names: &[&str]) -> Vec<OsString> {
        names.iter().map(OsString::from).collect()
    }

    #[test]
    fn render_nodes_are_sorted_by_minor_and_ignore_cards() {
        let entries = [
            OsString::from("card1"),
            OsString::from("renderD129"),
            OsString::from("by-path"),
            OsString::from("renderD1000"),
            OsString::from("renderD128"),
            OsString::from("card0"),
            OsString::from("renderD"),
            OsString::from("renderDx"),
            OsString::from_vec(b"renderD\xff".to_vec()),
            OsString::from("controlD64"),
        ];

        assert_eq!(
            render_nodes(entries),
            names(&["renderD128", "renderD129", "renderD1000"])
        );
        assert!(render_nodes(names(&["card0", "card1"])).is_empty());
    }

    #[test]
    fn a_device_that_is_not_a_drm_node_has_no_path() {
        // 1:3 is /dev/null; sysfs lists no DRM device under it.
        let node = DrmNodeId { major: 1, minor: 3 };

        let Err(TtyError::NodePath {
            node: named,
            source,
        }) = node_path(node)
        else {
            panic!("/dev/null is no DRM node");
        };

        assert_eq!(named, node);
        assert_eq!(source.kind(), io::ErrorKind::Other);
    }
}
