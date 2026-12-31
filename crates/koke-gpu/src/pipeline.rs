// SPDX-License-Identifier: GPL-3.0-or-later
//! Graphics pipelines on the shared layout: set 0 (push descriptor, bindings 0 and 1 =
//! combined image samplers) and 256 bytes of push constants.

use std::rc::Rc;

use ash::vk;
use koke_resource::census::Tracked;

use crate::device::{DeviceShared, Garbage};
use crate::error::{ContractError, GpuError};
use crate::image::ImageFormat;
use crate::memory::census_keys;
use crate::spirv_iface::{self, MAX_PUSH_BYTES, SAMPLER_BINDINGS, ShaderInterface, ShaderStage};

pub(crate) mod build;

use crate::submit::Filter;
use crate::submit_plan::ResourceState;

/// Color blending of a pipeline. The modes past source-over are those of a decoration's
/// paints (m6-plan 4.3a's blend formula: premultiplied colors, separate color and alpha
/// factors, `s` the source and `d` the destination).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Writes the source.
    Replace,
    /// Premultiplied source-over: color and alpha (ONE, ONE_MINUS_SRC_ALPHA).
    PremultipliedOver,
    /// Added: color (ONE, ONE), alpha (ZERO, ONE): the same sum on the scene through a
    /// transparent layer.
    Add,
    /// Screened: color (ONE, ONE_MINUS_SRC_COLOR), alpha (ONE, ONE_MINUS_SRC_ALPHA):
    /// `cs + cd − cs·cd`.
    Screen,
    /// The first draw of a multiply: color (DST_COLOR, ONE_MINUS_SRC_ALPHA), alpha (ZERO,
    /// ONE): `cs·cd + cd(1 − αs)`, the whole multiply over an opaque destination.
    MultiplyProduct,
    /// The second draw of a multiply over a destination that may be translucent: color
    /// (ONE_MINUS_DST_ALPHA, ONE), alpha (ONE, ONE_MINUS_SRC_ALPHA): adds `cs(1 − αd)`.
    MultiplyRest,
}

impl Blend {
    /// The blend factors: source and destination color, source and destination alpha;
    /// `None` for [`Blend::Replace`] (no blending).
    fn factors(self) -> Option<[vk::BlendFactor; 4]> {
        use vk::BlendFactor as F;
        match self {
            Self::Replace => None,
            Self::PremultipliedOver => Some([
                F::ONE,
                F::ONE_MINUS_SRC_ALPHA,
                F::ONE,
                F::ONE_MINUS_SRC_ALPHA,
            ]),
            Self::Add => Some([F::ONE, F::ONE, F::ZERO, F::ONE]),
            Self::Screen => Some([
                F::ONE,
                F::ONE_MINUS_SRC_COLOR,
                F::ONE,
                F::ONE_MINUS_SRC_ALPHA,
            ]),
            Self::MultiplyProduct => Some([F::DST_COLOR, F::ONE_MINUS_SRC_ALPHA, F::ZERO, F::ONE]),
            Self::MultiplyRest => Some([
                F::ONE_MINUS_DST_ALPHA,
                F::ONE,
                F::ONE,
                F::ONE_MINUS_SRC_ALPHA,
            ]),
        }
    }
}

/// The geometry a pipeline draws without vertex buffers.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Geometry {
    /// A quad from push constants.
    Quad,
    /// One triangle covering the render area.
    FullscreenTriangle,
    /// A grid of `cols × rows` cells, each two triangles: a triangle list of `6 · cols ·
    /// rows` vertices, vertex `i` at [`Geometry::grid_point`]`(i)`, which the vertex stage
    /// computes from `gl_VertexIndex` (a mesh such as wobbly's). A grid without cells or of
    /// more than `u32::MAX` vertices is refused by `create_pipeline`.
    Grid {
        /// The cells of a row.
        cols: u32,
        /// The rows of cells.
        rows: u32,
    },
}

/// The corners of a grid cell in vertex order: the triangles (0, 0) (1, 0) (0, 1) and
/// (0, 1) (1, 0) (1, 1).
const CELL_CORNERS: [(u32, u32); 6] = [(0, 0), (1, 0), (0, 1), (0, 1), (1, 0), (1, 1)];

impl Geometry {
    /// The vertices of one draw; `None` for a grid without cells or of more than
    /// `u32::MAX` vertices.
    pub fn vertex_count(self) -> Option<u32> {
        match self {
            Geometry::Quad => Some(4),
            Geometry::FullscreenTriangle => Some(3),
            Geometry::Grid { cols, rows } => {
                let cells = cols.checked_mul(rows).filter(|c| *c > 0)?;
                cells.checked_mul(6)
            }
        }
    }

    /// The grid point (column, row) of vertex `index` of a [`Geometry::Grid`] draw: corner
    /// `index % 6` of cell `index / 6`, the cells row by row, the corners in the order of two
    /// triangles that cover the cell ((0, 0), (1, 0), (0, 1), then (0, 1), (1, 0), (1, 1)).
    /// `None` for another geometry or an index past the last vertex.
    pub fn grid_point(self, index: u32) -> Option<(u32, u32)> {
        let Geometry::Grid { cols, .. } = self else {
            return None;
        };
        if index >= self.vertex_count()? {
            return None;
        }
        let cell = index / 6;
        let (dx, dy) = CELL_CORNERS[(index % 6) as usize];
        Some((cell % cols + dx, cell / cols + dy))
    }
}

/// A SPIR-V module that is valid for Vulkan 1.3. The pipeline-layout interface is checked
/// again by [`GpuDevice::create_pipeline`](crate::GpuDevice::create_pipeline); the rest of
/// SPIR-V validity cannot be checked at run time, so it is the invariant of this type.
#[derive(Copy, Clone, Debug)]
pub struct ShaderCode<'a>(&'a [u32]);

impl<'a> ShaderCode<'a> {
    /// Wraps SPIR-V words whose validity the caller vouches for.
    ///
    /// # Safety
    /// `words` must be a module that `spirv-val --target-env vulkan1.3` accepts
    /// (VUID-VkShaderModuleCreateInfo-pCode-08737 and the Vulkan environment rules), such
    /// as the committed output of a shader build that runs spirv-val and a test that keeps
    /// it in sync with its sources.
    pub const unsafe fn from_validated_words(words: &'a [u32]) -> Self {
        Self(words)
    }

    /// The words.
    pub fn words(&self) -> &'a [u32] {
        self.0
    }
}

/// How to create a [`Pipeline`].
#[derive(Copy, Clone, Debug)]
pub struct PipelineDesc<'a> {
    /// SPIR-V of the vertex stage.
    pub vertex: ShaderCode<'a>,
    /// SPIR-V of the fragment stage.
    pub fragment: ShaderCode<'a>,
    /// The format of the render targets.
    pub target: ImageFormat,
    /// The blending.
    pub blend: Blend,
    /// The geometry.
    pub geometry: Geometry,
}

/// A graphics pipeline. Cheap to clone; not `Send`.
#[derive(Clone, Debug)]
pub struct Pipeline(Rc<PipelineInner>);

#[derive(Debug)]
struct PipelineInner {
    shared: Rc<DeviceShared>,
    pipeline: vk::Pipeline,
    interface: ShaderInterface,
    target: vk::Format,
    vertices: u32,
    state: Rc<ResourceState>,
    counted: Option<Tracked>,
}

impl Pipeline {
    pub(crate) fn handle(&self) -> vk::Pipeline {
        self.0.pipeline
    }

    /// The bytes of push constants its stages read: at most the shared layout's 256 (a user's
    /// shader may declare a shorter block than its ABI's).
    pub fn push_bytes(&self) -> u32 {
        self.interface().push_bytes
    }

    /// What both stages use of the shared layout.
    pub(crate) fn interface(&self) -> ShaderInterface {
        self.0.interface
    }

    /// The Vulkan format of the render targets.
    pub(crate) fn target_format(&self) -> vk::Format {
        self.0.target
    }

    /// The vertex count of one draw.
    pub(crate) fn vertices(&self) -> u32 {
        self.0.vertices
    }

    pub(crate) fn state(&self) -> &Rc<ResourceState> {
        &self.0.state
    }

    /// True if `device` created the pipeline.
    pub(crate) fn belongs_to(&self, device: &DeviceShared) -> bool {
        std::ptr::eq(&*self.0.shared, device)
    }

    /// The generation of the device that created the pipeline.
    pub(crate) fn device_epoch(&self) -> crate::DeviceEpoch {
        self.0.shared.epoch
    }
}

impl Drop for PipelineInner {
    fn drop(&mut self) {
        self.shared.assert_owner_thread();
        if let Some(counted) = self.counted.take() {
            self.shared.defer(
                self.state.last_use(),
                Garbage::Pipeline {
                    pipeline: self.pipeline,
                    counted,
                },
            );
        }
    }
}

/// The layout every pipeline shares, and the samplers of its bindings.
#[derive(Debug, Default)]
pub(crate) struct SharedLayout {
    pub(crate) set_layout: vk::DescriptorSetLayout,
    pub(crate) layout: vk::PipelineLayout,
    nearest: vk::Sampler,
    linear: vk::Sampler,
    linear_mipmap: vk::Sampler,
}

/// The most anisotropy the `LinearMipmap` sampler uses (ADR-014 addendum M4, 8).
const MAX_ANISOTROPY: f32 = 16.0;

impl SharedLayout {
    /// The stages that see the push constants and the descriptor.
    pub(crate) const STAGES: vk::ShaderStageFlags = vk::ShaderStageFlags::from_raw(
        vk::ShaderStageFlags::VERTEX.as_raw() | vk::ShaderStageFlags::FRAGMENT.as_raw(),
    );

    /// Creates the objects into `self`; `max_sampler_anisotropy` is the device's limit. On
    /// failure the created ones stay in `self` for [`SharedLayout::destroy`].
    pub(crate) fn create(
        &mut self,
        device: &ash::Device,
        max_sampler_anisotropy: f32,
    ) -> Result<(), vk::Result> {
        let bindings: [vk::DescriptorSetLayoutBinding<'_>; SAMPLER_BINDINGS] =
            std::array::from_fn(|binding| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(binding as u32)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .descriptor_count(1)
                    .stage_flags(Self::STAGES)
            });
        // SAFETY: plain creation on a live device; the create info lives on this frame.
        self.set_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )
        }?;
        let set_layouts = [self.set_layout];
        let ranges = [vk::PushConstantRange::default()
            .stage_flags(Self::STAGES)
            .size(MAX_PUSH_BYTES)];
        // SAFETY: as above; the set layout was created on this device.
        self.layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&ranges),
                None,
            )
        }?;
        for filter in [Filter::Nearest, Filter::Linear, Filter::LinearMipmap] {
            let clamped = vk::SamplerCreateInfo::default()
                .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
            // Nearest and Linear read level 0 only; LinearMipmap is trilinear and anisotropic
            // over every level (the samplerAnisotropy feature is enabled at open).
            let info = match filter {
                Filter::Nearest | Filter::Linear => {
                    let vk_filter = match filter {
                        Filter::Nearest => vk::Filter::NEAREST,
                        _ => vk::Filter::LINEAR,
                    };
                    clamped
                        .mag_filter(vk_filter)
                        .min_filter(vk_filter)
                        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                        .max_lod(0.0)
                }
                Filter::LinearMipmap => clamped
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .min_lod(0.0)
                    .max_lod(vk::LOD_CLAMP_NONE)
                    .anisotropy_enable(true)
                    .max_anisotropy(MAX_ANISOTROPY.min(max_sampler_anisotropy)),
            };
            // SAFETY: plain creation on a live device; anisotropy stays within the device's
            // limit and its feature is enabled.
            let sampler = unsafe { device.create_sampler(&info, None) }?;
            match filter {
                Filter::Nearest => self.nearest = sampler,
                Filter::Linear => self.linear = sampler,
                Filter::LinearMipmap => self.linear_mipmap = sampler,
            }
        }
        Ok(())
    }

    /// The sampler of `filter`.
    pub(crate) fn sampler(&self, filter: Filter) -> vk::Sampler {
        match filter {
            Filter::Nearest => self.nearest,
            Filter::Linear => self.linear,
            Filter::LinearMipmap => self.linear_mipmap,
        }
    }

    /// Destroys the objects (null handles are skipped by Vulkan).
    ///
    /// # Safety
    /// No pipeline of the layout exists and no submission uses the samplers any more.
    pub(crate) unsafe fn destroy(&self, device: &ash::Device) {
        // SAFETY: the caller guarantees that nothing uses the objects.
        unsafe { device.destroy_sampler(self.nearest, None) };
        // SAFETY: as above.
        unsafe { device.destroy_sampler(self.linear, None) };
        // SAFETY: as above.
        unsafe { device.destroy_sampler(self.linear_mipmap, None) };
        // SAFETY: as above.
        unsafe { device.destroy_pipeline_layout(self.layout, None) };
        // SAFETY: as above.
        unsafe { device.destroy_descriptor_set_layout(self.set_layout, None) };
    }
}

/// The Vulkan format of the render targets of `f`.
pub(crate) fn vk_image_format(f: ImageFormat) -> vk::Format {
    match f {
        ImageFormat::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
        ImageFormat::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
        ImageFormat::Rgba8Unorm => vk::Format::R8G8B8A8_UNORM,
        ImageFormat::A2r10g10b10Unorm => vk::Format::A2R10G10B10_UNORM_PACK32,
        ImageFormat::A2b10g10r10Unorm => vk::Format::A2B10G10R10_UNORM_PACK32,
        ImageFormat::Rgba16Unorm => vk::Format::R16G16B16A16_UNORM,
        ImageFormat::R8Unorm => vk::Format::R8_UNORM,
    }
}

/// How a user's pipeline bounds its image accesses (CX15-1): an access out of the image's
/// bounds (a texel fetch past its size or levels, which no sampler clamps) reads a defined
/// value instead of being undefined behavior. Set per pipeline (`VK_EXT_pipeline_robustness`),
/// so the built-in draws keep the device's behavior.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ImageRobustness {
    /// robustImageAccess2: such a read is zero (transparent 0 for a format with alpha).
    RobustImageAccess2,
    /// robustImageAccess (required by Vulkan 1.3): such a read is zero, alpha 0 or 1.
    RobustImageAccess,
}

impl ImageRobustness {
    /// The create info that sets it on a pipeline, the buffers and vertex inputs left to the
    /// device (a user's shader has neither).
    pub(crate) fn info(self) -> vk::PipelineRobustnessCreateInfoEXT<'static> {
        let images = match self {
            Self::RobustImageAccess2 => {
                vk::PipelineRobustnessImageBehaviorEXT::ROBUST_IMAGE_ACCESS_2
            }
            Self::RobustImageAccess => vk::PipelineRobustnessImageBehaviorEXT::ROBUST_IMAGE_ACCESS,
        };
        let default = vk::PipelineRobustnessBufferBehaviorEXT::DEVICE_DEFAULT;
        vk::PipelineRobustnessCreateInfoEXT::default()
            .storage_buffers(default)
            .uniform_buffers(default)
            .vertex_inputs(default)
            .images(images)
    }
}

/// Checks both stages against the shared layout, then creates the pipeline.
pub(crate) fn create(
    shared: &Rc<DeviceShared>,
    d: &PipelineDesc<'_>,
) -> Result<Pipeline, GpuError> {
    let raw = create_raw(
        &shared.device,
        shared.layout.layout,
        d,
        &[],
        None,
        vk::PipelineCache::null(),
        vk::PipelineCreateFlags::empty(),
    )
    .map_err(|e| match e {
        RawError::Contract(e) => GpuError::Contract(e),
        RawError::Vulkan { op, code } => shared.error(op, code),
    })?;
    Ok(Pipeline::wrap(shared, raw))
}

impl Pipeline {
    /// Wraps a pipeline that `shared`'s device created, counted in its census.
    pub(crate) fn wrap(shared: &Rc<DeviceShared>, raw: RawPipeline) -> Self {
        Pipeline(Rc::new(PipelineInner {
            shared: Rc::clone(shared),
            pipeline: raw.pipeline,
            interface: raw.interface,
            target: raw.target,
            vertices: raw.vertices,
            state: Rc::default(),
            counted: Some(shared.census.track(census_keys::PIPELINE)),
        }))
    }
}

/// A Vulkan pipeline on the shared layout and what draws need to know of it, not yet owned
/// by a [`Pipeline`].
#[derive(Copy, Clone, Debug)]
pub(crate) struct RawPipeline {
    pub(crate) pipeline: vk::Pipeline,
    pub(crate) interface: ShaderInterface,
    pub(crate) target: vk::Format,
    pub(crate) vertices: u32,
}

/// Why [`create_raw`] made no pipeline.
#[derive(Debug)]
pub(crate) enum RawError {
    /// The description breaks the shared layout's contract.
    Contract(ContractError),
    /// A Vulkan call failed (`PIPELINE_COMPILE_REQUIRED` among them).
    Vulkan { op: &'static str, code: vk::Result },
}

/// Checks both stages against the shared layout (with the capabilities `extra` allowed in
/// the fragment stage), then creates the pipeline of `d` on `layout` with `robustness` (which
/// the device enabled), `cache` and `flags`. Touches no state but the device's: callable from
/// any thread.
pub(crate) fn create_raw(
    device: &ash::Device,
    layout: vk::PipelineLayout,
    d: &PipelineDesc<'_>,
    extra: &[u32],
    robustness: Option<ImageRobustness>,
    cache: vk::PipelineCache,
    flags: vk::PipelineCreateFlags,
) -> Result<RawPipeline, RawError> {
    let invalid = |e| RawError::Contract(ContractError::InvalidShader(e));
    let vertex = spirv_iface::check(d.vertex.words(), ShaderStage::Vertex).map_err(invalid)?;
    let fragment = spirv_iface::check_pair_with(d.vertex.words(), d.fragment.words(), extra)
        .map_err(invalid)?;
    let interface = ShaderInterface {
        push_bytes: vertex.push_bytes.max(fragment.push_bytes),
        samples: std::array::from_fn(|b| vertex.samples[b] || fragment.samples[b]),
    };
    let target = vk_image_format(d.target);
    let vertices =
        d.geometry
            .vertex_count()
            .ok_or(RawError::Contract(ContractError::OutOfBounds {
                what: "grid geometry",
            }))?;
    let topology = match d.geometry {
        Geometry::Quad => vk::PrimitiveTopology::TRIANGLE_STRIP,
        Geometry::FullscreenTriangle | Geometry::Grid { .. } => {
            vk::PrimitiveTopology::TRIANGLE_LIST
        }
    };
    let failed = |op| move |code| RawError::Vulkan { op, code };
    let vertex_module =
        ShaderModule::new(device, d.vertex).map_err(failed("vkCreateShaderModule"))?;
    let fragment_module =
        ShaderModule::new(device, d.fragment).map_err(failed("vkCreateShaderModule"))?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vertex_module.module)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(fragment_module.module)
            .name(c"main"),
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let [src_color, dst_color, src_alpha, dst_alpha] = d.blend.factors().unwrap_or([
        vk::BlendFactor::ONE,
        vk::BlendFactor::ZERO,
        vk::BlendFactor::ONE,
        vk::BlendFactor::ZERO,
    ]);
    let attachments = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(d.blend.factors().is_some())
        .src_color_blend_factor(src_color)
        .dst_color_blend_factor(dst_color)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(src_alpha)
        .dst_alpha_blend_factor(dst_alpha)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachments);
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let formats = [target];
    let mut rendering =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
    let mut robust = robustness.map(ImageRobustness::info);
    let mut info = vk::GraphicsPipelineCreateInfo::default()
        .flags(flags)
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .color_blend_state(&color_blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .push_next(&mut rendering);
    if let Some(robust) = &mut robust {
        info = info.push_next(robust);
    }
    // SAFETY: the modules passed the interface check against the shared layout, which
    // belongs to this device, as does `cache` (or it is null); every create info lives on
    // this frame. `robustness` is one the device supports, with pipelineRobustness enabled
    // (`requirements::user_image_robustness`, `LogicalDevice::new`). A `PIPELINE_COMPILE_REQUIRED` result leaves a null handle, which is
    // dropped with the error.
    let pipeline = unsafe { device.create_graphics_pipelines(cache, &[info], None) }.map_err(
        |(_, code)| RawError::Vulkan {
            op: "vkCreateGraphicsPipelines",
            code,
        },
    )?[0];
    Ok(RawPipeline {
        pipeline,
        interface,
        target,
        vertices,
    })
}

/// A shader module, destroyed when dropped (after pipeline creation).
struct ShaderModule<'d> {
    device: &'d ash::Device,
    module: vk::ShaderModule,
}

impl<'d> ShaderModule<'d> {
    fn new(device: &'d ash::Device, code: ShaderCode<'_>) -> Result<Self, vk::Result> {
        // SAFETY: the create info lives on this frame. The words are valid SPIR-V for
        // Vulkan 1.3 (VUID-VkShaderModuleCreateInfo-pCode-08737), the invariant of
        // `ShaderCode`; the interface check fitted them to the shared layout.
        let module = unsafe {
            device.create_shader_module(
                &vk::ShaderModuleCreateInfo::default().code(code.words()),
                None,
            )
        }?;
        Ok(Self { device, module })
    }
}

impl Drop for ShaderModule<'_> {
    fn drop(&mut self) {
        // SAFETY: a module may be destroyed once the pipelines created from it exist.
        unsafe { self.device.destroy_shader_module(self.module, None) };
    }
}

/// The committed SPIR-V of `shaders/spv`, by path relative to that directory (for example
/// `quad.vert.spv` or `contract/set1.frag.spv`), or `None` for another name.
#[cfg(feature = "testing")]
pub(crate) fn committed_test_shader(name: &str) -> Option<ShaderCode<'static>> {
    macro_rules! committed {
        ($($file:literal),* $(,)?) => {
            match name {
                $($file => {
                    const BYTES: &[u8] =
                        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/spv/", $file));
                    static WORDS: [u32; BYTES.len() / 4] = spirv_words(BYTES);
                    &WORDS
                })*
                _ => return None,
            }
        };
    }
    let words: &'static [u32] = committed!(
        "encode.frag.spv",
        "fullscreen.vert.spv",
        "grid.vert.spv",
        "heavy.frag.spv",
        "quad.vert.spv",
        "solid.frag.spv",
        "texture.frag.spv",
        "contract/binding01.frag.spv",
        "contract/binding1.frag.spv",
        "contract/binding2.frag.spv",
        "contract/block_array_in.frag.spv",
        "contract/block_in.frag.spv",
        "contract/block_member_location1.frag.spv",
        "contract/block_out.vert.spv",
        "contract/clip_distance.vert.spv",
        "contract/entry_not_main.frag.spv",
        "contract/frag_depth.frag.spv",
        "contract/input_component0.frag.spv",
        "contract/input_component2.frag.spv",
        "contract/input_location1.frag.spv",
        "contract/input_vec4.frag.spv",
        "contract/isampler.frag.spv",
        "contract/output_component2.vert.spv",
        "contract/output_index1.frag.spv",
        "contract/output_ivec4.frag.spv",
        "contract/output_location1.frag.spv",
        "contract/push128.frag.spv",
        "contract/push144.frag.spv",
        "contract/push256.frag.spv",
        "contract/push260.frag.spv",
        "contract/push_array.vert.spv",
        "contract/push_array_std140.frag.spv",
        "contract/push_ivec4.frag.spv",
        "contract/push_mat.frag.spv",
        "contract/push_mat.vert.spv",
        "contract/push_mat_row_major.frag.spv",
        "contract/push_nested.vert.spv",
        "contract/push_nested_std140.frag.spv",
        "contract/push_offset16.vert.spv",
        "contract/push_prefix.vert.spv",
        "contract/push_row_major144.frag.spv",
        "contract/push_row_major32.frag.spv",
        "contract/push_row_major_array.frag.spv",
        "contract/sampler3d.frag.spv",
        "contract/sampler_array.frag.spv",
        "contract/separate_sampler.frag.spv",
        "contract/set1.frag.spv",
        "contract/storage_buffer.frag.spv",
        "contract/storage_image.frag.spv",
        "contract/two_outputs.frag.spv",
        "contract/uniform_buffer.frag.spv",
        "contract/vertex_input.vert.spv",
        // G0's measurement modules (koke-render's gpu_tests::user_shader_cost).
        "measure/alu256_s1.frag.spv",
        "measure/alu256_s4.frag.spv",
        "measure/alu256_s16.frag.spv",
        "measure/alu1024_s1.frag.spv",
        "measure/alu1024_s4.frag.spv",
        "measure/alu1024_s16.frag.spv",
        "measure/alu4096_s1.frag.spv",
        "measure/alu4096_s4.frag.spv",
        "measure/alu4096_s16.frag.spv",
        // G4's users' shaders (koke-render's gpu_tests::user_pipelines, kokewm-core's
        // pipeline helper tests).
        "user/alu1300.frag.spv",
        "user/discard.frag.spv",
        "user/mat215.frag.spv",
        "user/mat800.frag.spv",
        "user/mat990.frag.spv",
        "user/plane.vert.spv",
    );
    // SAFETY: `shaders/compile.sh` (`shaders/measure/user_cost.sh` for `measure/`,
    // `shaders/user/gen.sh` for `user/`) runs `spirv-val --target-env vulkan1.3` on every
    // committed module, and the shader tests (koke-gpu's; koke-render's `user_shader_cost`
    // for `measure/`) keep them in sync with their sources; `user/` is written by its script
    // only, which validates before it writes.
    Some(unsafe { ShaderCode::from_validated_words(words) })
}

/// The little-endian words of a committed SPIR-V module, at compile time.
#[cfg(feature = "testing")]
const fn spirv_words<const N: usize>(bytes: &[u8]) -> [u32; N] {
    assert!(bytes.len() == N * 4, "SPIR-V is a whole number of words");
    let mut words = [0u32; N];
    let mut i = 0;
    while i < N {
        let b = [
            bytes[4 * i],
            bytes[4 * i + 1],
            bytes[4 * i + 2],
            bytes[4 * i + 3],
        ];
        words[i] = u32::from_le_bytes(b);
        i += 1;
    }
    words
}

#[cfg(test)]
mod tests {
    use ash::vk;
    use ash::vk::BlendFactor as F;

    use super::{Blend, Geometry, ImageRobustness};

    /// CX15-1: the create info a user's pipeline carries bounds its image accesses only (the
    /// buffers and vertex inputs keep the device's behavior; a user's shader has neither).
    #[test]
    fn a_users_pipeline_carries_image_robustness_alone() {
        for (robustness, images) in [
            (
                ImageRobustness::RobustImageAccess2,
                vk::PipelineRobustnessImageBehaviorEXT::ROBUST_IMAGE_ACCESS_2,
            ),
            (
                ImageRobustness::RobustImageAccess,
                vk::PipelineRobustnessImageBehaviorEXT::ROBUST_IMAGE_ACCESS,
            ),
        ] {
            let info = robustness.info();
            assert_eq!(info.images, images);
            let default = vk::PipelineRobustnessBufferBehaviorEXT::DEVICE_DEFAULT;
            assert_eq!(info.storage_buffers, default);
            assert_eq!(info.uniform_buffers, default);
            assert_eq!(info.vertex_inputs, default);
        }
    }

    /// m6-plan 4.3a's blend formula (CP-M6-0): each mode's color and alpha factors, applied
    /// to premultiplied colors with an ADD op; replace blends nothing.
    #[test]
    fn each_blend_has_the_factors_of_its_formula() {
        assert_eq!(Blend::Replace.factors(), None);
        let cases = [
            (
                Blend::PremultipliedOver,
                [
                    F::ONE,
                    F::ONE_MINUS_SRC_ALPHA,
                    F::ONE,
                    F::ONE_MINUS_SRC_ALPHA,
                ],
            ),
            (Blend::Add, [F::ONE, F::ONE, F::ZERO, F::ONE]),
            (
                Blend::Screen,
                [
                    F::ONE,
                    F::ONE_MINUS_SRC_COLOR,
                    F::ONE,
                    F::ONE_MINUS_SRC_ALPHA,
                ],
            ),
            (
                Blend::MultiplyProduct,
                [F::DST_COLOR, F::ONE_MINUS_SRC_ALPHA, F::ZERO, F::ONE],
            ),
            (
                Blend::MultiplyRest,
                [
                    F::ONE_MINUS_DST_ALPHA,
                    F::ONE,
                    F::ONE,
                    F::ONE_MINUS_SRC_ALPHA,
                ],
            ),
        ];
        for (blend, factors) in cases {
            assert_eq!(blend.factors(), Some(factors), "{blend:?}");
        }
    }

    #[test]
    fn vertex_counts_of_each_geometry() {
        assert_eq!(Geometry::Quad.vertex_count(), Some(4));
        assert_eq!(Geometry::FullscreenTriangle.vertex_count(), Some(3));
        assert_eq!(Geometry::Grid { cols: 4, rows: 3 }.vertex_count(), Some(72));
        assert_eq!(Geometry::Grid { cols: 1, rows: 1 }.vertex_count(), Some(6));
    }

    /// ADR-014 addendum M4, 6: a grid without cells, or with more vertices than a draw
    /// counts, is refused.
    #[test]
    fn grids_without_cells_or_past_u32_vertices_have_no_count() {
        for (cols, rows) in [(0, 1), (1, 0), (0, 0), (u32::MAX, 1), (65_536, 65_536)] {
            assert_eq!(
                Geometry::Grid { cols, rows }.vertex_count(),
                None,
                "{cols}x{rows}"
            );
        }
        // 6 · 715_827_882 = 4_294_967_292 vertices fit; one more cell does not.
        assert_eq!(
            Geometry::Grid {
                cols: 715_827_882,
                rows: 1
            }
            .vertex_count(),
            Some(4_294_967_292)
        );
        assert_eq!(
            Geometry::Grid {
                cols: 715_827_883,
                rows: 1
            }
            .vertex_count(),
            None
        );
    }

    /// Vertex i is corner i % 6 of cell i / 6, the cells row by row: two triangles that
    /// cover the cell.
    #[test]
    fn grid_vertices_map_to_their_cell_corners() {
        let grid = Geometry::Grid { cols: 3, rows: 2 };
        let corners: Vec<_> = (0..6).map(|i| grid.grid_point(i)).collect();
        assert_eq!(
            corners,
            [(0, 0), (1, 0), (0, 1), (0, 1), (1, 0), (1, 1)].map(Some)
        );
        // Cell 4 is column 1 of row 1.
        assert_eq!(grid.grid_point(4 * 6), Some((1, 1)));
        assert_eq!(grid.grid_point(4 * 6 + 5), Some((2, 2)));
        // The last vertex is the far corner of the last cell.
        assert_eq!(grid.grid_point(35), Some((3, 2)));
        assert_eq!(grid.grid_point(36), None, "past the last vertex");
        assert_eq!(Geometry::Quad.grid_point(0), None);
        // Every grid point is reached, each cell by its own six vertices.
        let mut seen = std::collections::HashSet::new();
        for i in 0..36 {
            let (x, y) = grid.grid_point(i).expect("a vertex");
            assert!(x <= 3 && y <= 2, "{i}: ({x}, {y})");
            seen.insert((x, y));
        }
        assert_eq!(seen.len(), 4 * 3);
    }

    #[test]
    fn grid_points_of_a_huge_grid_do_not_overflow() {
        let grid = Geometry::Grid {
            cols: 715_827_882,
            rows: 1,
        };
        assert_eq!(grid.grid_point(4_294_967_291), Some((715_827_882, 1)));
        assert_eq!(grid.grid_point(u32::MAX), None);
    }
}
