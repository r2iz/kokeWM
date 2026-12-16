// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether a surface's buffer may be scanned out as it is (m5b-plan W5, 3 の 22 and 23;
//! ADR-029 decisions 27 and 28): the one color fact the plane policy reads of a window's
//! surface, a lock surface and a cursor surface (`output::planes`), from the color state the
//! surface's latest commit applied.
//!
//! The state is the surface's plan's description (none: untagged), its current
//! color-representation metadata and the format of the buffer it shows; koke-color's
//! `SurfaceColorPlan` judges it. Only 8-bit RGB with premultiplied electrical α, no
//! representation metadata and an identity decode is eligible: what composition would show
//! unchanged. Any value the client set counts as metadata, an alpha mode set to the
//! default's too (J-2645: the gate errs on composition's side). A format koke-color does not decode (RGB565, packed YUV, ...) is not 8-bit
//! RGB either. A state with no decode (primaries no matrix reaches, a representation that
//! does not fit the format) is not eligible. Whether the output's encode passes code values
//! through is the plane policy's own row (`Encode(Hdr)`, the cursor's `HdrOutput`).

use koke_color::{
    DecodeError, ScanoutBlock, ScanoutEligibility, SurfaceColorPlan, SurfaceColorState,
};
use smithay::backend::allocator::Fourcc;
use smithay::wayland::compositor::SurfaceData;

use super::surfaces::plan_in;
use crate::protocols::color_management::DescriptionRecord as _;
use crate::protocols::color_representation::ColorRepresentation;

/// Whether the buffer of the surface whose data is `states`, in `fourcc`, may bypass
/// composition as it is. Takes the surface's data (not the surface) so that a walk of a
/// surface tree, which holds it, can ask.
pub(crate) fn scanout_eligibility(states: &SurfaceData, fourcc: Fourcc) -> ScanoutEligibility {
    let Some(format) = buffer_format(fourcc) else {
        return ScanoutEligibility::Ineligible(ScanoutBlock::Format);
    };
    let representation = *states.cached_state.get::<ColorRepresentation>().current();
    let state = SurfaceColorState {
        description: plan_in(states)
            .and_then(|plan| plan.description)
            .map(|record| *record.description()),
        representation: representation.decoded(),
        format,
    };
    match SurfaceColorPlan::new(&state) {
        // An alpha mode set to the default's is metadata too (J-2645): koke-color's
        // representation cannot tell it from none.
        Ok(plan) if plan.scanout().is_eligible() && !representation.is_unset() => {
            ScanoutEligibility::Ineligible(ScanoutBlock::Representation)
        }
        Ok(plan) => plan.scanout(),
        Err(DecodeError::RepresentationMismatch) => {
            ScanoutEligibility::Ineligible(ScanoutBlock::Representation)
        }
        Err(DecodeError::Primaries(_)) => {
            ScanoutEligibility::Ineligible(ScanoutBlock::ColorManaged)
        }
    }
}

/// The format koke-color decodes a buffer of `fourcc` as, if it decodes it.
fn buffer_format(fourcc: Fourcc) -> Option<koke_color::BufferFormat> {
    use koke_color::BufferFormat as B;
    use koke_color::ycbcr::CodeDepth;
    match fourcc {
        Fourcc::Xrgb8888 | Fourcc::Argb8888 | Fourcc::Xbgr8888 | Fourcc::Abgr8888 => {
            Some(B::Unorm8Rgb)
        }
        Fourcc::Xrgb2101010 | Fourcc::Argb2101010 | Fourcc::Xbgr2101010 | Fourcc::Abgr2101010 => {
            Some(B::Unorm10Rgb)
        }
        Fourcc::Xbgr16161616f | Fourcc::Abgr16161616f => Some(B::Float16Rgb),
        Fourcc::Nv12 => Some(B::Ycbcr420(CodeDepth::Bits8)),
        Fourcc::P010 => Some(B::Ycbcr420(CodeDepth::Bits10)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
