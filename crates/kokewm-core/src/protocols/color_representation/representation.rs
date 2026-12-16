// SPDX-License-Identifier: GPL-3.0-or-later
//! What a surface's color-representation metadata says (m5b-plan 4.8, m5b-tables 2.5 and
//! 2.6; ADR-029 decision 21): the alpha mode, the matrix coefficients with their range and
//! the chroma location a client set, double-buffered by `wl_surface.commit`; what kokeWM
//! takes for each one left unset; and whether they fit the pixel format of what the surface
//! shows (the commit's `pixel_format` check, CR:387-394 and :419-424).

use koke_color::ycbcr::{ChromaLocation, YcbcrCoefficients, YcbcrModel};
use smithay::backend::allocator::Fourcc;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::compositor::Cacheable;

/// How the alpha channel takes part in the color channels (CR:162-185).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum AlphaMode {
    /// The electrical (encoded) values are multiplied by alpha: what a surface without an
    /// alpha mode has (CR:128-130).
    #[default]
    PremultipliedElectrical,
    /// The optical (linear) values are multiplied by alpha.
    PremultipliedOptical,
    /// The color channels are not multiplied by alpha.
    Straight,
}

/// What a YCbCr surface without coefficients is decoded with: BT.709 in limited range
/// (H.273's usual default; m5b-plan 4.8, an inference). koke-color's decode applies it
/// (`SurfaceDecode::from_state`); the tests hold the two the same.
#[cfg(test)]
pub(crate) const DEFAULT_YCBCR: YcbcrModel = YcbcrModel::new(
    YcbcrCoefficients::Bt709,
    koke_color::ycbcr::YcbcrRange::Limited,
);

/// Where the chroma of a 4:2:0 surface without a chroma location sits: type 0 (H.264's and
/// H.273's default; m5b-plan 4.8, an inference). koke-color's decode applies it, as
/// [`DEFAULT_YCBCR`].
#[cfg(test)]
pub(crate) const DEFAULT_CHROMA_LOCATION: ChromaLocation = ChromaLocation::Type0;

/// The color-representation metadata of a surface: each value is unset until the client sets
/// it, and destroying the surface's object unsets all of them at the next commit.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColorRepresentation {
    pub(super) alpha_mode: Option<AlphaMode>,
    pub(super) ycbcr: Option<YcbcrModel>,
    pub(super) chroma_location: Option<ChromaLocation>,
}

impl ColorRepresentation {
    /// The metadata of the values set (`None`: unset), as a client's setters leave it.
    #[cfg(test)]
    pub(crate) const fn with(
        alpha_mode: Option<AlphaMode>,
        ycbcr: Option<YcbcrModel>,
        chroma_location: Option<ChromaLocation>,
    ) -> Self {
        Self {
            alpha_mode,
            ycbcr,
            chroma_location,
        }
    }

    /// Whether no value is set: the surface is shown as if it had no object (m5b-plan 3 の
    /// 23: one of the conditions of scanning its buffer out directly).
    pub(crate) fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    /// The alpha mode, premultiplied in electrical values when unset.
    pub(crate) fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode.unwrap_or_default()
    }

    /// How YCbCr contents decode: the set coefficients and range, [`DEFAULT_YCBCR`] when
    /// unset.
    #[cfg(test)]
    pub(crate) fn ycbcr(&self) -> YcbcrModel {
        self.ycbcr.unwrap_or(DEFAULT_YCBCR)
    }

    /// Where the chroma of 4:2:0 contents sits: the set location, [`DEFAULT_CHROMA_LOCATION`]
    /// when unset.
    #[cfg(test)]
    pub(crate) fn chroma_location(&self) -> ChromaLocation {
        self.chroma_location.unwrap_or(DEFAULT_CHROMA_LOCATION)
    }

    /// The values as koke-color decodes them: unset ones stay unset, an unset alpha mode is
    /// premultiplied in electrical values.
    pub(crate) fn decoded(&self) -> koke_color::Representation {
        koke_color::Representation {
            alpha: match self.alpha_mode() {
                AlphaMode::PremultipliedElectrical => {
                    koke_color::AlphaMode::PremultipliedElectrical
                }
                AlphaMode::PremultipliedOptical => koke_color::AlphaMode::PremultipliedOptical,
                AlphaMode::Straight => koke_color::AlphaMode::Straight,
            },
            ycbcr: self.ycbcr,
            chroma_location: self.chroma_location,
        }
    }

    /// Whether the set values fit contents of `family`: the commit's `pixel_format` check.
    /// The alpha mode fits every format (the protocol names no format for it).
    pub(crate) fn fits(&self, family: PixelFamily) -> Result<(), Incompatibility> {
        if let Some(model) = self.ycbcr {
            let identity = model.coefficients == YcbcrCoefficients::Identity;
            match (family, identity) {
                (PixelFamily::Rgb, false) => return Err(Incompatibility::RgbWithYcbcrMatrix),
                (PixelFamily::Ycbcr420 | PixelFamily::YcbcrOther, true) => {
                    return Err(Incompatibility::YcbcrWithIdentity);
                }
                _ => {}
            }
        }
        if self.chroma_location.is_some() && family != PixelFamily::Ycbcr420 {
            return Err(Incompatibility::ChromaLocationWithout420);
        }
        Ok(())
    }
}

impl Cacheable for ColorRepresentation {
    fn commit(&mut self, _dh: &DisplayHandle) -> Self {
        *self
    }

    fn merge_into(self, into: &mut Self, _dh: &DisplayHandle) {
        *into = self;
    }
}

/// Which family of pixel formats a buffer's is, as color-representation-v1 checks it: the
/// identity matrix is for the RGB family, the others for the YCbCr family (CR:191-275), and
/// a chroma location for 4:2:0 YCbCr only (CR:277-281).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PixelFamily {
    /// RGB, and the formats of fewer channels (R8, GR88): the identity matrix.
    Rgb,
    /// YCbCr with chroma halved in both directions (NV12, P010, YUV420).
    Ycbcr420,
    /// YCbCr subsampled otherwise or not at all (YUYV, NV16, NV24, Y410).
    YcbcrOther,
}

impl PixelFamily {
    /// The family of `format`.
    pub(crate) fn of(format: Fourcc) -> Self {
        use Fourcc as F;
        match format {
            F::Nv12
            | F::Nv21
            | F::Nv15
            | F::P010
            | F::P012
            | F::P016
            | F::Yuv420
            | F::Yvu420
            | F::Yuv420_8bit
            | F::Yuv420_10bit
            | F::X0l0
            | F::Y0l0 => Self::Ycbcr420,
            F::Nv16
            | F::Nv61
            | F::Nv24
            | F::Nv42
            | F::P210
            | F::Yuyv
            | F::Yvyu
            | F::Uyvy
            | F::Vyuy
            | F::Y210
            | F::Y212
            | F::Y216
            | F::X0l2
            | F::Y0l2
            | F::Yuv410
            | F::Yvu410
            | F::Yuv411
            | F::Yvu411
            | F::Yuv422
            | F::Yvu422
            | F::Yuv444
            | F::Yvu444
            | F::Ayuv
            | F::Xyuv8888
            | F::Vuy888
            | F::Vuy101010
            | F::Y410
            | F::Y412
            | F::Y416
            | F::Xvyu2101010
            | F::Xvyu12_16161616
            | F::Xvyu16161616
            | F::Q401
            | F::Q410 => Self::YcbcrOther,
            _ => Self::Rgb,
        }
    }
}

/// Why a surface's metadata does not fit what it shows: the `pixel_format` error.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Incompatibility {
    /// Coefficients other than the identity on an RGB format.
    #[error("coefficients other than the identity on an RGB pixel format")]
    RgbWithYcbcrMatrix,
    /// The identity coefficients on a YCbCr format.
    #[error("the identity coefficients on a YCbCr pixel format")]
    YcbcrWithIdentity,
    /// A chroma location on a format that is not 4:2:0 YCbCr.
    #[error("a chroma location on a pixel format that is not 4:2:0 YCbCr")]
    ChromaLocationWithout420,
}

#[cfg(test)]
mod tests;
