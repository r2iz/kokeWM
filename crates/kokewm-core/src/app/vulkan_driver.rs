// SPDX-License-Identifier: GPL-3.0-or-later
//! The Vulkan driver of the GPU kokeWM's TTY backend opens (`kokewm --vulkan-driver`), for
//! the session's launcher, which loads that driver alone as the gates load ANV alone on the
//! Arc (`scripts/kokewm-session.sh`; judgment-log 143.4). The TTY backend and this query use
//! the same render node (`backend::tty::node::select_display_render_node`). Its kernel
//! driver is the one sysfs names for that node; its Vulkan driver is the one kokeWM
//! knows for the kernel driver, when its manifest is installed where the Vulkan loader
//! looks for the system's drivers. Nothing is opened: a directory is listed, links and file
//! types are read.
//!
//! The answer on standard output is a line of what was found, by names only, and then, when
//! a driver was chosen, the path of its manifest. Exit codes: 0 once it answered, 2 on a
//! usage error, 1 when the answer cannot be written.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::backend::tty::node::select_display_render_node;

/// The flag that selects the query.
pub const FLAG: &str = "--vulkan-driver";

const USAGE: i32 = 2;

/// The Vulkan driver of each kernel driver kokeWM knows one for, by the name of its
/// manifest without `.json`: ANV for i915 and xe, RADV for amdgpu, NVIDIA for nvidia.
/// hasvk (i915's Gen7 and Gen8) is not one: it lacks kokeWM's Vulkan 1.3 device, and it would load beside ANV.
const VULKAN_DRIVERS: [(&str, &str); 6] = [
    ("aurora", "aurora_icd"),
    ("asahi", "asahi_icd"),
    ("i915", "intel_icd"),
    ("xe", "intel_icd"),
    ("amdgpu", "radeon_icd"),
    ("nvidia", "nvidia_icd"),
];

/// The system's directories of driver manifests, in the order the Vulkan loader reads them
/// when the session sets none of its own (`/etc/xdg` is `$XDG_CONFIG_DIRS`'s default, the
/// rest `$XDG_DATA_DIRS`'s and the loader's own; the user's are not read: judgment-log
/// 143.4 and 143.7).
const MANIFEST_DIRS: [&str; 4] = [
    "/etc/xdg/vulkan/icd.d",
    "/etc/vulkan/icd.d",
    "/usr/local/share/vulkan/icd.d",
    "/usr/share/vulkan/icd.d",
];

/// Where the answer is read from.
#[derive(Debug)]
pub(crate) struct Places {
    /// The device nodes (`/dev/dri`).
    dri: PathBuf,
    requested: Option<PathBuf>,
    /// sysfs (`/sys`).
    sys: PathBuf,
    /// The directories of driver manifests, first to last.
    manifests: Vec<PathBuf>,
}

impl Places {
    /// This host's.
    pub(crate) fn host() -> Self {
        Self {
            requested: std::env::var_os("KOKE_GPU_NODE").map(PathBuf::from),
            dri: PathBuf::from("/dev/dri"),
            sys: PathBuf::from("/sys"),
            manifests: MANIFEST_DIRS.iter().map(PathBuf::from).collect(),
        }
    }
}

/// The Vulkan driver of the GPU the TTY backend opens.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum VulkanDriver {
    /// The installed manifest of the driver for `kernel`, the kernel driver of the
    /// render node `node`: the launcher loads it alone.
    Manifest {
        node: String,
        kernel: String,
        manifest: PathBuf,
    },
    /// None is chosen, so that the loader loads every installed driver.
    Loader(NoManifest),
}

/// Why no Vulkan driver is chosen.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoManifest {
    /// The device nodes cannot be listed or have no render node.
    NoRenderNode,
    /// sysfs names no kernel driver for the render node `node`.
    NoKernelDriver { node: String },
    /// kokeWM knows no Vulkan driver for `kernel`, the kernel driver of `node`.
    UnknownKernelDriver { node: String, kernel: String },
    /// The manifest `name` of the Vulkan driver for `kernel` is not installed.
    NotInstalled {
        node: String,
        kernel: String,
        name: &'static str,
    },
}

impl VulkanDriver {
    /// The Vulkan driver of the GPU the TTY backend would open, as `places` show it.
    pub(crate) fn find(places: &Places) -> Self {
        let sys_drm = places.sys.join("class/drm");
        let Ok(Some(node)) =
            select_display_render_node(&places.dri, &sys_drm, places.requested.as_deref())
        else {
            return Self::Loader(NoManifest::NoRenderNode);
        };
        let node = node.to_string_lossy().into_owned();
        let Some(kernel) = kernel_driver(&places.sys, &node) else {
            return Self::Loader(NoManifest::NoKernelDriver { node });
        };
        let Some(name) = manifest_name(&kernel) else {
            return Self::Loader(NoManifest::UnknownKernelDriver { node, kernel });
        };
        match installed_manifest(&places.manifests, name) {
            Some(manifest) => Self::Manifest {
                node,
                kernel,
                manifest,
            },
            None => Self::Loader(NoManifest::NotInstalled { node, kernel, name }),
        }
    }
}

impl fmt::Display for VulkanDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest {
                node,
                kernel,
                manifest,
            } => {
                let file = manifest.file_name().unwrap_or_default().to_string_lossy();
                write!(f, "{file} for {kernel} ({node})")
            }
            Self::Loader(why) => {
                f.write_str("left to the loader: ")?;
                match why {
                    NoManifest::NoRenderNode => f.write_str("no render node"),
                    NoManifest::NoKernelDriver { node } => {
                        write!(f, "sysfs names no kernel driver for {node}")
                    }
                    NoManifest::UnknownKernelDriver { node, kernel } => {
                        write!(f, "no Vulkan driver is known for {kernel} ({node})")
                    }
                    NoManifest::NotInstalled { node, kernel, name } => {
                        write!(f, "no {name} manifest is installed for {kernel} ({node})")
                    }
                }
            }
        }
    }
}

/// The query's whole run (`args` from the program name on): returns the process's exit
/// status.
pub fn main(args: impl IntoIterator<Item = OsString>) -> i32 {
    if args.into_iter().nth(2).is_some() {
        eprintln!("usage: kokewm {FLAG}");
        return USAGE;
    }
    let driver = VulkanDriver::find(&Places::host());
    match answer(&driver, &mut io::stdout().lock()) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

/// Writes `driver` as the launcher reads it: its line, then its manifest's path if it has
/// one.
fn answer(driver: &VulkanDriver, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "{driver}")?;
    if let VulkanDriver::Manifest { manifest, .. } = driver {
        writeln!(out, "{}", manifest.display())?;
    }
    out.flush()
}

/// The kernel driver sysfs (`sys`) names for the device of the DRM node `node`.
fn kernel_driver(sys: &Path, node: &str) -> Option<String> {
    let link = sys.join("class/drm").join(node).join("device/driver");
    let target = std::fs::read_link(link).ok()?;
    Some(target.file_name()?.to_string_lossy().into_owned())
}

/// The manifest name of the Vulkan driver for the kernel driver `kernel`.
fn manifest_name(kernel: &str) -> Option<&'static str> {
    VULKAN_DRIVERS
        .iter()
        .find(|(known, _)| *known == kernel)
        .map(|&(_, name)| name)
}

/// The first manifest named `name` installed in `dirs`: in each directory in turn,
/// `<name>.json` and then `<name>.<arch>.json` (as some distributions name it), when it is a
/// regular file or a link to one.
fn installed_manifest(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    let files = [
        format!("{name}.json"),
        format!("{name}.{}.json", std::env::consts::ARCH),
    ];
    dirs.iter()
        .flat_map(|dir| files.iter().map(move |file| dir.join(file)))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    use super::*;

    /// A host of the test's own: `/dev/dri`, sysfs and the three manifest directories
    /// (`etc`, `local`, `share`) under a temporary directory.
    struct Host {
        _dir: tempfile::TempDir,
        places: Places,
    }

    impl Host {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let places = Places {
                requested: None,
                dri: root.join("dev/dri"),
                sys: root.join("sys"),
                manifests: ["etc", "local", "share"]
                    .iter()
                    .map(|d| root.join(d).join("vulkan/icd.d"))
                    .collect(),
            };
            fs::create_dir_all(&places.dri).unwrap();
            for dir in &places.manifests {
                fs::create_dir_all(dir).unwrap();
            }
            Self { _dir: dir, places }
        }

        /// The device node `name` in `/dev/dri`, with sysfs naming `kernel` as its driver
        /// (a link as the kernel makes it; nothing is behind it).
        fn node(&self, name: &str, kernel: Option<&str>) -> &Self {
            fs::write(self.places.dri.join(name), "").unwrap();
            let device = self.places.sys.join("class/drm").join(name).join("device");
            fs::create_dir_all(&device).unwrap();
            if let Some(kernel) = kernel {
                let target = Path::new("../../../../bus/pci/drivers").join(kernel);
                symlink(target, device.join("driver")).unwrap();
            }
            self
        }

        /// The manifest `file` in the manifest directory `which` (0 to 2).
        fn manifest(&self, which: usize, file: &str) -> PathBuf {
            let path = self.places.manifests[which].join(file);
            fs::write(&path, "{}\n").unwrap();
            path
        }

        /// The manifests of the user's Arc machine: ANV, hasvk, NVIDIA's and RADV, in
        /// `share`.
        fn arc_manifests(&self) {
            for file in [
                "intel_icd.json",
                "intel_hasvk_icd.json",
                "nvidia_icd.json",
                "radeon_icd.json",
            ] {
                self.manifest(2, file);
            }
        }

        fn find(&self) -> VulkanDriver {
            VulkanDriver::find(&self.places)
        }
    }

    fn manifest(node: &str, kernel: &str, path: PathBuf) -> VulkanDriver {
        VulkanDriver::Manifest {
            node: node.into(),
            kernel: kernel.into(),
            manifest: path,
        }
    }

    #[test]
    fn dual_gpu_selects_the_connected_nvidia_dgpu() {
        let host = Host::new();
        let sys_drm = host.places.sys.join("class/drm");
        let igpu = host.places.sys.join("devices/pci-igpu");
        let dgpu = host.places.sys.join("devices/pci-dgpu");
        fs::create_dir_all(&igpu).unwrap();
        fs::create_dir_all(&dgpu).unwrap();
        for name in ["card1", "renderD128"] {
            fs::write(host.places.dri.join(name), "").unwrap();
            fs::create_dir_all(sys_drm.join(name)).unwrap();
            symlink(&igpu, sys_drm.join(name).join("device")).unwrap();
        }
        for name in ["card2", "renderD129"] {
            fs::write(host.places.dri.join(name), "").unwrap();
            fs::create_dir_all(sys_drm.join(name)).unwrap();
            symlink(&dgpu, sys_drm.join(name).join("device")).unwrap();
        }
        symlink("../../bus/pci/drivers/i915", igpu.join("driver")).unwrap();
        symlink("../../bus/pci/drivers/nvidia", dgpu.join("driver")).unwrap();
        fs::create_dir_all(sys_drm.join("card1-HDMI-A-1")).unwrap();
        fs::write(sys_drm.join("card1-HDMI-A-1/status"), "disconnected\n").unwrap();
        fs::create_dir_all(sys_drm.join("card2-HDMI-A-2")).unwrap();
        fs::write(sys_drm.join("card2-HDMI-A-2/status"), "connected\n").unwrap();
        host.arc_manifests();

        fs::write(sys_drm.join("card1-HDMI-A-1/status"), "connected\n").unwrap();
        fs::write(sys_drm.join("card2-HDMI-A-2/enabled"), "enabled\n").unwrap();
        let driver = host.find();
        assert_eq!(
            driver,
            manifest(
                "renderD129",
                "nvidia",
                host.places.manifests[2].join("nvidia_icd.json")
            )
        );
    }

    /// The Arc (i915 on renderD128 beside card1) takes ANV's manifest alone, the one the
    /// gates and the launcher pinned before (judgment-log 143.4).
    #[test]
    fn an_i915_gpu_takes_anv() {
        let host = Host::new();
        host.node("card1", Some("i915"))
            .node("renderD128", Some("i915"));
        host.arc_manifests();
        let anv = host.places.manifests[2].join("intel_icd.json");

        let driver = host.find();

        assert_eq!(driver, manifest("renderD128", "i915", anv));
        assert_eq!(driver.to_string(), "intel_icd.json for i915 (renderD128)");
    }

    /// An AMD GPU takes RADV's manifest; one on xe takes ANV's.
    #[test]
    fn an_amdgpu_gpu_takes_radv_and_an_xe_gpu_anv() {
        for (kernel, file) in [("amdgpu", "radeon_icd.json"), ("xe", "intel_icd.json")] {
            let host = Host::new();
            host.node("card1", Some(kernel))
                .node("renderD128", Some(kernel));
            host.arc_manifests();
            let path = host.places.manifests[2].join(file);

            let driver = host.find();

            assert_eq!(driver, manifest("renderD128", kernel, path), "{kernel}");
            assert_eq!(
                driver.to_string(),
                format!("{file} for {kernel} (renderD128)")
            );
        }
    }

    #[test]
    fn apple_render_drivers_pick_their_own_manifests() {
        for kernel in ["aurora", "asahi"] {
            let host = Host::new();
            host.node("renderD128", Some(kernel));
            host.arc_manifests();
            let path = host.manifest(2, &format!("{kernel}_icd.{}.json", std::env::consts::ARCH));
            assert_eq!(host.find(), manifest("renderD128", kernel, path));
        }
    }

    /// The GPU is the first render node by its minor, as the TTY backend opens it: renderD129
    /// before renderD1000, whichever comes first in the directory.
    #[test]
    fn the_gpu_is_the_first_render_node_by_its_minor() {
        let host = Host::new();
        host.node("renderD1000", Some("i915"))
            .node("card0", Some("i915"))
            .node("renderD129", Some("amdgpu"));
        host.arc_manifests();

        let driver = host.find();

        assert_eq!(
            driver,
            manifest(
                "renderD129",
                "amdgpu",
                host.places.manifests[2].join("radeon_icd.json")
            )
        );
    }

    /// A kernel driver kokeWM knows no Vulkan driver for is left to the loader, also the old
    /// `radeon` one (RADV needs amdgpu) and none at all.
    #[test]
    fn another_kernel_driver_is_left_to_the_loader() {
        for kernel in ["nouveau", "virtio_gpu", "radeon", "nvidia-drm", "simpledrm"] {
            let host = Host::new();
            host.node("renderD128", Some(kernel));
            host.arc_manifests();

            let driver = host.find();

            assert_eq!(
                driver,
                VulkanDriver::Loader(NoManifest::UnknownKernelDriver {
                    node: "renderD128".into(),
                    kernel: kernel.into(),
                }),
                "{kernel}"
            );
            assert_eq!(
                driver.to_string(),
                format!("left to the loader: no Vulkan driver is known for {kernel} (renderD128)")
            );
        }
    }

    /// A driver whose manifest is not installed is left to the loader, which then finds any
    /// other (a pinned manifest that is missing would fail the instance with
    /// VK_ERROR_INCOMPATIBLE_DRIVER, as on the AMD machine).
    #[test]
    fn a_driver_whose_manifest_is_not_installed_is_left_to_the_loader() {
        let host = Host::new();
        host.node("renderD128", Some("amdgpu"));
        host.manifest(2, "intel_icd.json");
        fs::create_dir(host.places.manifests[1].join("radeon_icd.json")).unwrap();

        let driver = host.find();

        assert_eq!(
            driver,
            VulkanDriver::Loader(NoManifest::NotInstalled {
                node: "renderD128".into(),
                kernel: "amdgpu".into(),
                name: "radeon_icd",
            })
        );
        assert_eq!(
            driver.to_string(),
            "left to the loader: no radeon_icd manifest is installed for amdgpu (renderD128)"
        );
    }

    /// The manifest is looked for in the loader's order of directories, `<name>.json` before
    /// `<name>.<arch>.json` in each, and a link to a manifest counts.
    #[test]
    fn the_manifest_is_looked_for_in_the_loaders_order() {
        let arch = std::env::consts::ARCH;
        let host = Host::new();
        host.node("renderD128", Some("amdgpu"));
        host.manifest(2, "radeon_icd.json");
        let local = host.manifest(1, &format!("radeon_icd.{arch}.json"));
        assert_eq!(host.find(), manifest("renderD128", "amdgpu", local.clone()));

        let plain = host.manifest(1, "radeon_icd.json");
        assert_eq!(host.find(), manifest("renderD128", "amdgpu", plain.clone()));

        let etc = host.places.manifests[0].join("radeon_icd.json");
        symlink(&plain, &etc).unwrap();
        assert_eq!(host.find(), manifest("renderD128", "amdgpu", etc));
    }

    /// No render node (also no `/dev/dri` at all), or one sysfs names no driver for, is left
    /// to the loader.
    #[test]
    fn a_gpu_that_cannot_be_named_is_left_to_the_loader() {
        let host = Host::new();
        host.node("card0", Some("i915"));
        host.arc_manifests();
        assert_eq!(host.find(), VulkanDriver::Loader(NoManifest::NoRenderNode));
        fs::remove_file(host.places.dri.join("card0")).unwrap();
        fs::remove_dir(&host.places.dri).unwrap();
        let driver = host.find();
        assert_eq!(driver, VulkanDriver::Loader(NoManifest::NoRenderNode));
        assert_eq!(driver.to_string(), "left to the loader: no render node");

        let host = Host::new();
        host.node("renderD128", None);
        host.arc_manifests();
        let driver = host.find();
        assert_eq!(
            driver,
            VulkanDriver::Loader(NoManifest::NoKernelDriver {
                node: "renderD128".into()
            })
        );
        assert_eq!(
            driver.to_string(),
            "left to the loader: sysfs names no kernel driver for renderD128"
        );
    }

    /// The launcher reads the line, then the manifest's path when a driver was chosen.
    #[test]
    fn the_answer_is_a_line_then_the_manifests_path() {
        let mut out = Vec::new();
        let chosen = manifest(
            "renderD128",
            "i915",
            PathBuf::from("/usr/share/vulkan/icd.d/intel_icd.json"),
        );
        answer(&chosen, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "intel_icd.json for i915 (renderD128)\n/usr/share/vulkan/icd.d/intel_icd.json\n"
        );

        let mut out = Vec::new();
        answer(&VulkanDriver::Loader(NoManifest::NoRenderNode), &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "left to the loader: no render node\n"
        );
    }

    /// The host's places are the kernel's and the loader's directories, in its order.
    #[test]
    fn the_hosts_places_are_the_kernels_and_the_loaders() {
        let places = Places::host();

        assert_eq!(places.dri, Path::new("/dev/dri"));
        assert_eq!(places.sys, Path::new("/sys"));
        assert_eq!(
            places.manifests,
            [
                "/etc/xdg/vulkan/icd.d",
                "/etc/vulkan/icd.d",
                "/usr/local/share/vulkan/icd.d",
                "/usr/share/vulkan/icd.d"
            ]
            .map(PathBuf::from)
        );
    }
}
