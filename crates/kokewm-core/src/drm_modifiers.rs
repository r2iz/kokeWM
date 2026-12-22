// SPDX-License-Identifier: GPL-3.0-or-later
//! Names for the Intel DG2 DRM modifiers that drm-fourcc 2.2.0 does not know
//! (it names Intel modifiers up to X_TILED only). Values from libdrm `drm_fourcc.h`.

use std::borrow::Cow;

use smithay::backend::allocator::Modifier;

/// `DRM_FORMAT_MOD_VENDOR_NVIDIA` from libdrm `drm_fourcc.h`.
const DRM_FORMAT_MOD_VENDOR_NVIDIA: u64 = 0x03;

/// Decoded fields of `DRM_FORMAT_MOD_NVIDIA_BLOCK_LINEAR_2D(c, s, g, k, h)` from libdrm
/// `drm_fourcc.h`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct NvidiaBlockLinear {
    /// Compression type (`0` = uncompressed, `1..=5` = compressed, `6..=7` = reserved).
    pub(crate) c: u8,
    /// Sector layout (`0` = 16Bx2 / pre-Turing, `1` = Turing+, `2..=7` = extended).
    pub(crate) s: u8,
    /// Generation / GOB kind (`0..=3`).
    pub(crate) g: u8,
    /// Page kind (`0..=0xff`).
    pub(crate) k: u8,
    /// Log2 of block height in GOBs (`0..=5`).
    pub(crate) h: u8,
}

impl NvidiaBlockLinear {
    /// True when the modifier carries NVIDIA compression metadata (`c` in `1..=5`).
    pub(crate) fn is_compressed(self) -> bool {
        self.c != 0
    }
}

/// Parses `DRM_FORMAT_MOD_NVIDIA_BLOCK_LINEAR_2D(c, s, g, k, h)` from libdrm `drm_fourcc.h`,
/// including legacy `DRM_FORMAT_MOD_NVIDIA_16BX2_BLOCK(v)` (`c=0, s=0, g=0, k=0, h=v`).
/// Rejects modifiers with wrong vendor, missing bit 4, nonzero reserved bits, `h > 5`, or
/// reserved compression values `c >= 6`.
pub(crate) fn parse_nvidia_block_linear(modifier: Modifier) -> Option<NvidiaBlockLinear> {
    let raw = u64::from(modifier);
    let vendor = raw >> 56;
    if vendor != DRM_FORMAT_MOD_VENDOR_NVIDIA {
        return None;
    }
    // Bit 4 marks block-linear 2D.
    if raw & 0x10 == 0 {
        return None;
    }
    // Bits 5..=11 and 28..=55 are reserved and must be zero.
    const RESERVED_MASK: u64 = 0x0fe0 | 0x00ff_ffff_f000_0000;
    if raw & RESERVED_MASK != 0 {
        return None;
    }
    let h = (raw & 0xf) as u8;
    let k = ((raw >> 12) & 0xff) as u8;
    let g = ((raw >> 20) & 0x3) as u8;
    let s = (((raw >> 22) & 0x1) | ((raw >> 25) & 0x6)) as u8;
    let c = ((raw >> 23) & 0x7) as u8;
    if h > 5 || c > 5 {
        return None;
    }
    Some(NvidiaBlockLinear { c, s, g, k, h })
}

/// `I915_FORMAT_MOD_4_TILED`.
pub(crate) const I915_4_TILED: Modifier = Modifier::Unrecognized(0x0100_0000_0000_0009);

/// `I915_FORMAT_MOD_4_TILED_DG2_RC_CCS`: render compression.
pub(crate) const I915_4_TILED_DG2_RC_CCS: Modifier = Modifier::Unrecognized(0x0100_0000_0000_000a);

/// `I915_FORMAT_MOD_4_TILED_DG2_MC_CCS`: media compression. kokeWM never uses it.
pub(crate) const I915_4_TILED_DG2_MC_CCS: Modifier = Modifier::Unrecognized(0x0100_0000_0000_000b);

/// `I915_FORMAT_MOD_4_TILED_DG2_RC_CCS_CC`: render compression with a clear color plane
/// (two planes).
pub(crate) const I915_4_TILED_DG2_RC_CCS_CC: Modifier =
    Modifier::Unrecognized(0x0100_0000_0000_000c);

/// `I915_FORMAT_MOD_4_TILED_MTL_MC_CCS`: Meteor Lake's media compression. kokeWM never
/// uses it.
pub(crate) const I915_4_TILED_MTL_MC_CCS: Modifier = Modifier::Unrecognized(0x0100_0000_0000_000e);

/// The libdrm name of the modifiers kokeWM may see on this GPU, for logs; `None` for any
/// other modifier.
pub(crate) fn name(modifier: Modifier) -> Option<Cow<'static, str>> {
    let names = [
        (Modifier::Linear, "LINEAR"),
        (Modifier::I915_x_tiled, "I915_X_TILED"),
        (I915_4_TILED, "I915_4_TILED"),
        (I915_4_TILED_DG2_RC_CCS, "I915_4_TILED_DG2_RC_CCS"),
        (I915_4_TILED_DG2_MC_CCS, "I915_4_TILED_DG2_MC_CCS"),
        (I915_4_TILED_DG2_RC_CCS_CC, "I915_4_TILED_DG2_RC_CCS_CC"),
        (I915_4_TILED_MTL_MC_CCS, "I915_4_TILED_MTL_MC_CCS"),
    ];
    if let Some((_, name)) = names.into_iter().find(|&(m, _)| m == modifier) {
        return Some(Cow::Borrowed(name));
    }
    let bl = parse_nvidia_block_linear(modifier)?;
    Some(Cow::Owned(format!(
        "NVIDIA_BLOCK_LINEAR_2D(c={},s={},g={},k={:#x},h={})",
        bl.c, bl.s, bl.g, bl.k, bl.h
    )))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use smithay::backend::allocator::Modifier;

    use super::*;

    const fn nv_bl(c: u64, s: u64, g: u64, k: u64, h: u64) -> Modifier {
        let param = 0x10
            | (h & 0xf)
            | ((k & 0xff) << 12)
            | ((g & 0x3) << 20)
            | ((s & 0x1) << 22)
            | ((s & 0x6) << 25)
            | ((c & 0x7) << 23);
        Modifier::Unrecognized((DRM_FORMAT_MOD_VENDOR_NVIDIA << 56) | param)
    }

    const NAMED: [(Modifier, u64); 5] = [
        (I915_4_TILED, 0x0100_0000_0000_0009),
        (I915_4_TILED_DG2_RC_CCS, 0x0100_0000_0000_000a),
        (I915_4_TILED_DG2_MC_CCS, 0x0100_0000_0000_000b),
        (I915_4_TILED_DG2_RC_CCS_CC, 0x0100_0000_0000_000c),
        (I915_4_TILED_MTL_MC_CCS, 0x0100_0000_0000_000e),
    ];

    #[test]
    fn logged_names_are_the_libdrm_names() {
        let expected = [
            (Modifier::Linear, Some("LINEAR")),
            (Modifier::I915_x_tiled, Some("I915_X_TILED")),
            (I915_4_TILED, Some("I915_4_TILED")),
            (I915_4_TILED_DG2_RC_CCS, Some("I915_4_TILED_DG2_RC_CCS")),
            (I915_4_TILED_DG2_MC_CCS, Some("I915_4_TILED_DG2_MC_CCS")),
            (
                I915_4_TILED_DG2_RC_CCS_CC,
                Some("I915_4_TILED_DG2_RC_CCS_CC"),
            ),
            (I915_4_TILED_MTL_MC_CCS, Some("I915_4_TILED_MTL_MC_CCS")),
            (Modifier::Invalid, None),
            (Modifier::Unrecognized(0x0100_0000_0000_0011), None),
        ];
        for (modifier, name) in expected {
            assert_eq!(super::name(modifier).as_deref(), name, "{modifier:?}");
        }
        assert_eq!(
            super::name(Modifier::Unrecognized(0x0300_0000_0060_6014)),
            Some(Cow::Owned(
                "NVIDIA_BLOCK_LINEAR_2D(c=0,s=1,g=2,k=0x6,h=4)".to_owned()
            ))
        );
    }

    #[test]
    fn nvidia_block_linear_decodes_all_generations_and_rejects_invalid() {
        // Ampere / Ada / Blackwell generic 16Bx2.
        for h in 0..=5u8 {
            let m = Modifier::Unrecognized(0x0300_0000_0060_6010 + u64::from(h));
            assert_eq!(
                parse_nvidia_block_linear(m),
                Some(NvidiaBlockLinear {
                    c: 0,
                    s: 1,
                    g: 2,
                    k: 0x06,
                    h,
                })
            );
            assert!(!parse_nvidia_block_linear(m).unwrap().is_compressed());
        }
        // Turing.
        assert_eq!(
            parse_nvidia_block_linear(nv_bl(0, 1, 0, 0x06, 4)),
            Some(NvidiaBlockLinear {
                c: 0,
                s: 1,
                g: 0,
                k: 0x06,
                h: 4,
            })
        );
        // Maxwell / Pascal / Volta and legacy 16BX2_BLOCK.
        assert_eq!(
            parse_nvidia_block_linear(nv_bl(0, 0, 0, 0xfe, 4)),
            Some(NvidiaBlockLinear {
                c: 0,
                s: 0,
                g: 0,
                k: 0xfe,
                h: 4,
            })
        );
        assert_eq!(
            parse_nvidia_block_linear(nv_bl(0, 0, 0, 0, 2)),
            Some(NvidiaBlockLinear {
                c: 0,
                s: 0,
                g: 0,
                k: 0,
                h: 2,
            })
        );
        // High sector layout bits (26..=27).
        for s in 2..=7u8 {
            assert_eq!(
                parse_nvidia_block_linear(nv_bl(0, u64::from(s), 2, 0x06, 3)),
                Some(NvidiaBlockLinear {
                    c: 0,
                    s,
                    g: 2,
                    k: 0x06,
                    h: 3,
                })
            );
        }
        // Compressed modifiers c=1..=5.
        for c in 1..=5u8 {
            let parsed = parse_nvidia_block_linear(nv_bl(u64::from(c), 1, 2, 0x06, 4)).unwrap();
            assert_eq!(parsed.c, c);
            assert!(parsed.is_compressed());
        }
        // Invalid cases.
        assert_eq!(parse_nvidia_block_linear(nv_bl(0, 1, 2, 0x06, 6)), None);
        assert_eq!(parse_nvidia_block_linear(nv_bl(6, 1, 2, 0x06, 4)), None);
        assert_eq!(parse_nvidia_block_linear(nv_bl(7, 1, 2, 0x06, 4)), None);
        assert_eq!(
            parse_nvidia_block_linear(Modifier::Unrecognized(0x0300_0000_0060_6004)),
            None
        );
        assert_eq!(
            parse_nvidia_block_linear(Modifier::Unrecognized(0x0300_0000_0060_6034)),
            None
        );
        assert_eq!(
            parse_nvidia_block_linear(Modifier::Unrecognized(0x0300_0000_1060_6014)),
            None
        );
        assert_eq!(
            parse_nvidia_block_linear(Modifier::Unrecognized(0x0100_0000_0060_6014)),
            None
        );
    }

    #[test]
    fn names_carry_the_libdrm_values() {
        for (named, value) in NAMED {
            assert_eq!(u64::from(named), value, "{named:?}");
        }
    }

    #[test]
    fn named_constants_equal_the_modifiers_parsed_from_the_wire() {
        for (named, value) in NAMED {
            assert_eq!(Modifier::from(value), named, "{value:#x}");
        }
    }
}
