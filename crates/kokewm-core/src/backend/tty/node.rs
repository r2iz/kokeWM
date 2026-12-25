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

/// Selects the display GPU render node under `dri`, using `sys_drm` (`/sys/class/drm`) to:
/// - Resolve `KOKE_GPU_NODE` (`requested`) from an exact path, symlink, basename, or primary
///   `card*` node (returning an explicit `NotFound` error naming `requested` when invalid).
/// - When `requested` is `None` and multiple render nodes exist, prefer an enabled connected output, then the lowest-minor
///   render node whose sibling `card*` has at least one connected connector; fall back to the
///   lowest-minor render node otherwise.
pub(crate) fn select_display_render_node(
    dri: &Path,
    sys_drm: &Path,
    requested: Option<&Path>,
) -> io::Result<Option<OsString>> {
    let entries = match std::fs::read_dir(dri) {
        Ok(entries) => entries,
        Err(e) => {
            if let Some(req) = requested {
                return Err(io::Error::new(
                    e.kind(),
                    format!("KOKE_GPU_NODE={} cannot be used: {e}", req.display()),
                ));
            }
            return Err(e);
        }
    };
    let names = entries.filter_map(|entry| entry.ok().map(|entry| entry.file_name()));
    let renders = render_nodes(names);
    if let Some(req) = requested {
        return resolve_requested_node(dri, sys_drm, &renders, req);
    }
    if renders.len() > 1
        && let Some(connected) = renders
            .iter()
            .min_by_key(|node| std::cmp::Reverse(output_rank(sys_drm, node)))
    {
        return Ok(Some(connected.clone()));
    }
    Ok(renders.into_iter().next())
}

fn resolve_requested_node(
    dri: &Path,
    sys_drm: &Path,
    renders: &[OsString],
    req: &Path,
) -> io::Result<Option<OsString>> {
    let candidate = if req.components().count() == 1 {
        dri.join(req)
    } else {
        req.to_path_buf()
    };
    let resolved = std::fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
    // Direct render node match (exact path, symlink, or basename).
    if let Some(found) = renders.iter().find(|name| {
        let path = dri.join(name);
        let canon = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        path == candidate || path == resolved || canon == resolved
    }) {
        return Ok(Some(found.clone()));
    }
    // Primary card node -> sibling render node via shared sysfs device link.
    if let Some(card_name) = resolved.file_name().and_then(|n| n.to_str())
        && is_card_node(card_name)
        && let Ok(card_dev) = std::fs::canonicalize(sys_drm.join(card_name).join("device"))
        && let Some(found) = renders.iter().find(|render| {
            std::fs::canonicalize(sys_drm.join(render).join("device"))
                .is_ok_and(|dev| dev == card_dev)
        })
    {
        return Ok(Some(found.clone()));
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "KOKE_GPU_NODE={} does not match any render node in {}",
            req.display(),
            dri.display()
        ),
    ))
}

fn is_card_node(name: &str) -> bool {
    name.strip_prefix("card")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn output_rank(sys_drm: &Path, render_name: &OsString) -> u8 {
    let Ok(render_dev) = std::fs::canonicalize(sys_drm.join(render_name).join("device")) else {
        return 0;
    };
    let Ok(entries) = std::fs::read_dir(sys_drm) else {
        return 0;
    };
    let mut cards = Vec::new();
    let mut dir_names = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(s) = name.to_str() {
            if is_card_node(s)
                && std::fs::canonicalize(sys_drm.join(s).join("device"))
                    .is_ok_and(|dev| dev == render_dev)
            {
                cards.push(s.to_owned());
            }
            dir_names.push(s.to_owned());
        }
    }
    let mut rank = 0;
    for card in cards {
        let prefix = format!("{card}-");
        for name in dir_names.iter().filter(|name| name.starts_with(&prefix)) {
            let connector = sys_drm.join(name);
            if std::fs::read_to_string(connector.join("status"))
                .is_ok_and(|s| s.trim() == "connected")
            {
                if std::fs::read_to_string(connector.join("enabled"))
                    .is_ok_and(|s| s.trim() == "enabled")
                {
                    return 2;
                }
                rank = 1;
            }
        }
    }
    rank
}

pub(crate) fn session_render_node() -> io::Result<Option<DrmNodeId>> {
    let dri = Path::new("/dev/dri");
    let sys_drm = Path::new("/sys/class/drm");
    let requested = std::env::var_os("KOKE_GPU_NODE").map(PathBuf::from);
    select_display_render_node(dri, sys_drm, requested.as_deref())?
        .map(|name| DrmNodeId::from_path(&dri.join(name)))
        .transpose()
}

/// An explicit KMS device must resolve to a primary DRM node. Do not
/// silently drive a different card if the requested one is missing.
pub(crate) fn kms_override() -> io::Result<Option<DrmNodeId>> {
    let Some(path) = std::env::var_os("KOKE_KMS_NODE") else {
        return Ok(None);
    };
    let path = PathBuf::from(path);
    let path = if path.components().count() == 1 {
        Path::new("/dev/dri").join(path)
    } else {
        path
    };
    let id = DrmNodeId::from_path(&path)?;
    let node = DrmNode::from_dev_id(id.as_dev()).map_err(io::Error::other)?;
    if node.ty() != smithay::backend::drm::NodeType::Primary {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "KOKE_KMS_NODE must name a primary DRM card",
        ));
    }
    Ok(Some(id))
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

    #[test]
    fn dual_gpu_prefers_connected_connector_and_resolves_requested_forms() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dri = root.join("dev/dri");
        let sys_drm = root.join("sys/class/drm");
        let pci0 = root.join("sys/devices/pci0");
        let pci1 = root.join("sys/devices/pci1");
        std::fs::create_dir_all(&dri).unwrap();
        std::fs::create_dir_all(&pci0).unwrap();
        std::fs::create_dir_all(&pci1).unwrap();
        for name in ["card1", "renderD128", "card2", "renderD129"] {
            std::fs::write(dri.join(name), "").unwrap();
            std::fs::create_dir_all(sys_drm.join(name)).unwrap();
        }
        symlink(&pci0, sys_drm.join("card1/device")).unwrap();
        symlink(&pci0, sys_drm.join("renderD128/device")).unwrap();
        symlink(&pci1, sys_drm.join("card2/device")).unwrap();
        symlink(&pci1, sys_drm.join("renderD129/device")).unwrap();
        let by_path = dri.join("by-path");
        std::fs::create_dir_all(&by_path).unwrap();
        let sym = by_path.join("pci-0000:01:00.0-render");
        symlink(dri.join("renderD129"), &sym).unwrap();

        // No connector status files: fall back to lowest minor.
        assert_eq!(
            select_display_render_node(&dri, &sys_drm, None).unwrap(),
            Some(OsString::from("renderD128"))
        );

        // card1 disconnected, card2 connected -> prefer renderD129.
        std::fs::create_dir_all(sys_drm.join("card1-HDMI-A-1")).unwrap();
        std::fs::write(sys_drm.join("card1-HDMI-A-1/status"), "disconnected\n").unwrap();
        std::fs::create_dir_all(sys_drm.join("card2-HDMI-A-2")).unwrap();
        std::fs::write(sys_drm.join("card2-HDMI-A-2/status"), "connected\n").unwrap();
        assert_eq!(
            select_display_render_node(&dri, &sys_drm, None).unwrap(),
            Some(OsString::from("renderD129"))
        );

        // Explicit overrides: exact path, basename, symlink, primary card node.
        for req in [
            dri.join("renderD128"),
            PathBuf::from("renderD128"),
            dri.join("card1"),
            PathBuf::from("card1"),
        ] {
            assert_eq!(
                select_display_render_node(&dri, &sys_drm, Some(&req)).unwrap(),
                Some(OsString::from("renderD128")),
                "{req:?}"
            );
        }
        assert_eq!(
            select_display_render_node(&dri, &sys_drm, Some(&sym)).unwrap(),
            Some(OsString::from("renderD129"))
        );

        // Missing requested node returns a NotFound error naming it.
        let missing = dri.join("renderD999");
        let err = select_display_render_node(&dri, &sys_drm, Some(&missing)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(err.to_string().contains("renderD999"), "{err}");
    }
}
