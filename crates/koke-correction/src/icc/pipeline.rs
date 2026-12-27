// SPDX-License-Identifier: GPL-3.0-or-later
//! The tables of a profile, between the connection space and the device's code values: `lut8Type`,
//! `lut16Type`, `lutBToAType` and `lutAToBType`, each a chain of curves, matrices and a color
//! table (ICC.1:2022, 10.10 to 10.13).

use koke_color::{Mat3, PCS_WHITE, tetrahedral};

use super::curve::Curve;
use super::file::{Data, IccError, Tag};

/// The profile connection space, in which a profile's tables take or give colors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Pcs {
    Xyz,
    Lab,
}

/// Which way a table goes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    ToDevice,
    FromDevice,
}

/// How a table's [0, 1] says a color of the connection space.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Encoding {
    /// 1 is 1 + 32767/32768.
    Xyz,
    /// L* over 100, a* and b* from -128 to 127.
    Lab,
    /// The 16-bit Lab of `lut16Type`, whatever the profile's version: 0xFF00 is an L* of 100.
    LabOfLut16,
}

/// The most that [`Encoding::Xyz`] can say.
const XYZ_MOST: f64 = 65535.0 / 32768.0;
/// 0xFF00 of 0xFFFF.
const LAB16: f64 = 65280.0 / 65535.0;

impl Encoding {
    fn encode(self, xyz: [f64; 3]) -> [f64; 3] {
        let lab = || {
            let [l, a, b] = lab(xyz);
            [l / 100.0, (a + 128.0) / 255.0, (b + 128.0) / 255.0]
        };
        match self {
            Self::Xyz => xyz.map(|v| v / XYZ_MOST),
            Self::Lab => lab(),
            Self::LabOfLut16 => lab().map(|v| v * LAB16),
        }
    }

    fn decode(self, encoded: [f64; 3]) -> [f64; 3] {
        let xyz_of = |[l, a, b]: [f64; 3]| xyz([l * 100.0, a * 255.0 - 128.0, b * 255.0 - 128.0]);
        match self {
            Self::Xyz => encoded.map(|v| v * XYZ_MOST),
            Self::Lab => xyz_of(encoded),
            Self::LabOfLut16 => xyz_of(encoded.map(|v| v / LAB16)),
        }
    }
}

/// CIELAB of XYZ, both against the connection space's white.
fn lab(xyz: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = std::array::from_fn(|i| {
        let t = xyz[i] / PCS_WHITE[i];
        if t > (24.0_f64 / 116.0).powi(3) {
            t.cbrt()
        } else {
            t * (841.0 / 108.0) + 16.0 / 116.0
        }
    });
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

fn xyz([l, a, b]: [f64; 3]) -> [f64; 3] {
    let y = (l + 16.0) / 116.0;
    let f = [y + a / 500.0, y, y - b / 200.0];
    std::array::from_fn(|i| {
        let t = if f[i] > 24.0 / 116.0 {
            f[i].powi(3)
        } else {
            (f[i] - 16.0 / 116.0) * (108.0 / 841.0)
        };
        t * PCS_WHITE[i]
    })
}

/// The luminance, of white's, of a lightness L*.
pub(super) fn luminance_of(lightness: f64) -> f64 {
    xyz([lightness, 0.0, 0.0])[1]
}

/// One table of a profile.
#[derive(Debug, Clone)]
pub(super) struct Pipeline {
    encoding: Encoding,
    stages: Vec<Stage>,
}

#[derive(Debug, Clone)]
enum Stage {
    Curves([Curve; 3]),
    Matrix(Mat3, [f64; 3]),
    Table(Table),
}

/// Colors at the nodes of a grid, whose last channel varies fastest.
#[derive(Debug, Clone)]
struct Table {
    sizes: [usize; 3],
    nodes: Box<[u16]>,
    /// Between the nodes of a grid over Lab, linear along each axis, as LittleCMS does it: the
    /// grays lie along one of its axes, and not along the diagonal that a tetrahedron keeps.
    over_lab: bool,
}

impl Pipeline {
    pub(super) fn parse(tag: Tag<'_>, pcs: Pcs, direction: Direction) -> Result<Self, IccError> {
        let mut data = tag.data()?;
        let kind = data.kind()?;
        let lab = if kind == *b"mft2" {
            Encoding::LabOfLut16
        } else {
            Encoding::Lab
        };
        let encoding = match pcs {
            Pcs::Xyz => Encoding::Xyz,
            Pcs::Lab => lab,
        };
        // What the table takes: the matrix of the older types is of XYZ alone.
        let takes = (direction == Direction::ToDevice).then_some(pcs);
        let stages = match (&kind, direction) {
            (b"mft1", _) => older(&mut data, 1, takes)?,
            (b"mft2", _) => older(&mut data, 2, takes)?,
            (b"mBA ", Direction::ToDevice) => newer(&mut data, takes)?,
            (b"mAB ", Direction::FromDevice) => {
                let mut stages = newer(&mut data, takes)?;
                stages.reverse();
                stages
            }
            _ => return Err(data.wrong_type(kind)),
        };
        Ok(Self { encoding, stages })
    }

    /// The code values the table ([`Direction::ToDevice`]) gives the color `xyz`.
    pub(super) fn device_codes(&self, xyz: [f64; 3]) -> [f64; 3] {
        self.apply(self.encoding.encode(xyz))
    }

    /// The XYZ of the device's code values `codes` ([`Direction::FromDevice`]).
    pub(super) fn xyz(&self, codes: [f64; 3]) -> [f64; 3] {
        self.encoding.decode(self.apply(codes))
    }

    fn apply(&self, values: [f64; 3]) -> [f64; 3] {
        self.stages.iter().fold(values, |v, stage| match stage {
            Stage::Curves(curves) => std::array::from_fn(|c| curves[c].apply(v[c])),
            Stage::Matrix(matrix, offset) => {
                let v = matrix.apply(v);
                std::array::from_fn(|c| v[c] + offset[c])
            }
            Stage::Table(table) => table.apply(v),
        })
    }
}

/// The channels in and out, which must be three each: RGB and a connection space.
fn three_channels(data: &mut Data<'_>) -> Result<(), IccError> {
    if (data.u8()?, data.u8()?) == (3, 3) {
        Ok(())
    } else {
        Err(data.invalid("it does not take 3 channels to 3"))
    }
}

fn matrix(data: &mut Data<'_>) -> Result<Mat3, IccError> {
    let mut rows = [[0.0; 3]; 3];
    for value in rows.iter_mut().flatten() {
        *value = data.s15f16()?;
    }
    Ok(Mat3(rows))
}

/// `lut8Type` and `lut16Type`, of samples of `width` bytes: a matrix, curves, a color table
/// and curves.
fn older(data: &mut Data<'_>, width: usize, takes: Option<Pcs>) -> Result<Vec<Stage>, IccError> {
    three_channels(data)?;
    let nodes = data.u8()?;
    data.u8()?;
    let matrix = matrix(data)?;
    let (inputs, outputs) = match width {
        1 => (256, 256),
        _ => (data.u16()?, data.u16()?),
    };
    let curves = |data: &mut Data<'_>, count: u16| {
        if count < 2 {
            return Err(data.invalid("its curves have fewer than 2 entries"));
        }
        let mut channel = || data.samples(count.into(), width).map(Curve::Sampled);
        Ok(Stage::Curves([channel()?, channel()?, channel()?]))
    };
    let mut stages = Vec::with_capacity(4);
    if takes == Some(Pcs::Xyz) {
        stages.push(Stage::Matrix(matrix, [0.0; 3]));
    }
    stages.push(curves(data, inputs)?);
    stages.push(Stage::Table(Table::read(data, [nodes; 3], width, takes)?));
    stages.push(curves(data, outputs)?);
    Ok(stages)
}

/// `lutBToAType`: curves (`B`), then perhaps a matrix and its curves (`M`), then perhaps a
/// color table and its curves (`A`). A `lutAToBType` is laid out the same, and goes through
/// them backwards.
fn newer(data: &mut Data<'_>, takes: Option<Pcs>) -> Result<Vec<Stage>, IccError> {
    three_channels(data)?;
    data.u16()?;
    let mut offsets = [0; 5];
    for offset in &mut offsets {
        *offset = data.u32()?;
    }
    let [has_b, has_matrix, has_m, has_table, has_a] = offsets.map(|offset| offset != 0);
    if !has_b || has_matrix != has_m || has_table != has_a {
        return Err(data.invalid("it lacks some of its parts"));
    }
    let part = |offset: u32| (offset != 0).then(|| data.at_offset(offset));
    let curves = |mut data: Data<'_>| {
        let mut channel = || {
            data.align();
            Curve::read(&mut data)
        };
        Ok(Stage::Curves([channel()?, channel()?, channel()?]))
    };
    let [b, matrix_at, m, table, a] = offsets.map(part);
    let parts = [
        b.map(curves),
        matrix_at.map(|mut data| {
            let matrix = matrix(&mut data)?;
            let offset = [data.s15f16()?, data.s15f16()?, data.s15f16()?];
            Ok(Stage::Matrix(matrix, offset))
        }),
        m.map(curves),
        table.map(|mut data| {
            // One byte for each of up to 16 channels, the width of a sample, and padding.
            let sizes = data.bytes(16)?;
            let sizes = [sizes[0], sizes[1], sizes[2]];
            let width = data.u8()?.into();
            data.bytes(3)?;
            Table::read(&mut data, sizes, width, takes).map(Stage::Table)
        }),
        a.map(curves),
    ];
    parts.into_iter().flatten().collect()
}

impl Table {
    fn read(
        data: &mut Data<'_>,
        sizes: [u8; 3],
        width: usize,
        takes: Option<Pcs>,
    ) -> Result<Self, IccError> {
        let sizes = sizes.map(usize::from);
        if sizes.iter().any(|&size| size < 2) {
            return Err(data.invalid("its color table has fewer than 2 nodes an axis"));
        }
        Ok(Self {
            sizes,
            nodes: data.samples(sizes.iter().product::<usize>() * 3, width)?,
            over_lab: takes == Some(Pcs::Lab),
        })
    }

    fn apply(&self, at: [f64; 3]) -> [f64; 3] {
        let node = |[i, j, k]: [usize; 3]| {
            let first = ((i * self.sizes[1] + j) * self.sizes[2] + k) * 3;
            std::array::from_fn(|c| f64::from(self.nodes[first + c]) / f64::from(u16::MAX))
        };
        if self.over_lab {
            trilinear(self.sizes, at, node)
        } else {
            tetrahedral(self.sizes, at, node)
        }
    }
}

/// Interpolates a table of `sizes` nodes an axis (at least 2) at `at` ([0, 1] an axis, clamped),
/// linearly along each of them.
fn trilinear(sizes: [usize; 3], at: [f64; 3], node: impl Fn([usize; 3]) -> [f64; 3]) -> [f64; 3] {
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "at most 255 nodes an axis, and the position is within them"
    )]
    let places: [(usize, f64); 3] = std::array::from_fn(|axis| {
        let last = sizes[axis] - 1;
        let position = koke_color::sanitize(at[axis]).clamp(0.0, 1.0) * last as f64;
        let low = (position as usize).min(last - 1);
        (low, position - low as f64)
    });
    let mut value = [0.0; 3];
    for corner in 0..8 {
        let high: [bool; 3] = std::array::from_fn(|axis| corner >> axis & 1 == 1);
        let weight: f64 = (places.iter().zip(high))
            .map(|(&(_, fraction), high)| if high { fraction } else { 1.0 - fraction })
            .product();
        if weight > 0.0 {
            let v = node(std::array::from_fn(|axis| {
                places[axis].0 + usize::from(high[axis])
            }));
            value = std::array::from_fn(|c| value[c] + v[c] * weight);
        }
    }
    value
}
