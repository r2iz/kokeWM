// SPDX-License-Identifier: GPL-3.0-or-later
//! The modifier policy and the only conversions between koke-gpu's format types and
//! drm_fourcc's.

use std::collections::HashSet;

use koke_gpu::{
    CapabilityTable, CheckOutcome, ClientFormat, DmabufDesc, DmabufPlane, FormatTable, ModifierInfo,
};
use koke_render::ShmFormat;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Buffer as _, Format};
use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};

use super::error::VkSmithayError;
use crate::drm_modifiers::{
    I915_4_TILED, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC, parse_nvidia_block_linear,
};

/// The modifier stages, each adding to the previous one. MC_CCS is always excluded.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ModifierPolicy {
    /// LINEAR only.
    Linear,
    /// Adds 4_TILED (and X_TILED for sampling only).
    Tiled,
    /// Adds RC_CCS.
    Ccs,
    /// Adds RC_CCS_CC.
    CcsCc,
}

/// What the renderer does with a format.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FormatUse {
    /// Render into it.
    Render,
    /// Sample from it.
    Sample,
}

impl ModifierPolicy {
    /// The pairs of `formats` allowed by the policy for `usage`.
    pub(crate) fn filter(self, formats: &FormatSet, usage: FormatUse) -> FormatSet {
        formats
            .iter()
            .filter(|f| self.allows(f.modifier, usage))
            .copied()
            .collect()
    }

    /// True if `m` is allowed for `usage` at this stage.
    pub(crate) fn allows(self, m: DrmModifier, usage: FormatUse) -> bool {
        let first_stage = match m {
            DrmModifier::Linear => Self::Linear,
            DrmModifier::I915_x_tiled if usage == FormatUse::Sample => Self::Tiled,
            m if m == I915_4_TILED => Self::Tiled,
            m if m == I915_4_TILED_DG2_RC_CCS => Self::Ccs,
            m if m == I915_4_TILED_DG2_RC_CCS_CC => Self::CcsCc,
            m => match parse_nvidia_block_linear(m) {
                Some(nv) if nv.is_compressed() => Self::Ccs,
                Some(_) => Self::Tiled,
                None => return false,
            },
        };
        first_stage <= self
    }
}

/// The 8-bit RGB formats: koke-gpu imports them, koke-render samples them and encodes into
/// them. Memory textures have them too.
const RGB8_FORMATS: [DrmFourcc; 4] = [
    DrmFourcc::Argb8888,
    DrmFourcc::Xrgb8888,
    DrmFourcc::Abgr8888,
    DrmFourcc::Xbgr8888,
];

/// The 10-bit RGB formats: koke-render encodes into them (the HDR scanout, M1b), and samples
/// clients' dmabufs of them once the start-up check supports the pair (m5b-plan D0, ADR-029
/// decision 31). wl_shm offers no 10-bit format.
const RGB10_FORMATS: [DrmFourcc; 4] = [
    DrmFourcc::Argb2101010,
    DrmFourcc::Xrgb2101010,
    DrmFourcc::Abgr2101010,
    DrmFourcc::Xbgr2101010,
];

/// The half-float RGB formats of scRGB (m5b-plan D4, 12 の 8): sampled from clients'
/// dmabufs once the start-up check supports the pair, with their values outside [0, 1]. Not
/// render targets; wl_shm offers no half-float format (2.3 cuts FP16 shm first).
const HALF_FLOAT_FORMATS: [DrmFourcc; 2] = [DrmFourcc::Abgr16161616f, DrmFourcc::Xbgr16161616f];

/// The YCbCr formats (m5b-plan D3: koke-gpu imports them, the renderer draws them against
/// its reference in the start-up check and as `DrawOp::TextureYuv`): sampled from clients'
/// dmabufs of the candidates' modifiers once the start-up check supports the pair (W4,
/// ADR-029 decision 30). Not render targets, never scanned out (decision 27); wl_shm offers
/// none.
const YUV_FORMATS: [DrmFourcc; 2] = [DrmFourcc::Nv12, DrmFourcc::P010];

/// Whether a YCbCr candidate modifier is allowed: linear and uncompressed tiled modifiers
/// across vendors, excluding compressed and unknown modifiers. `check_ycbcr_formats` verifies
/// each candidate at startup before anything is advertised.
fn yuv_modifier_allowed(m: DrmModifier) -> bool {
    ModifierPolicy::Tiled.allows(m, FormatUse::Sample)
}

/// The client formats the start-up check takes (ADR-029 decision 30): the 10-bit and
/// half-float RGB formats and the YCbCr candidates with each modifier the device samples them
/// with and the policy allows for sampling.
pub(crate) fn client_format_candidates(
    table: &FormatTable,
    policy: ModifierPolicy,
) -> Vec<(koke_gpu::Fourcc, koke_gpu::Modifier)> {
    let checked_rgb = RGB10_FORMATS.into_iter().chain(HALF_FLOAT_FORMATS);
    let rgb = checked_rgb.flat_map(|code| {
        table
            .sample_modifiers(fourcc_to_gpu(code))
            .iter()
            .map(move |info| (code, info.modifier))
    });
    let yuv = YUV_FORMATS.into_iter().flat_map(|code| {
        table
            .sample_modifiers(fourcc_to_gpu(code))
            .iter()
            .filter(|info| yuv_modifier_allowed(modifier_from_gpu(info.modifier)))
            .map(move |info| (code, info.modifier))
    });
    rgb.chain(yuv)
        .filter(|&(_, m)| policy.allows(modifier_from_gpu(m), FormatUse::Sample))
        .map(|(code, m)| (fourcc_to_gpu(code), m))
        .collect()
}

/// What the start-up check of the client formats means for the start (ADR-029 decision 30,
/// J-2859): the client formats it leaves out, which are not advertised (unsupported, read
/// back wrong, or unchecked: their check did not finish in time, which is never a start
/// failure, for the GPU may be busy with another session), or the error of an outcome that
/// fails the start: running out of memory, or a device loss (the error of a device lost
/// while the renderer is made).
pub(crate) fn client_check_verdict(
    table: &CapabilityTable,
) -> Result<Vec<(ClientFormat, CheckOutcome)>, VkSmithayError> {
    let mut left_out = Vec::new();
    for &(format, outcome) in table.entries() {
        match outcome {
            CheckOutcome::Supported => {}
            CheckOutcome::Unsupported | CheckOutcome::InvalidResult | CheckOutcome::Timeout => {
                left_out.push((format, outcome));
            }
            CheckOutcome::DeviceLost => {
                return Err(koke_render::RenderError::Gpu(koke_gpu::GpuError::DeviceLost).into());
            }
            CheckOutcome::OutOfMemory => {
                return Err(VkSmithayError::ClientFormatCheck {
                    fourcc: format.fourcc,
                    modifier: format.modifier,
                    outcome,
                });
            }
        }
    }
    Ok(left_out)
}

/// The start-up check `later` of a later device generation, settled by the session's
/// check `session` (the first generation's, which the dmabuf global was made from; ADR-029
/// decision 38, J-2859): a pair the session left unchecked (`Timeout`) stays unchecked, for
/// the global does not advertise it; a pair whose check did not finish now keeps the
/// session's outcome, which the same node gave it; every other pair is `later`'s, so that a
/// real change still fails the rebuild. A device loss or running out of memory in `later`
/// stands whatever the session's outcome, so that it fails the generation's opening
/// (m5b-plan 4.10, E2).
pub(crate) fn settled_by_session(
    later: &CapabilityTable,
    session: &CapabilityTable,
) -> CapabilityTable {
    let entries = later
        .entries()
        .iter()
        .map(|&(format, outcome)| {
            let settled = match (session.outcome(format.fourcc, format.modifier), outcome) {
                (_, CheckOutcome::DeviceLost | CheckOutcome::OutOfMemory) => outcome,
                (Some(CheckOutcome::Timeout), _) => CheckOutcome::Timeout,
                (Some(earlier), CheckOutcome::Timeout) => earlier,
                _ => outcome,
            };
            (format, settled)
        })
        .collect();
    CapabilityTable::new(entries)
}

/// The render and sample formats of the device, filtered by the policy: render targets of
/// the 8-bit and 10-bit RGB formats (what `DrmCompositor` intersects with the plane's), and
/// textures (the dmabuf feedback's) of the 8-bit ones and of the 10-bit, half-float and YUV
/// pairs the start-up check supports; with that check of the client formats.
#[derive(Clone, Debug, Default)]
pub(crate) struct RendererFormats {
    pub(crate) render: FormatSet,
    pub(crate) sample: FormatSet,
    client: CapabilityTable,
}

impl RendererFormats {
    /// The formats of a device with the format table `table` whose start-up check of the
    /// client formats gave `client`, filtered by `policy`.
    pub(crate) fn new(
        table: &FormatTable,
        client: CapabilityTable,
        policy: ModifierPolicy,
    ) -> Self {
        let formats = Self::from_modifiers(
            |f| table.render_modifiers(f),
            |f| table.sample_modifiers(f),
            |f, m| client.is_supported(f, m),
            policy,
        );
        Self { client, ..formats }
    }

    /// The formats of a device that samples the pairs of `sampled` (each with its memory
    /// planes) and renders nothing, whose start-up check of the client formats gave
    /// `checks`, filtered by `policy`: for the tests outside this adapter, which name no
    /// koke-gpu format type.
    #[cfg(test)]
    pub(crate) fn of_device(
        sampled: &[(Format, u32)],
        checks: &[(Format, CheckOutcome)],
        policy: ModifierPolicy,
    ) -> Self {
        let mut table = FormatTable::default();
        for &(format, planes) in sampled {
            koke_gpu::testing::add_sample(
                &mut table,
                fourcc_to_gpu(format.code),
                ModifierInfo {
                    modifier: modifier_to_gpu(format.modifier),
                    planes,
                    max_extent: (16384, 16384),
                },
            );
        }
        let client = checks
            .iter()
            .map(|&(format, outcome)| {
                let fourcc = fourcc_to_gpu(format.code);
                let client = ClientFormat {
                    fourcc,
                    modifier: modifier_to_gpu(format.modifier),
                    path: FormatTable::sample_path(fourcc),
                };
                (client, outcome)
            })
            .collect();
        Self::new(&table, CapabilityTable::new(client), policy)
    }

    /// The start-up check of the client formats these came from.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn client(&self) -> &CapabilityTable {
        &self.client
    }

    /// The client formats left out because their start-up check did not finish (J-2859).
    pub(crate) fn unchecked(&self) -> Vec<Format> {
        self.client
            .entries()
            .iter()
            .filter(|(_, outcome)| *outcome == CheckOutcome::Timeout)
            .filter_map(|(f, _)| {
                Some(Format {
                    code: fourcc_from_gpu(f.fourcc)?,
                    modifier: modifier_from_gpu(f.modifier),
                })
            })
            .collect()
    }

    /// Whether these are the formats of `other`: the same pairs to render and to sample, in
    /// whatever order, from the same start-up check. What a rebuilt device must keep (ADR-021
    /// step 3, ADR-029 decision 38): the dmabuf global, the scanout chains and the host
    /// buffers were chosen from them.
    pub(crate) fn same_as(&self, other: &RendererFormats) -> bool {
        let set = |formats: &FormatSet| formats.iter().copied().collect::<HashSet<Format>>();
        set(&self.render) == set(&other.render)
            && set(&self.sample) == set(&other.sample)
            && self.client.same_capabilities(&other.client)
    }

    /// The formats of a device that renders each format with the modifiers `render_of`
    /// lists and samples it with those `sample_of` lists, of which a 10-bit, half-float or
    /// YUV pair is sampled only if `checked` says its start-up check supports it (a YUV
    /// pair also only of the candidates' modifiers), filtered by `policy`.
    fn from_modifiers<'a>(
        render_of: impl Fn(koke_gpu::Fourcc) -> &'a [ModifierInfo],
        sample_of: impl Fn(koke_gpu::Fourcc) -> &'a [ModifierInfo],
        checked: impl Fn(koke_gpu::Fourcc, koke_gpu::Modifier) -> bool,
        policy: ModifierPolicy,
    ) -> Self {
        let render = format_set(RGB8_FORMATS.into_iter().chain(RGB10_FORMATS), render_of);
        let checked_rgb = RGB10_FORMATS.into_iter().chain(HALF_FLOAT_FORMATS);
        let yuv = format_set(YUV_FORMATS, &sample_of)
            .into_iter()
            .filter(|f| yuv_modifier_allowed(f.modifier));
        let supported = format_set(checked_rgb, &sample_of)
            .into_iter()
            .chain(yuv)
            .filter(|f| checked(fourcc_to_gpu(f.code), modifier_to_gpu(f.modifier)));
        let sample = format_set(RGB8_FORMATS, &sample_of)
            .into_iter()
            .chain(supported)
            .collect();
        Self {
            render: policy.filter(&render, FormatUse::Render),
            sample: policy.filter(&sample, FormatUse::Sample),
            client: CapabilityTable::default(),
        }
    }

    /// The format of `d`, if these formats list its format and modifier for `usage`.
    pub(crate) fn check(&self, usage: FormatUse, d: &Dmabuf) -> Result<Format, VkSmithayError> {
        let set = match usage {
            FormatUse::Render => &self.render,
            FormatUse::Sample => &self.sample,
        };
        let format = d.format();
        if set.contains(&format) {
            Ok(format)
        } else {
            Err(VkSmithayError::UnsupportedFormat {
                fourcc: format.code,
                modifier: format.modifier,
            })
        }
    }
}

/// The pairs of `codes` and the modifiers `modifiers_of` lists for each.
fn format_set<'a>(
    codes: impl IntoIterator<Item = DrmFourcc>,
    modifiers_of: impl Fn(koke_gpu::Fourcc) -> &'a [ModifierInfo],
) -> FormatSet {
    codes
        .into_iter()
        .flat_map(|code| {
            modifiers_of(fourcc_to_gpu(code))
                .iter()
                .map(move |info| Format {
                    code,
                    modifier: modifier_from_gpu(info.modifier),
                })
        })
        .collect()
}

/// The formats that memory textures can have: the 8-bit RGB formats.
pub(crate) fn mem_formats() -> impl Iterator<Item = DrmFourcc> {
    RGB8_FORMATS.into_iter()
}

/// The layout of memory pixels of format `f`, if a memory texture can have it.
pub(crate) fn shm_format(f: DrmFourcc) -> Option<ShmFormat> {
    match f {
        DrmFourcc::Argb8888 => Some(ShmFormat::Argb8888),
        DrmFourcc::Xrgb8888 => Some(ShmFormat::Xrgb8888),
        DrmFourcc::Abgr8888 => Some(ShmFormat::Abgr8888),
        DrmFourcc::Xbgr8888 => Some(ShmFormat::Xbgr8888),
        _ => None,
    }
}

/// The bytes of a tightly packed row of `width` pixels of a memory format: every memory
/// format has 4-byte pixels. `InvalidSize` for a negative width or a row past `u32::MAX`
/// bytes.
pub(crate) fn mem_row_bytes(width: i32) -> Result<u32, VkSmithayError> {
    u32::try_from(width)
        .ok()
        .and_then(|w| w.checked_mul(4))
        .ok_or(VkSmithayError::InvalidSize)
}

/// Calls `import` with `d` described for koke-gpu: its size, format, modifier and planes,
/// which borrow `d`'s fds.
pub(crate) fn with_dmabuf_desc<R>(d: &Dmabuf, import: impl FnOnce(&DmabufDesc<'_>) -> R) -> R {
    let planes: Vec<DmabufPlane<'_>> = d
        .handles()
        .zip(d.offsets())
        .zip(d.strides())
        .map(|((fd, offset), stride)| DmabufPlane { fd, offset, stride })
        .collect();
    let format = d.format();
    import(&DmabufDesc {
        width: d.width(),
        height: d.height(),
        format: fourcc_to_gpu(format.code),
        modifier: modifier_to_gpu(format.modifier),
        planes: &planes,
    })
}

/// A drm_fourcc format as koke-gpu's.
pub(crate) fn fourcc_to_gpu(f: DrmFourcc) -> koke_gpu::Fourcc {
    koke_gpu::Fourcc(f as u32)
}

/// A koke-gpu format as drm_fourcc's, if drm_fourcc knows it.
pub(crate) fn fourcc_from_gpu(f: koke_gpu::Fourcc) -> Option<DrmFourcc> {
    DrmFourcc::try_from(f.0).ok()
}

/// True for the formats whose alpha channel is ignored (the X formats koke-gpu knows).
pub(crate) fn is_opaque(f: DrmFourcc) -> bool {
    koke_gpu::FormatTable::is_opaque(fourcc_to_gpu(f))
}

/// The longest edge that every one of `modifiers` the device supports (per `supported`, the
/// device's modifiers of the format) allows, so a buffer of that edge fits whichever of them
/// an allocator picks: the smallest `max_extent` (width or height) among them, and at most
/// the smaller edge of `max_render_size` (the device's largest render target). Modifiers
/// the device does not support are ignored; 0 if none is supported.
pub(crate) fn max_edge(
    supported: &[ModifierInfo],
    modifiers: &[DrmModifier],
    max_render_size: (u32, u32),
) -> u32 {
    supported
        .iter()
        .filter(|info| modifiers.contains(&modifier_from_gpu(info.modifier)))
        .map(|info| info.max_extent.0.min(info.max_extent.1))
        .min()
        .map_or(0, |edge| edge.min(max_render_size.0).min(max_render_size.1))
}

/// A drm_fourcc modifier as koke-gpu's.
pub(crate) fn modifier_to_gpu(m: DrmModifier) -> koke_gpu::Modifier {
    koke_gpu::Modifier(u64::from(m))
}

/// A koke-gpu modifier as drm_fourcc's.
pub(crate) fn modifier_from_gpu(m: koke_gpu::Modifier) -> DrmModifier {
    DrmModifier::from(m.0)
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::Format;
    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};

    use super::*;
    use crate::drm_modifiers::{
        I915_4_TILED, I915_4_TILED_DG2_MC_CCS, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC,
    };

    const EVERY_MODIFIER: [DrmModifier; 8] = [
        DrmModifier::Linear,
        DrmModifier::Invalid,
        DrmModifier::I915_x_tiled,
        DrmModifier::I915_y_tiled,
        I915_4_TILED,
        I915_4_TILED_DG2_RC_CCS,
        I915_4_TILED_DG2_MC_CCS,
        I915_4_TILED_DG2_RC_CCS_CC,
    ];

    fn device_formats() -> FormatSet {
        [DrmFourcc::Argb8888, DrmFourcc::Xrgb8888]
            .into_iter()
            .flat_map(|code| {
                EVERY_MODIFIER
                    .into_iter()
                    .map(move |modifier| Format { code, modifier })
            })
            .collect()
    }

    fn modifiers_of(set: &FormatSet, code: DrmFourcc) -> Vec<DrmModifier> {
        set.iter()
            .filter(|f| f.code == code)
            .map(|f| f.modifier)
            .collect()
    }

    #[test]
    fn nvidia_block_linear_policy_and_yuv_filtering() {
        let ampere = DrmModifier::Unrecognized(0x0300_0000_0060_6014);
        let turing = DrmModifier::Unrecognized(0x0300_0000_0040_6014);
        let maxwell = DrmModifier::Unrecognized(0x0300_0000_000f_e014);
        let compressed = DrmModifier::Unrecognized(0x0300_0000_00e0_6014); // c=1
        let invalid = DrmModifier::Unrecognized(0x0300_0000_0060_6016); // h=6

        for m in [ampere, turing, maxwell] {
            assert!(!ModifierPolicy::Linear.allows(m, FormatUse::Sample));
            assert!(ModifierPolicy::Tiled.allows(m, FormatUse::Render));
            assert!(ModifierPolicy::Tiled.allows(m, FormatUse::Sample));
            assert!(yuv_modifier_allowed(m));
        }

        assert!(!ModifierPolicy::Tiled.allows(compressed, FormatUse::Sample));
        assert!(ModifierPolicy::Ccs.allows(compressed, FormatUse::Render));
        assert!(ModifierPolicy::Ccs.allows(compressed, FormatUse::Sample));
        assert!(!yuv_modifier_allowed(compressed));

        assert!(!ModifierPolicy::CcsCc.allows(invalid, FormatUse::Sample));
        assert!(!yuv_modifier_allowed(invalid));
    }

    #[test]
    fn modifier_policy_stages_exclude_mc_ccs() {
        use DrmModifier::{I915_x_tiled, Linear};
        let expected = [
            (ModifierPolicy::Linear, vec![Linear], vec![Linear]),
            (
                ModifierPolicy::Tiled,
                vec![Linear, I915_4_TILED],
                vec![Linear, I915_x_tiled, I915_4_TILED],
            ),
            (
                ModifierPolicy::Ccs,
                vec![Linear, I915_4_TILED, I915_4_TILED_DG2_RC_CCS],
                vec![Linear, I915_x_tiled, I915_4_TILED, I915_4_TILED_DG2_RC_CCS],
            ),
            (
                ModifierPolicy::CcsCc,
                vec![
                    Linear,
                    I915_4_TILED,
                    I915_4_TILED_DG2_RC_CCS,
                    I915_4_TILED_DG2_RC_CCS_CC,
                ],
                vec![
                    Linear,
                    I915_x_tiled,
                    I915_4_TILED,
                    I915_4_TILED_DG2_RC_CCS,
                    I915_4_TILED_DG2_RC_CCS_CC,
                ],
            ),
        ];
        let formats = device_formats();

        for (policy, render, sample) in expected {
            for code in [DrmFourcc::Argb8888, DrmFourcc::Xrgb8888] {
                let rendered = policy.filter(&formats, FormatUse::Render);
                let sampled = policy.filter(&formats, FormatUse::Sample);

                assert_eq!(modifiers_of(&rendered, code), render, "{policy:?} {code}");
                assert_eq!(modifiers_of(&sampled, code), sample, "{policy:?} {code}");
            }
        }
    }

    #[test]
    fn policy_never_adds_pairs_the_device_lacks() {
        let formats: FormatSet = [Format {
            code: DrmFourcc::Xrgb8888,
            modifier: DrmModifier::Linear,
        }]
        .into_iter()
        .collect();

        let sampled = ModifierPolicy::CcsCc.filter(&formats, FormatUse::Sample);

        assert_eq!(
            sampled.iter().copied().collect::<Vec<_>>(),
            [Format {
                code: DrmFourcc::Xrgb8888,
                modifier: DrmModifier::Linear,
            }]
        );
    }

    #[test]
    fn format_set_lists_the_rgb_formats_with_their_modifiers() {
        let linear = [koke_gpu::ModifierInfo {
            modifier: koke_gpu::Modifier::LINEAR,
            planes: 1,
            max_extent: (16384, 16384),
        }];
        let tiled = [
            koke_gpu::ModifierInfo {
                modifier: modifier_to_gpu(I915_4_TILED),
                ..linear[0]
            },
            linear[0],
        ];

        let set = format_set(RGB8_FORMATS, |f| match f {
            koke_gpu::Fourcc::XRGB8888 => &tiled[..],
            koke_gpu::Fourcc::ABGR8888 => &linear[..],
            _ => &[],
        });

        assert_eq!(
            modifiers_of(&set, DrmFourcc::Xrgb8888),
            [I915_4_TILED, DrmModifier::Linear]
        );
        assert_eq!(
            modifiers_of(&set, DrmFourcc::Abgr8888),
            [DrmModifier::Linear]
        );
        assert_eq!(set.iter().count(), 3, "{set:?}");
    }

    const TEN_BIT: [DrmFourcc; 4] = [
        DrmFourcc::Argb2101010,
        DrmFourcc::Xrgb2101010,
        DrmFourcc::Abgr2101010,
        DrmFourcc::Xbgr2101010,
    ];

    /// The formats of a device that renders and samples every format with LINEAR and whose
    /// start-up check gives `checked`.
    fn every_format_linear_checked(
        checked: impl Fn(koke_gpu::Fourcc, koke_gpu::Modifier) -> bool,
    ) -> RendererFormats {
        let linear = [koke_gpu::ModifierInfo {
            modifier: koke_gpu::Modifier::LINEAR,
            planes: 1,
            max_extent: (16384, 16384),
        }];
        RendererFormats::from_modifiers(|_| &linear, |_| &linear, checked, ModifierPolicy::CcsCc)
    }

    /// The formats of a device that renders and samples every format with LINEAR, whose
    /// start-up check supports nothing.
    fn every_format_linear() -> RendererFormats {
        every_format_linear_checked(|_, _| false)
    }

    fn codes(set: &FormatSet) -> Vec<DrmFourcc> {
        set.iter().map(|f| f.code).collect()
    }

    /// M1b: the 10-bit formats are render targets (the HDR scanout, for `DrmCompositor`'s
    /// format intersection), after the 8-bit ones.
    #[test]
    fn render_formats_add_the_10_bit_formats() {
        let formats = every_format_linear();

        assert_eq!(
            codes(&formats.render),
            [
                DrmFourcc::Argb8888,
                DrmFourcc::Xrgb8888,
                DrmFourcc::Abgr8888,
                DrmFourcc::Xbgr8888,
                DrmFourcc::Argb2101010,
                DrmFourcc::Xrgb2101010,
                DrmFourcc::Abgr2101010,
                DrmFourcc::Xbgr2101010,
            ]
        );
    }

    /// M1b: without a start-up check that supports them, kokeWM offers clients no 10-bit
    /// buffer (dmabuf feedback), even where the device samples 10-bit; wl_shm never does
    /// (m5b-plan 3 の 26).
    #[test]
    fn sample_and_memory_formats_have_no_unchecked_10_bit() {
        let formats = every_format_linear();

        assert_eq!(
            codes(&formats.sample),
            [
                DrmFourcc::Argb8888,
                DrmFourcc::Xrgb8888,
                DrmFourcc::Abgr8888,
                DrmFourcc::Xbgr8888,
            ]
        );
        assert!(
            mem_formats().all(|f| !TEN_BIT.contains(&f)),
            "{:?}",
            mem_formats().collect::<Vec<_>>()
        );
        assert!(TEN_BIT.into_iter().all(|f| shm_format(f).is_none()));
    }

    /// D0: the 10-bit pairs the start-up check supports are sampled (the dmabuf feedback),
    /// after the 8-bit ones; a pair whose check failed is not (L2: a device whose check of
    /// XRGB2101010 fails).
    #[test]
    fn sample_formats_add_the_checked_10_bit_pairs() {
        let all = every_format_linear_checked(|_, _| true);
        assert_eq!(
            codes(&all.sample)[..8],
            [
                DrmFourcc::Argb8888,
                DrmFourcc::Xrgb8888,
                DrmFourcc::Abgr8888,
                DrmFourcc::Xbgr8888,
                DrmFourcc::Argb2101010,
                DrmFourcc::Xrgb2101010,
                DrmFourcc::Abgr2101010,
                DrmFourcc::Xbgr2101010,
            ]
        );
        let failed = every_format_linear_checked(|f, _| f != koke_gpu::Fourcc::XRGB2101010);
        assert!(!codes(&failed.sample).contains(&DrmFourcc::Xrgb2101010));
        assert!(codes(&failed.sample).contains(&DrmFourcc::Argb2101010));
        assert_eq!(
            codes(&failed.render),
            codes(&all.render),
            "render targets are unchecked"
        );
    }

    const HALF_FLOAT: [DrmFourcc; 2] = [DrmFourcc::Abgr16161616f, DrmFourcc::Xbgr16161616f];

    /// CP-M5b-2 I1-4 (J-2560, ADR-029 decision 30): the 8-bit pairs are sampled whatever the
    /// start-up check says, every modifier the device samples them with; only the 10-bit and
    /// half-float pairs follow it. A check that supports nothing leaves exactly the 8-bit
    /// pairs.
    #[test]
    fn the_8_bit_pairs_are_sampled_whatever_the_check_says() {
        let rgb8 = |formats: &RendererFormats| -> HashSet<Format> {
            formats
                .sample
                .iter()
                .filter(|f| RGB8_FORMATS.contains(&f.code))
                .copied()
                .collect()
        };
        let none = every_format_linear_checked(|_, _| false);
        let all = every_format_linear_checked(|_, _| true);
        assert_eq!(rgb8(&none), rgb8(&all));
        assert_eq!(rgb8(&none).len(), RGB8_FORMATS.len());
        assert_eq!(none.sample.iter().count(), RGB8_FORMATS.len());
        assert!(
            none.sample
                .iter()
                .all(|f| !TEN_BIT.contains(&f.code) && !HALF_FLOAT.contains(&f.code))
        );
        assert!(codes(&all.sample).contains(&DrmFourcc::Xrgb2101010));
    }

    /// D4: the half-float pairs the start-up check supports are sampled (dmabuf feedback),
    /// after the 10-bit ones; a pair whose check failed is not, they are never render
    /// targets, and wl_shm and memory textures do not have them (m5b-plan 2.3 cuts FP16
    /// shm first).
    #[test]
    fn sample_formats_add_the_checked_half_float_pairs() {
        let all = every_format_linear_checked(|_, _| true);
        assert_eq!(
            codes(&all.sample)[8..10],
            [DrmFourcc::Abgr16161616f, DrmFourcc::Xbgr16161616f]
        );
        assert!(
            codes(&all.render).iter().all(|f| !HALF_FLOAT.contains(f)),
            "{:?}",
            codes(&all.render)
        );
        let abgr = fourcc_to_gpu(DrmFourcc::Abgr16161616f);
        let failed = every_format_linear_checked(|f, _| f != abgr);
        assert!(!codes(&failed.sample).contains(&DrmFourcc::Abgr16161616f));
        assert!(codes(&failed.sample).contains(&DrmFourcc::Xbgr16161616f));
        assert!(
            codes(&every_format_linear().sample)
                .iter()
                .all(|f| !HALF_FLOAT.contains(f)),
            "unchecked"
        );
        assert!(mem_formats().all(|f| !HALF_FLOAT.contains(&f)));
        assert!(HALF_FLOAT.into_iter().all(|f| shm_format(f).is_none()));
    }

    const YUV: [DrmFourcc; 2] = [DrmFourcc::Nv12, DrmFourcc::P010];

    /// W4 (CP-M5b-1 (d), J-2534, ADR-029 decision 30): the YUV pairs of LINEAR, X_TILED and
    /// 4_TILED that the start-up check supports are sampled (the dmabuf feedback), after the
    /// half-float ones, as the policy allows them for sampling; a pair whose check did not
    /// pass is not, nor one of another modifier (RC_CCS, MC_CCS, Y_TILED) whatever the
    /// check says. They are never render targets, and memory textures do not have them.
    #[test]
    fn sample_formats_add_the_checked_yuv_pairs() {
        let every: Vec<ModifierInfo> = EVERY_MODIFIER
            .into_iter()
            .filter(|&m| m != DrmModifier::Invalid)
            .map(|m| ModifierInfo {
                modifier: modifier_to_gpu(m),
                planes: 2,
                max_extent: (16384, 16384),
            })
            .collect();
        let formats = |checked: &dyn Fn(koke_gpu::Fourcc, koke_gpu::Modifier) -> bool, policy| {
            RendererFormats::from_modifiers(|_| &every, |_| &every, checked, policy)
        };
        let yuv = |formats: &RendererFormats| -> Vec<(DrmFourcc, DrmModifier)> {
            formats
                .sample
                .iter()
                .filter(|f| YUV.contains(&f.code))
                .map(|f| (f.code, f.modifier))
                .collect()
        };
        use DrmModifier::{I915_x_tiled, Linear};

        let all = formats(&|_, _| true, ModifierPolicy::CcsCc);
        assert_eq!(
            yuv(&all),
            [
                (DrmFourcc::Nv12, Linear),
                (DrmFourcc::Nv12, I915_x_tiled),
                (DrmFourcc::Nv12, I915_4_TILED),
                (DrmFourcc::P010, Linear),
                (DrmFourcc::P010, I915_x_tiled),
                (DrmFourcc::P010, I915_4_TILED),
            ]
        );
        let sampled = codes(&all.sample);
        let last_half_float = sampled.iter().rposition(|f| HALF_FLOAT.contains(f));
        let first_yuv = sampled.iter().position(|f| YUV.contains(f));
        assert!(last_half_float < first_yuv, "{sampled:?}");
        assert!(
            codes(&all.render).iter().all(|f| !YUV.contains(f)),
            "{:?}",
            codes(&all.render)
        );

        let tile4 = modifier_to_gpu(I915_4_TILED);
        let failed = formats(
            &|f, m| !(f == koke_gpu::Fourcc::NV12 && m == tile4),
            ModifierPolicy::CcsCc,
        );
        assert!(!yuv(&failed).contains(&(DrmFourcc::Nv12, I915_4_TILED)));
        assert!(yuv(&failed).contains(&(DrmFourcc::P010, I915_4_TILED)));
        assert_eq!(yuv(&failed).len(), 5);

        assert_eq!(
            yuv(&formats(&|_, _| true, ModifierPolicy::Linear)),
            [(DrmFourcc::Nv12, Linear), (DrmFourcc::P010, Linear)]
        );
        assert_eq!(yuv(&formats(&|_, _| false, ModifierPolicy::CcsCc)), []);
        assert!(mem_formats().all(|f| !YUV.contains(&f)));
        assert!(YUV.into_iter().all(|f| shm_format(f).is_none()));
    }

    /// W4: the formats a device's start-up check gives (`RendererFormats::new`): the YUV
    /// pairs it supports are sampled, with their modifiers; one it read back wrong or left
    /// unchecked is not.
    #[test]
    fn renderer_formats_sample_the_yuv_pairs_the_check_supports() {
        let mut table = FormatTable::default();
        let info = |m: DrmModifier| koke_gpu::ModifierInfo {
            modifier: modifier_to_gpu(m),
            planes: 2,
            max_extent: (16384, 16384),
        };
        for code in [koke_gpu::Fourcc::NV12, koke_gpu::Fourcc::P010] {
            for m in [DrmModifier::Linear, DrmModifier::I915_x_tiled, I915_4_TILED] {
                koke_gpu::testing::add_sample(&mut table, code, info(m));
            }
        }
        let tile4 = modifier_to_gpu(I915_4_TILED);
        let x_tiled = modifier_to_gpu(DrmModifier::I915_x_tiled);
        let client = checked(&[
            (
                koke_gpu::Fourcc::NV12,
                koke_gpu::Modifier::LINEAR,
                CheckOutcome::Supported,
            ),
            (koke_gpu::Fourcc::NV12, x_tiled, CheckOutcome::InvalidResult),
            (koke_gpu::Fourcc::NV12, tile4, CheckOutcome::Supported),
            (
                koke_gpu::Fourcc::P010,
                koke_gpu::Modifier::LINEAR,
                CheckOutcome::Timeout,
            ),
            (koke_gpu::Fourcc::P010, x_tiled, CheckOutcome::Unsupported),
            (koke_gpu::Fourcc::P010, tile4, CheckOutcome::Supported),
        ]);
        let formats = RendererFormats::new(&table, client, ModifierPolicy::Tiled);
        assert_eq!(
            modifiers_of(&formats.sample, DrmFourcc::Nv12),
            [DrmModifier::Linear, I915_4_TILED]
        );
        assert_eq!(
            modifiers_of(&formats.sample, DrmFourcc::P010),
            [I915_4_TILED]
        );
    }

    fn checked(
        entries: &[(koke_gpu::Fourcc, koke_gpu::Modifier, CheckOutcome)],
    ) -> CapabilityTable {
        CapabilityTable::new(
            entries
                .iter()
                .map(|&(fourcc, modifier, outcome)| {
                    let path = koke_gpu::FormatTable::sample_path(fourcc);
                    (
                        ClientFormat {
                            fourcc,
                            modifier,
                            path,
                        },
                        outcome,
                    )
                })
                .collect(),
        )
    }

    /// A device whose start-up check leaves a pair out samples the others of the table.
    #[test]
    fn renderer_formats_sample_what_the_check_supports() {
        let mut table = FormatTable::default();
        let info = |m: koke_gpu::Modifier| koke_gpu::ModifierInfo {
            modifier: m,
            planes: 1,
            max_extent: (16384, 16384),
        };
        let tile4 = modifier_to_gpu(I915_4_TILED);
        for code in [DrmFourcc::Argb2101010, DrmFourcc::Argb8888] {
            for m in [koke_gpu::Modifier::LINEAR, tile4] {
                koke_gpu::testing::add_sample(&mut table, fourcc_to_gpu(code), info(m));
            }
        }
        let client = checked(&[
            (
                koke_gpu::Fourcc::ARGB2101010,
                koke_gpu::Modifier::LINEAR,
                CheckOutcome::Supported,
            ),
            (
                koke_gpu::Fourcc::ARGB2101010,
                tile4,
                CheckOutcome::InvalidResult,
            ),
        ]);
        let formats = RendererFormats::new(&table, client, ModifierPolicy::Tiled);
        assert_eq!(
            modifiers_of(&formats.sample, DrmFourcc::Argb2101010),
            [DrmModifier::Linear]
        );
        assert_eq!(
            modifiers_of(&formats.sample, DrmFourcc::Argb8888),
            [DrmModifier::Linear, I915_4_TILED]
        );
    }

    /// The candidates are the 10-bit and half-float pairs and the YUV ones of LINEAR, X_TILED
    /// and 4_TILED that the device samples and the policy allows for sampling.
    #[test]
    fn client_format_candidates_follow_the_table_and_the_policy() {
        let mut table = FormatTable::default();
        let info = |m: DrmModifier, planes| koke_gpu::ModifierInfo {
            modifier: modifier_to_gpu(m),
            planes,
            max_extent: (16384, 16384),
        };
        for m in [DrmModifier::Linear, I915_4_TILED, I915_4_TILED_DG2_RC_CCS] {
            koke_gpu::testing::add_sample(&mut table, koke_gpu::Fourcc::XRGB2101010, info(m, 1));
        }
        for m in [
            DrmModifier::Linear,
            DrmModifier::I915_x_tiled,
            I915_4_TILED,
            I915_4_TILED_DG2_MC_CCS,
        ] {
            koke_gpu::testing::add_sample(&mut table, koke_gpu::Fourcc::NV12, info(m, 2));
        }
        koke_gpu::testing::add_sample(
            &mut table,
            koke_gpu::Fourcc::ARGB8888,
            info(DrmModifier::Linear, 1),
        );
        for m in [DrmModifier::Linear, I915_4_TILED_DG2_RC_CCS_CC] {
            koke_gpu::testing::add_sample(
                &mut table,
                fourcc_to_gpu(DrmFourcc::Xbgr16161616f),
                info(m, 1),
            );
        }
        let pairs = |policy| -> Vec<(DrmFourcc, DrmModifier)> {
            client_format_candidates(&table, policy)
                .into_iter()
                .map(|(f, m)| {
                    (
                        fourcc_from_gpu(f).expect("a DRM format"),
                        modifier_from_gpu(m),
                    )
                })
                .collect()
        };
        assert_eq!(
            pairs(ModifierPolicy::CcsCc),
            [
                (DrmFourcc::Xrgb2101010, DrmModifier::Linear),
                (DrmFourcc::Xrgb2101010, I915_4_TILED),
                (DrmFourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS),
                (DrmFourcc::Xbgr16161616f, DrmModifier::Linear),
                (DrmFourcc::Xbgr16161616f, I915_4_TILED_DG2_RC_CCS_CC),
                (DrmFourcc::Nv12, DrmModifier::Linear),
                (DrmFourcc::Nv12, DrmModifier::I915_x_tiled),
                (DrmFourcc::Nv12, I915_4_TILED),
            ]
        );
        assert_eq!(
            pairs(ModifierPolicy::Linear),
            [
                (DrmFourcc::Xrgb2101010, DrmModifier::Linear),
                (DrmFourcc::Xbgr16161616f, DrmModifier::Linear),
                (DrmFourcc::Nv12, DrmModifier::Linear),
            ]
        );
    }

    /// ADR-029 decision 30 (J-2859): unsupported and invalid pairs are left out, and so is a
    /// pair whose check did not finish in time (unchecked: never a start failure, the GPU may
    /// be busy with another session); running out of memory fails the start, and a loss is
    /// the renderer's device loss.
    #[test]
    fn the_check_verdict_fails_the_start_only_on_memory_or_loss() {
        use koke_gpu::{Fourcc, Modifier};
        let left_out = client_check_verdict(&checked(&[
            (
                Fourcc::ARGB2101010,
                Modifier::LINEAR,
                CheckOutcome::Supported,
            ),
            (
                Fourcc::XRGB2101010,
                Modifier::LINEAR,
                CheckOutcome::Unsupported,
            ),
            (Fourcc::NV12, Modifier::LINEAR, CheckOutcome::InvalidResult),
        ]))
        .expect("no failure");
        assert_eq!(
            left_out
                .iter()
                .map(|(f, o)| (f.fourcc, *o))
                .collect::<Vec<_>>(),
            [
                (Fourcc::XRGB2101010, CheckOutcome::Unsupported),
                (Fourcc::NV12, CheckOutcome::InvalidResult),
            ]
        );
        let unchecked = client_check_verdict(&checked(&[
            (Fourcc::XRGB2101010, Modifier::LINEAR, CheckOutcome::Timeout),
            (Fourcc::P010, Modifier::LINEAR, CheckOutcome::Timeout),
        ]))
        .expect("a timeout is no failure");
        assert_eq!(
            unchecked
                .iter()
                .map(|(f, o)| (f.fourcc, *o))
                .collect::<Vec<_>>(),
            [
                (Fourcc::XRGB2101010, CheckOutcome::Timeout),
                (Fourcc::P010, CheckOutcome::Timeout),
            ]
        );
        let failed = client_check_verdict(&checked(&[(
            Fourcc::P010,
            Modifier::LINEAR,
            CheckOutcome::OutOfMemory,
        )]));
        assert!(
            matches!(
                failed,
                Err(VkSmithayError::ClientFormatCheck {
                    fourcc: Fourcc::P010,
                    outcome: CheckOutcome::OutOfMemory,
                    ..
                })
            ),
            "{failed:?}"
        );
        let lost = client_check_verdict(&checked(&[(
            Fourcc::P010,
            Modifier::LINEAR,
            CheckOutcome::DeviceLost,
        )]));
        assert!(
            matches!(
                lost,
                Err(VkSmithayError::Render(koke_render::RenderError::Gpu(
                    koke_gpu::GpuError::DeviceLost
                )))
            ),
            "{lost:?}"
        );
    }

    /// J-2859, ADR-029 decision 38: a later generation's check is settled by the session's
    /// (the first generation's, which the dmabuf global was made from): a pair whose check
    /// did not finish now keeps the session's outcome, a pair the session left unchecked
    /// stays unchecked whatever the later check says, and every other pair is the later
    /// check's (a real change still fails the rebuild). A timeout of a later check alone
    /// never changes what is advertised.
    #[test]
    fn a_later_check_is_settled_by_the_sessions() {
        use koke_gpu::{Fourcc, Modifier};
        let tile4 = modifier_to_gpu(I915_4_TILED);
        let session = checked(&[
            (
                Fourcc::ARGB2101010,
                Modifier::LINEAR,
                CheckOutcome::Supported,
            ),
            (Fourcc::XRGB2101010, Modifier::LINEAR, CheckOutcome::Timeout),
            (
                Fourcc::ABGR2101010,
                Modifier::LINEAR,
                CheckOutcome::Unsupported,
            ),
            (Fourcc::NV12, Modifier::LINEAR, CheckOutcome::Supported),
            (Fourcc::NV12, tile4, CheckOutcome::Timeout),
        ]);
        let later = checked(&[
            (Fourcc::ARGB2101010, Modifier::LINEAR, CheckOutcome::Timeout),
            (
                Fourcc::XRGB2101010,
                Modifier::LINEAR,
                CheckOutcome::Supported,
            ),
            (Fourcc::ABGR2101010, Modifier::LINEAR, CheckOutcome::Timeout),
            (Fourcc::NV12, Modifier::LINEAR, CheckOutcome::InvalidResult),
            (Fourcc::NV12, tile4, CheckOutcome::Timeout),
        ]);
        let settled = settled_by_session(&later, &session);
        let outcome = |f, m| settled.outcome(f, m);
        assert_eq!(
            outcome(Fourcc::ARGB2101010, Modifier::LINEAR),
            Some(CheckOutcome::Supported),
            "the session's outcome of a check that did not finish now"
        );
        assert_eq!(
            outcome(Fourcc::XRGB2101010, Modifier::LINEAR),
            Some(CheckOutcome::Timeout),
            "unchecked in the session: not advertised by a later generation either"
        );
        assert_eq!(
            outcome(Fourcc::ABGR2101010, Modifier::LINEAR),
            Some(CheckOutcome::Unsupported)
        );
        assert_eq!(
            outcome(Fourcc::NV12, Modifier::LINEAR),
            Some(CheckOutcome::InvalidResult),
            "a real change is the later check's"
        );
        assert_eq!(outcome(Fourcc::NV12, tile4), Some(CheckOutcome::Timeout));
        assert_eq!(settled.entries().len(), later.entries().len());

        let only_timeouts = checked(&[
            (Fourcc::ARGB2101010, Modifier::LINEAR, CheckOutcome::Timeout),
            (Fourcc::XRGB2101010, Modifier::LINEAR, CheckOutcome::Timeout),
            (Fourcc::ABGR2101010, Modifier::LINEAR, CheckOutcome::Timeout),
            (Fourcc::NV12, Modifier::LINEAR, CheckOutcome::Timeout),
            (Fourcc::NV12, tile4, CheckOutcome::Supported),
        ]);
        assert!(
            settled_by_session(&only_timeouts, &session).same_capabilities(&session),
            "a busy GPU at a rebuild keeps the session's table"
        );
    }

    /// m5b-plan E2 (4.10: a loss in the recovery's check is a loss, not `FormatsChanged`
    /// nor an unchecked pair): a later check's device loss and running out of memory stand
    /// whatever the session's outcome of the pair, its `Timeout` too, so that the opening
    /// of that generation fails ([`client_check_verdict`]).
    #[test]
    fn a_loss_or_no_memory_in_a_later_check_is_never_settled_away() {
        use koke_gpu::{Fourcc, Modifier};
        let session = checked(&[
            (Fourcc::NV12, Modifier::LINEAR, CheckOutcome::Timeout),
            (Fourcc::P010, Modifier::LINEAR, CheckOutcome::Timeout),
        ]);
        let later = checked(&[
            (Fourcc::NV12, Modifier::LINEAR, CheckOutcome::DeviceLost),
            (Fourcc::P010, Modifier::LINEAR, CheckOutcome::OutOfMemory),
        ]);

        let settled = settled_by_session(&later, &session);

        assert_eq!(
            settled.outcome(Fourcc::NV12, Modifier::LINEAR),
            Some(CheckOutcome::DeviceLost)
        );
        assert_eq!(
            settled.outcome(Fourcc::P010, Modifier::LINEAR),
            Some(CheckOutcome::OutOfMemory)
        );
        assert!(client_check_verdict(&settled).is_err());
    }

    #[test]
    fn memory_formats_are_the_shm_layouts() {
        let layouts: Vec<_> = mem_formats().map(shm_format).collect();
        assert_eq!(
            layouts,
            [
                Some(koke_render::ShmFormat::Argb8888),
                Some(koke_render::ShmFormat::Xrgb8888),
                Some(koke_render::ShmFormat::Abgr8888),
                Some(koke_render::ShmFormat::Xbgr8888),
            ]
        );
        assert_eq!(shm_format(DrmFourcc::Abgr16161616f), None);
    }

    #[test]
    fn dmabuf_desc_borrows_the_planes() {
        use smithay::backend::allocator::Allocator;
        use std::os::fd::AsRawFd;

        let d = crate::testkit::memfd::MemfdAllocator::new()
            .create_buffer(6, 4, DrmFourcc::Xbgr8888, &[DrmModifier::Linear])
            .expect("a memfd dmabuf");

        let (size, format, modifier, planes) = with_dmabuf_desc(&d, |desc| {
            (
                (desc.width, desc.height),
                desc.format,
                desc.modifier,
                desc.planes
                    .iter()
                    .map(|p| (p.fd.as_raw_fd(), p.offset, p.stride))
                    .collect::<Vec<_>>(),
            )
        });

        assert_eq!(size, (6, 4));
        assert_eq!(format, koke_gpu::Fourcc::XBGR8888);
        assert_eq!(modifier, koke_gpu::Modifier::LINEAR);
        let expected: Vec<_> = d
            .handles()
            .zip(d.offsets())
            .zip(d.strides())
            .map(|((fd, offset), stride)| (fd.as_raw_fd(), offset, stride))
            .collect();
        assert_eq!(planes, expected);
        assert_eq!(planes.len(), 1);
    }

    /// ADR-021 step 3 and ADR-029 decision 38 (`Runtime::keeps_formats`): a rebuilt device
    /// keeps the formats when it renders and samples the same pairs, in whatever order, and
    /// its start-up check gave the same table; a change of any one of the three is not kept.
    #[test]
    fn formats_are_kept_with_the_same_pairs_and_check_alone() {
        let pair = |code, modifier| Format { code, modifier };
        let xrgb = pair(DrmFourcc::Xrgb8888, DrmModifier::Linear);
        let xrgb_tiled = pair(DrmFourcc::Xrgb8888, I915_4_TILED);
        let argb10 = pair(DrmFourcc::Argb2101010, DrmModifier::Linear);
        let check = |outcome| {
            checked(&[
                (
                    koke_gpu::Fourcc::ARGB2101010,
                    koke_gpu::Modifier::LINEAR,
                    CheckOutcome::Supported,
                ),
                (koke_gpu::Fourcc::NV12, koke_gpu::Modifier::LINEAR, outcome),
            ])
        };
        let formats =
            |render: &[Format], sample: &[Format], client: CapabilityTable| RendererFormats {
                render: render.iter().copied().collect(),
                sample: sample.iter().copied().collect(),
                client,
            };
        let current = formats(
            &[xrgb, argb10],
            &[xrgb, xrgb_tiled, argb10],
            check(CheckOutcome::Supported),
        );
        let reordered = RendererFormats {
            client: CapabilityTable::new(current.client.entries().iter().rev().copied().collect()),
            ..formats(
                &[argb10, xrgb],
                &[argb10, xrgb_tiled, xrgb],
                CapabilityTable::default(),
            )
        };
        assert!(reordered.same_as(&current));
        assert!(current.same_as(&current.clone()));

        let changed = [
            formats(
                &[xrgb],
                &[xrgb, xrgb_tiled, argb10],
                check(CheckOutcome::Supported),
            ),
            formats(
                &[xrgb, argb10],
                &[xrgb, argb10],
                check(CheckOutcome::Supported),
            ),
            formats(
                &[xrgb, argb10],
                &[xrgb, xrgb_tiled, argb10],
                check(CheckOutcome::InvalidResult),
            ),
            formats(
                &[xrgb, argb10],
                &[xrgb, xrgb_tiled, argb10],
                CapabilityTable::default(),
            ),
        ];
        for new in &changed {
            assert!(!new.same_as(&current), "{new:?}");
            assert!(!current.same_as(new), "{new:?}");
        }
    }

    #[test]
    fn check_accepts_only_the_pairs_listed_for_the_use() {
        use smithay::backend::allocator::Allocator;

        let d = crate::testkit::memfd::MemfdAllocator::new()
            .create_buffer(6, 4, DrmFourcc::Xrgb8888, &[DrmModifier::Linear])
            .expect("a memfd dmabuf");
        let linear_xrgb = Format {
            code: DrmFourcc::Xrgb8888,
            modifier: DrmModifier::Linear,
        };
        let formats = RendererFormats {
            render: [linear_xrgb].into_iter().collect(),
            sample: FormatSet::default(),
            client: CapabilityTable::default(),
        };

        assert_eq!(formats.check(FormatUse::Render, &d).ok(), Some(linear_xrgb));
        assert!(matches!(
            formats.check(FormatUse::Sample, &d),
            Err(VkSmithayError::UnsupportedFormat {
                fourcc: DrmFourcc::Xrgb8888,
                modifier: DrmModifier::Linear,
            })
        ));
    }

    #[test]
    fn memory_rows_hold_four_bytes_per_pixel() {
        assert_eq!(mem_row_bytes(0).ok(), Some(0));
        assert_eq!(mem_row_bytes(64).ok(), Some(256));
    }

    /// B2-05: a row that does not fit a u32 is an error, not an overflow (a panic where
    /// overflow checks are on, a wrapped stride elsewhere); so is a negative width.
    #[test]
    fn memory_rows_too_wide_for_u32_are_an_error() {
        for width in [1 << 30, i32::MAX, -1] {
            assert!(
                matches!(mem_row_bytes(width), Err(VkSmithayError::InvalidSize)),
                "{width}"
            );
        }
        let widest = i32::try_from(u32::MAX / 4).expect("a width");
        assert_eq!(mem_row_bytes(widest).ok(), Some(u32::MAX - 3));
    }

    #[test]
    fn x_formats_are_opaque() {
        assert!(is_opaque(DrmFourcc::Xrgb8888));
        assert!(is_opaque(DrmFourcc::Xbgr8888));
        assert!(!is_opaque(DrmFourcc::Argb8888));
        assert!(!is_opaque(DrmFourcc::Abgr8888));
    }

    #[test]
    fn max_edge_is_the_smallest_extent_of_the_listed_modifiers() {
        let info = |modifier: DrmModifier, max_extent| ModifierInfo {
            modifier: modifier_to_gpu(modifier),
            planes: 1,
            max_extent,
        };
        let supported = [
            info(DrmModifier::Linear, (16384, 8192)),
            info(I915_4_TILED, (16384, 16384)),
            info(I915_4_TILED_DG2_RC_CCS, (4096, 16384)),
        ];

        let unbounded = (u32::MAX, u32::MAX);

        assert_eq!(max_edge(&supported, &[I915_4_TILED], unbounded), 16384);
        assert_eq!(
            max_edge(&supported, &[DrmModifier::Linear], unbounded),
            8192
        );
        assert_eq!(
            max_edge(
                &supported,
                &[I915_4_TILED, I915_4_TILED_DG2_RC_CCS],
                unbounded
            ),
            4096
        );
        assert_eq!(
            max_edge(
                &supported,
                &[I915_4_TILED, I915_4_TILED_DG2_MC_CCS],
                unbounded
            ),
            16384,
            "unsupported modifiers are ignored"
        );
        assert_eq!(
            max_edge(&supported, &[I915_4_TILED_DG2_MC_CCS], unbounded),
            0
        );
        assert_eq!(max_edge(&supported, &[], unbounded), 0);
        assert_eq!(max_edge(&[], &[DrmModifier::Linear], unbounded), 0);
    }

    /// GPU-6: the device's largest render target bounds the edge too.
    #[test]
    fn max_edge_is_bounded_by_the_largest_render_target() {
        let supported = [koke_gpu::ModifierInfo {
            modifier: koke_gpu::Modifier::LINEAR,
            planes: 1,
            max_extent: (16384, 16384),
        }];

        assert_eq!(
            max_edge(&supported, &[DrmModifier::Linear], (8192, 16384)),
            8192
        );
        assert_eq!(
            max_edge(&supported, &[DrmModifier::Linear], (16384, 4096)),
            4096
        );
        assert_eq!(
            max_edge(&supported, &[I915_4_TILED], (8192, 8192)),
            0,
            "still 0 when no modifier is supported"
        );
    }

    #[test]
    fn format_conversion_round_trips() {
        for code in [
            DrmFourcc::Argb8888,
            DrmFourcc::Xrgb8888,
            DrmFourcc::Abgr8888,
            DrmFourcc::Xbgr8888,
            DrmFourcc::Argb2101010,
            DrmFourcc::Xrgb2101010,
            DrmFourcc::Abgr2101010,
            DrmFourcc::Xbgr2101010,
            DrmFourcc::Abgr16161616f,
        ] {
            let gpu = fourcc_to_gpu(code);
            assert_eq!(gpu.0, code as u32, "{code}");
            assert_eq!(fourcc_from_gpu(gpu), Some(code), "{code}");
        }
        assert_eq!(
            fourcc_to_gpu(DrmFourcc::Argb8888),
            koke_gpu::Fourcc::ARGB8888
        );
        assert_eq!(
            fourcc_to_gpu(DrmFourcc::Xrgb8888),
            koke_gpu::Fourcc::XRGB8888
        );
        assert_eq!(
            fourcc_to_gpu(DrmFourcc::Abgr8888),
            koke_gpu::Fourcc::ABGR8888
        );
        assert_eq!(
            fourcc_to_gpu(DrmFourcc::Xbgr8888),
            koke_gpu::Fourcc::XBGR8888
        );
        assert_eq!(fourcc_from_gpu(koke_gpu::Fourcc(0)), None);

        for modifier in EVERY_MODIFIER {
            let gpu = modifier_to_gpu(modifier);
            assert_eq!(gpu.0, u64::from(modifier), "{modifier:?}");
            assert_eq!(modifier_from_gpu(gpu), modifier, "{modifier:?}");
        }
        assert_eq!(
            modifier_to_gpu(DrmModifier::Linear),
            koke_gpu::Modifier::LINEAR
        );
        assert_eq!(
            modifier_to_gpu(DrmModifier::Invalid),
            koke_gpu::Modifier::INVALID
        );
        assert_eq!(
            modifier_from_gpu(koke_gpu::Modifier(0x0100_0000_0000_000a)),
            I915_4_TILED_DG2_RC_CCS
        );
    }
}
