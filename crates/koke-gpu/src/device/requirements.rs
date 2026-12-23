// SPDX-License-Identifier: GPL-3.0-or-later
//! What `GpuDevice::open` requires of a physical device and the kernel. Pure; tested
//! without a GPU.

use std::ffi::CStr;

use ash::{ext, khr, vk};

use crate::pipeline::ImageRobustness;
use crate::spirv_iface::MAX_PUSH_BYTES;

/// The device extensions koke-gpu enables on every device.
pub(crate) const REQUIRED_EXTENSIONS: [&CStr; 7] = [
    khr::external_memory_fd::NAME,
    ext::external_memory_dma_buf::NAME,
    ext::image_drm_format_modifier::NAME,
    ext::queue_family_foreign::NAME,
    khr::external_semaphore_fd::NAME,
    khr::push_descriptor::NAME,
    ext::physical_device_drm::NAME,
];

/// What the requirement check needs to know about a physical device and the kernel.
#[derive(Clone, Debug, Default)]
pub(crate) struct DeviceFacts {
    /// The device's Vulkan API version.
    pub(crate) api_version: u32,
    /// The names of the device extensions.
    pub(crate) extensions: Vec<String>,
    pub(crate) timeline_semaphore: bool,
    pub(crate) synchronization2: bool,
    pub(crate) dynamic_rendering: bool,
    /// Builds that fail rather than compile (`FAIL_ON_PIPELINE_COMPILE_REQUIRED`; m7-plan
    /// 4.7). Required by Vulkan 1.3.
    pub(crate) pipeline_creation_cache_control: bool,
    /// A user's `discard` (CX2-3). Required by Vulkan 1.3.
    pub(crate) shader_demote_to_helper_invocation: bool,
    /// A queue family with graphics and compute.
    pub(crate) graphics_queue: bool,
    /// SYNC_FD semaphores are both exportable and importable
    /// (VUID-VkExportSemaphoreCreateInfo-handleTypes-01124).
    pub(crate) sync_fd_semaphores: bool,
    /// The kernel has the dma-buf sync_file ioctls.
    pub(crate) kernel_sync_file_ioctls: bool,
    /// `maxPushConstantsSize`: the shared layout's push range needs [`MAX_PUSH_BYTES`].
    pub(crate) max_push_constants_size: u32,
    /// The samplerAnisotropy feature, for the `LinearMipmap` sampler.
    pub(crate) sampler_anisotropy: bool,
    /// `VK_EXT_pipeline_robustness` with its pipelineRobustness feature (optional; CX15-1).
    pub(crate) pipeline_robustness: bool,
    /// The robustImageAccess feature (required by Vulkan 1.3).
    pub(crate) robust_image_access: bool,
    /// `VK_EXT_robustness2`'s robustImageAccess2 feature (optional).
    pub(crate) robust_image_access2: bool,
    /// `VK_EXT_host_image_copy` with its hostImageCopy feature, whose copies can leave an
    /// image ready to be sampled (optional).
    pub(crate) host_image_copy: bool,
}

/// How users' pipelines bound their image accesses on a device of `f` (CX15-1): per pipeline,
/// with the strongest image robustness the device supports. `None` without
/// `VK_EXT_pipeline_robustness` or any image robustness: the device opens all the same (its
/// built-in draws need none), and builds no user's pipeline.
pub(crate) fn user_image_robustness(f: &DeviceFacts) -> Option<ImageRobustness> {
    if !f.pipeline_robustness {
        return None;
    }
    if f.robust_image_access2 {
        Some(ImageRobustness::RobustImageAccess2)
    } else if f.robust_image_access {
        Some(ImageRobustness::RobustImageAccess)
    } else {
        None
    }
}

/// Checks the device requirements of `GpuDevice::open`. On failure, returns the reasons.
pub(crate) fn check_requirements(f: &DeviceFacts) -> Result<(), Vec<&'static str>> {
    let mut missing = Vec::new();
    if f.api_version < vk::API_VERSION_1_3 {
        missing.push("Vulkan 1.3");
    }
    for name in REQUIRED_EXTENSIONS {
        let name = name.to_str().unwrap_or("a required extension");
        if !f.extensions.iter().any(|e| e == name) {
            missing.push(name);
        }
    }
    for (present, feature) in [
        (f.timeline_semaphore, "the timelineSemaphore feature"),
        (f.synchronization2, "the synchronization2 feature"),
        (f.dynamic_rendering, "the dynamicRendering feature"),
        (
            f.pipeline_creation_cache_control,
            "the pipelineCreationCacheControl feature",
        ),
        (
            f.shader_demote_to_helper_invocation,
            "the shaderDemoteToHelperInvocation feature",
        ),
        (f.graphics_queue, "a graphics and compute queue family"),
        (
            f.sync_fd_semaphores,
            "SYNC_FD semaphores that are exportable and importable",
        ),
        (
            f.kernel_sync_file_ioctls,
            "the kernel's dma-buf sync_file ioctls (Linux 5.20)",
        ),
        (
            f.max_push_constants_size >= MAX_PUSH_BYTES,
            "a push constant range of 256 bytes",
        ),
        (f.sampler_anisotropy, "the samplerAnisotropy feature"),
    ] {
        if !present {
            missing.push(feature);
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing)
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{DeviceFacts, REQUIRED_EXTENSIONS, check_requirements, user_image_robustness};
    use crate::pipeline::ImageRobustness;

    fn complete() -> DeviceFacts {
        DeviceFacts {
            api_version: vk::make_api_version(0, 1, 4, 354),
            extensions: REQUIRED_EXTENSIONS
                .iter()
                .map(|n| n.to_string_lossy().into_owned())
                .chain(["VK_EXT_memory_budget".to_owned()])
                .collect(),
            timeline_semaphore: true,
            synchronization2: true,
            dynamic_rendering: true,
            pipeline_creation_cache_control: true,
            shader_demote_to_helper_invocation: true,
            graphics_queue: true,
            sync_fd_semaphores: true,
            kernel_sync_file_ioctls: true,
            max_push_constants_size: 256,
            sampler_anisotropy: true,
            pipeline_robustness: true,
            robust_image_access: true,
            robust_image_access2: true,
            host_image_copy: true,
        }
    }

    /// Without host image copies textures are uploaded through staging memory.
    #[test]
    fn host_image_copies_are_no_requirement() {
        let facts = DeviceFacts {
            host_image_copy: false,
            ..complete()
        };
        assert_eq!(check_requirements(&facts), Ok(()));
    }

    /// M4 (ADR-014 addendum M4, 2 and 8): the shared layout's 256-byte push range and the
    /// anisotropic sampler are device requirements.
    #[test]
    fn requirements_report_a_short_push_range_and_no_anisotropy() {
        let mut facts = complete();
        facts.max_push_constants_size = 128;
        let reasons = check_requirements(&facts).expect_err("a 128-byte push range");
        assert_eq!(reasons, ["a push constant range of 256 bytes"]);

        let mut facts = complete();
        facts.max_push_constants_size = 255;
        assert!(check_requirements(&facts).is_err(), "255 bytes");
        facts.max_push_constants_size = 4096;
        assert_eq!(check_requirements(&facts), Ok(()), "more than 256 bytes");

        let mut facts = complete();
        facts.sampler_anisotropy = false;
        let reasons = check_requirements(&facts).expect_err("no anisotropy");
        assert_eq!(reasons, ["the samplerAnisotropy feature"]);
    }

    /// m7-plan 4.7 (CX2-3): user pipelines fail rather than compile in kokeWM's process,
    /// and a user's `discard` needs demotion; both are Vulkan 1.3 features every device
    /// enables.
    #[test]
    fn requirements_report_no_cache_control_and_no_demotion() {
        let mut facts = complete();
        facts.pipeline_creation_cache_control = false;
        let reasons = check_requirements(&facts).expect_err("no cache control");
        assert_eq!(reasons, ["the pipelineCreationCacheControl feature"]);

        let mut facts = complete();
        facts.shader_demote_to_helper_invocation = false;
        let reasons = check_requirements(&facts).expect_err("no demotion");
        assert_eq!(reasons, ["the shaderDemoteToHelperInvocation feature"]);
    }

    #[test]
    fn a_complete_device_is_accepted() {
        assert_eq!(check_requirements(&complete()), Ok(()));
    }

    #[test]
    fn requirements_report_missing_extensions() {
        let mut facts = complete();
        facts
            .extensions
            .retain(|e| e != "VK_EXT_external_memory_dma_buf" && e != "VK_KHR_push_descriptor");
        let reasons = check_requirements(&facts).expect_err("two extensions are missing");
        assert!(
            reasons.contains(&"VK_EXT_external_memory_dma_buf"),
            "{reasons:?}"
        );
        assert!(reasons.contains(&"VK_KHR_push_descriptor"), "{reasons:?}");
        assert_eq!(reasons.len(), 2, "{reasons:?}");
    }

    #[test]
    fn requirements_report_missing_sync_fd() {
        let mut facts = complete();
        facts.sync_fd_semaphores = false;
        let reasons = check_requirements(&facts).expect_err("no SYNC_FD semaphores");
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert!(reasons[0].contains("SYNC_FD"), "{reasons:?}");

        let mut facts = complete();
        facts.kernel_sync_file_ioctls = false;
        let reasons = check_requirements(&facts).expect_err("an old kernel");
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert!(reasons[0].contains("sync_file"), "{reasons:?}");
    }

    #[test]
    fn requirements_report_version_features_and_queue() {
        let facts = DeviceFacts {
            api_version: vk::make_api_version(0, 1, 2, 0),
            timeline_semaphore: false,
            synchronization2: false,
            dynamic_rendering: false,
            graphics_queue: false,
            ..complete()
        };
        let reasons = check_requirements(&facts).expect_err("an old device");
        for needle in [
            "Vulkan 1.3",
            "timelineSemaphore",
            "synchronization2",
            "dynamicRendering",
            "graphics",
        ] {
            assert!(
                reasons.iter().any(|r| r.contains(needle)),
                "{needle}: {reasons:?}"
            );
        }
    }

    /// CX15-1: users' pipelines bound their image accesses per pipeline
    /// (`VK_EXT_pipeline_robustness`), with robustImageAccess2 where the device supports it,
    /// else robustImageAccess; without the extension or either, there is no robustness for
    /// them, and the device still opens (it is no requirement: the built-in draws need none).
    #[test]
    fn users_pipelines_take_the_strongest_image_robustness_per_pipeline() {
        assert_eq!(
            user_image_robustness(&complete()),
            Some(ImageRobustness::RobustImageAccess2)
        );
        let v1 = DeviceFacts {
            robust_image_access2: false,
            ..complete()
        };
        assert_eq!(
            user_image_robustness(&v1),
            Some(ImageRobustness::RobustImageAccess)
        );
        for facts in [
            DeviceFacts {
                pipeline_robustness: false,
                ..complete()
            },
            DeviceFacts {
                robust_image_access: false,
                ..v1.clone()
            },
        ] {
            assert_eq!(user_image_robustness(&facts), None, "{facts:?}");
            check_requirements(&facts).expect("no requirement");
        }
    }
}
