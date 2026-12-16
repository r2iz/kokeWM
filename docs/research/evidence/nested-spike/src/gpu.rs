// SPDX-License-Identifier: GPL-3.0-or-later
//! Raw-ash renderer (derived from target/scratch-m1a-vkcore-r2): draws pattern ops into an FP16
//! scene and encodes it into an imported dmabuf, one vkQueueSubmit2 per frame, exporting SYNC_FD.

use crate::gbm_alloc::GbmBuffer;
use crate::pattern::{Op, TEX};
use ash::vk;
use std::ffi::{CStr, c_void};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::atomic::{AtomicUsize, Ordering};

static VALIDATION: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn debug_cb(
    sev: vk::DebugUtilsMessageSeverityFlagsEXT,
    ty: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: the loader passes a valid callback data pointer with a NUL-terminated message.
    let msg = unsafe { CStr::from_ptr((*data).p_message) }.to_string_lossy();
    if sev.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR)
        || (sev.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING)
            && ty.contains(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION))
    {
        VALIDATION.fetch_add(1, Ordering::Relaxed);
    }
    eprintln!("[vk {sev:?} {ty:?}] {msg}");
    vk::FALSE
}

pub fn validation_count() -> usize {
    VALIDATION.load(Ordering::Relaxed)
}

const SCENE_FMT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
/// DRM ARGB8888 and XRGB8888 are both B8G8R8A8_UNORM in memory; XRGB is drawn through an identity view.
const TARGET_FMT: vk::Format = vk::Format::B8G8R8A8_UNORM;

pub struct Image {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

pub struct Scene {
    img: Image,
    width: u32,
    height: u32,
}

struct InFlight {
    value: u64,
    cb: vk::CommandBuffer,
    wait: Option<vk::Semaphore>,
}

pub struct Submitted {
    pub value: u64,
    /// None when the driver reported the work already complete (-1).
    pub fence: Option<OwnedFd>,
}

pub struct Gpu {
    _entry: ash::Entry,
    instance: ash::Instance,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    pd: vk::PhysicalDevice,
    device: ash::Device,
    queue: vk::Queue,
    qf: u32,
    ext_mem_fd: ash::khr::external_memory_fd::Device,
    ext_sem_fd: ash::khr::external_semaphore_fd::Device,
    push_desc: ash::khr::push_descriptor::Device,
    timeline: vk::Semaphore,
    timeline_value: u64,
    export_sem: vk::Semaphore,
    pool: vk::CommandPool,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    sampler: vk::Sampler,
    p_solid: vk::Pipeline,
    p_texture: vk::Pipeline,
    p_encode: vk::Pipeline,
    in_flight: Vec<InFlight>,
}

fn spv(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

fn color_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1)
}

struct Barrier {
    image: vk::Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_qf: u32,
    dst_qf: u32,
    src_stage: vk::PipelineStageFlags2,
    src_access: vk::AccessFlags2,
    dst_stage: vk::PipelineStageFlags2,
    dst_access: vk::AccessFlags2,
}

impl Gpu {
    /// Opens the Vulkan device whose render node is `render_dev` (a dev_t), via VK_EXT_physical_device_drm.
    pub fn new(render_dev: u64, validation: bool) -> Result<Self, String> {
        // SAFETY: plain ash usage; every create call gets valid, fully initialised create infos.
        unsafe {
            let entry = ash::Entry::load().map_err(|e| format!("libvulkan: {e}"))?;
            let layers = if validation {
                vec![c"VK_LAYER_KHRONOS_validation".as_ptr()]
            } else {
                vec![]
            };
            let exts = [ash::ext::debug_utils::NAME.as_ptr()];
            let app = vk::ApplicationInfo::default()
                .application_name(c"kokewm-nested-spike")
                .api_version(vk::API_VERSION_1_3);
            let instance = entry
                .create_instance(
                    &vk::InstanceCreateInfo::default()
                        .application_info(&app)
                        .enabled_layer_names(&layers)
                        .enabled_extension_names(&exts),
                    None,
                )
                .map_err(|e| format!("instance: {e}"))?;
            let du = ash::ext::debug_utils::Instance::new(&entry, &instance);
            let messenger = du
                .create_debug_utils_messenger(
                    &vk::DebugUtilsMessengerCreateInfoEXT::default()
                        .message_severity(
                            vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                                | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
                        )
                        .message_type(
                            vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                                | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE
                                | vk::DebugUtilsMessageTypeFlagsEXT::GENERAL,
                        )
                        .pfn_user_callback(Some(debug_cb)),
                    None,
                )
                .map_err(|e| format!("messenger: {e}"))?;
            let (maj, min) = (
                rustix::fs::major(render_dev) as i64,
                rustix::fs::minor(render_dev) as i64,
            );
            let mut chosen = None;
            for pd in instance
                .enumerate_physical_devices()
                .map_err(|e| e.to_string())?
            {
                let dev_exts = instance
                    .enumerate_device_extension_properties(pd)
                    .map_err(|e| e.to_string())?;
                if !dev_exts
                    .iter()
                    .any(|e| e.extension_name_as_c_str() == Ok(ash::ext::physical_device_drm::NAME))
                {
                    continue;
                }
                let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::default();
                let mut p2 = vk::PhysicalDeviceProperties2::default().push_next(&mut drm);
                instance.get_physical_device_properties2(pd, &mut p2);
                let name = p2
                    .properties
                    .device_name_as_c_str()
                    .map(|c| c.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if drm.has_render != 0 && drm.render_major == maj && drm.render_minor == min {
                    println!("gpu: {name} (render {maj}:{min})");
                    chosen = Some(pd);
                }
            }
            let pd =
                chosen.ok_or_else(|| format!("no Vulkan device for render node {maj}:{min}"))?;
            let required: [&CStr; 6] = [
                ash::khr::external_memory_fd::NAME,
                ash::ext::external_memory_dma_buf::NAME,
                ash::ext::image_drm_format_modifier::NAME,
                ash::ext::queue_family_foreign::NAME,
                ash::khr::external_semaphore_fd::NAME,
                ash::khr::push_descriptor::NAME,
            ];
            let qf = instance
                .get_physical_device_queue_family_properties(pd)
                .iter()
                .position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS))
                .ok_or("no graphics queue")? as u32;
            let prio = [1.0f32];
            let qci = [vk::DeviceQueueCreateInfo::default()
                .queue_family_index(qf)
                .queue_priorities(&prio)];
            let ext_ptrs: Vec<_> = required.iter().map(|n| n.as_ptr()).collect();
            let mut e12 = vk::PhysicalDeviceVulkan12Features::default().timeline_semaphore(true);
            let mut e13 = vk::PhysicalDeviceVulkan13Features::default()
                .synchronization2(true)
                .dynamic_rendering(true);
            let device = instance
                .create_device(
                    pd,
                    &vk::DeviceCreateInfo::default()
                        .queue_create_infos(&qci)
                        .enabled_extension_names(&ext_ptrs)
                        .push_next(&mut e12)
                        .push_next(&mut e13),
                    None,
                )
                .map_err(|e| format!("device: {e}"))?;
            let queue = device.get_device_queue(qf, 0);
            let mut tci = vk::SemaphoreTypeCreateInfo::default()
                .semaphore_type(vk::SemaphoreType::TIMELINE)
                .initial_value(0);
            let timeline = device
                .create_semaphore(
                    &vk::SemaphoreCreateInfo::default().push_next(&mut tci),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let mut esci = vk::ExportSemaphoreCreateInfo::default()
                .handle_types(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
            let export_sem = device
                .create_semaphore(
                    &vk::SemaphoreCreateInfo::default().push_next(&mut esci),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(qf)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let bindings = [vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
            let set_layout = device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default()
                        .flags(vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR)
                        .bindings(&bindings),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let pcr = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
                .size(48)];
            let sls = [set_layout];
            let layout = device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(&sls)
                        .push_constant_ranges(&pcr),
                    None,
                )
                .map_err(|e| e.to_string())?;
            // REPEAT so one quad tiles the client texture over the whole buffer; NEAREST at texel centres is exact.
            let sampler = device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::NEAREST)
                        .min_filter(vk::Filter::NEAREST)
                        .address_mode_u(vk::SamplerAddressMode::REPEAT)
                        .address_mode_v(vk::SamplerAddressMode::REPEAT),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let module = |b: &[u8]| {
                device
                    .create_shader_module(
                        &vk::ShaderModuleCreateInfo::default().code(&spv(b)),
                        None,
                    )
                    .unwrap()
            };
            let quad = module(include_bytes!("../shaders/quad.vert.spv"));
            let solid = module(include_bytes!("../shaders/solid.frag.spv"));
            let tex = module(include_bytes!("../shaders/texture.frag.spv"));
            let full = module(include_bytes!("../shaders/fullscreen.vert.spv"));
            let enc = module(include_bytes!("../shaders/encode.frag.spv"));
            let pipeline = |vs, fs, fmt: vk::Format, topo: vk::PrimitiveTopology| {
                let stages = [
                    vk::PipelineShaderStageCreateInfo::default()
                        .stage(vk::ShaderStageFlags::VERTEX)
                        .module(vs)
                        .name(c"main"),
                    vk::PipelineShaderStageCreateInfo::default()
                        .stage(vk::ShaderStageFlags::FRAGMENT)
                        .module(fs)
                        .name(c"main"),
                ];
                let vi = vk::PipelineVertexInputStateCreateInfo::default();
                let ia = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topo);
                let vp = vk::PipelineViewportStateCreateInfo::default()
                    .viewport_count(1)
                    .scissor_count(1);
                let rs = vk::PipelineRasterizationStateCreateInfo::default()
                    .polygon_mode(vk::PolygonMode::FILL)
                    .cull_mode(vk::CullModeFlags::NONE)
                    .line_width(1.0);
                let ms = vk::PipelineMultisampleStateCreateInfo::default()
                    .rasterization_samples(vk::SampleCountFlags::TYPE_1);
                let att = [vk::PipelineColorBlendAttachmentState::default()
                    .blend_enable(false)
                    .color_write_mask(vk::ColorComponentFlags::RGBA)];
                let cb = vk::PipelineColorBlendStateCreateInfo::default().attachments(&att);
                let dyns = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
                let ds = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyns);
                let fmts = [fmt];
                let mut rendering =
                    vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&fmts);
                let ci = vk::GraphicsPipelineCreateInfo::default()
                    .stages(&stages)
                    .vertex_input_state(&vi)
                    .input_assembly_state(&ia)
                    .viewport_state(&vp)
                    .rasterization_state(&rs)
                    .multisample_state(&ms)
                    .color_blend_state(&cb)
                    .dynamic_state(&ds)
                    .layout(layout)
                    .push_next(&mut rendering);
                device
                    .create_graphics_pipelines(vk::PipelineCache::null(), &[ci], None)
                    .unwrap()[0]
            };
            let strip = vk::PrimitiveTopology::TRIANGLE_STRIP;
            let p_solid = pipeline(quad, solid, SCENE_FMT, strip);
            let p_texture = pipeline(quad, tex, SCENE_FMT, strip);
            let p_encode = pipeline(full, enc, TARGET_FMT, vk::PrimitiveTopology::TRIANGLE_LIST);
            for m in [quad, solid, tex, full, enc] {
                device.destroy_shader_module(m, None);
            }
            Ok(Self {
                ext_mem_fd: ash::khr::external_memory_fd::Device::new(&instance, &device),
                ext_sem_fd: ash::khr::external_semaphore_fd::Device::new(&instance, &device),
                push_desc: ash::khr::push_descriptor::Device::new(&instance, &device),
                _entry: entry,
                debug: Some((du, messenger)),
                instance,
                pd,
                device,
                queue,
                qf,
                timeline,
                timeline_value: 0,
                export_sem,
                pool,
                set_layout,
                layout,
                sampler,
                p_solid,
                p_texture,
                p_encode,
                in_flight: Vec::new(),
            })
        }
    }

    /// DRM modifiers we can render B8G8R8A8_UNORM into (COLOR_ATTACHMENT through the modifier).
    pub fn renderable_modifiers(&self) -> Vec<u64> {
        // SAFETY: standard two-call enumeration with correctly sized output storage.
        unsafe {
            let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
            let mut fp = vk::FormatProperties2::default().push_next(&mut list);
            self.instance
                .get_physical_device_format_properties2(self.pd, TARGET_FMT, &mut fp);
            let mut v = vec![
                vk::DrmFormatModifierPropertiesEXT::default();
                list.drm_format_modifier_count as usize
            ];
            let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
                .drm_format_modifier_properties(&mut v);
            let mut fp = vk::FormatProperties2::default().push_next(&mut list);
            self.instance
                .get_physical_device_format_properties2(self.pd, TARGET_FMT, &mut fp);
            v.iter()
                .filter(|p| {
                    p.drm_format_modifier_tiling_features
                        .contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT)
                })
                .map(|p| p.drm_format_modifier)
                .collect()
        }
    }

    /// Imports a single-BO dmabuf as a B8G8R8A8_UNORM image with explicit modifier plane layouts.
    pub fn import(&self, b: &GbmBuffer, usage: vk::ImageUsageFlags) -> Result<Image, String> {
        // SAFETY: the create infos describe the dmabuf exactly as GBM allocated it; the dup'd fd is
        // handed to Vulkan only after a successful allocate_memory.
        unsafe {
            let layouts: Vec<vk::SubresourceLayout> = b
                .planes
                .iter()
                .map(|&(offset, stride)| vk::SubresourceLayout {
                    offset: offset as u64,
                    size: 0,
                    row_pitch: stride as u64,
                    array_pitch: 0,
                    depth_pitch: 0,
                })
                .collect();
            let mut mod_info = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
                .drm_format_modifier(b.modifier)
                .plane_layouts(&layouts);
            let mut ext = vk::ExternalMemoryImageCreateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
            let ci = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(TARGET_FMT)
                .extent(vk::Extent3D {
                    width: b.width,
                    height: b.height,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED)
                .push_next(&mut ext)
                .push_next(&mut mod_info);
            let image = self
                .device
                .create_image(&ci, None)
                .map_err(|e| format!("create_image: {e}"))?;
            let mut fdp = vk::MemoryFdPropertiesKHR::default();
            self.ext_mem_fd
                .get_memory_fd_properties(
                    vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
                    b.fd.as_raw_fd(),
                    &mut fdp,
                )
                .map_err(|e| format!("fd props: {e}"))?;
            let req = self.device.get_image_memory_requirements(image);
            let bits = req.memory_type_bits & fdp.memory_type_bits;
            if bits == 0 {
                self.device.destroy_image(image, None);
                return Err("no memory type for dmabuf".into());
            }
            let dup = b.fd.try_clone().map_err(|e| e.to_string())?;
            let mut import = vk::ImportMemoryFdInfoKHR::default()
                .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
                .fd(dup.as_raw_fd());
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let memory = self
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(bits.trailing_zeros())
                        .push_next(&mut import)
                        .push_next(&mut dedicated),
                    None,
                )
                .map_err(|e| format!("allocate_memory: {e}"))?;
            let _ = dup.into_raw_fd();
            self.device
                .bind_image_memory(image, memory, 0)
                .map_err(|e| format!("bind: {e}"))?;
            let view = self.view(image, TARGET_FMT)?;
            Ok(Image {
                image,
                memory,
                view,
            })
        }
    }

    fn view(&self, image: vk::Image, fmt: vk::Format) -> Result<vk::ImageView, String> {
        // SAFETY: `image` is a live 2D colour image of format `fmt`.
        unsafe {
            self.device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(fmt)
                        .subresource_range(color_range()),
                    None,
                )
                .map_err(|e| format!("view: {e}"))
        }
    }

    pub fn create_scene(&self, width: u32, height: u32) -> Result<Scene, String> {
        // SAFETY: device-local optimal image with memory from a type the requirements allow.
        unsafe {
            let image = self
                .device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(SCENE_FMT)
                        .extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED)
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(|e| format!("scene image: {e}"))?;
            let req = self.device.get_image_memory_requirements(image);
            let mp = self.instance.get_physical_device_memory_properties(self.pd);
            let ty = (0..mp.memory_type_count)
                .find(|&i| {
                    req.memory_type_bits & (1 << i) != 0
                        && mp.memory_types[i as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .ok_or("no device-local memory type")?;
            let memory = self
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(ty),
                    None,
                )
                .map_err(|e| format!("scene memory: {e}"))?;
            self.device
                .bind_image_memory(image, memory, 0)
                .map_err(|e| e.to_string())?;
            let view = self.view(image, SCENE_FMT)?;
            Ok(Scene {
                img: Image {
                    image,
                    memory,
                    view,
                },
                width,
                height,
            })
        }
    }

    pub fn destroy_image(&self, img: Image) {
        // SAFETY: callers only destroy images after `wait_idle` (no pending GPU use).
        unsafe {
            self.device.destroy_image_view(img.view, None);
            self.device.destroy_image(img.image, None);
            self.device.free_memory(img.memory, None);
        }
    }

    pub fn destroy_scene(&self, s: Scene) {
        self.destroy_image(s.img);
    }

    /// Records and submits one frame: `ops` into the scene, then the scene encoded into `target`.
    /// `wait` is a sync_file (EXPORT_SYNC_FILE(WRITE) of the target) the GPU waits on before writing.
    pub fn render(
        &mut self,
        target: &Image,
        scene: &Scene,
        texture: &Image,
        ops: &[Op],
        wait: Option<OwnedFd>,
    ) -> Result<Submitted, String> {
        self.reap();
        let (w, h) = (scene.width, scene.height);
        // SAFETY: every handle is live; barriers keep scene/target/texture accesses ordered within
        // this queue, and FOREIGN acquire/release brackets the host's access to the dmabufs.
        let cb = unsafe {
            let d = &self.device;
            let cb = d
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(self.pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .map_err(|e| e.to_string())?[0];
            d.begin_command_buffer(
                cb,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .map_err(|e| e.to_string())?;
            use vk::{AccessFlags2 as A, ImageLayout as L, PipelineStageFlags2 as S};
            let foreign = vk::QUEUE_FAMILY_FOREIGN_EXT;
            let ign = vk::QUEUE_FAMILY_IGNORED;
            self.barriers(
                cb,
                &[
                    // Every frame redraws the whole scene: discard, but order after last frame's encode reads.
                    Barrier {
                        image: scene.img.image,
                        old: L::UNDEFINED,
                        new: L::COLOR_ATTACHMENT_OPTIMAL,
                        src_qf: ign,
                        dst_qf: ign,
                        src_stage: S::FRAGMENT_SHADER,
                        src_access: A::NONE,
                        dst_stage: S::COLOR_ATTACHMENT_OUTPUT,
                        dst_access: A::COLOR_ATTACHMENT_WRITE,
                    },
                    // Full encode: the old contents are discarded.
                    Barrier {
                        image: target.image,
                        old: L::UNDEFINED,
                        new: L::COLOR_ATTACHMENT_OPTIMAL,
                        src_qf: foreign,
                        dst_qf: self.qf,
                        src_stage: S::NONE,
                        src_access: A::NONE,
                        dst_stage: S::COLOR_ATTACHMENT_OUTPUT,
                        dst_access: A::COLOR_ATTACHMENT_WRITE,
                    },
                    Barrier {
                        image: texture.image,
                        old: L::GENERAL,
                        new: L::SHADER_READ_ONLY_OPTIMAL,
                        src_qf: foreign,
                        dst_qf: self.qf,
                        src_stage: S::NONE,
                        src_access: A::NONE,
                        dst_stage: S::FRAGMENT_SHADER,
                        dst_access: A::SHADER_SAMPLED_READ,
                    },
                ],
            );
            let full = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D {
                    width: w,
                    height: h,
                },
            };
            let viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: w as f32,
                height: h as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            let clear = vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 1.0],
                },
            };
            let att = [vk::RenderingAttachmentInfo::default()
                .image_view(scene.img.view)
                .image_layout(L::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(clear)];
            d.cmd_begin_rendering(
                cb,
                &vk::RenderingInfo::default()
                    .render_area(full)
                    .layer_count(1)
                    .color_attachments(&att),
            );
            d.cmd_set_viewport(cb, 0, &[viewport]);
            d.cmd_set_scissor(cb, 0, &[full]);
            let (fw, fh) = (w as f32, h as f32);
            for op in ops {
                match *op {
                    Op::Texture(r) => {
                        d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, self.p_texture);
                        self.push_texture(cb, texture.view);
                        let t = TEX as f32;
                        let uv = [
                            r.x0 as f32 / t,
                            r.y0 as f32 / t,
                            r.x1 as f32 / t,
                            r.y1 as f32 / t,
                        ];
                        self.push(
                            cb,
                            [
                                r.x0 as f32 / fw,
                                r.y0 as f32 / fh,
                                r.x1 as f32 / fw,
                                r.y1 as f32 / fh,
                            ],
                            uv,
                            [1.0; 4],
                        );
                    }
                    Op::Solid(r, c) => {
                        d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, self.p_solid);
                        let f = |v: u8| v as f32 / 255.0;
                        self.push(
                            cb,
                            [
                                r.x0 as f32 / fw,
                                r.y0 as f32 / fh,
                                r.x1 as f32 / fw,
                                r.y1 as f32 / fh,
                            ],
                            [0.0; 4],
                            [f(c[0]), f(c[1]), f(c[2]), 1.0],
                        );
                    }
                }
                d.cmd_draw(cb, 4, 1, 0, 0);
            }
            d.cmd_end_rendering(cb);
            self.barriers(
                cb,
                &[Barrier {
                    image: scene.img.image,
                    old: L::COLOR_ATTACHMENT_OPTIMAL,
                    new: L::SHADER_READ_ONLY_OPTIMAL,
                    src_qf: ign,
                    dst_qf: ign,
                    src_stage: S::COLOR_ATTACHMENT_OUTPUT,
                    src_access: A::COLOR_ATTACHMENT_WRITE,
                    dst_stage: S::FRAGMENT_SHADER,
                    dst_access: A::SHADER_SAMPLED_READ,
                }],
            );
            let att = [vk::RenderingAttachmentInfo::default()
                .image_view(target.view)
                .image_layout(L::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)];
            d.cmd_begin_rendering(
                cb,
                &vk::RenderingInfo::default()
                    .render_area(full)
                    .layer_count(1)
                    .color_attachments(&att),
            );
            d.cmd_set_viewport(cb, 0, &[viewport]);
            d.cmd_set_scissor(cb, 0, &[full]);
            d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, self.p_encode);
            self.push_texture(cb, scene.img.view);
            d.cmd_draw(cb, 3, 1, 0, 0);
            d.cmd_end_rendering(cb);
            self.barriers(
                cb,
                &[
                    Barrier {
                        image: target.image,
                        old: L::COLOR_ATTACHMENT_OPTIMAL,
                        new: L::GENERAL,
                        src_qf: self.qf,
                        dst_qf: foreign,
                        src_stage: S::COLOR_ATTACHMENT_OUTPUT,
                        src_access: A::COLOR_ATTACHMENT_WRITE,
                        dst_stage: S::NONE,
                        dst_access: A::NONE,
                    },
                    Barrier {
                        image: texture.image,
                        old: L::SHADER_READ_ONLY_OPTIMAL,
                        new: L::GENERAL,
                        src_qf: self.qf,
                        dst_qf: foreign,
                        src_stage: S::FRAGMENT_SHADER,
                        src_access: A::NONE,
                        dst_stage: S::NONE,
                        dst_access: A::NONE,
                    },
                ],
            );
            d.end_command_buffer(cb).map_err(|e| e.to_string())?;
            cb
        };
        self.submit(cb, wait)
    }

    /// A bounded busy pass on this device's own queue: `draws` full-scene solid draws into
    /// `scene`. Touches no dmabuf; its sync_file stands in for a slow foreign reader.
    pub fn busy_pass(&mut self, scene: &Scene, draws: u32) -> Result<Submitted, String> {
        self.reap();
        let full = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D {
                width: scene.width,
                height: scene.height,
            },
        };
        // SAFETY: every handle is live; the barrier orders this pass after the previous one.
        let cb = unsafe {
            let d = &self.device;
            let cb = d
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(self.pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .map_err(|e| e.to_string())?[0];
            d.begin_command_buffer(
                cb,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .map_err(|e| e.to_string())?;
            let ign = vk::QUEUE_FAMILY_IGNORED;
            self.barriers(
                cb,
                &[Barrier {
                    image: scene.img.image,
                    old: vk::ImageLayout::UNDEFINED,
                    new: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    src_qf: ign,
                    dst_qf: ign,
                    src_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    src_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    dst_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    dst_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                }],
            );
            let att = [vk::RenderingAttachmentInfo::default()
                .image_view(scene.img.view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)];
            d.cmd_begin_rendering(
                cb,
                &vk::RenderingInfo::default()
                    .render_area(full)
                    .layer_count(1)
                    .color_attachments(&att),
            );
            d.cmd_set_viewport(
                cb,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: scene.width as f32,
                    height: scene.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            d.cmd_set_scissor(cb, 0, &[full]);
            d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, self.p_solid);
            for i in 0..draws {
                let c = (i % 256) as f32 / 255.0;
                self.push(cb, [0.0, 0.0, 1.0, 1.0], [0.0; 4], [c, c, c, 1.0]);
                d.cmd_draw(cb, 4, 1, 0, 0);
            }
            d.cmd_end_rendering(cb);
            d.end_command_buffer(cb).map_err(|e| e.to_string())?;
            cb
        };
        self.submit(cb, None)
    }

    /// One `vkQueueSubmit2` of `cb`: optionally waits on a sync_file (imported as a temporary
    /// semaphore at ALL_COMMANDS), signals the next timeline value and exports a SYNC_FD.
    fn submit(
        &mut self,
        cb: vk::CommandBuffer,
        wait: Option<OwnedFd>,
    ) -> Result<Submitted, String> {
        // SAFETY: `cb` is fully recorded; the wait semaphore and `cb` live until `reap` sees the
        // timeline value of this submission.
        unsafe {
            let d = &self.device;
            let wait_sem = match wait {
                Some(fd) => {
                    let s = d
                        .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                        .map_err(|e| e.to_string())?;
                    self.ext_sem_fd
                        .import_semaphore_fd(
                            &vk::ImportSemaphoreFdInfoKHR::default()
                                .semaphore(s)
                                .flags(vk::SemaphoreImportFlags::TEMPORARY)
                                .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD)
                                .fd(fd.into_raw_fd()),
                        )
                        .map_err(|e| format!("import sync_file: {e}"))?;
                    Some(s)
                }
                None => None,
            };
            self.timeline_value += 1;
            let value = self.timeline_value;
            let cbi = [vk::CommandBufferSubmitInfo::default().command_buffer(cb)];
            let wi: Vec<_> = wait_sem
                .iter()
                .map(|&s| {
                    vk::SemaphoreSubmitInfo::default()
                        .semaphore(s)
                        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                })
                .collect();
            let si = [
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(self.timeline)
                    .value(value)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(self.export_sem)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
            ];
            let submit = vk::SubmitInfo2::default()
                .wait_semaphore_infos(&wi)
                .command_buffer_infos(&cbi)
                .signal_semaphore_infos(&si);
            d.queue_submit2(self.queue, &[submit], vk::Fence::null())
                .map_err(|e| format!("submit: {e}"))?;
            self.in_flight.push(InFlight {
                value,
                cb,
                wait: wait_sem,
            });
            let raw = self
                .ext_sem_fd
                .get_semaphore_fd(
                    &vk::SemaphoreGetFdInfoKHR::default()
                        .semaphore(self.export_sem)
                        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD),
                )
                .map_err(|e| format!("export sync_file: {e}"))?;
            let fence = (raw >= 0).then(|| OwnedFd::from_raw_fd(raw));
            Ok(Submitted { value, fence })
        }
    }

    /// Frees command buffers and wait semaphores of completed submissions.
    fn reap(&mut self) {
        // SAFETY: only objects whose submission reached the timeline value are destroyed.
        unsafe {
            let done = self
                .device
                .get_semaphore_counter_value(self.timeline)
                .unwrap_or(0);
            let (finished, pending): (Vec<_>, Vec<_>) =
                self.in_flight.drain(..).partition(|f| f.value <= done);
            self.in_flight = pending;
            for f in finished {
                self.device.free_command_buffers(self.pool, &[f.cb]);
                if let Some(s) = f.wait {
                    self.device.destroy_semaphore(s, None);
                }
            }
        }
    }

    pub fn wait_idle(&mut self) {
        // SAFETY: plain device-wide wait.
        unsafe {
            let _ = self.device.device_wait_idle();
        }
        self.reap();
    }

    fn barriers(&self, cb: vk::CommandBuffer, bs: &[Barrier]) {
        let v: Vec<_> = bs
            .iter()
            .map(|b| {
                vk::ImageMemoryBarrier2::default()
                    .image(b.image)
                    .old_layout(b.old)
                    .new_layout(b.new)
                    .src_queue_family_index(b.src_qf)
                    .dst_queue_family_index(b.dst_qf)
                    .src_stage_mask(b.src_stage)
                    .src_access_mask(b.src_access)
                    .dst_stage_mask(b.dst_stage)
                    .dst_access_mask(b.dst_access)
                    .subresource_range(color_range())
            })
            .collect();
        // SAFETY: `cb` is recording; the barriers reference live images.
        unsafe {
            self.device
                .cmd_pipeline_barrier2(cb, &vk::DependencyInfo::default().image_memory_barriers(&v))
        };
    }

    fn push(&self, cb: vk::CommandBuffer, dst: [f32; 4], uv: [f32; 4], color: [f32; 4]) {
        let mut bytes = [0u8; 48];
        for (i, v) in dst.iter().chain(&uv).chain(&color).enumerate() {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
        }
        // SAFETY: 48 bytes match the pipeline layout's push-constant range.
        unsafe {
            self.device.cmd_push_constants(
                cb,
                self.layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                &bytes,
            )
        };
    }

    fn push_texture(&self, cb: vk::CommandBuffer, view: vk::ImageView) {
        let info = [vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let w = [vk::WriteDescriptorSet::default()
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&info)];
        // SAFETY: `cb` is recording with a pipeline bound that uses `self.layout`.
        unsafe {
            self.push_desc.cmd_push_descriptor_set(
                cb,
                vk::PipelineBindPoint::GRAPHICS,
                self.layout,
                0,
                &w,
            )
        };
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        self.wait_idle();
        // SAFETY: the device is idle; objects are destroyed children-first.
        unsafe {
            let d = &self.device;
            d.destroy_pipeline(self.p_solid, None);
            d.destroy_pipeline(self.p_texture, None);
            d.destroy_pipeline(self.p_encode, None);
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            d.destroy_sampler(self.sampler, None);
            d.destroy_command_pool(self.pool, None);
            d.destroy_semaphore(self.timeline, None);
            d.destroy_semaphore(self.export_sem, None);
            d.destroy_device(None);
            if let Some((du, m)) = self.debug.take() {
                du.destroy_debug_utils_messenger(m, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}
