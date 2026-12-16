// SPDX-License-Identifier: GPL-3.0-or-later
//! Names for the Intel DG2 DRM modifiers that drm-fourcc 2.2.0 does not know
//! (it names Intel modifiers up to X_TILED only). Values from libdrm `drm_fourcc.h`.

use smithay::backend::allocator::Modifier;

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
pub(crate) fn name(modifier: Modifier) -> Option<&'static str> {
    let names = [
        (Modifier::Linear, "LINEAR"),
        (Modifier::I915_x_tiled, "I915_X_TILED"),
        (I915_4_TILED, "I915_4_TILED"),
        (I915_4_TILED_DG2_RC_CCS, "I915_4_TILED_DG2_RC_CCS"),
        (I915_4_TILED_DG2_MC_CCS, "I915_4_TILED_DG2_MC_CCS"),
        (I915_4_TILED_DG2_RC_CCS_CC, "I915_4_TILED_DG2_RC_CCS_CC"),
        (I915_4_TILED_MTL_MC_CCS, "I915_4_TILED_MTL_MC_CCS"),
    ];
    names
        .into_iter()
        .find(|&(m, _)| m == modifier)
        .map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::Modifier;

    use super::*;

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
            assert_eq!(super::name(modifier), name, "{modifier:?}");
        }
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
