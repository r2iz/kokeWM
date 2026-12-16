// SPDX-License-Identifier: GPL-3.0-or-later
//! The mip chain of a device-owned image: how many levels it may have, the extent of each,
//! and the blits that fill them from level 0 (ADR-014 addendum M4, 7). Pure; tested without
//! a GPU.

use ash::vk;

use crate::error::ContractError;
use crate::image::ImageUsage;

/// The most levels an image of `size` has: `⌊log2(max(width, height))⌋ + 1`, down to a 1×1
/// level; 0 for an empty size.
pub(crate) fn max_levels(size: (u32, u32)) -> u32 {
    let longer = size.0.max(size.1);
    if size.0 == 0 || size.1 == 0 {
        0
    } else {
        u32::BITS - longer.leading_zeros()
    }
}

/// The extent of `level` of an image of `size`: each side halved per level (rounded down),
/// at least 1.
pub(crate) fn level_extent(size: (u32, u32), level: u32) -> (u32, u32) {
    let halve = |side: u32| side.checked_shr(level).unwrap_or(0).max(1);
    (halve(size.0), halve(size.1))
}

/// Checks the level count of an image of `size` with `usage`: from 1 to
/// [`max_levels`] (`OutOfBounds`), and a chain of more than one level is sampled and filled
/// by blits from level to level, so it needs `sampled`, `copy_src` and `upload_dst`
/// (`MissingUsage`).
pub(crate) fn check_levels(
    size: (u32, u32),
    levels: u32,
    usage: ImageUsage,
) -> Result<(), ContractError> {
    if levels == 0 || levels > max_levels(size) {
        return Err(ContractError::OutOfBounds { what: "mip levels" });
    }
    if levels > 1 && !(usage.sampled && usage.copy_src && usage.upload_dst) {
        return Err(ContractError::MissingUsage {
            needed: "sampled, copy_src and upload_dst (a mip chain)",
        });
    }
    Ok(())
}

/// Checks that optimally tiled images of a format with `features` can have a mip chain:
/// blits from and to them with a linear filter.
pub(crate) fn check_features(features: vk::FormatFeatureFlags) -> Result<(), ContractError> {
    let needed = vk::FormatFeatureFlags::BLIT_SRC
        | vk::FormatFeatureFlags::BLIT_DST
        | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR;
    if features.contains(needed) {
        Ok(())
    } else {
        Err(ContractError::MipsUnsupported)
    }
}

/// One blit of a mip chain: the whole of `level − 1` (of extent `src`) scaled into the whole
/// of `level` (of extent `dst`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Blit {
    pub(crate) level: u32,
    pub(crate) src: (u32, u32),
    pub(crate) dst: (u32, u32),
}

/// The blits that fill levels 1 to `levels − 1` of an image of `size`, in order.
pub(crate) fn blits(size: (u32, u32), levels: u32) -> impl Iterator<Item = Blit> {
    (1..levels).map(move |level| Blit {
        level,
        src: level_extent(size, level - 1),
        dst: level_extent(size, level),
    })
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{Blit, blits, check_features, check_levels, level_extent, max_levels};
    use crate::error::ContractError;
    use crate::image::ImageUsage;

    const MIP_USAGE: ImageUsage = ImageUsage {
        sampled: true,
        render_target: true,
        upload_dst: true,
        copy_src: true,
    };

    #[test]
    fn max_levels_halve_the_longer_side_down_to_one() {
        for (size, levels) in [
            ((1, 1), 1),
            ((2, 1), 2),
            ((3, 3), 2),
            ((4, 4), 3),
            ((1, 1000), 10),
            ((640, 480), 10),
            ((3840, 2160), 12),
            ((4096, 2048), 13),
            ((u32::MAX, 1), 32),
            ((0, 0), 0),
        ] {
            assert_eq!(max_levels(size), levels, "{size:?}");
        }
    }

    #[test]
    fn level_extents_floor_and_stay_at_least_one() {
        assert_eq!(level_extent((3840, 2160), 0), (3840, 2160));
        assert_eq!(level_extent((3840, 2160), 1), (1920, 1080));
        assert_eq!(level_extent((3840, 2160), 11), (1, 1));
        assert_eq!(level_extent((5, 3), 1), (2, 1));
        assert_eq!(level_extent((5, 3), 2), (1, 1));
        assert_eq!(level_extent((1, 1000), 3), (1, 125));
        // A level past any chain does not overflow the shift.
        assert_eq!(level_extent((u32::MAX, u32::MAX), 31), (1, 1));
        assert_eq!(level_extent((u32::MAX, u32::MAX), 32), (1, 1));
        assert_eq!(level_extent((7, 7), u32::MAX), (1, 1));
    }

    /// The checks of `create_image` for the level count (m4-plan 3 の 16).
    #[test]
    fn level_check_table() {
        let bounds = |r: Result<(), ContractError>| {
            matches!(r, Err(ContractError::OutOfBounds { what: "mip levels" }))
        };
        assert!(bounds(check_levels((16, 16), 0, MIP_USAGE)), "no level");
        assert!(bounds(check_levels((16, 16), 6, MIP_USAGE)), "past 1x1");
        assert!(
            bounds(check_levels((1, 1), 2, MIP_USAGE)),
            "a 1x1 has one level"
        );
        assert!(
            bounds(check_levels((0, 16), 1, MIP_USAGE)),
            "an empty image"
        );
        for (size, levels) in [
            ((16, 16), 5),
            ((16, 16), 1),
            ((1, 64), 7),
            ((48, 1), 6),
            ((640, 360), 10),
            ((641, 359), 10),
            ((3840, 2160), 12),
        ] {
            assert!(
                check_levels(size, levels, MIP_USAGE).is_ok(),
                "{size:?} with {levels}"
            );
        }
        // A chain is filled by blits and sampled.
        for missing in [
            ImageUsage {
                copy_src: false,
                ..MIP_USAGE
            },
            ImageUsage {
                upload_dst: false,
                ..MIP_USAGE
            },
            ImageUsage {
                sampled: false,
                ..MIP_USAGE
            },
        ] {
            assert!(
                matches!(
                    check_levels((16, 16), 2, missing),
                    Err(ContractError::MissingUsage { .. })
                ),
                "{missing:?}"
            );
            assert!(
                check_levels((16, 16), 1, missing).is_ok(),
                "one level needs no blit: {missing:?}"
            );
        }
    }

    #[test]
    fn blits_fill_each_level_from_the_one_above() {
        assert_eq!(blits((5, 3), 1).count(), 0);
        let chain: Vec<Blit> = blits((5, 3), 3).collect();
        assert_eq!(
            chain,
            [
                Blit {
                    level: 1,
                    src: (5, 3),
                    dst: (2, 1)
                },
                Blit {
                    level: 2,
                    src: (2, 1),
                    dst: (1, 1)
                },
            ]
        );
        let long: Vec<Blit> = blits((1, 1000), 10).collect();
        assert_eq!(long.len(), 9);
        assert_eq!(long[8].dst, (1, 1));
        assert!(long.windows(2).all(|w| w[0].dst == w[1].src));
    }

    /// ADR-014 addendum M4, 7: a format whose optimally tiled images cannot be blitted with
    /// a linear filter has no mip chain.
    #[test]
    fn mip_chains_need_linear_blits_of_the_format() {
        let all = vk::FormatFeatureFlags::BLIT_SRC
            | vk::FormatFeatureFlags::BLIT_DST
            | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR
            | vk::FormatFeatureFlags::SAMPLED_IMAGE;
        assert!(check_features(all).is_ok());
        for missing in [
            vk::FormatFeatureFlags::BLIT_SRC,
            vk::FormatFeatureFlags::BLIT_DST,
            vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR,
        ] {
            assert!(
                matches!(
                    check_features(all & !missing),
                    Err(ContractError::MipsUnsupported)
                ),
                "{missing:?}"
            );
        }
    }
}
