// SPDX-License-Identifier: GPL-3.0-or-later
//! The image of a sky read from a PNG file the user names: untrusted, so its size is checked
//! before anything is allocated for it, and read row by row into a texture no larger than
//! [`MAX_WIDTH`] by [`MAX_HEIGHT`], each side averaged down on its own. It takes as long as
//! the image is large: never on the main loop.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use koke_render::ops::SkyWrap;
use png::{BitDepth, ColorType, Decoder, Limits, Transformations};
use rustix::fs::OFlags;

use crate::config::SkydomeConfig;

/// The widest texture of a sky: a 4K output shows a whole turn at half of its resolution, a
/// mirrored half turn at all of it.
pub(crate) const MAX_WIDTH: u32 = 8192;
/// The tallest: a 4K output shows its half turn at its resolution.
pub(crate) const MAX_HEIGHT: u32 = 4096;
/// The longest side of a file's image.
const MAX_SOURCE_SIDE: u32 = 16384;
/// The most pixels of a file's image: twice as wide and high as the texture.
const MAX_SOURCE_PIXELS: u64 = 4 * MAX_WIDTH as u64 * MAX_HEIGHT as u64;
/// The largest file.
const MAX_FILE_BYTES: u64 = 512 << 20;
/// What the decoder may hold besides the row it reads.
const DECODER_BYTES: usize = 16 << 20;

/// A sky's texture before it is on the GPU: premultiplied RGBA8, rows from straight up to
/// straight down, tightly packed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SkyImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Every pixel is opaque.
    pub(crate) opaque: bool,
    pub(crate) pixels: Vec<u8>,
}

/// Why a file is no sky.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SkyImageError {
    #[error("HOME is not set")]
    NoHome,
    #[error("{0}")]
    Read(#[from] io::Error),
    #[error("it is not a regular file")]
    NotAFile,
    #[error("the file is larger than {} MiB", MAX_FILE_BYTES >> 20)]
    FileTooLarge,
    #[error("not a PNG image that can be read: {0}")]
    Png(#[from] png::DecodingError),
    #[error(
        "the image is {width}x{height}: more than {MAX_SOURCE_SIDE} pixels on a side, or than \
         {} megapixels",
        MAX_SOURCE_PIXELS / 1_000_000
    )]
    TooLarge { width: u32, height: u32 },
    #[error("interlaced PNG images are not read: save it without interlacing")]
    Interlaced,
    #[error("there is no memory for the image")]
    NoMemory,
}

/// Reads the sky that the configuration names.
pub(crate) fn read(of: &SkydomeConfig) -> Result<SkyImage, SkyImageError> {
    let path = match of.texture.strip_prefix("~") {
        Ok(from_home) => {
            let home = std::env::var_os("HOME").ok_or(SkyImageError::NoHome)?;
            PathBuf::from(home).join(from_home)
        }
        Err(_) => of.texture.clone(),
    };
    load(&path, wrap(of))
}

/// How the image of the sky `of` goes round.
pub(super) fn wrap(of: &SkydomeConfig) -> SkyWrap {
    if of.mirror {
        SkyWrap::Mirrored
    } else {
        SkyWrap::Around
    }
}

/// Reads the sky of the PNG file `path`, to go round as `wrap` says.
fn load(path: &Path, wrap: SkyWrap) -> Result<SkyImage, SkyImageError> {
    let mut decoder = Decoder::new_with_limits(
        BufReader::new(open(path)?),
        Limits {
            bytes: DECODER_BYTES,
        },
    );
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let info = decoder.read_header_info()?;
    let (width, height) = info.size();
    if info.interlaced {
        return Err(SkyImageError::Interlaced);
    }
    let pixels = u64::from(width) * u64::from(height);
    if width.max(height) > MAX_SOURCE_SIDE || pixels > MAX_SOURCE_PIXELS {
        return Err(SkyImageError::TooLarge { width, height });
    }
    let mut reader = decoder.read_info()?;
    let samples = match reader.output_color_type() {
        (ColorType::Grayscale, BitDepth::Eight) => Samples::Gray,
        (ColorType::GrayscaleAlpha, BitDepth::Eight) => Samples::GrayAlpha,
        (ColorType::Rgb, BitDepth::Eight) => Samples::Rgb,
        (ColorType::Rgba, BitDepth::Eight) => Samples::Rgba,
        (color, depth) => unreachable!("EXPAND and STRIP_16 leave no {color:?} of {depth:?}"),
    };
    let mut shrunk = Shrink::new((width, height), wrap)?;
    while let Some(row) = reader.next_row()? {
        shrunk.row(row.data(), samples);
    }
    // The rows end before the file does: a file cut after them is no whole image either.
    reader.finish()?;
    Ok(shrunk.finish())
}

/// The regular file at `path`, no larger than a sky's may be. Opening does not wait for a
/// writer, should it be a FIFO.
fn open(path: &Path) -> Result<File, SkyImageError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(OFlags::NONBLOCK.bits().cast_signed())
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(SkyImageError::NotAFile);
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(SkyImageError::FileTooLarge);
    }
    Ok(file)
}

/// What the bytes of a decoded pixel are.
#[derive(Copy, Clone, Debug)]
enum Samples {
    Gray,
    GrayAlpha,
    Rgb,
    Rgba,
}

impl Samples {
    /// The pixels of `row`, premultiplied, 0 to 255.
    fn premultiplied(self, row: &[u8]) -> impl Iterator<Item = [f32; 4]> {
        let bytes = match self {
            Self::Gray => 1,
            Self::GrayAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        };
        row.chunks_exact(bytes).map(move |p| {
            let (color, alpha) = match self {
                Self::Gray => ([p[0]; 3], 255),
                Self::GrayAlpha => ([p[0]; 3], p[1]),
                Self::Rgb => ([p[0], p[1], p[2]], 255),
                Self::Rgba => ([p[0], p[1], p[2]], p[3]),
            };
            let a = f32::from(alpha);
            let [r, g, b] = color.map(|c| f32::from(c) * a / 255.0);
            [r, g, b, a]
        })
    }
}

/// How the pixels of one side fall on the fewer pixels it is averaged to.
#[derive(Copy, Clone, Debug)]
struct Side {
    from: u32,
    to: u32,
}

impl Side {
    /// The pixel that `at` falls on, its share there, and its share on the next one. The
    /// shares of all that fall on a pixel add up to one.
    fn shares(self, at: u32) -> (usize, f32, f32) {
        let (from, to) = (u64::from(self.from), u64::from(self.to));
        let start = u64::from(at) * to;
        let pixel = start / from;
        // In parts of a source pixel's `to`, of which a pixel holds `from`.
        let room = (pixel + 1) * from - start;
        let here = room.min(to);
        let share = |part: u64| part as f32 / from as f32;
        (pixel as usize, share(here), share(to - here))
    }
}

/// An image read row by row and averaged down to what a sky's texture may be.
struct Shrink {
    across: Side,
    down: Side,
    /// The texture's last column repeats its first.
    repeats: bool,
    /// The rows read.
    read: u32,
    /// The sums of the row that is being filled, and of the one after it.
    sums: [Vec<[f32; 4]>; 2],
    opaque: bool,
    pixels: Vec<u8>,
}

impl Shrink {
    fn new((width, height): (u32, u32), wrap: SkyWrap) -> Result<Self, SkyImageError> {
        let repeats = wrap == SkyWrap::Around;
        let across = Side {
            from: width,
            to: width.min(MAX_WIDTH - u32::from(repeats)),
        };
        let down = Side {
            from: height,
            to: height.min(MAX_HEIGHT),
        };
        let mut pixels = Vec::new();
        let texture_width = across.to as usize + usize::from(repeats);
        pixels
            .try_reserve_exact(texture_width * down.to as usize * 4)
            .map_err(|_| SkyImageError::NoMemory)?;
        // A pixel may give the last one's next a share of nothing.
        let sums = || vec![[0.0; 4]; across.to as usize + 1];
        Ok(Self {
            across,
            down,
            repeats,
            read: 0,
            sums: [sums(), sums()],
            opaque: true,
            pixels,
        })
    }

    /// Adds the next row of the image.
    fn row(&mut self, row: &[u8], samples: Samples) {
        if self.read == self.down.from {
            return;
        }
        let (at, here, next) = self.down.shares(self.read);
        self.read += 1;
        for (x, pixel) in (0..self.across.from).zip(samples.premultiplied(row)) {
            let (to, share, rest) = self.across.shares(x);
            for (sums, down) in self.sums.iter_mut().zip([here, next]) {
                for (c, v) in pixel.iter().enumerate() {
                    sums[to][c] += v * share * down;
                    sums[to + 1][c] += v * rest * down;
                }
            }
        }
        // The row is whole once the next one falls on another.
        let whole = self.read == self.down.from || self.down.shares(self.read).0 > at;
        if whole {
            self.push_row();
        }
    }

    /// Rounds the row that is filled into the texture, and goes on to the next.
    fn push_row(&mut self) {
        let start = self.pixels.len();
        let [filled, next] = &mut self.sums;
        for sum in &filled[..self.across.to as usize] {
            let pixel = sum.map(|v| (v + 0.5) as u8);
            self.opaque &= pixel[3] == 255;
            self.pixels.extend_from_slice(&pixel);
        }
        if self.repeats {
            self.pixels.extend_from_within(start..start + 4);
        }
        filled.fill([0.0; 4]);
        std::mem::swap(filled, next);
    }

    fn finish(self) -> SkyImage {
        SkyImage {
            width: self.across.to + u32::from(self.repeats),
            height: self.down.to,
            opaque: self.opaque,
            pixels: self.pixels,
        }
    }
}

#[cfg(test)]
mod tests;
