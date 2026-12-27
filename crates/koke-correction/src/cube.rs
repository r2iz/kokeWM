// SPDX-License-Identifier: GPL-3.0-or-later
//! `.cube` files: 3D LUTs as text (Adobe's Cube LUT Specification 1.0, and the range line of
//! DaVinci Resolve's). A LUT takes the signal of the picture to the signal to show.
//!
//! What the numbers mean is never guessed: a keyword that is not known fails the file, and so
//! does a 1D table.

use std::ops::RangeInclusive;

use koke_color::{Lut3, tetrahedral};

/// How many nodes an axis a file may have.
const SIZES: RangeInclusive<usize> = 2..=256;

/// How much of an unknown keyword is told.
const TOLD: usize = 32;

/// The 3D LUT of a `.cube` file.
#[derive(Debug, Clone, PartialEq)]
pub struct CubeLut {
    size: usize,
    /// The inputs of the first node and of the last, a channel each.
    domain: [[f64; 3]; 2],
    /// Within the signal ([0, 1]); red's steps fastest, then green's, then blue's.
    nodes: Vec<[f32; 3]>,
}

/// Why a file is no 3D LUT that can be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CubeError {
    /// A curve a channel, alone or before a 3D table.
    #[error("it has a 1D table, and only a 3D one can be used")]
    OneDimensional,
    /// Nothing says how many nodes there are.
    #[error("it has no LUT_3D_SIZE before its colors")]
    NoSize,
    /// The table is cut short, or goes on.
    #[error("it needs {needed} colors for its LUT_3D_SIZE, and has {found}")]
    Colors {
        /// What the size needs.
        needed: usize,
        /// What the file has.
        found: usize,
    },
    /// The first node's input is not below the last one's.
    #[error("its domain is empty")]
    Domain,
    /// A line that cannot be read.
    #[error("line {line}: {problem}")]
    Line {
        /// Counted from 1.
        line: usize,
        /// What is wrong with it.
        problem: CubeLineProblem,
    },
}

/// What is wrong with a line of a `.cube` file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CubeLineProblem {
    /// It might change what the numbers mean.
    #[error("the keyword {0} is not known")]
    Unknown(String),
    /// The settings come before the table.
    #[error("a keyword after the first color")]
    AfterTable,
    /// The size of the table.
    #[error("LUT_3D_SIZE must be a whole number from {} to {}", SIZES.start(), SIZES.end())]
    Size,
    /// So many numbers belong there, each within the range of an `f32`.
    #[error("{0} numbers must be here")]
    Numbers(usize),
}

impl CubeLut {
    /// Reads the file in `bytes`. Its text may be in any encoding that contains ASCII: only
    /// its title and its comments can have other characters, and they are not read. Colors past
    /// the ends of the signal are cut there.
    pub fn parse(bytes: &[u8]) -> Result<Self, CubeError> {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let mut size = None;
        let mut domain = [[0.0; 3], [1.0; 3]];
        let mut nodes = Vec::new();
        let mut found = 0;
        for (index, line) in bytes.split(|&b| b == b'\n').enumerate() {
            let line = line.trim_ascii();
            let failed = |problem| CubeError::Line {
                line: index + 1,
                problem,
            };
            let Some(&first) = line.first().filter(|&&b| b != b'#') else {
                continue;
            };
            if !first.is_ascii_alphabetic() {
                let needed = size.map(nodes_of).ok_or(CubeError::NoSize)?;
                let color = numbers(line).map_err(failed)?;
                found += 1;
                if found <= needed {
                    #[expect(clippy::cast_possible_truncation, reason = "far finer than a signal")]
                    nodes.push(color.map(|v| v.clamp(0.0, 1.0) as f32));
                }
                continue;
            }
            if found > 0 {
                return Err(failed(CubeLineProblem::AfterTable));
            }
            let end = line.iter().position(u8::is_ascii_whitespace);
            let (keyword, value) = line.split_at(end.unwrap_or(line.len()));
            match keyword {
                b"TITLE" => {}
                b"LUT_3D_SIZE" => {
                    size = Some(read_size(value).ok_or_else(|| failed(CubeLineProblem::Size))?);
                }
                b"DOMAIN_MIN" => domain[0] = numbers(value).map_err(failed)?,
                b"DOMAIN_MAX" => domain[1] = numbers(value).map_err(failed)?,
                b"LUT_3D_INPUT_RANGE" => {
                    domain = numbers::<2>(value).map_err(failed)?.map(|v| [v; 3]);
                }
                b"LUT_1D_SIZE" => return Err(CubeError::OneDimensional),
                _ => return Err(failed(CubeLineProblem::Unknown(told(keyword)))),
            }
        }
        let size = size.ok_or(CubeError::NoSize)?;
        let needed = nodes_of(size);
        if found != needed {
            return Err(CubeError::Colors { needed, found });
        }
        if (0..3).any(|c| domain[0][c] >= domain[1][c]) {
            return Err(CubeError::Domain);
        }
        Ok(Self {
            size,
            domain,
            nodes,
        })
    }

    /// What the LUT makes of `rgb`, tetrahedrally interpolated. Past the domain's ends, the
    /// nodes there hold; NaN is read as the first.
    pub fn apply(&self, rgb: [f64; 3]) -> [f64; 3] {
        let [min, max] = self.domain;
        let at = std::array::from_fn(|c| (rgb[c] - min[c]) / (max[c] - min[c]));
        let n = self.size;
        tetrahedral([n; 3], at, |[r, g, b]| {
            self.nodes[r + n * (g + n * b)].map(f64::from)
        })
    }

    /// The size of the [`Lut3`] that has this LUT's nodes for its own, if there is one.
    pub(crate) fn exact_size(&self) -> Option<usize> {
        let over_signal = self.domain == [[0.0; 3], [1.0; 3]];
        (over_signal && Lut3::SIZES.contains(&self.size)).then_some(self.size)
    }
}

fn nodes_of(size: usize) -> usize {
    size.pow(3)
}

/// The number after `LUT_3D_SIZE`, if a table may have it.
fn read_size(value: &[u8]) -> Option<usize> {
    let size = str::from_utf8(value).ok()?.trim_ascii().parse().ok()?;
    SIZES.contains(&size).then_some(size)
}

/// The `N` numbers that `line` consists of, each one that an `f32` can hold.
fn numbers<const N: usize>(line: &[u8]) -> Result<[f64; N], CubeLineProblem> {
    let read = || {
        let mut words = str::from_utf8(line).ok()?.split_ascii_whitespace();
        let mut numbers = [0.0; N];
        for number in &mut numbers {
            *number = words
                .next()?
                .parse()
                .ok()
                .filter(|v: &f64| v.abs() <= f32::MAX.into())?;
        }
        words.next().is_none().then_some(numbers)
    };
    read().ok_or(CubeLineProblem::Numbers(N))
}

/// `keyword` for a message: in ASCII, and cut short.
fn told(keyword: &[u8]) -> String {
    let mut told = keyword[..keyword.len().min(TOLD)]
        .escape_ascii()
        .to_string();
    if keyword.len() > TOLD {
        told.push_str("...");
    }
    told
}
