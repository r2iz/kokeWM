// SPDX-License-Identifier: GPL-3.0-or-later
//! The largest render target and texture of a device. Pure; tested without a GPU.

use ash::vk;

use crate::error::ContractError;

/// The largest render target (width, height). A render pass's area lies inside its target
/// and its viewport is the whole target, so the target must fit both maxFramebufferWidth /
/// Height and maxViewportDimensions.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct RenderLimits {
    max: (u32, u32),
}

impl RenderLimits {
    /// The limits a physical device reports.
    pub(crate) fn from_device(limits: &vk::PhysicalDeviceLimits) -> Self {
        Self {
            max: (
                limits
                    .max_framebuffer_width
                    .min(limits.max_viewport_dimensions[0]),
                limits
                    .max_framebuffer_height
                    .min(limits.max_viewport_dimensions[1]),
            ),
        }
    }

    /// The largest render target (width, height).
    pub(crate) fn max(&self) -> (u32, u32) {
        self.max
    }

    /// True if a target of `size` can be rendered to.
    pub(crate) fn admits(&self, size: (u32, u32)) -> bool {
        size.0 <= self.max.0 && size.1 <= self.max.1
    }

    /// Refuses a render target of `size` that the device cannot render to.
    pub(crate) fn check(&self, size: (u32, u32)) -> Result<(), ContractError> {
        if self.admits(size) {
            Ok(())
        } else {
            Err(ContractError::OutOfBounds {
                what: "render target size",
            })
        }
    }

    /// Limits of `max`, to test the render path with a small limit.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn of(max: (u32, u32)) -> Self {
        Self { max }
    }
}

/// The largest texture that uploads fill (width, height): the smallest `maxExtent` that the
/// device reports for an optimally tiled 2D image of each format, sampled and an upload
/// destination. A texture of that size can be created in every supported format.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextureLimits {
    max: (u32, u32),
}

impl TextureLimits {
    /// The limits of the `extents` the device reports for the formats it supports; none
    /// if it supports none of them.
    pub(crate) fn from_extents(extents: impl IntoIterator<Item = vk::Extent3D>) -> Self {
        let max = extents
            .into_iter()
            .map(|e| (e.width, e.height))
            .reduce(|(w, h), (w2, h2)| (w.min(w2), h.min(h2)))
            .unwrap_or((0, 0));
        Self { max }
    }

    /// The largest texture (width, height).
    pub(crate) fn max(&self) -> (u32, u32) {
        self.max
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{RenderLimits, TextureLimits};
    use crate::error::ContractError;

    #[test]
    fn texture_limits_take_the_smallest_extent_of_the_formats() {
        let extent = |width, height| vk::Extent3D {
            width,
            height,
            depth: 1,
        };
        let limits = TextureLimits::from_extents([extent(16384, 8192), extent(8192, 16384)]);
        assert_eq!(limits.max(), (8192, 8192));
        assert_eq!(
            TextureLimits::from_extents([extent(4096, 2048)]).max(),
            (4096, 2048)
        );
        assert_eq!(TextureLimits::from_extents([]).max(), (0, 0), "no format");
    }

    fn limits(framebuffer: (u32, u32), viewport: [u32; 2]) -> RenderLimits {
        RenderLimits::from_device(&vk::PhysicalDeviceLimits {
            max_framebuffer_width: framebuffer.0,
            max_framebuffer_height: framebuffer.1,
            max_viewport_dimensions: viewport,
            ..Default::default()
        })
    }

    #[test]
    fn render_limits_take_the_smaller_of_framebuffer_and_viewport() {
        assert_eq!(limits((16384, 8192), [8192, 16384]).max(), (8192, 8192));
        assert_eq!(limits((4096, 4096), [16384, 16384]).max(), (4096, 4096));
    }

    #[test]
    fn render_limits_admit_up_to_the_maximum() {
        let l = limits((16384, 16384), [16384, 8192]);
        assert!(l.admits((16384, 8192)));
        assert!(l.admits((1, 1)));
        assert!(!l.admits((16385, 1)));
        assert!(!l.admits((1, 8193)));
    }

    #[test]
    fn render_limits_check_refuses_larger_targets_as_out_of_bounds() {
        let l = limits((64, 64), [64, 32]);
        assert!(l.check((64, 32)).is_ok());
        for size in [(65, 1), (1, 33)] {
            assert!(matches!(
                l.check(size),
                Err(ContractError::OutOfBounds {
                    what: "render target size"
                })
            ));
        }
    }
}
