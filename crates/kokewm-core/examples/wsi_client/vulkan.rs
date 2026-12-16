// SPDX-License-Identifier: GPL-3.0-or-later
//! The client's Vulkan, the only module of the client that may use `unsafe` (ADR-014's
//! audited site for m5b-plan E1, scripts/check-deps.sh): a Wayland surface of Mesa's WSI
//! ([`Wsi`]), the formats it offers, and a swapchain that presents one picture of texels
//! as they are, copied into each image ([`Presenter`]).
//!
//! The instance enables `VK_KHR_surface`, `VK_KHR_wayland_surface` and
//! `VK_EXT_swapchain_colorspace` (with the validation layer, `VK_EXT_debug_utils`), never
//! `VK_KHR_display`, with which ANV would open the card's primary (KMS) node: the device
//! is reached through its render node only.
#![deny(
    unsafe_op_in_unsafe_fn,
    clippy::undocumented_unsafe_blocks,
    clippy::multiple_unsafe_ops_per_block
)]

use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ash::{ext, khr, vk};

use crate::wayland::WaylandHandles;

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";
/// How long an acquire, a fence or a present wait may take.
const TIMEOUT: Duration = Duration::from_secs(5);

/// The validation layer's errors and warnings so far.
static VALIDATION_MESSAGES: AtomicUsize = AtomicUsize::new(0);

/// The validation layer's errors and warnings so far (0 without the layer).
pub(crate) fn validation_messages() -> usize {
    VALIDATION_MESSAGES.load(Ordering::Relaxed)
}

/// A Vulkan surface of the window, and the device that presents to it.
pub(crate) struct Wsi<'w> {
    _entry: ash::Entry,
    instance: ash::Instance,
    debug: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    surfaces: khr::surface::Instance,
    surface: vk::SurfaceKHR,
    physical: vk::PhysicalDevice,
    queue_family: u32,
    name: String,
    _window: WaylandHandles<'w>,
}

fn failed(what: &str) -> impl FnOnce(vk::Result) -> String + '_ {
    move |e| format!("{what}: {e}")
}

impl<'w> Wsi<'w> {
    /// Creates the instance (with the validation layer if `validation`), the surface of
    /// `window`, and picks the first device whose queue family presents to it.
    pub(crate) fn new(window: WaylandHandles<'w>, validation: bool) -> Result<Self, String> {
        // SAFETY: loads the system Vulkan loader, which stays loaded while `entry` lives.
        let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("no Vulkan loader: {e}"))?;
        let app = vk::ApplicationInfo::default()
            .application_name(c"kokewm-wsi-client")
            .api_version(vk::API_VERSION_1_3);
        let mut extensions: Vec<*const c_char> = vec![
            khr::surface::NAME.as_ptr(),
            khr::wayland_surface::NAME.as_ptr(),
            ext::swapchain_colorspace::NAME.as_ptr(),
        ];
        let layers = [VALIDATION_LAYER.as_ptr()];
        let mut messenger = vk::DebugUtilsMessengerCreateInfoEXT::default()
            .message_severity(
                vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                    | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
            )
            // The validation layer's own messages: the loader's (general) tell of the
            // implicit layers the test's environment turns off.
            .message_type(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION)
            .pfn_user_callback(Some(on_message));
        let mut info = vk::InstanceCreateInfo::default().application_info(&app);
        if validation {
            extensions.push(ext::debug_utils::NAME.as_ptr());
            info = info.enabled_layer_names(&layers).push_next(&mut messenger);
        }
        let info = info.enabled_extension_names(&extensions);
        // SAFETY: every pointer of the create info lives on this frame.
        let instance =
            unsafe { entry.create_instance(&info, None) }.map_err(failed("vkCreateInstance"))?;
        let mut wsi = Self {
            surfaces: khr::surface::Instance::new(&entry, &instance),
            debug: None,
            surface: vk::SurfaceKHR::null(),
            physical: vk::PhysicalDevice::null(),
            queue_family: 0,
            name: String::new(),
            instance,
            _entry: entry,
            _window: window,
        };
        if validation {
            let debug = ext::debug_utils::Instance::new(&wsi._entry, &wsi.instance);
            let info = vk::DebugUtilsMessengerCreateInfoEXT {
                p_next: std::ptr::null(),
                ..messenger
            };
            // SAFETY: the callback has no user data.
            let handle = unsafe { debug.create_debug_utils_messenger(&info, None) }
                .map_err(failed("vkCreateDebugUtilsMessengerEXT"))?;
            wsi.debug = Some((debug, handle));
        }
        let wayland = khr::wayland_surface::Instance::new(&wsi._entry, &wsi.instance);
        let info = vk::WaylandSurfaceCreateInfoKHR::default()
            .display(window.display.as_ptr())
            .surface(window.surface.as_ptr());
        // SAFETY: the display and the surface are libwayland's, alive while the window that
        // `window` borrows lives, which outlives `wsi` ('w).
        wsi.surface = unsafe { wayland.create_wayland_surface(&info, None) }
            .map_err(failed("vkCreateWaylandSurfaceKHR"))?;
        // SAFETY: a query of the live instance.
        let physicals = unsafe { wsi.instance.enumerate_physical_devices() }
            .map_err(failed("vkEnumeratePhysicalDevices"))?;
        for physical in physicals {
            // SAFETY: a query of a physical device of the instance.
            let families = unsafe {
                wsi.instance
                    .get_physical_device_queue_family_properties(physical)
            };
            for (index, family) in (0u32..).zip(families) {
                if !family.queue_flags.contains(vk::QueueFlags::GRAPHICS) {
                    continue;
                }
                // SAFETY: a query of the surface and a queue family of the device.
                let presents = unsafe {
                    wsi.surfaces
                        .get_physical_device_surface_support(physical, index, wsi.surface)
                }
                .map_err(failed("vkGetPhysicalDeviceSurfaceSupportKHR"))?;
                if presents {
                    // SAFETY: a query of a physical device of the instance.
                    let properties =
                        unsafe { wsi.instance.get_physical_device_properties(physical) };
                    wsi.name = properties
                        .device_name_as_c_str()
                        .map_or_else(|_| "?".into(), |n| n.to_string_lossy().into_owned());
                    wsi.physical = physical;
                    wsi.queue_family = index;
                    return Ok(wsi);
                }
            }
        }
        Err("no device presents to the surface".into())
    }

    /// The device's name.
    pub(crate) fn device_name(&self) -> &str {
        &self.name
    }

    /// What `vkGetPhysicalDeviceSurfaceFormatsKHR` offers for the surface.
    pub(crate) fn surface_formats(&self) -> Result<Vec<vk::SurfaceFormatKHR>, String> {
        // SAFETY: a query of the live surface on its device.
        unsafe {
            self.surfaces
                .get_physical_device_surface_formats(self.physical, self.surface)
        }
        .map_err(failed("vkGetPhysicalDeviceSurfaceFormatsKHR"))
    }
}

impl Drop for Wsi<'_> {
    fn drop(&mut self) {
        // SAFETY: the presenter, which borrows `self`, is gone, and with it the swapchain.
        unsafe { self.surfaces.destroy_surface(self.surface, None) };
        if let Some((debug, handle)) = self.debug.take() {
            // SAFETY: destroyed once, before its instance.
            unsafe { debug.destroy_debug_utils_messenger(handle, None) };
        }
        // SAFETY: every object of the instance is gone.
        unsafe { self.instance.destroy_instance(None) };
    }
}

unsafe extern "system" fn on_message(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _: *mut c_void,
) -> vk::Bool32 {
    VALIDATION_MESSAGES.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the layer passes valid callback data for the call's duration.
    let message = unsafe { data.as_ref() }
        // SAFETY: the message is a NUL-terminated string of the layer, or null.
        .and_then(|d| unsafe { d.message_as_c_str() })
        .map_or_else(|| "?".into(), |m| m.to_string_lossy().into_owned());
    eprintln!("wsi_client: validation {severity:?}: {message}");
    vk::FALSE
}

/// What a [`Presenter`] makes and presents: a swapchain of `format` in `color_space`, of
/// `extent`, whose every image is the `texels` (tightly packed rows of the format).
pub(crate) struct Picture<'a> {
    pub(crate) format: vk::Format,
    pub(crate) color_space: vk::ColorSpaceKHR,
    pub(crate) extent: vk::Extent2D,
    pub(crate) texels: &'a [u8],
}

/// What [`Presenter::present`] did.
pub(crate) struct Presented {
    /// The presents that `vkQueuePresentKHR` took.
    pub(crate) frames: u64,
    /// Whether `vkWaitForPresentKHR` saw the last one presented (`None`: the device has no
    /// `VK_KHR_present_wait`).
    pub(crate) last_waited: Option<bool>,
}

/// A device and a swapchain on a [`Wsi`]'s surface that present one picture.
pub(crate) struct Presenter<'s, 'w> {
    wsi: &'s Wsi<'w>,
    device: ash::Device,
    swapchains: khr::swapchain::Device,
    present_wait: Option<khr::present_wait::Device>,
    queue: vk::Queue,
    swapchain: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    extent: vk::Extent2D,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    acquired: vk::Semaphore,
    drawn: Vec<vk::Semaphore>,
    fence: vk::Fence,
    presented: u64,
}

impl<'s, 'w> Presenter<'s, 'w> {
    /// Creates the device (with `VK_KHR_present_id` and `VK_KHR_present_wait` when it has
    /// them), the swapchain of `picture` (FIFO, premultiplied α, transfer destination) and
    /// the staging buffer of its texels.
    pub(crate) fn new(wsi: &'s Wsi<'w>, picture: &Picture<'_>) -> Result<Self, String> {
        let instance = &wsi.instance;
        // SAFETY: a query of a physical device of the instance.
        let available = unsafe { instance.enumerate_device_extension_properties(wsi.physical) }
            .map_err(failed("vkEnumerateDeviceExtensionProperties"))?;
        let has = |name: &CStr| {
            available
                .iter()
                .any(|e| e.extension_name_as_c_str() == Ok(name))
        };
        let waits = has(khr::present_id::NAME) && has(khr::present_wait::NAME);
        let mut extensions = vec![khr::swapchain::NAME.as_ptr()];
        if waits {
            extensions.extend([
                khr::present_id::NAME.as_ptr(),
                khr::present_wait::NAME.as_ptr(),
            ]);
        }
        let priorities = [1.0];
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(wsi.queue_family)
            .queue_priorities(&priorities)];
        let mut present_id = vk::PhysicalDevicePresentIdFeaturesKHR::default().present_id(true);
        let mut present_wait =
            vk::PhysicalDevicePresentWaitFeaturesKHR::default().present_wait(true);
        let mut info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&extensions);
        if waits {
            info = info.push_next(&mut present_id).push_next(&mut present_wait);
        }
        // SAFETY: every pointer of the create info lives on this frame.
        let device = unsafe { instance.create_device(wsi.physical, &info, None) }
            .map_err(failed("vkCreateDevice"))?;
        let mut this = Self {
            swapchains: khr::swapchain::Device::new(instance, &device),
            present_wait: waits.then(|| khr::present_wait::Device::new(instance, &device)),
            // SAFETY: the device has one queue of this family.
            queue: unsafe { device.get_device_queue(wsi.queue_family, 0) },
            device,
            wsi,
            swapchain: vk::SwapchainKHR::null(),
            images: Vec::new(),
            extent: picture.extent,
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            pool: vk::CommandPool::null(),
            commands: vk::CommandBuffer::null(),
            acquired: vk::Semaphore::null(),
            drawn: Vec::new(),
            fence: vk::Fence::null(),
            presented: 0,
        };
        this.create_swapchain(picture)?;
        this.create_staging(picture.texels)?;
        this.create_sync()?;
        Ok(this)
    }

    /// The swapchain's images.
    pub(crate) fn image_count(&self) -> usize {
        self.images.len()
    }

    fn create_swapchain(&mut self, picture: &Picture<'_>) -> Result<(), String> {
        let (surfaces, physical, surface) =
            (&self.wsi.surfaces, self.wsi.physical, self.wsi.surface);
        // SAFETY: a query of the live surface on its device.
        let caps = unsafe { surfaces.get_physical_device_surface_capabilities(physical, surface) }
            .map_err(failed("vkGetPhysicalDeviceSurfaceCapabilitiesKHR"))?;
        if !caps
            .supported_composite_alpha
            .contains(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED)
        {
            return Err(format!(
                "no premultiplied composite alpha: {:?}",
                caps.supported_composite_alpha
            ));
        }
        if !caps
            .supported_usage_flags
            .contains(vk::ImageUsageFlags::TRANSFER_DST)
        {
            return Err(format!(
                "the images cannot be transfer destinations: {:?}",
                caps.supported_usage_flags
            ));
        }
        if caps.current_extent.width != u32::MAX && caps.current_extent != picture.extent {
            return Err(format!("the surface is {:?}", caps.current_extent));
        }
        let mut count = caps.min_image_count.max(2);
        if caps.max_image_count > 0 {
            count = count.min(caps.max_image_count);
        }
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(surface)
            .min_image_count(count)
            .image_format(picture.format)
            .image_color_space(picture.color_space)
            .image_extent(picture.extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::TRANSFER_DST)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(vk::SurfaceTransformFlagsKHR::IDENTITY)
            .composite_alpha(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED)
            .present_mode(vk::PresentModeKHR::FIFO)
            .clipped(true);
        // SAFETY: the create info lives on this frame; the surface outlives the swapchain.
        self.swapchain = unsafe { self.swapchains.create_swapchain(&info, None) }
            .map_err(failed("vkCreateSwapchainKHR"))?;
        // SAFETY: a query of the live swapchain.
        self.images = unsafe { self.swapchains.get_swapchain_images(self.swapchain) }
            .map_err(failed("vkGetSwapchainImagesKHR"))?;
        Ok(())
    }

    fn create_staging(&mut self, texels: &[u8]) -> Result<(), String> {
        let size = u64::try_from(texels.len()).map_err(|e| e.to_string())?;
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(vk::BufferUsageFlags::TRANSFER_SRC);
        // SAFETY: the create info lives on this frame.
        self.buffer =
            unsafe { self.device.create_buffer(&info, None) }.map_err(failed("vkCreateBuffer"))?;
        // SAFETY: a query of the live buffer.
        let needs = unsafe { self.device.get_buffer_memory_requirements(self.buffer) };
        // SAFETY: a query of the device's physical device.
        let types = unsafe {
            self.wsi
                .instance
                .get_physical_device_memory_properties(self.wsi.physical)
        };
        let wanted = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let index = (0..types.memory_type_count)
            .find(|&i| {
                needs.memory_type_bits & (1 << i) != 0
                    && types.memory_types[i as usize]
                        .property_flags
                        .contains(wanted)
            })
            .ok_or("no host-visible coherent memory")?;
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(index);
        // SAFETY: the allocate info lives on this frame.
        self.memory = unsafe { self.device.allocate_memory(&info, None) }
            .map_err(failed("vkAllocateMemory"))?;
        // SAFETY: the memory is new, of the buffer's requirements, and bound once.
        unsafe { self.device.bind_buffer_memory(self.buffer, self.memory, 0) }
            .map_err(failed("vkBindBufferMemory"))?;
        // SAFETY: the memory is host visible and not mapped; it holds at least `size` bytes.
        let mapped = unsafe {
            self.device
                .map_memory(self.memory, 0, size, vk::MemoryMapFlags::empty())
        }
        .map_err(failed("vkMapMemory"))?;
        // SAFETY: the mapping holds `texels.len()` bytes and does not overlap `texels`.
        unsafe {
            std::ptr::copy_nonoverlapping(texels.as_ptr(), mapped.cast::<u8>(), texels.len());
        }
        // SAFETY: the memory is mapped (coherent: no flush is needed).
        unsafe { self.device.unmap_memory(self.memory) };
        Ok(())
    }

    fn create_sync(&mut self) -> Result<(), String> {
        let info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(self.wsi.queue_family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        // SAFETY: the create info lives on this frame.
        self.pool = unsafe { self.device.create_command_pool(&info, None) }
            .map_err(failed("vkCreateCommandPool"))?;
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: the pool is live.
        self.commands = unsafe { self.device.allocate_command_buffers(&info) }
            .map_err(failed("vkAllocateCommandBuffers"))?[0];
        let info = vk::SemaphoreCreateInfo::default();
        // SAFETY: the create info lives on this frame.
        self.acquired = unsafe { self.device.create_semaphore(&info, None) }
            .map_err(failed("vkCreateSemaphore"))?;
        for _ in &self.images {
            // SAFETY: the create info lives on this frame.
            let drawn = unsafe { self.device.create_semaphore(&info, None) }
                .map_err(failed("vkCreateSemaphore"))?;
            self.drawn.push(drawn);
        }
        let info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
        // SAFETY: the create info lives on this frame.
        self.fence =
            unsafe { self.device.create_fence(&info, None) }.map_err(failed("vkCreateFence"))?;
        Ok(())
    }

    /// Presents the picture `frames` times, calling `between` after each present (the
    /// window's events), then waits until the last one is presented.
    pub(crate) fn present(
        &mut self,
        frames: u64,
        mut between: impl FnMut() -> Result<(), String>,
    ) -> Result<Presented, String> {
        let timeout = u64::try_from(TIMEOUT.as_nanos()).unwrap_or(u64::MAX);
        for _ in 0..frames {
            // SAFETY: the fence is live; the previous submit signals it.
            unsafe { self.device.wait_for_fences(&[self.fence], true, timeout) }
                .map_err(failed("vkWaitForFences"))?;
            // SAFETY: the acquire semaphore's previous wait (the previous submit) is done.
            let (index, _) = unsafe {
                self.swapchains.acquire_next_image(
                    self.swapchain,
                    timeout,
                    self.acquired,
                    vk::Fence::null(),
                )
            }
            .map_err(failed("vkAcquireNextImageKHR"))?;
            let at = usize::try_from(index).map_err(|e| e.to_string())?;
            self.record(self.images[at])?;
            // SAFETY: the fence is signaled and no submit uses it.
            unsafe { self.device.reset_fences(&[self.fence]) }.map_err(failed("vkResetFences"))?;
            let waits = [self.acquired];
            let stages = [vk::PipelineStageFlags::TRANSFER];
            let signals = [self.drawn[at]];
            let commands = [self.commands];
            let submit = vk::SubmitInfo::default()
                .wait_semaphores(&waits)
                .wait_dst_stage_mask(&stages)
                .command_buffers(&commands)
                .signal_semaphores(&signals);
            // SAFETY: the command buffer is recorded; the semaphores and the fence are live
            // and unused by pending work (the image's semaphore was waited by its previous
            // present, which the acquire of the image again completed).
            unsafe { self.device.queue_submit(self.queue, &[submit], self.fence) }
                .map_err(failed("vkQueueSubmit"))?;
            let swapchains = [self.swapchain];
            let indices = [index];
            let ids = [self.presented + 1];
            let mut id = vk::PresentIdKHR::default().present_ids(&ids);
            let mut info = vk::PresentInfoKHR::default()
                .wait_semaphores(&signals)
                .swapchains(&swapchains)
                .image_indices(&indices);
            if self.present_wait.is_some() {
                info = info.push_next(&mut id);
            }
            // SAFETY: the present info lives on this frame; the image was acquired.
            unsafe { self.swapchains.queue_present(self.queue, &info) }
                .map_err(failed("vkQueuePresentKHR"))?;
            self.presented += 1;
            between()?;
        }
        let last_waited = match &self.present_wait {
            None => None,
            // SAFETY: a wait on the live swapchain for an ID it presented.
            Some(wait) => Some(
                match unsafe { wait.wait_for_present(self.swapchain, self.presented, timeout) } {
                    Ok(()) => true,
                    Err(vk::Result::TIMEOUT) => false,
                    Err(e) => return Err(format!("vkWaitForPresentKHR: {e}")),
                },
            ),
        };
        Ok(Presented {
            frames: self.presented,
            last_waited,
        })
    }

    /// Records the copy of the staging buffer into `image`, in the present layout after.
    fn record(&self, image: vk::Image) -> Result<(), String> {
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let to_copy = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        let to_present = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::empty())
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        let region = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .image_extent(vk::Extent3D {
                width: self.extent.width,
                height: self.extent.height,
                depth: 1,
            });
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the command buffer's previous submit is done (its fence was waited).
        unsafe { self.device.begin_command_buffer(self.commands, &begin) }
            .map_err(failed("vkBeginCommandBuffer"))?;
        // SAFETY: recording; the barrier's image is a live swapchain image.
        unsafe {
            self.device.cmd_pipeline_barrier(
                self.commands,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_copy],
            );
        }
        // SAFETY: recording; the buffer holds the image's texels, the image is in the
        // transfer destination layout.
        unsafe {
            self.device.cmd_copy_buffer_to_image(
                self.commands,
                self.buffer,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
        }
        // SAFETY: recording; as above.
        unsafe {
            self.device.cmd_pipeline_barrier(
                self.commands,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_present],
            );
        }
        // SAFETY: recording.
        unsafe { self.device.end_command_buffer(self.commands) }
            .map_err(failed("vkEndCommandBuffer"))
    }
}

impl Drop for Presenter<'_, '_> {
    fn drop(&mut self) {
        // SAFETY: waits for the device's work before its objects go; an error leaves
        // nothing better to do than to go on.
        let _ = unsafe { self.device.device_wait_idle() };
        // SAFETY: the device is idle; each object is destroyed once, before the device.
        unsafe {
            self.device.destroy_fence(self.fence, None);
        }
        for &semaphore in self.drawn.iter().chain([&self.acquired]) {
            // SAFETY: as above.
            unsafe { self.device.destroy_semaphore(semaphore, None) };
        }
        // SAFETY: as above (the pool frees its command buffer).
        unsafe { self.device.destroy_command_pool(self.pool, None) };
        // SAFETY: as above.
        unsafe { self.device.destroy_buffer(self.buffer, None) };
        // SAFETY: as above, after the buffer bound to it.
        unsafe { self.device.free_memory(self.memory, None) };
        // SAFETY: as above; the swapchain goes before its surface (the Wsi outlives this).
        unsafe { self.swapchains.destroy_swapchain(self.swapchain, None) };
        // SAFETY: every object of the device is gone.
        unsafe { self.device.destroy_device(None) };
    }
}
