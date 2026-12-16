// SPDX-License-Identifier: GPL-3.0-or-later
//! The format of the buffers kokeWM hands to the host, and their size cap. Pure.

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Fourcc, Modifier};

use crate::backend::nested::HostError;
use crate::backend::nested::formats::choose_host_format;

/// The host buffer formats in order of preference.
pub(crate) const PREFERRED: [Fourcc; 2] = [Fourcc::Xrgb8888, Fourcc::Argb8888];
/// The longest host buffer edge kokeWM allocates, whatever the device allows: host
/// texture limits and the like fail by size otherwise.
pub(crate) const MAX_BUFFER_EDGE: u32 = 8192;

/// The format, modifiers and edge cap of the host buffers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostBufferFormat {
    pub(crate) fourcc: Fourcc,
    /// In the order of the probe's acceptance; the allocator picks among them.
    pub(crate) modifiers: Vec<Modifier>,
    /// The longest buffer edge (`HostGeometry::derive`'s `max_px`).
    pub(crate) max_edge: u32,
}

/// The first format of [`PREFERRED`] with modifiers that the host's probe `accepted` and
/// that are `renderable`, and whose target edge the renderer supports for every one of
/// them (`max_target_edge`, as `VkRenderer::max_target_edge`); the edge is also capped at
/// [`MAX_BUFFER_EDGE`]. `NoCommonFormat` when no format qualifies.
pub(crate) fn host_buffer_format(
    accepted: &FormatSet,
    renderable: &FormatSet,
    max_target_edge: impl Fn(Fourcc, &[Modifier]) -> u32,
) -> Result<HostBufferFormat, HostError> {
    let usable: FormatSet = accepted
        .iter()
        .filter(|f| renderable.contains(f))
        .copied()
        .collect();
    PREFERRED
        .iter()
        .find_map(|&code| {
            let (fourcc, modifiers) = choose_host_format(&usable, &[code])?;
            let max_edge = max_target_edge(fourcc, &modifiers).min(MAX_BUFFER_EDGE);
            (max_edge > 0).then_some(HostBufferFormat {
                fourcc,
                modifiers,
                max_edge,
            })
        })
        .ok_or_else(|| HostError::NoCommonFormat {
            host: describe(accepted),
            renderer: describe(renderable),
        })
}

/// `XR24:0x0, AR24:0x100000000000009, ...` (for the error message).
fn describe(set: &FormatSet) -> String {
    let formats: Vec<String> = set
        .iter()
        .map(|f| format!("{}:{:#x}", f.code, u64::from(f.modifier)))
        .collect();
    if formats.is_empty() {
        "none".into()
    } else {
        formats.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::allocator::{Format, Fourcc, Modifier};

    use super::{HostBufferFormat, MAX_BUFFER_EDGE, host_buffer_format};
    use crate::backend::nested::HostError;
    use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS};

    fn set(formats: &[(Fourcc, Modifier)]) -> FormatSet {
        formats
            .iter()
            .map(|&(code, modifier)| Format { code, modifier })
            .collect()
    }

    const XR24: Fourcc = Fourcc::Xrgb8888;
    const AR24: Fourcc = Fourcc::Argb8888;

    #[test]
    fn accepted_and_renderable_modifiers_of_the_preferred_format() {
        let accepted = set(&[
            (AR24, Modifier::Linear),
            (XR24, Modifier::Linear),
            (XR24, I915_4_TILED),
            (XR24, I915_4_TILED_DG2_RC_CCS),
        ]);
        let renderable = set(&[
            (XR24, Modifier::Linear),
            (XR24, I915_4_TILED),
            (AR24, Modifier::Linear),
        ]);

        let chosen = host_buffer_format(&accepted, &renderable, |_, _| 16384).unwrap();

        assert_eq!(
            chosen,
            HostBufferFormat {
                fourcc: XR24,
                modifiers: vec![Modifier::Linear, I915_4_TILED],
                max_edge: MAX_BUFFER_EDGE,
            },
            "RC_CCS is not renderable here; the edge is capped at 8192"
        );
    }

    #[test]
    fn the_edge_is_what_the_renderer_allows_for_every_modifier() {
        let formats = set(&[(XR24, Modifier::Linear), (XR24, I915_4_TILED)]);
        let chosen = host_buffer_format(&formats, &formats, |fourcc, modifiers| {
            assert_eq!(fourcc, XR24);
            assert_eq!(modifiers, [Modifier::Linear, I915_4_TILED]);
            4096
        })
        .unwrap();
        assert_eq!(chosen.max_edge, 4096);
    }

    #[test]
    fn a_format_the_renderer_cannot_target_falls_back_to_the_next() {
        let formats = set(&[(XR24, Modifier::Linear), (AR24, Modifier::Linear)]);
        let chosen = host_buffer_format(
            &formats,
            &formats,
            |fourcc, _| {
                if fourcc == XR24 { 0 } else { 2048 }
            },
        )
        .unwrap();
        assert_eq!((chosen.fourcc, chosen.max_edge), (AR24, 2048));
    }

    #[test]
    fn nothing_in_common_is_no_common_format() {
        let accepted = set(&[(XR24, I915_4_TILED)]);
        let renderable = set(&[(XR24, Modifier::Linear)]);

        let err = host_buffer_format(&accepted, &renderable, |_, _| 8192).unwrap_err();

        let HostError::NoCommonFormat { host, renderer } = err else {
            panic!("{err}");
        };
        assert!(host.contains("0x100000000000009"), "{host}");
        assert!(renderer.contains("XR24:0x0"), "{renderer}");
    }
}
