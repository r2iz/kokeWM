// SPDX-License-Identifier: GPL-3.0-or-later
//! The known pattern of the WSI test client (m5b-plan E1): a grid of patches inside a border
//! of reference white, as the texels of the swapchain's format, and the picture an SDR
//! output must show for it: the CPU reference (koke-color) decodes each texel by the
//! surface's description, adapts the window to SDR and encodes it, over the black of the
//! output's clear.

use koke_color::{AdaptTarget, OutputAdapt, OutputColor, SurfaceDecode};
pub(crate) use kokewm_core::testkit::wsi_pattern::Pattern;

use crate::image::RgbImage;

/// What an SDR output shows of the window of `pattern`: each texel as `decode` reads it, the
/// window adapted to SDR, over black, in SDR's encode, rounded to 8 bits.
pub(crate) fn on_sdr(pattern: &Pattern, decode: &SurfaceDecode) -> RgbImage {
    let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [decode]);
    let encode = OutputColor::Sdr.encode_plan();
    let (w, h) = pattern.extent();
    RgbImage::from_fn(w, h, |x, y| {
        // Premultiplied over the opaque black clear: the color as it is.
        let [r, g, b, _] = adapt.apply(decode.apply(pattern.texel_at(x, y).sample()));
        encode
            .apply([r, g, b])
            .map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
    })
}

#[cfg(test)]
mod tests {
    use koke_color::{
        BufferFormat, ImageDescription, NamedPrimaries, ParametricParams, PrimariesParam,
        SurfaceColorState, Tf,
    };

    use super::*;

    /// The border's width and a patch's side, in pixels (the pattern's own).
    const BORDER: u32 = 4;
    const CELL: u32 = 16;

    /// The reference reads the patches as their names say: on SDR, PQ's reference white is
    /// near SDR's white (the window's curve leaves room for its headroom) and the peak SDR's
    /// white, black and transparent black are black, and α darkens the white it covers
    /// (premultiplied over black).
    #[test]
    fn the_reference_shows_the_hdr10_patches_on_sdr() {
        let description = ImageDescription::parametric(ParametricParams {
            tf: Some(Tf::St2084Pq),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            ..ParametricParams::default()
        })
        .unwrap();
        let decode = SurfaceDecode::from_state(&SurfaceColorState {
            description: Some(description),
            ..SurfaceColorState::untagged(BufferFormat::Unorm10Rgb)
        })
        .unwrap();
        let pattern = Pattern::hdr10();
        let picture = on_sdr(&pattern, &decode);
        let center = |column: u32, row: u32| {
            picture.pixel(
                BORDER + column * CELL + CELL / 2,
                BORDER + row * CELL + CELL / 2,
            )
        };
        let white = picture.pixel(0, 0);
        assert!(white.iter().all(|&c| c >= 200), "the border: {white:?}");
        assert_eq!(center(0, 0), [0, 0, 0], "black");
        assert_eq!(center(1, 0), white, "the reference white");
        assert_eq!(center(2, 0), [255, 255, 255], "the peak");
        // BT.2020's red, outside BT.709, mapped into it: still red, lighter.
        let [r, g, b] = center(0, 1);
        assert!(r >= 250 && g < 128 && b < 128, "red: {:?}", [r, g, b]);
        let two_thirds = center(0, 2);
        let third = center(1, 2);
        assert!(
            white[0] > two_thirds[0] && two_thirds[0] > third[0] && third[0] > 0,
            "α: {two_thirds:?}, {third:?}"
        );
        assert_eq!(center(2, 2), [0, 0, 0], "transparent");
    }
}
