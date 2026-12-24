// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU nodes under /dev/dri: which render node to open (pure), and the device path of
//! the display GPU's primary node.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

use koke_gpu::DrmNodeId;
use smithay::backend::drm::{DrmNode, NodeType};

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
///   render node with a connected connector. For Apple SoCs the DCP owns those
///   connectors on a different device. Fall back to the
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

/// Apple display and render platform devices have separate sysfs parents.
fn driver_name(sys_drm: &Path, node: &OsStr) -> Option<OsString> {
    let driver = std::fs::read_link(sys_drm.join(node).join("device/driver")).ok()?;
    Some(driver.file_name()?.to_owned())
}

fn output_rank(sys_drm: &Path, render_name: &OsStr) -> u8 {
    let Ok(render_dev) = std::fs::canonicalize(sys_drm.join(render_name).join("device")) else {
        return 0;
    };
    let Ok(entries) = std::fs::read_dir(sys_drm) else {
        return 0;
    };
    let apple = matches!(
        driver_name(sys_drm, render_name)
            .as_deref()
            .and_then(OsStr::to_str),
        Some("aurora" | "asahi")
    );
    let mut cards = Vec::new();
    let mut dir_names = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(s) = name.to_str() {
            if is_card_node(s)
                && (std::fs::canonicalize(sys_drm.join(s).join("device"))
                    .is_ok_and(|dev| dev == render_dev)
                    || (apple
                        && driver_name(sys_drm, &name).as_deref() == Some(OsStr::new("apple-drm"))))
            {
                cards.push(s.to_owned());
            }
            dir_names.push(s.to_owned());
        }
    }
    cards
        .iter()
        .filter_map(|card| connector_rank(sys_drm, card, &dir_names))
        .max()
        .unwrap_or(0)
}

/// The best connector on this card: enabled and connected, connected, or present.
/// A render-only card has no connector rank.
fn connector_rank(sys_drm: &Path, card: &str, names: &[String]) -> Option<u8> {
    let prefix = format!("{card}-");
    names
        .iter()
        .filter(|name| name.starts_with(&prefix))
        .filter_map(|name| {
            let connector = sys_drm.join(name);
            let status = std::fs::read_to_string(connector.join("status")).ok()?;
            if status.trim() != "connected" {
                return Some(0);
            }
            let enabled = std::fs::read_to_string(connector.join("enabled"))
                .is_ok_and(|value| value.trim() == "enabled");
            Some(if enabled { 2 } else { 1 })
        })
        .max()
}

/// Picks an Apple DCP card from the current seat; never guess between equally ranked cards.
fn apple_kms_card(sys_drm: &Path, cards: &[PathBuf]) -> io::Result<Option<PathBuf>> {
    let names: Vec<String> = std::fs::read_dir(sys_drm)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    let mut best = None;
    let mut tied = false;
    for path in cards {
        let Some(card) = path
            .file_name()
            .and_then(OsStr::to_str)
            .filter(|name| is_card_node(name))
        else {
            continue;
        };
        if driver_name(sys_drm, OsStr::new(card)).as_deref() != Some(OsStr::new("apple-drm")) {
            continue;
        }
        let Some(rank) = connector_rank(sys_drm, card, &names) else {
            continue;
        };
        match best {
            Some((old, _)) if rank < old => (),
            Some((old, _)) if rank == old => tied = true,
            _ => {
                best = Some((rank, path));
                tied = false;
            }
        }
    }
    if tied {
        return Err(io::Error::other(
            "multiple Apple display cards match this seat; set KOKE_KMS_NODE to the desired card",
        ));
    }
    Ok(best.map(|(_, path)| path.clone()))
}

fn requested_kms_card(dri: &Path, cards: &[PathBuf], requested: &Path) -> io::Result<PathBuf> {
    let path = if requested.is_absolute() {
        requested.to_owned()
    } else {
        dri.join(requested)
    };
    let resolved = path.canonicalize();
    if let Ok(path) = resolved
        && cards
            .iter()
            .any(|card| card.canonicalize().is_ok_and(|card| card == path))
    {
        return Ok(path);
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!(
            "KOKE_KMS_NODE={} is not a DRM card on this seat",
            requested.display()
        ),
    ))
}

/// Borealis exposes a primary node on the GPU, but the connectors belong to
/// Apple DCP. Honeykrisp can also expose just a render node.
fn uses_apple_dcp(driver: &str) -> bool {
    matches!(driver, "Honeykrisp" | "Borealis")
}

/// Prefer an explicit selection, then Apple DCP or the GPU's own primary node.
pub(crate) fn session_kms_node(
    seat: &str,
    primary: Option<DrmNodeId>,
    driver: &str,
) -> Result<(DrmNodeId, PathBuf), TtyError> {
    let requested = std::env::var_os("KOKE_KMS_NODE");
    if requested.is_none() && !uses_apple_dcp(driver) {
        let primary = primary.ok_or(TtyError::NoDisplayGpu)?;
        return node_path(primary).map(|path| (primary, path));
    }
    let cards = smithay::backend::udev::all_gpus(seat).map_err(TtyError::SelectDisplay)?;
    let path = if let Some(requested) = requested {
        requested_kms_card(Path::new("/dev/dri"), &cards, Path::new(&requested))
            .map_err(TtyError::SelectDisplay)?
    } else {
        apple_kms_card(Path::new("/sys/class/drm"), &cards)
            .map_err(TtyError::SelectDisplay)?
            .ok_or_else(|| TtyError::SelectDisplay(io::Error::new(
                io::ErrorKind::NotFound,
                "no Apple DCP card with connectors was found on this seat; check /sys/class/drm or set KOKE_KMS_NODE",
            )))?
    };
    let card = DrmNode::from_path(&path)
        .ok()
        .filter(|card| card.ty() == NodeType::Primary)
        .ok_or_else(|| {
            TtyError::SelectDisplay(io::Error::other(format!(
                "{} is not a DRM primary node",
                path.display(),
            )))
        })?;
    Ok((DrmNodeId::from_dev(card.dev_id()), path))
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
    fn apple_drivers_use_dcp_even_when_the_gpu_has_a_primary_node() {
        assert!(uses_apple_dcp("Borealis"));
        assert!(uses_apple_dcp("Honeykrisp"));
        assert!(!uses_apple_dcp("radv"));
        assert!(!uses_apple_dcp(""));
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
    fn apple_kms_selection_ignores_other_drivers_and_requires_a_clear_winner() {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let sys_drm = dir.path();
        let cards: Vec<_> = (0..4)
            .map(|id| PathBuf::from(format!("/dev/dri/card{id}")))
            .collect();
        for (id, driver) in ["simple-framebuffer", "apple-drm", "apple-drm", "asahi"]
            .iter()
            .enumerate()
        {
            let device = sys_drm.join(format!("card{id}/device"));
            fs::create_dir_all(&device).unwrap();
            symlink(
                Path::new("../../drivers").join(driver),
                device.join("driver"),
            )
            .unwrap();
        }
        let connector = |name: &str, status: &str, enabled: &str| {
            let path = sys_drm.join(name);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("status"), status).unwrap();
            fs::write(path.join("enabled"), enabled).unwrap();
        };
        connector("card0-Unknown-1", "connected", "enabled");
        connector("card1-eDP-1", "connected", "enabled");
        connector("card2-DP-1", "connected", "disabled");
        assert_eq!(
            apple_kms_card(sys_drm, &cards).unwrap(),
            Some(cards[1].clone())
        );
        assert_eq!(
            apple_kms_card(sys_drm, &cards[2..]).unwrap(),
            Some(cards[2].clone())
        );
        assert_eq!(apple_kms_card(sys_drm, &cards[3..]).unwrap(), None);

        connector("card2-DP-1", "connected", "enabled");
        let err = apple_kms_card(sys_drm, &cards).unwrap_err();
        assert!(err.to_string().contains("KOKE_KMS_NODE"), "{err}");
    }

    #[test]
    fn apple_render_node_inherits_dcp_outputs_but_not_another_cards_connectors() {
        use std::fs;
        use std::os::unix::fs::symlink;
        for driver in ["aurora", "asahi"] {
            let dir = tempfile::tempdir().unwrap();
            let dri = dir.path().join("dri");
            let sys = dir.path().join("drm");
            fs::create_dir(&dri).unwrap();
            for (node, kernel) in [
                ("renderD128", "virtio_gpu"),
                ("renderD129", driver),
                ("card3", "apple-drm"),
            ] {
                fs::write(dri.join(node), "").unwrap();
                let device = sys.join(node).join("device");
                fs::create_dir_all(&device).unwrap();
                symlink(kernel, device.join("driver")).unwrap();
            }
            let connector = sys.join("card3-eDP-1");
            fs::create_dir(&connector).unwrap();
            let pick = |request| {
                select_display_render_node(&dri, &sys, request)
                    .unwrap()
                    .unwrap()
            };
            fs::write(connector.join("status"), "connected").unwrap();
            fs::write(connector.join("enabled"), "enabled").unwrap();
            assert_eq!(pick(None), "renderD129");
            assert_eq!(pick(Some(Path::new("renderD128"))), "renderD128");
            fs::write(connector.join("status"), "disconnected").unwrap();
            assert_eq!(pick(None), "renderD128");
            fs::write(connector.join("status"), "connected").unwrap();
            fs::rename(
                sys.join("card3/device/driver"),
                sys.join("card3/device/old"),
            )
            .unwrap();
            symlink("amdgpu", sys.join("card3/device/driver")).unwrap();
            assert_eq!(pick(None), "renderD128");
        }
    }

    #[test]
    fn explicit_kms_card_can_be_a_symlink_but_must_be_on_the_seat() {
        use std::fs;
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path();
        let card = dri.join("card1");
        let other = dri.join("card2");
        let link = dri.join("display");
        for path in [&card, &other] {
            fs::write(path, "").unwrap();
        }
        symlink(&card, &link).unwrap();
        for request in [Path::new("card1"), card.as_path(), link.as_path()] {
            assert_eq!(
                requested_kms_card(dri, std::slice::from_ref(&card), request).unwrap(),
                card
            );
        }
        assert!(requested_kms_card(dri, &[card], &other).is_err());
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
