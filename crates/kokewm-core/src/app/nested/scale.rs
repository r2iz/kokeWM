// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's own output scale in the nested mode. Pure.

use koke_geom::{Framebuffer, Scale120, Size};

use crate::backend::nested::geometry::HostGeometry;
use crate::output::InvalidateReason;

/// `--nested-scale`: follow the host's scale or use a fixed one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum NestedScalePolicy {
    FollowHost,
    Fixed(Scale120),
}

/// The mode and scale of kokeWM's nested output.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct NestedOutputState {
    pub(crate) mode_px: Size<i32, Framebuffer>,
    pub(crate) scale: Scale120,
}

impl NestedOutputState {
    /// The mode is the host buffer size; the scale is the host's or the fixed one.
    pub(crate) fn from_host(g: &HostGeometry, policy: NestedScalePolicy) -> Self {
        let scale = match policy {
            NestedScalePolicy::FollowHost => g.host_scale,
            NestedScalePolicy::Fixed(s) => s,
        };
        Self {
            mode_px: g.buffer_px,
            scale,
        }
    }

    /// Why the render state is invalidated when the host geometry changed and the output
    /// went from `prev` to `self`: a size change is `Resized`, a scale-only change
    /// `ScaleChanged`, and no change of the output `HostGeometry`.
    ///
    /// Every host geometry change invalidates (C2): the driver answers a configure only
    /// with a buffer commit of the new logical size, so the next frame must not be skipped
    /// even when the output stays the same.
    pub(crate) fn invalidation(&self, prev: &Self) -> InvalidateReason {
        if self.mode_px != prev.mode_px {
            InvalidateReason::Resized
        } else if self.scale != prev.scale {
            InvalidateReason::ScaleChanged
        } else {
            InvalidateReason::HostGeometry
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{OutputLogical, Scale120, Size};

    use super::{NestedOutputState, NestedScalePolicy};
    use crate::backend::nested::geometry::HostGeometry;
    use crate::output::InvalidateReason;

    fn scale(wire: u32) -> Scale120 {
        Scale120::from_wire(wire).unwrap()
    }

    fn geometry(logical: (i32, i32), host_scale: u32, buffer: (i32, i32)) -> HostGeometry {
        HostGeometry {
            host_logical: Size::<i32, OutputLogical>::new(logical.0, logical.1).unwrap(),
            host_scale: scale(host_scale),
            buffer_px: Size::new(buffer.0, buffer.1).unwrap(),
        }
    }

    #[test]
    fn nested_scale_follow_vs_fixed_and_invalidation_reason() {
        let g = geometry((1280, 720), 180, (1920, 1080));

        let follow = NestedOutputState::from_host(&g, NestedScalePolicy::FollowHost);
        assert_eq!(follow.mode_px, Size::new(1920, 1080).unwrap());
        assert_eq!(follow.scale, scale(180));

        let fixed = NestedOutputState::from_host(&g, NestedScalePolicy::Fixed(Scale120::ONE));
        assert_eq!(fixed.mode_px, Size::new(1920, 1080).unwrap());
        assert_eq!(fixed.scale, Scale120::ONE);

        assert_eq!(follow.invalidation(&fixed), InvalidateReason::ScaleChanged);

        let resized = geometry((1000, 720), 180, (1500, 1080));
        let resized = NestedOutputState::from_host(&resized, NestedScalePolicy::FollowHost);
        assert_eq!(resized.invalidation(&follow), InvalidateReason::Resized);

        let rescaled = geometry((1280, 720), 120, (1280, 720));
        let rescaled = NestedOutputState::from_host(&rescaled, NestedScalePolicy::FollowHost);
        assert_eq!(
            rescaled.invalidation(&follow),
            InvalidateReason::Resized,
            "a size change wins over a scale change"
        );
    }

    /// C2: at scale 0.2 the logical widths 100 and 101 both make 20 px, so the output does
    /// not change; the configure of 101 is still answered only by a full frame.
    #[test]
    fn a_host_geometry_change_that_keeps_the_output_still_invalidates() {
        let before = HostGeometry::derive(logical(100, 50), scale(24), 8192).unwrap();
        let after = HostGeometry::derive(logical(101, 50), scale(24), 8192).unwrap();
        assert_ne!(before, after, "the host geometry changed");
        for policy in [
            NestedScalePolicy::FollowHost,
            NestedScalePolicy::Fixed(Scale120::ONE),
        ] {
            let prev = NestedOutputState::from_host(&before, policy);
            let next = NestedOutputState::from_host(&after, policy);
            assert_eq!(prev, next, "{policy:?}: the output stays the same");
            assert_eq!(
                next.invalidation(&prev),
                InvalidateReason::HostGeometry,
                "{policy:?}"
            );
        }
    }

    fn logical(w: i32, h: i32) -> Size<i32, OutputLogical> {
        Size::new(w, h).unwrap()
    }
}
