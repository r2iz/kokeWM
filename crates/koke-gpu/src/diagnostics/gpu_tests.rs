// SPDX-License-Identifier: GPL-3.0-or-later
//! G0: the validation gate reacts. These self-checks use raw ash on the device of a
//! `GpuTestEnv`, so they live in this module, where `unsafe` is allowed.

use ash::vk;

use crate::barrier::Levels;
use crate::device::GpuDevice;
use crate::image::{ImageDesc, ImageFormat, ImageUsage};
use crate::memory::{HostAccess, HostBuffer, MemoryCategory};
use crate::pipeline::{Blend, Geometry, PipelineDesc, SharedLayout};
use crate::submit::Filter;
use crate::testing::GpuTestEnv;
use crate::testing::committed_shader;

/// Injects a WARNING message, which the diagnostics count as a validation error.
fn inject_warning(device: &GpuDevice) {
    let (debug_utils, _) = device
        .0
        .vk_instance
        .debug_utils
        .as_ref()
        .expect("a validated device has a messenger");
    let data = vk::DebugUtilsMessengerCallbackDataEXT::default()
        .message_id_name(c"KOKE-G0-injected")
        .message(c"a message injected by the G0 self-check");
    // SAFETY: the instance is live and the callback data lives on this frame.
    unsafe {
        debug_utils.submit_debug_utils_message(
            vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
            vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION,
            &data,
        );
    }
}

#[test]
fn diagnostics_count_injected_message() {
    let env = GpuTestEnv::new("diagnostics_count_injected_message");
    inject_warning(env.device());
    let diagnostics = env.destroy_device();
    assert_eq!(diagnostics.error_count(), 1, "{:?}", diagnostics.messages());
    assert!(
        diagnostics
            .messages()
            .iter()
            .any(|m| m.id_name == "KOKE-G0-injected")
    );
}

// The gate itself: `finish`, `assert_back_to` and the second device's drop fail a test.

#[test]
#[should_panic(expected = "validation errors")]
fn finish_panics_on_validation_error() {
    let env = GpuTestEnv::new("finish_panics_on_validation_error");
    inject_warning(env.device());
    env.finish();
}

#[test]
#[should_panic(expected = "not back to the baseline")]
fn assert_back_to_panics_on_fd_leak() {
    let mut env = GpuTestEnv::new("assert_back_to_panics_on_fd_leak");
    let baseline = env.baseline();
    // FdHistogram counts memfds: holding one across the check is a leak.
    let _held = rustix::fs::memfd_create("koke-g0-leak", rustix::fs::MemfdFlags::CLOEXEC)
        .expect("memfd_create");
    env.assert_back_to(&baseline);
}

#[test]
#[should_panic(expected = "not back to the baseline")]
fn assert_back_to_panics_on_census_leak() {
    let mut env = GpuTestEnv::new("assert_back_to_panics_on_census_leak");
    let baseline = env.baseline();
    let _held = env
        .device()
        .create_image(&ImageDesc {
            width: 4,
            height: 4,
            format: ImageFormat::Rgba8Unorm,
            usage: ImageUsage {
                sampled: true,
                ..ImageUsage::default()
            },
            opaque: false,
            category: MemoryCategory::SceneBuffer,
            mip_levels: 1,
        })
        .expect("an image");
    env.assert_back_to(&baseline);
}

#[test]
#[should_panic(expected = "the second device reported validation errors")]
fn second_device_drop_panics_on_validation_error() {
    let env = GpuTestEnv::new("second_device_drop_panics_on_validation_error");
    let second = env.second_device();
    inject_warning(second.device());
    drop(second);
}

#[test]
fn diagnostics_catch_leaked_sampler() {
    let env = GpuTestEnv::new("diagnostics_catch_leaked_sampler");
    let device = &env.device().0.device;
    // SAFETY: plain creation on a live device. The sampler is leaked on purpose: the
    // object tracker must report it when the device is destroyed.
    let leaked = unsafe { device.create_sampler(&vk::SamplerCreateInfo::default(), None) };
    assert!(leaked.is_ok(), "{leaked:?}");
    let diagnostics = env.destroy_device();
    let messages = diagnostics.messages();
    assert!(
        messages
            .iter()
            .any(|m| m.id_name == "VUID-vkDestroyDevice-device-05137"),
        "{messages:?}"
    );
    assert!(diagnostics.error_count() >= 1);
}

/// Committed SPIR-V from `shaders/compile.sh`.
fn image_barrier(
    image: vk::Image,
    (dst_stage, dst_access): (vk::PipelineStageFlags2, vk::AccessFlags2),
    new_layout: vk::ImageLayout,
) -> vk::ImageMemoryBarrier2<'static> {
    vk::ImageMemoryBarrier2::default()
        .image(image)
        .dst_stage_mask(dst_stage)
        .dst_access_mask(dst_access)
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(new_layout)
        .subresource_range(Levels::all(1).vk())
}

/// Copies into an image and samples it in a draw with no barrier between the two, the
/// hazard the renderer's barriers exist to prevent.
#[test]
fn sync_validation_catches_missing_barrier() {
    const SIZE: u32 = 16;
    let env = GpuTestEnv::new("sync_validation_catches_missing_barrier");
    let gpu = env.device();
    let shared = &gpu.0;
    let device = &shared.device;
    let image = |usage| {
        gpu.create_image(&ImageDesc {
            width: SIZE,
            height: SIZE,
            format: ImageFormat::Rgba8Unorm,
            usage,
            opaque: false,
            category: MemoryCategory::SceneBuffer,
            mip_levels: 1,
        })
        .expect("an image")
    };
    let texture = image(ImageUsage {
        upload_dst: true,
        sampled: true,
        ..ImageUsage::default()
    });
    let target = image(ImageUsage {
        render_target: true,
        ..ImageUsage::default()
    });
    let pipeline = gpu
        .create_pipeline(&PipelineDesc {
            vertex: committed_shader("fullscreen.vert.spv"),
            fragment: committed_shader("encode.frag.spv"),
            target: ImageFormat::Rgba8Unorm,
            blend: Blend::Replace,
            geometry: Geometry::FullscreenTriangle,
        })
        .expect("a sampling pipeline");
    let pixels = (SIZE * SIZE * 4) as usize;
    let mut staging =
        HostBuffer::new(shared, pixels, HostAccess::Staging).expect("a staging buffer");
    staging.write().fill(0x80);
    staging.flush().expect("a flush");

    // SAFETY: plain creation on a live device.
    let pool = unsafe {
        device.create_command_pool(
            &vk::CommandPoolCreateInfo::default().queue_family_index(shared.queue_family),
            None,
        )
    }
    .expect("a command pool");
    // SAFETY: the pool is new and used only here.
    let cb = unsafe {
        device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1),
        )
    }
    .expect("a command buffer")[0];
    // SAFETY: a new command buffer of this device.
    unsafe { device.begin_command_buffer(cb, &vk::CommandBufferBeginInfo::default()) }
        .expect("vkBeginCommandBuffer");
    // Layout transitions only: the texture's orders nothing before the copy, and the
    // target's does not involve the texture. GENERAL serves both the copy and the sample.
    let barriers = [
        image_barrier(
            texture.handle(),
            (
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_WRITE,
            ),
            vk::ImageLayout::GENERAL,
        ),
        image_barrier(
            target.handle(),
            (
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            ),
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        ),
    ];
    // SAFETY: the command buffer is recording outside a render pass; the images are alive.
    unsafe {
        device.cmd_pipeline_barrier2(
            cb,
            &vk::DependencyInfo::default().image_memory_barriers(&barriers),
        );
    }
    let from = staging.placement();
    let region = vk::BufferImageCopy::default()
        .buffer_offset(from.offset)
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        )
        .image_extent(vk::Extent3D {
            width: SIZE,
            height: SIZE,
            depth: 1,
        });
    // SAFETY: the buffer holds the whole image, which is in GENERAL (barrier above).
    unsafe {
        device.cmd_copy_buffer_to_image(
            cb,
            from.buffer,
            texture.handle(),
            vk::ImageLayout::GENERAL,
            &[region],
        );
    }
    let area = vk::Rect2D {
        offset: vk::Offset2D::default(),
        extent: vk::Extent2D {
            width: SIZE,
            height: SIZE,
        },
    };
    let attachments = [vk::RenderingAttachmentInfo::default()
        .image_view(target.attachment_view())
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::DONT_CARE)
        .store_op(vk::AttachmentStoreOp::STORE)];
    // SAFETY: the target is in COLOR_ATTACHMENT_OPTIMAL (barrier above).
    unsafe {
        device.cmd_begin_rendering(
            cb,
            &vk::RenderingInfo::default()
                .render_area(area)
                .layer_count(1)
                .color_attachments(&attachments),
        );
    }
    let viewport = vk::Viewport {
        width: SIZE as f32,
        height: SIZE as f32,
        max_depth: 1.0,
        ..Default::default()
    };
    // SAFETY: the command buffer is recording inside the pass.
    unsafe { device.cmd_set_viewport(cb, 0, &[viewport]) };
    // SAFETY: as above.
    unsafe { device.cmd_set_scissor(cb, 0, &[area]) };
    // SAFETY: as above; the pipeline's format is the target's.
    unsafe { device.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, pipeline.handle()) };
    // SAFETY: as above; 48 bytes inside the shared layout's range.
    unsafe {
        device.cmd_push_constants(cb, shared.layout.layout, SharedLayout::STAGES, 0, &[0; 48]);
    }
    let pool_sizes = [vk::DescriptorPoolSize::default()
        .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
        .descriptor_count(crate::spirv_iface::SAMPLER_BINDINGS as u32)];
    // SAFETY: plain pool creation on a live device.
    let descriptor_pool = unsafe {
        device.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(1)
                .pool_sizes(&pool_sizes),
            None,
        )
    }
    .expect("a descriptor pool");
    let layouts = [shared.layout.set_layout];
    // SAFETY: pool and layout belong to this device.
    let set = unsafe {
        device.allocate_descriptor_sets(
            &vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(descriptor_pool)
                .set_layouts(&layouts),
        )
    }
    .expect("a descriptor set")[0];
    let images = [vk::DescriptorImageInfo::default()
        .sampler(shared.layout.sampler(Filter::Nearest))
        .image_view(texture.sampled_view())
        .image_layout(vk::ImageLayout::GENERAL)];
    let writes = [vk::WriteDescriptorSet::default()
        .dst_set(set)
        .dst_binding(0)
        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
        .image_info(&images)];
    // SAFETY: binding 0 of the shared layout; the texture is in GENERAL.
    unsafe { device.update_descriptor_sets(&writes, &[]) };
    // SAFETY: `set` was allocated from `shared.layout.set_layout`.
    unsafe {
        device.cmd_bind_descriptor_sets(
            cb,
            vk::PipelineBindPoint::GRAPHICS,
            shared.layout.layout,
            0,
            &[set],
            &[],
        );
    }
    // No barrier: the draw samples what the copy wrote. Synchronization validation sees
    // the sample only with `syncval_shader_accesses_heuristic` (`device::open`).
    // SAFETY: pipeline, push constants, descriptor, viewport and scissor are set.
    unsafe { device.cmd_draw(cb, pipeline.vertices(), 1, 0, 0) };
    // SAFETY: the pass began above.
    unsafe { device.cmd_end_rendering(cb) };
    // SAFETY: the command buffer is recording outside a render pass.
    unsafe { device.end_command_buffer(cb) }.expect("vkEndCommandBuffer");
    let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(cb)];
    let submit = vk::SubmitInfo2::default().command_buffer_infos(&commands);
    // SAFETY: the queue belongs to this device and no other thread uses it.
    unsafe { device.queue_submit2(shared.queue, &[submit], vk::Fence::null()) }
        .expect("vkQueueSubmit2");
    // SAFETY: waiting has no precondition.
    unsafe { device.queue_wait_idle(shared.queue) }.expect("vkQueueWaitIdle");
    // SAFETY: the queue is idle, so nothing uses the descriptor pool or command buffer any more.
    unsafe { device.destroy_descriptor_pool(descriptor_pool, None) };
    // SAFETY: as above.
    unsafe { device.destroy_command_pool(pool, None) };
    drop((staging, texture, target, pipeline));

    let diagnostics = env.destroy_device();
    let messages = diagnostics.messages();
    assert!(
        messages
            .iter()
            .any(|m| m.id_name == "SYNC-HAZARD-READ-AFTER-WRITE"),
        "{messages:?}"
    );
    assert_eq!(
        diagnostics.error_count(),
        1,
        "only the hazard: {messages:?}"
    );
}
