// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening a device: the instance with its validation settings, the physical device of a
//! DRM node, and the logical device. Each owner destroys what it created when dropped.

use std::ffi::{CStr, c_char};
use std::sync::Arc;

use ash::{ext, vk};

use super::limits::{RenderLimits, TextureLimits};
use super::requirements::{
    DeviceFacts, REQUIRED_EXTENSIONS, check_requirements, user_image_robustness,
};
use super::{DrmNodeId, Validation};
use crate::diagnostics::{self, Diagnostics};
use crate::error::{OpenError, Unsuitable};
use crate::image::ImageFormat;
use crate::pipeline::build::CacheIdentity;
use crate::pipeline::{ImageRobustness, vk_image_format};
use crate::timing::TimestampClock;

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// A Vulkan instance and, with validation, its debug messenger.
pub(crate) struct Instance {
    pub(crate) instance: ash::Instance,
    pub(crate) debug_utils: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    /// The user data of the messengers, which report until `vkDestroyInstance` returns.
    /// Released in `Drop` after the instance is destroyed.
    diagnostics: Option<Arc<Diagnostics>>,
    /// Keeps the loader loaded until the instance is destroyed.
    _entry: ash::Entry,
}

impl Instance {
    /// Creates the instance. With validation, the messenger is also chained into instance
    /// creation, so messages of instance creation and destruction reach `diagnostics` too;
    /// synchronization validation is enabled with `VK_EXT_layer_settings`.
    pub(crate) fn new(
        validation: Validation,
        diagnostics: &Arc<Diagnostics>,
    ) -> Result<Self, OpenError> {
        // SAFETY: loads the system Vulkan loader, which stays loaded while `entry` lives.
        let entry =
            unsafe { ash::Entry::load() }.map_err(|e| OpenError::NoLoader(e.to_string()))?;
        let app = vk::ApplicationInfo::default()
            .application_name(c"kokewm")
            .api_version(vk::API_VERSION_1_3);
        let info = vk::InstanceCreateInfo::default().application_info(&app);
        if validation == Validation::Off {
            // SAFETY: the create info lives on this frame.
            let instance = unsafe { entry.create_instance(&info, None) }
                .map_err(|e| OpenError::vulkan("vkCreateInstance", e))?;
            return Ok(Self {
                instance,
                debug_utils: None,
                diagnostics: None,
                _entry: entry,
            });
        }
        check_validation_layer(&entry)?;
        let layers = [VALIDATION_LAYER.as_ptr()];
        let extensions = [
            ext::debug_utils::NAME.as_ptr(),
            ext::layer_settings::NAME.as_ptr(),
        ];
        let (enabled, disabled) = (vk::TRUE, vk::FALSE);
        let sync = if validation == Validation::CoreAndSync {
            &enabled
        } else {
            &disabled
        };
        let callback_action: [*const c_char; 1] = [c"VK_DBG_LAYER_ACTION_CALLBACK".as_ptr()];
        let settings = [
            bool_setting(c"validate_core", &enabled),
            bool_setting(c"validate_sync", sync),
            bool_setting(c"syncval_full_validation", sync),
            // Without it, synchronization validation ignores the memory accesses of shaders,
            // such as sampling a texture (`sync_validation_catches_missing_barrier`).
            bool_setting(c"syncval_shader_accesses_heuristic", sync),
            bool_setting(c"enable_message_limit", &disabled),
            vk::LayerSettingEXT {
                p_layer_name: VALIDATION_LAYER.as_ptr(),
                p_setting_name: c"debug_action".as_ptr(),
                ty: vk::LayerSettingTypeEXT::STRING,
                value_count: 1,
                p_values: callback_action.as_ptr().cast(),
                ..Default::default()
            },
        ];
        let mut layer_settings = vk::LayerSettingsCreateInfoEXT::default().settings(&settings);
        let mut messenger = diagnostics::messenger_info(diagnostics);
        let info = info
            .enabled_layer_names(&layers)
            .enabled_extension_names(&extensions)
            .push_next(&mut messenger)
            .push_next(&mut layer_settings);
        // SAFETY: every pointer in the create info lives on this frame; the messenger's
        // user data is `diagnostics`, which the caller holds until this returns and the
        // instance holds from then until after vkDestroyInstance.
        let instance = unsafe { entry.create_instance(&info, None) }
            .map_err(|e| OpenError::vulkan("vkCreateInstance", e))?;
        let debug_utils = ext::debug_utils::Instance::new(&entry, &instance);
        let mut this = Self {
            instance,
            debug_utils: None,
            diagnostics: Some(Arc::clone(diagnostics)),
            _entry: entry,
        };
        let info = diagnostics::messenger_info(diagnostics);
        // SAFETY: the create info's user data outlives the messenger (the instance holds
        // it, see above).
        let messenger = unsafe { debug_utils.create_debug_utils_messenger(&info, None) }
            .map_err(|e| OpenError::vulkan("vkCreateDebugUtilsMessengerEXT", e))?;
        this.debug_utils = Some((debug_utils, messenger));
        Ok(this)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if let Some((debug_utils, messenger)) = self.debug_utils.take() {
            // SAFETY: the messenger is destroyed once, before its instance.
            unsafe { debug_utils.destroy_debug_utils_messenger(messenger, None) };
        }
        // SAFETY: every object created from the instance is gone (the logical device is
        // dropped first).
        unsafe { self.instance.destroy_instance(None) };
        // Only now may the messengers' user data go.
        self.diagnostics = None;
    }
}

fn bool_setting<'a>(name: &'a CStr, value: &'a vk::Bool32) -> vk::LayerSettingEXT<'a> {
    vk::LayerSettingEXT {
        p_layer_name: VALIDATION_LAYER.as_ptr(),
        p_setting_name: name.as_ptr(),
        ty: vk::LayerSettingTypeEXT::BOOL32,
        value_count: 1,
        p_values: std::ptr::from_ref(value).cast(),
        ..Default::default()
    }
}

/// The validation layer must exist and expose `VK_EXT_layer_settings`; without it the layer
/// would ignore the settings and run without synchronization validation.
fn check_validation_layer(entry: &ash::Entry) -> Result<(), OpenError> {
    // SAFETY: a query on a loaded entry.
    let layers = unsafe { entry.enumerate_instance_layer_properties() }
        .map_err(|e| OpenError::vulkan("vkEnumerateInstanceLayerProperties", e))?;
    if !layers
        .iter()
        .any(|l| l.layer_name_as_c_str() == Ok(VALIDATION_LAYER))
    {
        return Err(OpenError::ValidationUnavailable);
    }
    // SAFETY: a query on a loaded entry.
    let extensions =
        unsafe { entry.enumerate_instance_extension_properties(Some(VALIDATION_LAYER)) }
            .map_err(|e| OpenError::vulkan("vkEnumerateInstanceExtensionProperties", e))?;
    if !extensions
        .iter()
        .any(|e| e.extension_name_as_c_str() == Ok(ext::layer_settings::NAME))
    {
        return Err(OpenError::ValidationUnavailable);
    }
    Ok(())
}

/// A physical device that meets the requirements and has the requested DRM node.
pub(crate) struct Candidate {
    pub(crate) physical: vk::PhysicalDevice,
    pub(crate) name: String,
    pub(crate) driver: String,
    pub(crate) api_version: u32,
    pub(crate) render_node: DrmNodeId,
    pub(crate) primary_node: Option<DrmNodeId>,
    pub(crate) queue_family: u32,
    pub(crate) memory_budget: bool,
    pub(crate) limits: RenderLimits,
    pub(crate) texture_limits: TextureLimits,
    /// `maxSamplerAnisotropy`.
    pub(crate) max_sampler_anisotropy: f32,
    /// How the queue's timestamps count, if it writes them.
    pub(crate) timestamps: Option<TimestampClock>,
    /// What identifies its driver's pipeline-cache blobs.
    pub(crate) cache_identity: CacheIdentity,
    /// How users' pipelines bound their image accesses; `None`: no user's pipeline is built.
    pub(crate) user_images: Option<ImageRobustness>,
    /// Whether the host can fill images ([`HostCopies`](crate::image::host_copy::HostCopies)).
    pub(crate) host_image_copy: bool,
}

/// The facts of one physical device.
struct Probe {
    name: String,
    driver: String,
    facts: DeviceFacts,
    limits: RenderLimits,
    max_sampler_anisotropy: f32,
    timestamps: Option<TimestampClock>,
    render_node: Option<DrmNodeId>,
    primary_node: Option<DrmNodeId>,
    queue_family: Option<u32>,
    cache_identity: CacheIdentity,
}

/// The physical device whose primary or render node is `node`, if it meets the
/// requirements; otherwise the reasons of every device.
pub(crate) fn select(instance: &Instance, node: DrmNodeId) -> Result<Candidate, OpenError> {
    // SAFETY: a query on a live instance.
    let physicals = unsafe { instance.instance.enumerate_physical_devices() }
        .map_err(|e| OpenError::vulkan("vkEnumeratePhysicalDevices", e))?;
    let mut reasons = Vec::new();
    for physical in physicals {
        let probe = probe(&instance.instance, physical)?;
        if probe.render_node != Some(node) && probe.primary_node != Some(node) {
            reasons.push(Unsuitable {
                device: probe.name,
                missing: vec!["a primary or render node equal to the requested node"],
            });
            continue;
        }
        if let Err(missing) = check_requirements(&probe.facts) {
            reasons.push(Unsuitable {
                device: probe.name,
                missing,
            });
            continue;
        }
        let (Some(render_node), Some(queue_family)) = (probe.render_node, probe.queue_family)
        else {
            reasons.push(Unsuitable {
                device: probe.name,
                missing: vec!["a render node"],
            });
            continue;
        };
        let memory_budget = probe
            .facts
            .extensions
            .iter()
            .any(|e| e.as_bytes() == ext::memory_budget::NAME.to_bytes());
        return Ok(Candidate {
            physical,
            name: probe.name,
            driver: probe.driver,
            api_version: probe.facts.api_version,
            render_node,
            primary_node: probe.primary_node,
            queue_family,
            memory_budget,
            limits: probe.limits,
            max_sampler_anisotropy: probe.max_sampler_anisotropy,
            timestamps: probe.timestamps,
            cache_identity: probe.cache_identity,
            user_images: user_image_robustness(&probe.facts),
            host_image_copy: probe.facts.host_image_copy,
            texture_limits: texture_limits(&instance.instance, physical)?,
        });
    }
    Err(OpenError::NoSuitableDevice { node, reasons })
}

fn probe(instance: &ash::Instance, physical: vk::PhysicalDevice) -> Result<Probe, OpenError> {
    // SAFETY: queries on a live instance.
    let extensions: Vec<String> =
        unsafe { instance.enumerate_device_extension_properties(physical) }
            .map_err(|e| OpenError::vulkan("vkEnumerateDeviceExtensionProperties", e))?
            .iter()
            .filter_map(|e| e.extension_name_as_c_str().ok())
            .map(|e| e.to_string_lossy().into_owned())
            .collect();
    let has = |name: &CStr| extensions.iter().any(|e| e.as_bytes() == name.to_bytes());
    let has_drm = has(ext::physical_device_drm::NAME);

    // SAFETY: a query on a live instance.
    let api_version = unsafe { instance.get_physical_device_properties(physical) }.api_version;
    let vulkan_1_3 = api_version >= vk::API_VERSION_1_3;
    let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::default();
    let mut driver = vk::PhysicalDeviceDriverProperties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default();
    if has_drm {
        properties = properties.push_next(&mut drm);
    }
    if vulkan_1_3 {
        properties = properties.push_next(&mut driver);
    }
    // SAFETY: the pNext chain holds only structures of extensions and versions the device
    // supports, and lives on this frame.
    unsafe { instance.get_physical_device_properties2(physical, &mut properties) };
    let limits = RenderLimits::from_device(&properties.properties.limits);
    let timestamp_period = properties.properties.limits.timestamp_period;
    let max_push_constants_size = properties.properties.limits.max_push_constants_size;
    let max_sampler_anisotropy = properties.properties.limits.max_sampler_anisotropy;
    let cache_identity = CacheIdentity {
        vendor_id: properties.properties.vendor_id,
        device_id: properties.properties.device_id,
        driver_version: properties.properties.driver_version,
        uuid: properties.properties.pipeline_cache_uuid,
    };
    let name = properties
        .properties
        .device_name_as_c_str()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let driver_name = driver
        .driver_name_as_c_str()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut vulkan12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut vulkan13 = vk::PhysicalDeviceVulkan13Features::default();
    let mut pipeline_robustness = vk::PhysicalDevicePipelineRobustnessFeaturesEXT::default();
    let mut robustness2 = vk::PhysicalDeviceRobustness2FeaturesEXT::default();
    let mut host_image_copy = vk::PhysicalDeviceHostImageCopyFeaturesEXT::default();
    let mut sampler_anisotropy = false;
    if vulkan_1_3 {
        let mut features = vk::PhysicalDeviceFeatures2::default()
            .push_next(&mut vulkan12)
            .push_next(&mut vulkan13);
        if has(ext::pipeline_robustness::NAME) {
            features = features.push_next(&mut pipeline_robustness);
        }
        if has(ext::robustness2::NAME) {
            features = features.push_next(&mut robustness2);
        }
        if has(ext::host_image_copy::NAME) {
            features = features.push_next(&mut host_image_copy);
        }
        // SAFETY: a Vulkan 1.3 device knows both core structures, and the device supports
        // the extension of each other one chained; the chain lives on this frame.
        unsafe { instance.get_physical_device_features2(physical, &mut features) };
        sampler_anisotropy = features.features.sampler_anisotropy != 0;
    }

    // SAFETY: a query on a live instance.
    let families = unsafe { instance.get_physical_device_queue_family_properties(physical) };
    let queue_family = families
        .iter()
        .position(|q| {
            q.queue_flags
                .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
        })
        .and_then(|i| u32::try_from(i).ok());
    let timestamps = queue_family.and_then(|i| {
        TimestampClock::of(families[i as usize].timestamp_valid_bits, timestamp_period)
    });

    let mut sync_fd = vk::ExternalSemaphoreProperties::default();
    // SAFETY: a query on a live instance (core in Vulkan 1.1).
    unsafe {
        instance.get_physical_device_external_semaphore_properties(
            physical,
            &vk::PhysicalDeviceExternalSemaphoreInfo::default()
                .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD),
            &mut sync_fd,
        );
    }
    let node = |has: vk::Bool32, major: i64, minor: i64| {
        (has_drm && has != 0).then_some(DrmNodeId {
            major: u32::try_from(major).unwrap_or(u32::MAX),
            minor: u32::try_from(minor).unwrap_or(u32::MAX),
        })
    };
    let facts = DeviceFacts {
        api_version,
        timeline_semaphore: vulkan12.timeline_semaphore != 0,
        synchronization2: vulkan13.synchronization2 != 0,
        dynamic_rendering: vulkan13.dynamic_rendering != 0,
        pipeline_creation_cache_control: vulkan13.pipeline_creation_cache_control != 0,
        shader_demote_to_helper_invocation: vulkan13.shader_demote_to_helper_invocation != 0,
        graphics_queue: queue_family.is_some(),
        sync_fd_semaphores: sync_fd.external_semaphore_features.contains(
            vk::ExternalSemaphoreFeatureFlags::EXPORTABLE
                | vk::ExternalSemaphoreFeatureFlags::IMPORTABLE,
        ),
        kernel_sync_file_ioctls: crate::dmabuf::sync::kernel_has_sync_file_ioctls(),
        max_push_constants_size,
        sampler_anisotropy,
        pipeline_robustness: pipeline_robustness.pipeline_robustness != 0,
        robust_image_access: vulkan13.robust_image_access != 0,
        robust_image_access2: robustness2.robust_image_access2 != 0,
        host_image_copy: host_image_copy.host_image_copy != 0
            && host_copy_layouts(instance, physical)
                .contains(&vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL),
        extensions,
    };
    Ok(Probe {
        name,
        driver: driver_name,
        limits,
        max_sampler_anisotropy,
        timestamps,
        render_node: node(drm.has_render, drm.render_major, drm.render_minor),
        primary_node: node(drm.has_primary, drm.primary_major, drm.primary_minor),
        queue_family,
        facts,
        cache_identity,
    })
}

/// The layouts in which the host can write images of `physical`, which supports
/// `VK_EXT_host_image_copy`.
fn host_copy_layouts(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
) -> Vec<vk::ImageLayout> {
    let mut host = vk::PhysicalDeviceHostImageCopyPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut host);
    // SAFETY: the device supports the extension of the chained structure, whose null arrays
    // ask for their lengths; the chain lives on this frame.
    unsafe { instance.get_physical_device_properties2(physical, &mut properties) };
    let mut layouts = vec![vk::ImageLayout::UNDEFINED; host.copy_dst_layout_count as usize];
    let mut host =
        vk::PhysicalDeviceHostImageCopyPropertiesEXT::default().copy_dst_layouts(&mut layouts);
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut host);
    // SAFETY: as above, with the one array as long as its count says.
    unsafe { instance.get_physical_device_properties2(physical, &mut properties) };
    let written = host.copy_dst_layout_count as usize;
    layouts.truncate(written);
    layouts
}

/// The largest texture of `physical` that uploads fill ([`TextureLimits`]); a format that
/// cannot be such a texture does not count.
fn texture_limits(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
) -> Result<TextureLimits, OpenError> {
    let mut extents = Vec::new();
    for format in ImageFormat::ALL {
        // SAFETY: a query on a live instance.
        let properties = unsafe {
            instance.get_physical_device_image_format_properties(
                physical,
                vk_image_format(format),
                vk::ImageType::TYPE_2D,
                vk::ImageTiling::OPTIMAL,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
                vk::ImageCreateFlags::empty(),
            )
        };
        match properties {
            Ok(p) => extents.push(p.max_extent),
            Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) => {}
            Err(e) => {
                return Err(OpenError::vulkan(
                    "vkGetPhysicalDeviceImageFormatProperties",
                    e,
                ));
            }
        }
    }
    Ok(TextureLimits::from_extents(extents))
}

/// A logical device, destroyed when dropped.
pub(crate) struct LogicalDevice(pub(crate) ash::Device);

impl LogicalDevice {
    /// Creates the device with the required extensions (and memory_budget if available),
    /// timeline semaphores, synchronization2, dynamic rendering, pipeline creation cache
    /// control (builds that fail rather than compile), demotion to helper invocations (a
    /// user's `discard`; CX2-3), sampler anisotropy, pipeline robustness where users'
    /// pipelines take it (no robustness for the device as a whole; CX15-1), host image copies
    /// if available, and one queue.
    pub(crate) fn new(instance: &Instance, c: &Candidate) -> Result<Self, OpenError> {
        let priorities = [1.0f32];
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(c.queue_family)
            .queue_priorities(&priorities)];
        let mut extensions: Vec<*const c_char> =
            REQUIRED_EXTENSIONS.iter().map(|n| n.as_ptr()).collect();
        if c.memory_budget {
            extensions.push(ext::memory_budget::NAME.as_ptr());
        }
        if c.user_images.is_some() {
            extensions.push(ext::pipeline_robustness::NAME.as_ptr());
        }
        if c.host_image_copy {
            extensions.push(ext::host_image_copy::NAME.as_ptr());
        }
        let mut pipeline_robustness =
            vk::PhysicalDevicePipelineRobustnessFeaturesEXT::default().pipeline_robustness(true);
        let mut host_image_copy =
            vk::PhysicalDeviceHostImageCopyFeaturesEXT::default().host_image_copy(true);
        let mut vulkan12 = vk::PhysicalDeviceVulkan12Features::default().timeline_semaphore(true);
        let mut vulkan13 = vk::PhysicalDeviceVulkan13Features::default()
            .synchronization2(true)
            .dynamic_rendering(true)
            .pipeline_creation_cache_control(true)
            .shader_demote_to_helper_invocation(true);
        let features = vk::PhysicalDeviceFeatures::default().sampler_anisotropy(true);
        let mut info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&extensions)
            .enabled_features(&features)
            .push_next(&mut vulkan12)
            .push_next(&mut vulkan13);
        if c.user_images.is_some() {
            info = info.push_next(&mut pipeline_robustness);
        }
        if c.host_image_copy {
            info = info.push_next(&mut host_image_copy);
        }
        // SAFETY: the physical device meets the requirements checked in `select`; the create
        // info lives on this frame.
        unsafe { instance.instance.create_device(c.physical, &info, None) }
            .map(Self)
            .map_err(|e| OpenError::vulkan("vkCreateDevice", e))
    }
}

impl Drop for LogicalDevice {
    fn drop(&mut self) {
        // SAFETY: the device owner destroys every child object first (`DeviceShared`).
        unsafe { self.0.destroy_device(None) };
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use std::sync::Arc;

    use super::Instance;
    use crate::device::Validation;
    use crate::diagnostics::Diagnostics;
    use crate::testing::GpuSlot;

    #[test]
    fn instance_keeps_its_diagnostics_until_destroyed() {
        let _slot = GpuSlot::acquire();
        let diagnostics = Arc::new(Diagnostics::default());
        let instance = Instance::new(Validation::CoreAndSync, &diagnostics).expect("an instance");
        let weak = Arc::downgrade(&diagnostics);
        drop(diagnostics);
        let kept = weak
            .upgrade()
            .expect("the messenger's user data must outlive vkDestroyInstance");
        assert_eq!(kept.error_count(), 0, "{:?}", kept.messages());
        drop(kept);
        drop(instance);
        assert!(weak.upgrade().is_none());
    }
}
