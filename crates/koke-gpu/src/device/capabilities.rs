// SPDX-License-Identifier: GPL-3.0-or-later
//! The start-up check of the client formats (m5b-plan 3 の 25, ADR-029 decision 30): for
//! each (fourcc, modifier) the caller would advertise in its dmabuf feedback, the device
//! allocates a small dmabuf of it, imports it the way a client's buffer is imported, and,
//! for RGB, writes a known pattern through one import and reads it back through another (the
//! half-float formats' pattern holds scRGB values outside [0, 1], read back exactly). A
//! pair is checked on its own (LINEAR passing vouches for no tiled modifier), and the result
//! is one [`CheckOutcome`] per pair of the [`CapabilityTable`].
//!
//! A YCbCr pair is checked here as far as its import: the image with the plane views of its
//! shader path ([`SamplePath::Planes`]). koke-gpu has no shader to draw it with; the renderer
//! that does draws a buffer of known codes ([`GpuDevice::export_filled_ycbcr`]) and compares
//! it with its reference (koke-render's `Renderer::check_ycbcr_formats`), so callers do not
//! advertise YCbCr pairs on this check alone.

use std::time::Duration;

use super::GpuDevice;
use super::export::{self, ExportError};
use crate::dmabuf::{self, ForeignImage, ForeignUsage};
use crate::error::{GpuError, ImportError, SubmitError};
use crate::format::{self, FormatTable, Fourcc, Modifier, SamplePath};
use crate::submit::{HostReadback, Input, Load, PxRect, Target};

/// The extent of a check's dmabuf: even, as 4:2:0 needs (m5b-plan 3 の 25).
pub(crate) const CHECK_EXTENT: (u32, u32) = (16, 16);

/// The side of a block of one color of the RGB pattern.
const BLOCK: u32 = 2;

/// A client format: a format, a modifier and how the shader path samples it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientFormat {
    /// The format.
    pub fourcc: Fourcc,
    /// The modifier.
    pub modifier: Modifier,
    /// How the shader path samples it (`None` for a format koke-gpu does not import).
    pub path: Option<SamplePath>,
}

/// The result of checking one client format (ADR-029 decision 30).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CheckOutcome {
    /// The format and modifier import, and read back what was written.
    Supported,
    /// The device lacks a feature or a query fails for them: not advertised.
    Unsupported,
    /// They import but read back other values, or the import of the device's own buffer
    /// fails a layout check: not advertised.
    InvalidResult,
    /// The device ran out of memory during the check.
    OutOfMemory,
    /// The device was lost during the check.
    DeviceLost,
    /// The check did not finish before its deadline.
    Timeout,
}

impl CheckOutcome {
    /// The outcome of a check that failed with `e`: out of memory, a device loss, a Vulkan
    /// call that failed (unsupported), no free submit slot (a timeout: the GPU has not
    /// finished the check's earlier work, as after a stage that timed out), or a broken
    /// contract (an invalid result).
    pub fn of_gpu(e: &GpuError) -> Self {
        match e {
            GpuError::OutOfMemory { .. } => Self::OutOfMemory,
            GpuError::DeviceLost => Self::DeviceLost,
            GpuError::Vulkan { .. } => Self::Unsupported,
            GpuError::Busy => Self::Timeout,
            GpuError::StaleDevice | GpuError::Contract(_) | GpuError::Sync(_) => {
                Self::InvalidResult
            }
        }
    }

    /// The outcome of a check whose import failed with `e`: an import the format table
    /// refuses is not supported; one whose layout, from the device itself, is refused is an
    /// invalid result.
    pub fn of_import(e: &ImportError) -> Self {
        match e {
            ImportError::UnsupportedModifier { .. } | ImportError::TooLarge => Self::Unsupported,
            ImportError::Gpu(e) | ImportError::ImportFailedAt { source: e, .. } => Self::of_gpu(e),
            ImportError::FdDup(_) => Self::OutOfMemory,
            ImportError::PlaneCount { .. }
            | ImportError::PlaneLayout
            | ImportError::NotDmabuf
            | ImportError::BufferTooSmall { .. }
            | ImportError::Stride { .. }
            | ImportError::Offset { .. }
            | ImportError::SubsampledExtent { .. } => Self::InvalidResult,
        }
    }

    /// The outcome of a check whose submission failed with `e`.
    pub fn of_submit(e: &SubmitError) -> Self {
        match e {
            SubmitError::DeviceLost => Self::DeviceLost,
            SubmitError::Gpu(e) | SubmitError::FenceExport(e) => Self::of_gpu(e),
            SubmitError::FenceAttach(_) => Self::InvalidResult,
        }
    }

    /// The outcome of a check whose dmabuf could not be exported or filled.
    pub fn of_export(e: &ExportError) -> Self {
        match e {
            ExportError::Unsupported => Self::Unsupported,
            ExportError::Gpu(e) => Self::of_gpu(e),
            ExportError::Import(e) => Self::of_import(e),
            ExportError::Submit(e) => Self::of_submit(e),
        }
    }
}

/// The outcome of the start-up check of each client format.
#[derive(Clone, Debug, Default)]
pub struct CapabilityTable {
    entries: Vec<(ClientFormat, CheckOutcome)>,
}

impl CapabilityTable {
    /// A table of `entries`.
    pub fn new(entries: Vec<(ClientFormat, CheckOutcome)>) -> Self {
        Self { entries }
    }

    /// Each checked client format and its outcome, in the order checked.
    pub fn entries(&self) -> &[(ClientFormat, CheckOutcome)] {
        &self.entries
    }

    /// The outcome of `fourcc` with `modifier`, if it was checked.
    pub fn outcome(&self, fourcc: Fourcc, modifier: Modifier) -> Option<CheckOutcome> {
        self.entries
            .iter()
            .find(|(f, _)| f.fourcc == fourcc && f.modifier == modifier)
            .map(|&(_, outcome)| outcome)
    }

    /// True if `fourcc` with `modifier` was checked and is supported.
    pub fn is_supported(&self, fourcc: Fourcc, modifier: Modifier) -> bool {
        self.outcome(fourcc, modifier) == Some(CheckOutcome::Supported)
    }

    /// True if both tables have the same client formats with the same outcomes, whatever
    /// their order: what a rebuilt device must keep (ADR-029 decision 38).
    pub fn same_capabilities(&self, other: &CapabilityTable) -> bool {
        let sorted = |t: &CapabilityTable| {
            let mut entries = t.entries.clone();
            entries.sort();
            entries
        };
        sorted(self) == sorted(other)
    }
}

/// The codes (red, green, blue, alpha) of the pattern's block `(bx, by)` for a format of
/// `bits` color bits and `alpha_bits` alpha bits: every block differs in red.
fn block_codes(bx: u32, by: u32, bits: u32, alpha_bits: u32) -> [u32; 4] {
    let max = (1 << bits) - 1;
    let red = (by * 8 + bx) * max / 63;
    [
        red,
        max - red,
        (red * 7 + 3) % (max + 1),
        (bx + by) % (1 << alpha_bits),
    ]
}

/// How an RGB format of the check packs its channels into a 32-bit pixel: the bits of
/// red, green, blue and alpha and the shift of each.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Packing {
    bits: u32,
    alpha_bits: u32,
    /// The shifts of red, green, blue and alpha.
    shifts: [u32; 4],
}

impl Packing {
    /// The packing of the view of `fourcc`, if it is one of the RGB formats koke-gpu imports.
    fn of(fourcc: Fourcc) -> Option<Self> {
        use ash::vk::Format;
        let view = format::color_planes(fourcc).first()?.view;
        let (bits, alpha_bits, shifts) = match view {
            Format::A2R10G10B10_UNORM_PACK32 => (10, 2, [20, 10, 0, 30]),
            Format::A2B10G10R10_UNORM_PACK32 => (10, 2, [0, 10, 20, 30]),
            Format::B8G8R8A8_UNORM => (8, 8, [16, 8, 0, 24]),
            Format::R8G8B8A8_UNORM => (8, 8, [0, 8, 16, 24]),
            _ => return None,
        };
        Some(Self {
            bits,
            alpha_bits,
            shifts,
        })
    }

    fn codes(self, bx: u32, by: u32) -> [u32; 4] {
        block_codes(bx, by, self.bits, self.alpha_bits)
    }

    /// Packs `codes` for block `(bx, by)` into little-endian pixel bytes.
    fn pack(self, bx: u32, by: u32) -> [u8; 4] {
        let codes = self.codes(bx, by);
        let word = (0..4).fold(0u32, |word, i| word | codes[i] << self.shifts[i]);
        word.to_le_bytes()
    }
    /// The clear color of block `(bx, by)`: its codes normalized.
    fn clear(self, bx: u32, by: u32) -> [f32; 4] {
        let maxima = [self.bits, self.bits, self.bits, self.alpha_bits].map(|b| (1u32 << b) - 1);
        let codes = self.codes(bx, by);
        std::array::from_fn(|i| codes[i] as f32 / maxima[i] as f32)
    }

    /// The channels of the little-endian pixel `px`.
    fn unpack(self, px: [u8; 4]) -> [u32; 4] {
        let word = u32::from_le_bytes(px);
        let widths = [self.bits, self.bits, self.bits, self.alpha_bits];
        std::array::from_fn(|i| (word >> self.shifts[i]) & ((1 << widths[i]) - 1))
    }

    /// True if `pixels` (rows of `stride` bytes of an image of [`CHECK_EXTENT`]) hold the
    /// pattern, each channel within one code.
    fn matches(self, pixels: &[u8], stride: u32) -> bool {
        let (w, h) = CHECK_EXTENT;
        (0..h).all(|y| {
            (0..w).all(|x| {
                let at = (y * stride + x * 4) as usize;
                let Some(px) = pixels.get(at..at + 4) else {
                    return false;
                };
                let got = self.unpack([px[0], px[1], px[2], px[3]]);
                let want = self.codes(x / BLOCK, y / BLOCK);
                got.iter().zip(want).all(|(&g, w)| g.abs_diff(w) <= 1)
            })
        })
    }
}

/// The value of the half-float pattern's block `(bx, by)` in channel `c` (red, green, blue,
/// alpha): every block differs in red, and the colors reach below -1, above 1 and scRGB's
/// 125 (10000 cd/m²), all exact in FP16 (m5b-plan D4, CP-M5b-1 (e)).
fn half_value(bx: u32, by: u32, c: usize) -> f32 {
    let i = (by * 8 + bx) as f32;
    match c {
        0 => (i - 24.0) * 0.375,
        1 => 1.0 - i * 0.03125,
        2 => i * 2.0,
        _ => (bx + by) as f32 % 4.0 * 0.25,
    }
}

/// Encodes a normal or zero binary32 `v` (such as [`half_value`]) as exact IEEE-754 binary16.
fn f32_to_half_bits(v: f32) -> u16 {
    if v == 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mantissa = bits & 0x7f_ffff;
    debug_assert!((1..31).contains(&exponent), "{v} is a normal FP16 value");
    debug_assert_eq!(mantissa & 0x1fff, 0, "{v} has 11 significant bits");
    sign | (exponent as u16) << 10 | (mantissa >> 13) as u16
}

/// The value of the little-endian binary16 `bits`.
fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    sign * match exponent {
        0 => mantissa * 2f32.powi(-24),
        31 if mantissa == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + mantissa / 1024.0) * 2f32.powi(e - 15),
    }
}

/// How the check writes and reads the pattern of an RGB format.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Pattern {
    /// Codes packed into a 32-bit pixel, read back within one code.
    Packed(Packing),
    /// Half floats, 8 bytes a pixel, read back exactly.
    Half,
}

impl Pattern {
    /// The pattern of `fourcc`, if it is one of the RGB formats koke-gpu imports.
    fn of(fourcc: Fourcc) -> Option<Self> {
        match format::color_planes(fourcc).first()?.view {
            ash::vk::Format::R16G16B16A16_SFLOAT => Some(Self::Half),
            _ => Packing::of(fourcc).map(Self::Packed),
        }
    }

    /// The clear color of block `(bx, by)`.
    fn clear(self, bx: u32, by: u32) -> [f32; 4] {
        match self {
            Self::Packed(packing) => packing.clear(bx, by),
            Self::Half => std::array::from_fn(|c| half_value(bx, by, c)),
        }
    }

    /// Encodes the full [`CHECK_EXTENT`] pattern tightly packed for `fill_image`.
    fn encode_image(self) -> Vec<u8> {
        let (w, h) = CHECK_EXTENT;
        let bpp = match self {
            Self::Packed(_) => 4,
            Self::Half => 8,
        };
        let mut pixels = vec![0u8; (w * h * bpp) as usize];
        for y in 0..h {
            for x in 0..w {
                let at = ((y * w + x) * bpp) as usize;
                let (bx, by) = (x / BLOCK, y / BLOCK);
                match self {
                    Self::Packed(packing) => {
                        pixels[at..at + 4].copy_from_slice(&packing.pack(bx, by));
                    }
                    Self::Half => {
                        for c in 0..4 {
                            let bits = f32_to_half_bits(half_value(bx, by, c));
                            pixels[at + 2 * c..at + 2 * c + 2].copy_from_slice(&bits.to_le_bytes());
                        }
                    }
                }
            }
        }
        pixels
    }

    /// True if `pixels` (rows of `stride` bytes of an image of [`CHECK_EXTENT`]) hold the
    /// pattern.
    fn matches(self, pixels: &[u8], stride: u32) -> bool {
        if let Self::Packed(packing) = self {
            return packing.matches(pixels, stride);
        }
        let (w, h) = CHECK_EXTENT;
        (0..h).all(|y| {
            (0..w).all(|x| {
                let at = (y * stride + x * 8) as usize;
                let Some(px) = pixels.get(at..at + 8) else {
                    return false;
                };
                (0..4).all(|c| {
                    let got = half_to_f32(u16::from_le_bytes([px[2 * c], px[2 * c + 1]]));
                    got == half_value(x / BLOCK, y / BLOCK, c)
                })
            })
        })
    }
}

/// How the check writes the pattern into an RGB dmabuf.
enum ProbeWrite {
    /// Drawn with render-pass clears (renderable modifiers).
    RenderTarget(ForeignImage),
    /// Copied via `TRANSFER_DST` (sample-only modifiers such as `LINEAR` on NVIDIA).
    CopyDst(ForeignImage),
}

/// An RGB format being checked: the imports of its dmabuf and what was read back.
struct RgbProbe {
    index: usize,
    pattern: Pattern,
    writer: ProbeWrite,
    sampled: ForeignImage,
    readback: Option<HostReadback>,
}

/// Checks `candidates` on `device`, giving the GPU work `deadline` to finish (module docs).
/// The caller, which owns the clock, measures the whole check.
pub(crate) fn check(
    device: &GpuDevice,
    candidates: &[(Fourcc, Modifier)],
    deadline: Duration,
) -> CapabilityTable {
    let mut outcomes: Vec<(ClientFormat, Option<CheckOutcome>)> = candidates
        .iter()
        .map(|&(fourcc, modifier)| {
            let format = ClientFormat {
                fourcc,
                modifier,
                path: FormatTable::sample_path(fourcc),
            };
            (format, None)
        })
        .collect();
    let mut probes = Vec::new();
    for (index, (client, outcome)) in outcomes.iter_mut().enumerate() {
        match prepare(device, *client) {
            Ok(Some((pattern, writer, sampled))) => probes.push(RgbProbe {
                index,
                pattern,
                writer,
                sampled,
                readback: None,
            }),
            Ok(None) => *outcome = Some(CheckOutcome::Supported),
            Err(failed) => *outcome = Some(failed),
        }
    }
    if !probes.is_empty() {
        let failed = write_and_read(device, &mut probes, deadline).err();
        for probe in probes {
            let outcome = failed.unwrap_or_else(|| {
                let read = probe
                    .readback
                    .as_ref()
                    .and_then(|r| r.bytes().map(|b| (b, r.stride())));
                match read {
                    Some((bytes, stride)) if probe.pattern.matches(bytes, stride) => {
                        CheckOutcome::Supported
                    }
                    _ => CheckOutcome::InvalidResult,
                }
            });
            outcomes[probe.index].1 = Some(outcome);
        }
    }
    let entries = outcomes
        .into_iter()
        .map(|(format, outcome)| (format, outcome.unwrap_or(CheckOutcome::InvalidResult)))
        .collect();
    let table = CapabilityTable::new(entries);
    tracing::debug!(entries = ?table.entries(), "client formats checked");
    table
}

/// Exports and imports a dmabuf of `client`: for RGB, its pattern, a writer import (render
/// target when renderable, `TRANSFER_DST` fill import when sample-only) and a sampled import;
/// for YCbCr, `None` once the sampled import has its plane views.
fn prepare(
    device: &GpuDevice,
    client: ClientFormat,
) -> Result<Option<(Pattern, ProbeWrite, ForeignImage)>, CheckOutcome> {
    let shared = &device.0;
    let path = client.path.ok_or(CheckOutcome::Unsupported)?;
    let info = shared
        .formats
        .sample_modifiers(client.fourcc)
        .iter()
        .find(|m| m.modifier == client.modifier)
        .copied()
        .ok_or(CheckOutcome::Unsupported)?;
    let rgb = match path {
        SamplePath::Rgb => {
            let renderable = shared
                .formats
                .render_modifiers(client.fourcc)
                .iter()
                .any(|m| m.modifier == client.modifier);
            let pattern = Pattern::of(client.fourcc).ok_or(CheckOutcome::Unsupported)?;
            Some((pattern, renderable))
        }
        SamplePath::Planes(_) => None,
    };
    let exported = export::export(
        shared,
        client.fourcc,
        client.modifier,
        info.planes,
        CHECK_EXTENT,
    )
    .map_err(|e| CheckOutcome::of_export(&e))?;
    let planes = exported.planes();
    let desc = exported.desc(&planes);
    let sampled = device
        .import_dmabuf(&desc, ForeignUsage::Sampled)
        .map_err(|e| CheckOutcome::of_import(&e))?;
    let Some((pattern, renderable)) = rgb else {
        let views = sampled.plane_views().len();
        return if views == format::color_planes(client.fourcc).len() {
            Ok(None)
        } else {
            Err(CheckOutcome::InvalidResult)
        };
    };
    let writer = if renderable {
        ProbeWrite::RenderTarget(
            device
                .import_dmabuf(&desc, ForeignUsage::RenderTarget)
                .map_err(|e| CheckOutcome::of_import(&e))?,
        )
    } else {
        ProbeWrite::CopyDst(
            dmabuf::import_rgb_for_fill(shared, &desc).map_err(|e| CheckOutcome::of_import(&e))?,
        )
    };
    Ok(Some((pattern, writer, sampled)))
}

/// Writes the pattern of every probe through its writer import (all `TRANSFER_DST` fills
/// first, then render target clears, matching submission step ordering), copies it out of its
/// sampled import in a second submission, and waits for that up to `wait`.
fn write_and_read(
    device: &GpuDevice,
    probes: &mut [RgbProbe],
    wait: Duration,
) -> Result<(), CheckOutcome> {
    let (w, h) = CHECK_EXTENT;
    let mut write = device
        .begin_submission()
        .map_err(|e| CheckOutcome::of_gpu(&e))?;
    for probe in probes.iter() {
        if let ProbeWrite::CopyDst(dst) = &probe.writer {
            let pixels = probe.pattern.encode_image();
            write
                .fill_image(dst, &pixels)
                .map_err(|e| CheckOutcome::of_gpu(&e))?;
        }
    }
    for probe in probes.iter() {
        let ProbeWrite::RenderTarget(target) = &probe.writer else {
            continue;
        };
        for by in 0..h / BLOCK {
            for bx in 0..w / BLOCK {
                let block = PxRect {
                    x: (bx * BLOCK) as i32,
                    y: (by * BLOCK) as i32,
                    width: BLOCK,
                    height: BLOCK,
                };
                let clear = Load::Clear(probe.pattern.clear(bx, by));
                drop(
                    write
                        .render(Target::Foreign(target), clear, block, &[])
                        .map_err(|e| CheckOutcome::of_gpu(&e))?,
                );
            }
        }
    }
    write.submit().map_err(|e| CheckOutcome::of_submit(&e))?;
    let mut read = device
        .begin_submission()
        .map_err(|e| CheckOutcome::of_gpu(&e))?;
    let full = PxRect {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    for probe in probes.iter_mut() {
        probe.readback = Some(
            read.copy_to_host(Input::Foreign(&probe.sampled), full)
                .map_err(|e| CheckOutcome::of_gpu(&e))?,
        );
    }
    let fence = read.submit().map_err(|e| CheckOutcome::of_submit(&e))?;
    let waited = fence.wait_blocking(wait);
    if let Err(e) = device.completed() {
        return Err(CheckOutcome::of_gpu(&e));
    }
    match waited {
        Ok(true) => Ok(()),
        Ok(false) => Err(CheckOutcome::Timeout),
        Err(e) => Err(CheckOutcome::of_gpu(&GpuError::Sync(e))),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BLOCK, CHECK_EXTENT, CapabilityTable, CheckOutcome, ClientFormat, Packing, Pattern,
    };
    use crate::error::{ContractError, GpuError, ImportError, SubmitError};
    use crate::format::{Fourcc, Modifier, SamplePath};
    use crate::memory::MemoryCategory;

    /// Only the start-up failures are told apart from "do not advertise" (ADR-029 decision 30).
    #[test]
    fn failures_map_to_their_outcomes() {
        let oom = GpuError::OutOfMemory {
            category: MemoryCategory::ImportedDmabuf,
        };
        assert_eq!(CheckOutcome::of_gpu(&oom), CheckOutcome::OutOfMemory);
        assert_eq!(
            CheckOutcome::of_gpu(&GpuError::DeviceLost),
            CheckOutcome::DeviceLost
        );
        let vulkan = GpuError::Vulkan { op: "x", code: -11 };
        assert_eq!(CheckOutcome::of_gpu(&vulkan), CheckOutcome::Unsupported);
        let contract = GpuError::Contract(ContractError::FormatMismatch);
        assert_eq!(CheckOutcome::of_gpu(&contract), CheckOutcome::InvalidResult);
        // J-2859: no free submit slot during the check is the GPU not finishing the check's
        // earlier work (a stage that timed out), not a broken contract.
        assert_eq!(CheckOutcome::of_gpu(&GpuError::Busy), CheckOutcome::Timeout);

        let unsupported = ImportError::UnsupportedModifier {
            format: Fourcc::NV12,
            modifier: Modifier::LINEAR,
        };
        assert_eq!(
            CheckOutcome::of_import(&unsupported),
            CheckOutcome::Unsupported
        );
        let small = ImportError::BufferTooSmall { size: 1, needed: 2 };
        assert_eq!(CheckOutcome::of_import(&small), CheckOutcome::InvalidResult);
        let lost_view = ImportError::ImportFailedAt {
            plane: 1,
            source: GpuError::DeviceLost,
        };
        assert_eq!(
            CheckOutcome::of_import(&lost_view),
            CheckOutcome::DeviceLost
        );
        assert_eq!(
            CheckOutcome::of_import(&ImportError::Gpu(oom)),
            CheckOutcome::OutOfMemory
        );
        // CP-M5b-2 I1-2: a view of an import that runs out of memory is made the way the
        // import's image and memory are (`allocation_error`): out of memory, a start failure.
        let view = ImportError::ImportFailedAt {
            plane: 1,
            source: GpuError::allocation(
                "vkCreateImageView(dmabuf plane)",
                ash::vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
                MemoryCategory::ImportedDmabuf,
            ),
        };
        assert_eq!(CheckOutcome::of_import(&view), CheckOutcome::OutOfMemory);
        assert_eq!(
            CheckOutcome::of_submit(&SubmitError::DeviceLost),
            CheckOutcome::DeviceLost
        );
    }

    fn client(fourcc: Fourcc, modifier: Modifier) -> ClientFormat {
        ClientFormat {
            fourcc,
            modifier,
            path: Some(SamplePath::Rgb),
        }
    }

    #[test]
    fn tables_compare_their_outcomes_in_any_order() {
        let a = (
            client(Fourcc::ARGB2101010, Modifier::LINEAR),
            CheckOutcome::Supported,
        );
        let b = (
            client(Fourcc::XRGB2101010, Modifier::LINEAR),
            CheckOutcome::Unsupported,
        );
        let one = CapabilityTable::new(vec![a, b]);
        let other = CapabilityTable::new(vec![b, a]);
        assert!(one.same_capabilities(&other));
        let changed = (b.0, CheckOutcome::Supported);
        assert!(!one.same_capabilities(&CapabilityTable::new(vec![a, changed])));
        assert!(!one.same_capabilities(&CapabilityTable::new(vec![a])));
        assert!(one.is_supported(Fourcc::ARGB2101010, Modifier::LINEAR));
        assert!(!one.is_supported(Fourcc::XRGB2101010, Modifier::LINEAR));
        assert!(!one.is_supported(Fourcc::ABGR2101010, Modifier::LINEAR));
        assert_eq!(one.outcome(Fourcc::ABGR2101010, Modifier::LINEAR), None);
    }

    /// The pattern is read back within a code; a misplaced pixel is not.
    #[test]
    fn the_pattern_matches_itself_and_not_a_shifted_copy() {
        for fourcc in [
            Fourcc::ARGB2101010,
            Fourcc::XRGB2101010,
            Fourcc::ABGR2101010,
            Fourcc::XBGR2101010,
            Fourcc::ARGB8888,
            Fourcc::ABGR8888,
        ] {
            let packing = Packing::of(fourcc).expect("an RGB format");
            let (w, h) = CHECK_EXTENT;
            let stride = w * 4 + 16;
            let mut pixels = vec![0u8; (stride * h) as usize];
            for y in 0..h {
                for x in 0..w {
                    let codes = packing.codes(x / BLOCK, y / BLOCK);
                    let word = (0..4).fold(0u32, |word, i| word | codes[i] << packing.shifts[i]);
                    let at = (y * stride + x * 4) as usize;
                    pixels[at..at + 4].copy_from_slice(&word.to_le_bytes());
                }
            }
            assert!(packing.matches(&pixels, stride), "{fourcc:?}");
            let at = (3 * stride + 5 * 4) as usize;
            let other = ((5 * stride + 3 * 4) as usize, at);
            let moved: [u8; 4] = pixels[other.0..other.0 + 4].try_into().expect("4 bytes");
            pixels[other.1..other.1 + 4].copy_from_slice(&moved);
            assert!(
                !packing.matches(&pixels, stride),
                "{fourcc:?}: a misplaced pixel"
            );
            assert!(
                !packing.matches(&pixels[..pixels.len() - 1], stride),
                "short"
            );
        }
        assert_eq!(Packing::of(Fourcc::NV12), None);
    }

    /// The half bits of `v`, a normal FP16 value or zero (the pattern's values are).
    fn half_bits(v: f32) -> u16 {
        if v == 0.0 {
            return 0;
        }
        let bits = v.to_bits();
        let sign = ((bits >> 16) & 0x8000) as u16;
        let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
        assert!((1..31).contains(&exponent), "{v} is a normal FP16 value");
        let mantissa = bits & 0x7f_ffff;
        assert_eq!(mantissa & 0x1fff, 0, "{v} has 11 significant bits");
        sign | (exponent as u16) << 10 | (mantissa >> 13) as u16
    }

    /// D4: the half-float pattern holds scRGB values outside [0, 1] (negative, above 1, the
    /// 125 of 10000 cd/m²), every block differs, and it is read back exactly; a misplaced
    /// pixel or a value clamped to [0, 1] is not.
    #[test]
    fn the_half_float_pattern_keeps_values_outside_the_unit_range() {
        for fourcc in [Fourcc::ABGR16161616F, Fourcc::XBGR16161616F] {
            let pattern = Pattern::of(fourcc).expect("a half-float format");
            let blocks: Vec<[f32; 4]> = (0..8)
                .flat_map(|by| (0..8).map(move |bx| pattern.clear(bx, by)))
                .collect();
            let values = || blocks.iter().flat_map(|b| b[..3].iter().copied());
            assert!(values().any(|v| v < -1.0), "{fourcc:?}: negative");
            assert!(values().any(|v| v > 1.0 && v < 2.0), "{fourcc:?}: above 1");
            assert!(values().any(|v| v >= 125.0), "{fourcc:?}: 10000 cd/m²");
            let reds: std::collections::HashSet<u32> =
                blocks.iter().map(|b| b[0].to_bits()).collect();
            assert_eq!(reds.len(), 64, "every block differs in red");

            let (w, h) = CHECK_EXTENT;
            let stride = w * 8 + 32;
            let mut pixels = vec![0u8; (stride * h) as usize];
            for y in 0..h {
                for x in 0..w {
                    let at = (y * stride + x * 8) as usize;
                    let clear = pattern.clear(x / BLOCK, y / BLOCK);
                    for (c, v) in clear.into_iter().enumerate() {
                        pixels[at + 2 * c..at + 2 * c + 2]
                            .copy_from_slice(&half_bits(v).to_le_bytes());
                    }
                }
            }
            assert!(pattern.matches(&pixels, stride), "{fourcc:?}");
            let mut clamped = pixels.clone();
            for y in 0..h {
                for x in 0..w {
                    let at = (y * stride + x * 8) as usize;
                    let clear = pattern.clear(x / BLOCK, y / BLOCK);
                    for (c, v) in clear.into_iter().enumerate() {
                        clamped[at + 2 * c..at + 2 * c + 2]
                            .copy_from_slice(&half_bits(v.clamp(0.0, 1.0)).to_le_bytes());
                    }
                }
            }
            assert!(!pattern.matches(&clamped, stride), "{fourcc:?}: clamped");
            let (at, other) = ((3 * stride + 5 * 8) as usize, (5 * stride + 3 * 8) as usize);
            let moved: [u8; 8] = pixels[other..other + 8].try_into().expect("8 bytes");
            pixels[at..at + 8].copy_from_slice(&moved);
            assert!(!pattern.matches(&pixels, stride), "{fourcc:?}: misplaced");
            assert!(!pattern.matches(&pixels[..pixels.len() - 1], stride));
        }
        assert!(matches!(
            Pattern::of(Fourcc::ARGB2101010),
            Some(Pattern::Packed(_))
        ));
        assert!(Pattern::of(Fourcc::NV12).is_none());
    }

    #[test]
    fn encode_image_round_trips_through_matches() {
        for fourcc in [
            Fourcc::ARGB2101010,
            Fourcc::XRGB2101010,
            Fourcc::ABGR2101010,
            Fourcc::XBGR2101010,
            Fourcc::ARGB8888,
            Fourcc::ABGR8888,
            Fourcc::ABGR16161616F,
            Fourcc::XBGR16161616F,
        ] {
            let pattern = Pattern::of(fourcc).expect("RGB pattern");
            let bytes = pattern.encode_image();
            let stride = match pattern {
                Pattern::Packed(_) => CHECK_EXTENT.0 * 4,
                Pattern::Half => CHECK_EXTENT.0 * 8,
            };
            assert!(pattern.matches(&bytes, stride), "{fourcc:?}");
        }
    }

    /// The clear colors are the codes normalized, so a UNORM write of them is the code.
    #[test]
    fn clear_colors_are_normalized_codes() {
        let packing = Packing::of(Fourcc::ARGB2101010).expect("RGB10");
        for (bx, by) in [(0, 0), (7, 7), (3, 5)] {
            let codes = packing.codes(bx, by);
            let clear = packing.clear(bx, by);
            for (i, max) in [1023.0, 1023.0, 1023.0, 3.0].into_iter().enumerate() {
                assert_eq!((clear[i] * max).round() as u32, codes[i]);
            }
        }
        let blocks: std::collections::HashSet<u32> = (0..8)
            .flat_map(|by| (0..8).map(move |bx| packing.codes(bx, by)[0]))
            .collect();
        assert_eq!(blocks.len(), 64, "every block differs in red");
    }
}
