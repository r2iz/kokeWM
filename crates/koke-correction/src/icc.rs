// SPDX-License-Identifier: GPL-3.0-or-later
//! ICC profiles of monitors (ICC.1:2001-04 to ICC.1:2022, versions 2 and 4), read the one way
//! an output needs them: from the compositor's colors to the monitor's code values.
//!
//! - The intent is relative colorimetric, with black point compensation: white is the
//!   monitor's white, black its black, and a color the monitor cannot show is the one its
//!   profile's table gives, or is clipped without a table.
//! - The colors go through `B2A1`, else `B2A0`, else the matrix and the tone curves, as
//!   LittleCMS picks them. The floating-point tables of version 4 (`D2B…`, `B2D…`) are not
//!   read: a profile that has them has the others too.
//! - `vcgt`, the video card's table that calibrated the monitor before it was measured, comes
//!   last: the profile holds for the monitor with it only.

mod curve;
mod file;
mod pipeline;
#[cfg(test)]
mod tests;

pub use file::{IccError, Signature, TagProblem};

use koke_color::{Mat3, PCS_WHITE, Primaries, TransferFunction, rgb_to_pcs};

use curve::Curve;
use file::{File, Tag};
use pipeline::{Direction, Pipeline};

/// The lightest a monitor's black may be to be compensated for: a lighter one is no black.
const MAX_BLACK_LIGHTNESS: f64 = 50.0;

/// A monitor as an ICC profile describes it.
#[derive(Debug, Clone)]
pub struct IccProfile {
    /// Linear BT.709 to the connection space.
    from_blend: Mat3,
    device: Device,
    /// The luminance the monitor's black has, of its white's.
    black: f64,
    /// What `vcgt` makes of each channel's code values.
    calibration: Option<[Curve; 3]>,
}

/// How a profile takes the connection space's colors to code values.
#[derive(Debug, Clone)]
#[expect(
    clippy::large_enum_variant,
    reason = "a profile has one, and there are few"
)]
enum Device {
    /// To linear light, then through each channel's curve backwards.
    Matrix(Mat3, [Curve; 3]),
    Table(Pipeline),
}

impl IccProfile {
    /// Reads the profile in `bytes`. Fails for one that is not a monitor's of versions 2 to 4,
    /// or whose way to code values cannot be read.
    pub fn parse(bytes: &[u8]) -> Result<Self, IccError> {
        let file = File::parse(bytes)?;
        let table =
            |first: &[u8; 4], second: &[u8; 4]| file.tag(first).or_else(|| file.tag(second));
        let (device, black) = match table(b"B2A1", b"B2A0") {
            Some(tag) => {
                let device = Pipeline::parse(tag, file.pcs, Direction::ToDevice)?;
                // Without the way back, there is nothing to tell the black by.
                let black = match table(b"A2B1", b"A2B0") {
                    Some(tag) => {
                        Pipeline::parse(tag, file.pcs, Direction::FromDevice)?.xyz([0.0; 3])
                    }
                    None => [0.0; 3],
                };
                (Device::Table(device), black)
            }
            None => {
                let (colorants, curves) = matrix(&file)?;
                let black = colorants.apply(curves.each_ref().map(|c| c.apply(0.0)));
                let inverse = (colorants.inverse()).map_err(|_| {
                    IccError::tag(b"rXYZ", TagProblem::Invalid("the primaries span no space"))
                })?;
                (Device::Matrix(inverse, curves), black)
            }
        };
        let calibration = file.tag(b"vcgt").map(Curve::calibration).transpose()?;
        Ok(Self {
            from_blend: rgb_to_pcs(&Primaries::BT709).expect("BT.709 spans a space"),
            device,
            black: usable_black(black[1]),
            calibration,
        })
    }

    /// The code values that show, on this monitor, the color that `rgb` is in kokeWM's SDR
    /// signal (BT.709, D65, gamma 2.2; clamped to [0, 1]).
    pub fn device_codes(&self, rgb: [f64; 3]) -> [f64; 3] {
        let light =
            rgb.map(|v| TransferFunction::Gamma22.decode(koke_color::sanitize(v).clamp(0.0, 1.0)));
        let xyz = self.compensate(self.from_blend.apply(light));
        let codes = match &self.device {
            Device::Matrix(inverse, curves) => {
                let light = inverse.apply(xyz);
                std::array::from_fn(|c| curves[c].invert(light[c]))
            }
            Device::Table(table) => table.device_codes(xyz),
        };
        match &self.calibration {
            Some(curves) => std::array::from_fn(|c| curves[c].apply(codes[c])),
            None => codes,
        }
    }

    /// Black point compensation: the straight line in XYZ that takes black to the monitor's
    /// (as a gray of the same luminance) and white to itself.
    fn compensate(&self, xyz: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| xyz[i] * (1.0 - self.black) + PCS_WHITE[i] * self.black)
    }
}

/// The luminance `y` of a monitor's black if it is one: at least 0, and no lighter than
/// [`MAX_BLACK_LIGHTNESS`].
fn usable_black(y: f64) -> f64 {
    let lightest = pipeline::luminance_of(MAX_BLACK_LIGHTNESS);
    if (0.0..=lightest).contains(&y) {
        y
    } else {
        0.0
    }
}

/// The primaries (columns, relative to D50) and the tone curves of a profile without tables.
fn matrix(file: &File<'_>) -> Result<(Mat3, [Curve; 3]), IccError> {
    let colorants = [b"rXYZ", b"gXYZ", b"bXYZ"].map(|name| file.tag(name));
    let curves = [b"rTRC", b"gTRC", b"bTRC"].map(|name| file.tag(name));
    let ([Some(r), Some(g), Some(b)], [Some(rc), Some(gc), Some(bc)]) = (colorants, curves) else {
        return Err(IccError::NoWayToDevice);
    };
    let [r, g, b] = [r.xyz()?, g.xyz()?, b.xyz()?];
    let curves = [Curve::tone(rc)?, Curve::tone(gc)?, Curve::tone(bc)?];
    Ok((Mat3(std::array::from_fn(|i| [r[i], g[i], b[i]])), curves))
}

impl Tag<'_> {
    /// The first color of an `XYZType`.
    fn xyz(&self) -> Result<[f64; 3], IccError> {
        let mut data = self.of_type(b"XYZ ")?;
        Ok([data.s15f16()?, data.s15f16()?, data.s15f16()?])
    }
}
