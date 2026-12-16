// SPDX-License-Identifier: GPL-3.0-or-later
//! The host window's logical size and scale, and the buffer size derived from them. Pure.
use koke_geom::{Framebuffer, OutputLogical, Scale120, ScaleError, Size};

/// The geometry of the host window. `host_scale` is the last fractional preferred scale,
/// 120 (1.0) until one arrives. The viewport destination is always `host_logical`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostGeometry {
    pub(crate) host_logical: Size<i32, OutputLogical>,
    pub(crate) host_scale: Scale120,
    pub(crate) buffer_px: Size<i32, Framebuffer>,
}

/// The geometry cannot be derived.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GeometryError {
    /// The logical size is empty.
    #[error("the host window has an empty logical size")]
    Empty,
    /// An edge does not scale.
    #[error(transparent)]
    Scale(#[from] ScaleError),
}

impl HostGeometry {
    /// Derives the buffer size (each edge with `Scale120::logical_edge_to_physical`). A
    /// buffer with an edge over `max_px` is scaled down to fit, keeping its aspect ratio
    /// within a pixel, so the viewport never stretches the picture.
    pub(crate) fn derive(
        host_logical: Size<i32, OutputLogical>,
        host_scale: Scale120,
        max_px: u32,
    ) -> Result<Self, GeometryError> {
        if host_logical.is_empty() {
            return Err(GeometryError::Empty);
        }
        let physical = |logical: i32| -> Result<i64, ScaleError> {
            Ok(i64::from(
                host_scale.logical_edge_to_physical(logical)?.max(1),
            ))
        };
        let (w, h) = (physical(host_logical.w())?, physical(host_logical.h())?);
        let max = i64::from(max_px.max(1));
        let long = w.max(h);
        // Round half away from zero, like the edges themselves.
        let fit = |edge: i64| {
            if long <= max {
                edge
            } else {
                ((2 * edge * max + long) / (2 * long)).clamp(1, max)
            }
        };
        let edge = |e: i64| i32::try_from(fit(e)).expect("a fitted edge is at most an i32 edge");
        let buffer_px = Size::new(edge(w), edge(h)).expect("fitted edges are positive");
        Ok(Self {
            host_logical,
            host_scale,
            buffer_px,
        })
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{OutputLogical, Scale120, Size};

    use super::*;

    const MAX: u32 = 8192;

    fn logical(w: i32, h: i32) -> Size<i32, OutputLogical> {
        Size::new(w, h).unwrap()
    }

    fn scale(wire: u32) -> Scale120 {
        Scale120::from_wire(wire).unwrap()
    }

    fn px(g: &HostGeometry) -> (i32, i32) {
        (g.buffer_px.w(), g.buffer_px.h())
    }

    #[test]
    fn logical_1280x720_at_180_is_1920x1080_with_viewport() {
        let g = HostGeometry::derive(logical(1280, 720), scale(180), MAX).unwrap();
        assert_eq!(px(&g), (1920, 1080));
        assert_eq!(g.host_logical, logical(1280, 720));
        assert_eq!(g.host_scale, scale(180));
    }

    #[test]
    fn edge_1001_at_180_is_1502() {
        let g = HostGeometry::derive(logical(1001, 1001), scale(180), MAX).unwrap();
        assert_eq!(px(&g), (1502, 1502));
    }

    #[test]
    fn scale_one_is_identity() {
        let g = HostGeometry::derive(logical(1280, 800), Scale120::ONE, MAX).unwrap();
        assert_eq!(px(&g), (1280, 800));
    }

    #[test]
    fn zero_or_huge_edges_error_or_clamp() {
        assert!(matches!(
            HostGeometry::derive(logical(0, 720), Scale120::ONE, MAX),
            Err(GeometryError::Empty)
        ));
        assert!(matches!(
            HostGeometry::derive(logical(1280, 0), Scale120::ONE, MAX),
            Err(GeometryError::Empty)
        ));

        let g = HostGeometry::derive(logical(6000, 10), scale(240), MAX).unwrap();
        assert_eq!(px(&g), (8192, 14));
        assert_eq!(
            g.host_logical,
            logical(6000, 10),
            "the viewport keeps the logical size"
        );

        let g = HostGeometry::derive(logical(4000, 3000), scale(240), 4096).unwrap();
        assert_eq!(px(&g), (4096, 3072));

        assert!(matches!(
            HostGeometry::derive(logical(i32::MAX, 10), scale(240), MAX),
            Err(GeometryError::Scale(ScaleError::Overflow))
        ));
    }

    #[test]
    fn clamp_keeps_the_aspect_ratio() {
        let g = HostGeometry::derive(logical(3000, 4000), scale(240), 4096).unwrap();
        assert_eq!(px(&g), (3072, 4096));
        let g = HostGeometry::derive(logical(8192, 8191), Scale120::ONE, 4096).unwrap();
        assert_eq!(px(&g), (4096, 4096), "4095.5 rounds away from zero");
        let g = HostGeometry::derive(logical(100_000, 1), scale(240), MAX).unwrap();
        assert_eq!(px(&g), (8192, 1), "the short edge stays at least 1 px");
        let g = HostGeometry::derive(logical(4096, 4096), scale(120), 4096).unwrap();
        assert_eq!(px(&g), (4096, 4096), "no clamp at the limit");
    }

    #[test]
    fn tiny_scale_never_gives_an_empty_buffer() {
        let g = HostGeometry::derive(logical(1, 1), scale(1), MAX).unwrap();
        assert_eq!(px(&g), (1, 1));
    }
}
