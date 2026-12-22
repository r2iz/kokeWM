// SPDX-License-Identifier: GPL-3.0-or-later AND MIT
//
// The format table (`FORMATS`) is ported from wlroots (render/vulkan/pixel_format.c).
// wlroots' notice:
//
// Copyright (c) 2017, 2018 Drew DeVault
// Copyright (c) 2014 Jari Vetoniemi
// Copyright (c) 2023 The wlroots contributors
//
// Permission is hereby granted, free of charge, to any person obtaining a copy of
// this software and associated documentation files (the "Software"), to deal in
// the Software without restriction, including without limitation the rights to
// use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies
// of the Software, and to permit persons to whom the Software is furnished to do
// so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

//! DRM formats and modifiers, and the table of what the device can render to and sample.
//!
//! A format has one or more color planes: RGB has one, sampled through one view; NV12 and
//! P010 have two (Y and the interleaved CbCr at half the width and height), sampled through
//! one view per plane by the shader path (ADR-029 decision 29). The memory planes of a dmabuf
//! are the modifier's, which may add auxiliary planes (the clear color of `RC_CCS_CC`).
//!
//! These are koke-gpu's own types; kokewm-core converts them in `vk_smithay::formats` only.

use ash::vk;

/// A DRM fourcc format code.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fourcc(pub u32);

impl Fourcc {
    /// `DRM_FORMAT_XRGB8888`.
    pub const XRGB8888: Self = Self(u32::from_le_bytes(*b"XR24"));
    /// `DRM_FORMAT_ARGB8888`.
    pub const ARGB8888: Self = Self(u32::from_le_bytes(*b"AR24"));
    /// `DRM_FORMAT_XBGR8888`.
    pub const XBGR8888: Self = Self(u32::from_le_bytes(*b"XB24"));
    /// `DRM_FORMAT_ABGR8888`.
    pub const ABGR8888: Self = Self(u32::from_le_bytes(*b"AB24"));
    /// `DRM_FORMAT_XRGB2101010`.
    pub const XRGB2101010: Self = Self(u32::from_le_bytes(*b"XR30"));
    /// `DRM_FORMAT_ARGB2101010`.
    pub const ARGB2101010: Self = Self(u32::from_le_bytes(*b"AR30"));
    /// `DRM_FORMAT_XBGR2101010`.
    pub const XBGR2101010: Self = Self(u32::from_le_bytes(*b"XB30"));
    /// `DRM_FORMAT_ABGR2101010`.
    pub const ABGR2101010: Self = Self(u32::from_le_bytes(*b"AB30"));
    /// `DRM_FORMAT_ABGR16161616F`: half-float red, green, blue and alpha in memory order
    /// (scRGB's buffers).
    pub const ABGR16161616F: Self = Self(u32::from_le_bytes(*b"AB4H"));
    /// `DRM_FORMAT_XBGR16161616F`: [`Self::ABGR16161616F`] whose alpha is ignored.
    pub const XBGR16161616F: Self = Self(u32::from_le_bytes(*b"XB4H"));
    /// `DRM_FORMAT_NV12`: 8-bit Y, then interleaved Cb and Cr at half the width and height.
    pub const NV12: Self = Self(u32::from_le_bytes(*b"NV12"));
    /// `DRM_FORMAT_P010`: NV12's layout in 16-bit words whose top 10 bits are the code.
    pub const P010: Self = Self(u32::from_le_bytes(*b"P010"));
}

/// A DRM format modifier.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Modifier(pub u64);

impl Modifier {
    /// NVIDIA BLOCK_LINEAR_2D, with no compression or reserved bits.
    pub fn is_nvidia_block_linear_uncompressed(self) -> bool {
        self.0 >> 56 == 3
            && self.0 & 0x10 != 0
            && self.0 & 0x00ff_ffff_f380_0fe0 == 0
            && self.0 & 15 <= 5
    }

    /// `DRM_FORMAT_MOD_LINEAR`.
    pub const LINEAR: Self = Self(0);
    /// `DRM_FORMAT_MOD_INVALID`: the modifier is implicit.
    pub const INVALID: Self = Self(0x00ff_ffff_ffff_ffff);
    /// `I915_FORMAT_MOD_X_TILED`.
    pub(crate) const I915_X_TILED: Self = Self(0x0100_0000_0000_0001);
    /// `I915_FORMAT_MOD_Y_TILED`.
    pub(crate) const I915_Y_TILED: Self = Self(0x0100_0000_0000_0002);
    /// `I915_FORMAT_MOD_4_TILED`.
    pub(crate) const I915_4_TILED: Self = Self(0x0100_0000_0000_0009);
    /// `I915_FORMAT_MOD_4_TILED_DG2_RC_CCS`.
    pub(crate) const I915_4_TILED_DG2_RC_CCS: Self = Self(0x0100_0000_0000_000a);
    /// `I915_FORMAT_MOD_4_TILED_DG2_MC_CCS`.
    pub(crate) const I915_4_TILED_DG2_MC_CCS: Self = Self(0x0100_0000_0000_000b);
    /// `I915_FORMAT_MOD_4_TILED_DG2_RC_CCS_CC`.
    pub(crate) const I915_4_TILED_DG2_RC_CCS_CC: Self = Self(0x0100_0000_0000_000c);
}

/// A modifier supported for a format.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ModifierInfo {
    /// The modifier.
    pub modifier: Modifier,
    /// The number of memory planes.
    pub planes: u32,
    /// The largest image extent (width, height).
    pub max_extent: (u32, u32),
}

/// How the shader path samples the imports of a format (m5b-plan 4.7, ADR-029 decision 29).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SamplePath {
    /// One view of the RGB image.
    Rgb,
    /// One view per color plane of a YCbCr image, Y and then CbCr; the shader applies the
    /// YCbCr matrix, range and chroma location.
    Planes(PlaneViews),
}

/// The formats of the plane views of a YCbCr import.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlaneViews {
    /// `R8_UNORM` and `R8G8_UNORM` (NV12): a sample is the code / 255.
    Unorm8,
    /// `R16_UNORM` and `R16G16_UNORM` (P010): a sample is the 16-bit word / 65535, so the
    /// 10-bit code `v` in its top bits reads `64v / 65535`, which the decode corrects by
    /// 65535 / 65472. Vulkan's `R10X6` views are not used: ANV samples them as `R16`
    /// (m5b Y0a; ADR-029 decision 29).
    Unorm16,
}

/// The formats and modifiers of a device.
#[derive(Debug, Default)]
pub struct FormatTable {
    render: Vec<(Fourcc, Vec<ModifierInfo>)>,
    sample: Vec<(Fourcc, Vec<ModifierInfo>)>,
}

impl FormatTable {
    /// Modifiers of `f` usable as a render target: COLOR_ATTACHMENT and BLEND, and the
    /// dmabuf import query succeeded with the usage of an import.
    pub fn render_modifiers(&self, f: Fourcc) -> &[ModifierInfo] {
        modifiers_of(&self.render, f)
    }

    /// Modifiers of `f` usable as a sampled texture: every view of the format's sample
    /// path can be sampled with a linear filter, and the dmabuf import query succeeded with
    /// the flags, usage and view formats of an import.
    pub fn sample_modifiers(&self, f: Fourcc) -> &[ModifierInfo] {
        modifiers_of(&self.sample, f)
    }

    /// True for the formats without an alpha channel: the X formats, whose alpha is
    /// ignored, and the YCbCr ones.
    pub fn is_opaque(f: Fourcc) -> bool {
        FORMATS.iter().any(|e| e.fourcc == f && !e.has_alpha)
    }

    /// How the shader path samples imports of `f`, or `None` if koke-gpu does not import
    /// `f`.
    pub fn sample_path(f: Fourcc) -> Option<SamplePath> {
        entry(f).map(|e| e.path)
    }

    /// Adds a modifier that the device can import `f` with as a render target.
    pub(crate) fn add_render(&mut self, f: Fourcc, info: ModifierInfo) {
        add(&mut self.render, f, info);
    }

    /// Adds a modifier that the device can import `f` with as a sampled texture.
    pub(crate) fn add_sample(&mut self, f: Fourcc, info: ModifierInfo) {
        add(&mut self.sample, f, info);
    }
}

fn modifiers_of(list: &[(Fourcc, Vec<ModifierInfo>)], f: Fourcc) -> &[ModifierInfo] {
    list.iter()
        .find(|(fourcc, _)| *fourcc == f)
        .map_or(&[], |(_, modifiers)| modifiers.as_slice())
}

fn add(list: &mut Vec<(Fourcc, Vec<ModifierInfo>)>, f: Fourcc, info: ModifierInfo) {
    match list.iter_mut().find(|(fourcc, _)| *fourcc == f) {
        Some((_, modifiers)) => modifiers.push(info),
        None => list.push((f, vec![info])),
    }
}

/// One color plane of a format, as the shader path samples it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ColorPlane {
    /// The format of the plane's view.
    pub(crate) view: vk::Format,
    /// The bytes of one texel of the view.
    pub(crate) texel_bytes: u32,
    /// The plane has half the width and height of the image (the chroma of 4:2:0).
    pub(crate) subsampled: bool,
}

impl ColorPlane {
    /// The extent of this plane of an image of `extent` (width, height).
    pub(crate) fn extent(self, extent: (u32, u32)) -> (u32, u32) {
        if self.subsampled {
            (extent.0.div_ceil(2), extent.1.div_ceil(2))
        } else {
            extent
        }
    }
}

/// How a modifier lays the rows of a plane out in memory, as far as the import checks need
/// it (libdrm `drm_fourcc.h`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tiling {
    /// Rows of texels one after another.
    Linear,
    /// Tiles of `width` bytes by `rows` rows; a row pitch is a multiple of `pitch_align`
    /// bytes (a multiple of `width`), and a plane takes whole rows of tiles.
    Tiled {
        /// The width of a tile in bytes.
        width: u32,
        /// The rows of a tile.
        rows: u32,
        /// What a row pitch must be a multiple of.
        pitch_align: u32,
    },
    /// A modifier whose tiling koke-gpu does not know: only the texel size and the width
    /// bound the pitch, and the rows are not rounded.
    Unknown,
}

/// The tiling of `m`. Intel's X tiles are 512 bytes by 8 rows, its Y and 4 tiles 128 bytes
/// by 32 rows; the DG2 CCS modifiers are Tile 4 whose main surface pitch is a multiple of
/// four tile widths (their CCS lies outside the BO).
pub(crate) fn tiling(m: Modifier) -> Tiling {
    let tiles = |width, rows, pitch_align| Tiling::Tiled {
        width,
        rows,
        pitch_align,
    };
    match m {
        Modifier::LINEAR => Tiling::Linear,
        Modifier::I915_X_TILED => tiles(512, 8, 512),
        Modifier::I915_Y_TILED | Modifier::I915_4_TILED => tiles(128, 32, 128),
        Modifier::I915_4_TILED_DG2_RC_CCS
        | Modifier::I915_4_TILED_DG2_MC_CCS
        | Modifier::I915_4_TILED_DG2_RC_CCS_CC => tiles(128, 32, 512),
        _ => Tiling::Unknown,
    }
}

/// One DRM format and the Vulkan format of the same memory layout.
struct FormatEntry {
    fourcc: Fourcc,
    vk: vk::Format,
    has_alpha: bool,
    path: SamplePath,
    /// The color planes, in plane order.
    planes: &'static [ColorPlane],
}

const fn rgb(view: vk::Format) -> [ColorPlane; 1] {
    [ColorPlane {
        view,
        texel_bytes: 4,
        subsampled: false,
    }]
}

const BGRA8: [ColorPlane; 1] = rgb(vk::Format::B8G8R8A8_UNORM);
const RGBA8: [ColorPlane; 1] = rgb(vk::Format::R8G8B8A8_UNORM);
const A2R10G10B10: [ColorPlane; 1] = rgb(vk::Format::A2R10G10B10_UNORM_PACK32);
const A2B10G10R10: [ColorPlane; 1] = rgb(vk::Format::A2B10G10R10_UNORM_PACK32);
const RGBA16F: [ColorPlane; 1] = [ColorPlane {
    view: vk::Format::R16G16B16A16_SFLOAT,
    texel_bytes: 8,
    subsampled: false,
}];

/// Y, then CbCr of half the width and height.
const fn yuv420(y: vk::Format, y_bytes: u32, cbcr: vk::Format) -> [ColorPlane; 2] {
    [
        ColorPlane {
            view: y,
            texel_bytes: y_bytes,
            subsampled: false,
        },
        ColorPlane {
            view: cbcr,
            texel_bytes: 2 * y_bytes,
            subsampled: true,
        },
    ]
}

const NV12_PLANES: [ColorPlane; 2] = yuv420(vk::Format::R8_UNORM, 1, vk::Format::R8G8_UNORM);
const P010_PLANES: [ColorPlane; 2] = yuv420(vk::Format::R16_UNORM, 2, vk::Format::R16G16_UNORM);

/// The DRM formats koke-gpu imports. The RGB ones are ported from wlroots
/// `render/vulkan/pixel_format.c` (MIT). DRM names channels from the most significant bit of
/// a little-endian word. The 8-bit Vulkan formats name them in memory byte order, so their
/// channel order is inverted; the packed 10-bit Vulkan formats name them from the most
/// significant bit as DRM does. The X formats share their Vulkan format with the A formats;
/// their alpha is ignored. The half-float formats (m5b-plan D4) name their channels from the
/// least significant bit of a 64-bit word, which is memory order as Vulkan names
/// `R16G16B16A16_SFLOAT`; DRM's ARGB16161616F and XRGB16161616F have no Vulkan format and
/// are not imported (nor by wlroots). NV12's CbCr plane holds Cb in the low byte of each
/// 16-bit word, which Vulkan's `B8R8` plane (and the `R8G8` view's `.r`) reads first; P010 is
/// the same in 16-bit words (wlroots maps both to these multi-planar formats).
const FORMATS: [FormatEntry; 12] = [
    FormatEntry {
        fourcc: Fourcc::XRGB8888,
        vk: vk::Format::B8G8R8A8_UNORM,
        has_alpha: false,
        path: SamplePath::Rgb,
        planes: &BGRA8,
    },
    FormatEntry {
        fourcc: Fourcc::XBGR8888,
        vk: vk::Format::R8G8B8A8_UNORM,
        has_alpha: false,
        path: SamplePath::Rgb,
        planes: &RGBA8,
    },
    FormatEntry {
        fourcc: Fourcc::ARGB8888,
        vk: vk::Format::B8G8R8A8_UNORM,
        has_alpha: true,
        path: SamplePath::Rgb,
        planes: &BGRA8,
    },
    FormatEntry {
        fourcc: Fourcc::ABGR8888,
        vk: vk::Format::R8G8B8A8_UNORM,
        has_alpha: true,
        path: SamplePath::Rgb,
        planes: &RGBA8,
    },
    FormatEntry {
        fourcc: Fourcc::XRGB2101010,
        vk: vk::Format::A2R10G10B10_UNORM_PACK32,
        has_alpha: false,
        path: SamplePath::Rgb,
        planes: &A2R10G10B10,
    },
    FormatEntry {
        fourcc: Fourcc::XBGR2101010,
        vk: vk::Format::A2B10G10R10_UNORM_PACK32,
        has_alpha: false,
        path: SamplePath::Rgb,
        planes: &A2B10G10R10,
    },
    FormatEntry {
        fourcc: Fourcc::ARGB2101010,
        vk: vk::Format::A2R10G10B10_UNORM_PACK32,
        has_alpha: true,
        path: SamplePath::Rgb,
        planes: &A2R10G10B10,
    },
    FormatEntry {
        fourcc: Fourcc::ABGR2101010,
        vk: vk::Format::A2B10G10R10_UNORM_PACK32,
        has_alpha: true,
        path: SamplePath::Rgb,
        planes: &A2B10G10R10,
    },
    FormatEntry {
        fourcc: Fourcc::ABGR16161616F,
        vk: vk::Format::R16G16B16A16_SFLOAT,
        has_alpha: true,
        path: SamplePath::Rgb,
        planes: &RGBA16F,
    },
    FormatEntry {
        fourcc: Fourcc::XBGR16161616F,
        vk: vk::Format::R16G16B16A16_SFLOAT,
        has_alpha: false,
        path: SamplePath::Rgb,
        planes: &RGBA16F,
    },
    FormatEntry {
        fourcc: Fourcc::NV12,
        vk: vk::Format::G8_B8R8_2PLANE_420_UNORM,
        has_alpha: false,
        path: SamplePath::Planes(PlaneViews::Unorm8),
        planes: &NV12_PLANES,
    },
    FormatEntry {
        fourcc: Fourcc::P010,
        vk: vk::Format::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16,
        has_alpha: false,
        path: SamplePath::Planes(PlaneViews::Unorm16),
        planes: &P010_PLANES,
    },
];

fn entry(f: Fourcc) -> Option<&'static FormatEntry> {
    FORMATS.iter().find(|e| e.fourcc == f)
}

/// The DRM formats koke-gpu can import.
pub(crate) fn fourccs() -> impl Iterator<Item = Fourcc> {
    FORMATS.iter().map(|e| e.fourcc)
}

/// The Vulkan format of the memory layout of `f` (multi-planar for YCbCr).
pub(crate) fn vk_format(f: Fourcc) -> Option<vk::Format> {
    entry(f).map(|e| e.vk)
}

/// The color planes of `f`, in plane order; empty if koke-gpu does not import `f`.
pub(crate) fn color_planes(f: Fourcc) -> &'static [ColorPlane] {
    entry(f).map_or(&[], |e| e.planes)
}

/// The bytes of one pixel of `f`, if it has one color plane.
pub(crate) fn pixel_bytes(f: Fourcc) -> Option<u32> {
    match color_planes(f) {
        [plane] => Some(plane.texel_bytes),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{
        FORMATS, FormatTable, Fourcc, Modifier, ModifierInfo, PlaneViews, SamplePath, Tiling,
        color_planes, fourccs, pixel_bytes, tiling, vk_format,
    };
    use crate::image::ImageFormat;
    use crate::pipeline::vk_image_format;

    /// A copy out of an imported image sizes its buffer with the entry's pixel size.
    #[test]
    fn pixel_bytes_match_the_vulkan_format() {
        let images = [
            ImageFormat::Rgba16Float,
            ImageFormat::Bgra8Unorm,
            ImageFormat::Rgba8Unorm,
            ImageFormat::A2r10g10b10Unorm,
            ImageFormat::A2b10g10r10Unorm,
        ];
        for e in FORMATS.iter().filter(|e| e.planes.len() == 1) {
            let image = images
                .into_iter()
                .find(|&i| vk_image_format(i) == e.vk)
                .unwrap_or_else(|| panic!("{:?} has an image format of the same layout", e.vk));
            assert_eq!(
                pixel_bytes(e.fourcc),
                Some(image.pixel_bytes()),
                "{:?}",
                e.fourcc
            );
            assert_eq!(e.planes[0].view, e.vk, "{:?}", e.fourcc);
        }
    }

    /// The DRM format of `format` with or without an alpha channel.
    fn fourcc_of(format: vk::Format, has_alpha: bool) -> Option<Fourcc> {
        FORMATS
            .iter()
            .find(|e| e.vk == format && e.has_alpha == has_alpha)
            .map(|e| e.fourcc)
    }

    #[test]
    fn fourcc_vk_format_table_round_trips() {
        let mut seen = 0;
        for f in fourccs() {
            let format = vk_format(f).expect("every listed fourcc has a Vulkan format");
            assert_eq!(fourcc_of(format, !FormatTable::is_opaque(f)), Some(f));
            seen += 1;
        }
        assert_eq!(seen, 12);
    }

    #[test]
    fn channel_order_follows_wlroots() {
        assert_eq!(
            vk_format(Fourcc::ARGB8888),
            Some(vk::Format::B8G8R8A8_UNORM)
        );
        assert_eq!(
            vk_format(Fourcc::XRGB8888),
            Some(vk::Format::B8G8R8A8_UNORM)
        );
        assert_eq!(
            vk_format(Fourcc::ABGR8888),
            Some(vk::Format::R8G8B8A8_UNORM)
        );
        assert_eq!(
            vk_format(Fourcc::XBGR8888),
            Some(vk::Format::R8G8B8A8_UNORM)
        );
        assert_eq!(vk_format(Fourcc(u32::from_le_bytes(*b"NV16"))), None);
    }

    /// The packed 10-bit formats name their channels from the most significant bit in both
    /// APIs, so the names match (wlroots `pixel_format.c` as well).
    #[test]
    fn ten_bit_formats_keep_the_packed_channel_order() {
        for (fourcc, format) in [
            (Fourcc::ARGB2101010, vk::Format::A2R10G10B10_UNORM_PACK32),
            (Fourcc::XRGB2101010, vk::Format::A2R10G10B10_UNORM_PACK32),
            (Fourcc::ABGR2101010, vk::Format::A2B10G10R10_UNORM_PACK32),
            (Fourcc::XBGR2101010, vk::Format::A2B10G10R10_UNORM_PACK32),
        ] {
            assert_eq!(vk_format(fourcc), Some(format), "{fourcc:?}");
            assert_eq!(pixel_bytes(fourcc), Some(4), "{fourcc:?}");
            assert_eq!(FormatTable::sample_path(fourcc), Some(SamplePath::Rgb));
        }
    }

    /// NV12 and P010 are the multi-planar 4:2:0 formats of their layout (m5b-tables 4.7.1),
    /// sampled through R8 / R8G8 and R16 / R16G16 plane views (CP-M5b-1, J-2531).
    #[test]
    fn yuv_formats_have_two_color_planes_and_their_plane_views() {
        assert_eq!(
            vk_format(Fourcc::NV12),
            Some(vk::Format::G8_B8R8_2PLANE_420_UNORM)
        );
        assert_eq!(
            vk_format(Fourcc::P010),
            Some(vk::Format::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16)
        );
        let views = |f| -> Vec<(vk::Format, u32, bool)> {
            color_planes(f)
                .iter()
                .map(|p| (p.view, p.texel_bytes, p.subsampled))
                .collect()
        };
        assert_eq!(
            views(Fourcc::NV12),
            [
                (vk::Format::R8_UNORM, 1, false),
                (vk::Format::R8G8_UNORM, 2, true)
            ]
        );
        assert_eq!(
            views(Fourcc::P010),
            [
                (vk::Format::R16_UNORM, 2, false),
                (vk::Format::R16G16_UNORM, 4, true)
            ]
        );
        assert_eq!(
            FormatTable::sample_path(Fourcc::NV12),
            Some(SamplePath::Planes(PlaneViews::Unorm8))
        );
        assert_eq!(
            FormatTable::sample_path(Fourcc::P010),
            Some(SamplePath::Planes(PlaneViews::Unorm16))
        );
        for f in [Fourcc::NV12, Fourcc::P010] {
            assert_eq!(pixel_bytes(f), None, "{f:?} has no single pixel size");
            assert!(FormatTable::is_opaque(f), "{f:?}");
        }
        assert_eq!(FormatTable::sample_path(Fourcc(0)), None);
        assert!(color_planes(Fourcc(0)).is_empty());
    }

    /// m5b-plan D4 (12 の 8): the half-float formats of scRGB are RGBA16F in memory order,
    /// one 8-byte plane sampled as RGB; the X format reads alpha 1.
    #[test]
    fn half_float_formats_are_rgba16f() {
        let (abgr, xbgr) = (Fourcc::ABGR16161616F, Fourcc::XBGR16161616F);
        assert_eq!(abgr, Fourcc(u32::from_le_bytes(*b"AB4H")));
        assert_eq!(xbgr, Fourcc(u32::from_le_bytes(*b"XB4H")));
        for f in [abgr, xbgr] {
            assert_eq!(vk_format(f), Some(vk::Format::R16G16B16A16_SFLOAT), "{f:?}");
            assert_eq!(pixel_bytes(f), Some(8), "{f:?}");
            assert_eq!(FormatTable::sample_path(f), Some(SamplePath::Rgb), "{f:?}");
        }
        assert!(FormatTable::is_opaque(xbgr));
        assert!(!FormatTable::is_opaque(abgr));
        for drm_only in [b"AR4H", b"XR4H"] {
            assert_eq!(vk_format(Fourcc(u32::from_le_bytes(*drm_only))), None);
        }
    }

    #[test]
    fn the_chroma_plane_has_half_the_extent() {
        let [y, cbcr] = color_planes(Fourcc::NV12) else {
            panic!("NV12 has two planes");
        };
        assert_eq!(y.extent((1920, 1080)), (1920, 1080));
        assert_eq!(cbcr.extent((1920, 1080)), (960, 540));
        assert_eq!(cbcr.extent((16, 10)), (8, 5));
    }

    /// The tiles of libdrm's Intel modifiers; an unknown modifier is not rounded.
    #[test]
    fn modifiers_have_their_tiling() {
        assert_eq!(tiling(Modifier::LINEAR), Tiling::Linear);
        let tiled = |width, rows, pitch_align| Tiling::Tiled {
            width,
            rows,
            pitch_align,
        };
        assert_eq!(tiling(Modifier::I915_X_TILED), tiled(512, 8, 512));
        assert_eq!(tiling(Modifier::I915_Y_TILED), tiled(128, 32, 128));
        assert_eq!(tiling(Modifier::I915_4_TILED), tiled(128, 32, 128));
        for m in [
            Modifier::I915_4_TILED_DG2_RC_CCS,
            Modifier::I915_4_TILED_DG2_MC_CCS,
            Modifier::I915_4_TILED_DG2_RC_CCS_CC,
        ] {
            assert_eq!(tiling(m), tiled(128, 32, 512), "{m:?}");
        }
        assert_eq!(tiling(Modifier(0x0200_0000_0000_0001)), Tiling::Unknown);
        assert_eq!(tiling(Modifier::INVALID), Tiling::Unknown);
    }

    #[test]
    fn x_formats_are_opaque() {
        assert!(FormatTable::is_opaque(Fourcc::XRGB8888));
        assert!(FormatTable::is_opaque(Fourcc::XBGR8888));
        assert!(!FormatTable::is_opaque(Fourcc::ARGB8888));
        assert!(!FormatTable::is_opaque(Fourcc::ABGR8888));
        assert!(FormatTable::is_opaque(Fourcc::XRGB2101010));
        assert!(FormatTable::is_opaque(Fourcc::XBGR2101010));
        assert!(!FormatTable::is_opaque(Fourcc::ARGB2101010));
        assert!(!FormatTable::is_opaque(Fourcc::ABGR2101010));
    }

    #[test]
    fn table_lists_modifiers_per_format_and_use() {
        let info = |m: u64, planes| ModifierInfo {
            modifier: Modifier(m),
            planes,
            max_extent: (16384, 16384),
        };
        let mut table = FormatTable::default();
        table.add_render(Fourcc::ARGB8888, info(0, 1));
        table.add_render(Fourcc::ARGB8888, info(9, 1));
        table.add_sample(Fourcc::ARGB8888, info(0, 1));
        table.add_sample(Fourcc::XRGB8888, info(12, 2));
        table.add_sample(Fourcc::NV12, info(9, 2));

        assert_eq!(
            table.render_modifiers(Fourcc::ARGB8888),
            [info(0, 1), info(9, 1)]
        );
        assert_eq!(table.sample_modifiers(Fourcc::ARGB8888), [info(0, 1)]);
        assert_eq!(table.sample_modifiers(Fourcc::XRGB8888), [info(12, 2)]);
        assert_eq!(table.sample_modifiers(Fourcc::NV12), [info(9, 2)]);
        assert!(table.render_modifiers(Fourcc::XRGB8888).is_empty());
        assert!(table.render_modifiers(Fourcc::ABGR8888).is_empty());
        assert!(table.render_modifiers(Fourcc::NV12).is_empty());
    }
}
