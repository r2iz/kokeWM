// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether a surface's buffer may be scanned out as it is (m5b-plan W5, 3 の 22 and 23;
//! ADR-029 decisions 27 and 28): the one color fact the plane policy reads of a window's
//! surface, a lock surface and a cursor surface (`output::planes`), from the color state the
//! surface's latest commit applied.
//!
//! The state is the surface's plan's description (none: untagged), its current
//! color-representation metadata and the format of the buffer it shows; koke-color's
//! `SurfaceColorPlan` judges it against the output's actual color and depth. Explicit
//! representation metadata, including the default alpha mode, blocks the bypass.

use koke_color::{
    DecodeError, ScanoutBlock, ScanoutEligibility, ScanoutTarget, SurfaceColorPlan,
    SurfaceColorState,
};
use smithay::backend::allocator::Fourcc;
use smithay::wayland::compositor::SurfaceData;

use super::surfaces::plan_in;
use crate::protocols::color_management::DescriptionRecord as _;
use crate::protocols::color_representation::ColorRepresentation;

/// Whether the buffer of the surface whose data is `states`, in `fourcc`, may bypass
/// composition on an 8-bit SDR output as it is. Takes the surface's data (not the surface)
/// so that a walk of a surface tree, which holds it, can ask.
pub(crate) fn scanout_eligibility(states: &SurfaceData, fourcc: Fourcc) -> ScanoutEligibility {
    scanout_eligibility_for(states, fourcc, ScanoutTarget::Sdr8)
}

/// Whether the buffer of the surface whose data is `states`, in `fourcc`, may bypass
/// composition on `target`, derived from the actual decode, adaptation, luminance scale,
/// and encode transform for that output.
pub(crate) fn scanout_eligibility_for(
    states: &SurfaceData,
    fourcc: Fourcc,
    target: ScanoutTarget,
) -> ScanoutEligibility {
    let Some(format) = buffer_format(fourcc) else {
        return ScanoutEligibility::Ineligible(ScanoutBlock::Format);
    };
    let representation = *states.cached_state.get::<ColorRepresentation>().current();
    let plan = plan_in(states);
    if let Some(current) = &plan
        && current.representation == representation
        && representation.is_unset()
        && let Some(decode) = current.decode
        && decode.format() == format
    {
        return decode.scanout_for(target);
    }
    let state = SurfaceColorState {
        description: plan
            .and_then(|plan| plan.description)
            .map(|record| *record.description()),
        representation: representation.decoded(),
        format,
    };
    match SurfaceColorPlan::new(&state) {
        // An alpha mode set to the default's is metadata too (J-2645): koke-color's
        // representation cannot tell it from none.
        Ok(plan) => {
            let eligibility = plan.scanout_for(target);
            if eligibility.is_eligible() && !representation.is_unset() {
                ScanoutEligibility::Ineligible(ScanoutBlock::Representation)
            } else {
                eligibility
            }
        }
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
