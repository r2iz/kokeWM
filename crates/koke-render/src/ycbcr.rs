// SPDX-License-Identifier: GPL-3.0-or-later
//! A 4:2:0 YCbCr picture of codes on the CPU (NV12's 8-bit, P010's 10-bit): its bytes as a
//! dmabuf's color planes hold them, and what the shader path (`texture_color.frag`) samples
//! of it at a buffer point (ADR-029 decision 29): the Y plane with the draw's filter, the CbCr
//! plane bilinearly at the chroma coordinates its location gives (koke-color's
//! `ChromaLocation::chroma_uv` and `ChromaPlane`), both clamped to the edge. It is the CPU
//! side of the start-up check of the YCbCr client formats and of the reference's YCbCr
//! textures; koke-color's `SurfaceDecode::apply` takes the samples from there.

use koke_color::ycbcr::{ChromaLocation, ChromaPlane, CodeDepth};
use koke_geom::{Buffer, Point};

use crate::ops::Filter;

/// A YCbCr picture of `width` x `height` luma codes and `width/2` x `height/2` (Cb, Cr) codes,
/// rows from the top, both sides even (the 4:2:0 buffers kokeWM imports).
#[derive(Clone, Debug, PartialEq)]
pub struct YcbcrPicture {
    width: u32,
    height: u32,
    depth: CodeDepth,
    luma: Vec<u16>,
    chroma: Vec<[u16; 2]>,
    /// The chroma codes as signal values, which [`ChromaPlane`] samples.
    chroma_signal: Vec<[f64; 2]>,
}

impl YcbcrPicture {
    /// The picture of `luma` and `chroma` codes of `depth` bits; `None` for an odd or empty
    /// side, codes past `depth`, or planes of other sizes.
    pub fn new(
        (width, height): (u32, u32),
        depth: CodeDepth,
        luma: Vec<u16>,
        chroma: Vec<[u16; 2]>,
    ) -> Option<Self> {
        let even = |v: u32| v > 0 && v.is_multiple_of(2);
        let samples = |w: u32, h: u32| (w as usize).checked_mul(h as usize);
        let max = depth.max_code();
        let fits = even(width)
            && even(height)
            && samples(width, height) == Some(luma.len())
            && samples(width / 2, height / 2) == Some(chroma.len())
            && luma
                .iter()
                .chain(chroma.iter().flatten())
                .all(|&c| c <= max);
        let max = f64::from(max);
        let chroma_signal = chroma
            .iter()
            .map(|c| c.map(|v| f64::from(v) / max))
            .collect();
        fits.then_some(Self {
            width,
            height,
            depth,
            luma,
            chroma,
            chroma_signal,
        })
    }

    /// The picture made of `luma(x, y)` and `chroma(x, y)` (in their planes' samples).
    pub fn from_fn(
        (width, height): (u32, u32),
        depth: CodeDepth,
        luma: impl Fn(u32, u32) -> u16,
        chroma: impl Fn(u32, u32) -> [u16; 2],
    ) -> Option<Self> {
        let luma = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| luma(x, y))
            .collect();
        let chroma = (0..height / 2)
            .flat_map(|y| (0..width / 2).map(move |x| (x, y)))
            .map(|(x, y)| chroma(x, y))
            .collect();
        Self::new((width, height), depth, luma, chroma)
    }

    /// The size in luma samples.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The bits of the codes.
    #[cfg(any(test, feature = "testing"))]
    pub fn depth(&self) -> CodeDepth {
        self.depth
    }

    /// The bytes of the Y plane and of the CbCr plane, rows tightly packed, as NV12 (a byte
    /// per code) or P010 (a little-endian word per code, the code in its top 10 bits) holds
    /// them: what koke-gpu's `GpuDevice::export_filled_ycbcr` takes.
    pub fn plane_bytes(&self) -> [Vec<u8>; 2] {
        let bytes = |codes: &mut dyn Iterator<Item = u16>| -> Vec<u8> {
            match self.depth {
                CodeDepth::Bits8 => codes.map(|c| c as u8).collect(),
                CodeDepth::Bits10 => codes
                    .flat_map(|c| koke_color::ycbcr::p010_word(c).to_le_bytes())
                    .collect(),
            }
        };
        [
            bytes(&mut self.luma.iter().copied()),
            bytes(&mut self.chroma.iter().flatten().copied()),
        ]
    }

    /// What the shader path samples at buffer point `b` (luma samples, before `y_invert`):
    /// (Y, Cb, Cr, 1) as signal values (code / (2^n − 1); P010's R16 samples brought back,
    /// as the decode's 10-bit rows do), Y with `filter`, Cb and Cr bilinearly where
    /// `location` puts them. `y_invert` stores both planes' rows bottom-up; the chroma
    /// location is the buffer's.
    pub fn sample(
        &self,
        b: Point<f64, Buffer>,
        y_invert: bool,
        filter: Filter,
        location: ChromaLocation,
    ) -> [f64; 4] {
        let max = f64::from(self.depth.max_code());
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let y = if y_invert { h - b.y() } else { b.y() };
        let luma = |x: f64, y: f64| {
            let clamp = |v: f64, len: u32| v.clamp(0.0, f64::from(len - 1)) as u32;
            let (x, y) = (clamp(x, self.width), clamp(y, self.height));
            f64::from(self.luma[y as usize * self.width as usize + x as usize]) / max
        };
        let y_signal = match filter {
            Filter::Nearest => luma(b.x().floor(), y.floor()),
            Filter::Linear | Filter::LinearMipmap => {
                let (fx, fy) = (b.x() - 0.5, y - 0.5);
                let (x0, y0) = (fx.floor(), fy.floor());
                let (wx, wy) = (fx - x0, fy - y0);
                let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
                lerp(
                    lerp(luma(x0, y0), luma(x0 + 1.0, y0), wx),
                    lerp(luma(x0, y0 + 1.0), luma(x0 + 1.0, y0 + 1.0), wx),
                    wy,
                )
            }
        };
        let plane = ChromaPlane::new(self.width / 2, self.height / 2, &self.chroma_signal)
            .expect("the chroma plane has its picture's size");
        let sides = [self.width, self.height]
            .map(|v| std::num::NonZeroU32::new(v).expect("a picture has no empty side"));
        let [cu, cv] = location
            .chroma_uv(sides[0], sides[1])
            .apply([b.x() / w, b.y() / h]);
        let cv = if y_invert { 1.0 - cv } else { cv };
        let [cb, cr] = plane.sample([cu, cv]);
        [y_signal, cb, cr, 1.0]
    }
}

#[cfg(test)]
mod tests {
    use koke_color::ycbcr::{ChromaLocation, CodeDepth};
    use koke_geom::Point;

    use super::YcbcrPicture;
    use crate::ops::Filter;

    fn picture(depth: CodeDepth) -> YcbcrPicture {
        YcbcrPicture::from_fn(
            (4, 4),
            depth,
            |x, y| (y * 4 + x) as u16 * 10,
            |x, y| [100 + (y * 2 + x) as u16 * 20, 200 - (y * 2 + x) as u16 * 20],
        )
        .expect("a picture")
    }

    #[test]
    fn pictures_have_even_sides_and_codes_of_their_depth() {
        assert!(YcbcrPicture::from_fn((3, 4), CodeDepth::Bits8, |_, _| 0, |_, _| [0; 2]).is_none());
        assert!(
            YcbcrPicture::from_fn((4, 4), CodeDepth::Bits8, |_, _| 256, |_, _| [0; 2]).is_none()
        );
        assert!(
            YcbcrPicture::from_fn((4, 4), CodeDepth::Bits10, |_, _| 1023, |_, _| [0; 2]).is_some()
        );
        assert!(
            YcbcrPicture::new((4, 4), CodeDepth::Bits8, vec![0; 15], vec![[0; 2]; 4]).is_none()
        );
    }

    /// CP-M5b-3 J2-2: sides whose product passes u32 do not wrap to the length of empty
    /// planes.
    #[test]
    fn sides_past_u32_are_no_picture() {
        for side in [65536, 131072] {
            assert!(
                YcbcrPicture::new((side, side), CodeDepth::Bits8, Vec::new(), Vec::new()).is_none(),
                "{side}"
            );
        }
    }

    /// NV12 holds a byte per code, P010 the code in the top 10 bits of a little-endian word;
    /// CbCr pairs interleave, Cb first.
    #[test]
    fn plane_bytes_are_nv12s_and_p010s() {
        let [y, c] = picture(CodeDepth::Bits8).plane_bytes();
        assert_eq!((y.len(), c.len()), (16, 8));
        assert_eq!(&y[..3], &[0, 10, 20]);
        assert_eq!(&c[..4], &[100, 200, 120, 180]);
        let [y, c] = picture(CodeDepth::Bits10).plane_bytes();
        assert_eq!((y.len(), c.len()), (32, 16));
        assert_eq!(u16::from_le_bytes([y[2], y[3]]), 10 << 6);
        assert_eq!(u16::from_le_bytes([c[0], c[1]]), 100 << 6);
    }

    /// At a luma texel center, Y is the texel's code; the chroma sample of type 1 (centered)
    /// at the top-left 2 x 2 block's middle is that block's chroma, and type 2's (co-sited)
    /// at luma (0, 0) is it too. Between columns, type 0 mixes it with its right neighbour.
    #[test]
    fn samples_are_the_codes_where_the_location_puts_the_chroma() {
        let p = picture(CodeDepth::Bits8);
        let at = |x: f64, y: f64, loc| p.sample(Point::new(x, y), false, Filter::Nearest, loc);
        let s = at(1.5, 2.5, ChromaLocation::Type1);
        assert_eq!(s[0], 90.0 / 255.0);
        assert_eq!(at(1.0, 1.0, ChromaLocation::Type1)[1], 100.0 / 255.0);
        assert_eq!(
            at(0.5, 0.5, ChromaLocation::Type2)[1..3],
            [100.0 / 255.0, 200.0 / 255.0]
        );
        // Type 0 at luma (1.5, 1.0): chroma u = 0.5 (between columns 0 and 1), v = 0.5.
        let mixed = at(1.5, 1.0, ChromaLocation::Type0)[1];
        assert!((mixed - 110.0 / 255.0).abs() < 1e-12, "{mixed}");
    }

    /// Bottom-up rows put buffer row 0 at the stored bottom, for both planes.
    #[test]
    fn y_invert_reads_both_planes_bottom_up() {
        let p = picture(CodeDepth::Bits8);
        let up = p.sample(
            Point::new(0.5, 0.5),
            true,
            Filter::Nearest,
            ChromaLocation::Type2,
        );
        assert_eq!(up[0], 120.0 / 255.0);
        let down = p.sample(
            Point::new(0.5, 3.5),
            false,
            Filter::Nearest,
            ChromaLocation::Type2,
        );
        assert_eq!(up[0], down[0]);
        let flipped = p.sample(
            Point::new(1.0, 3.0),
            true,
            Filter::Nearest,
            ChromaLocation::Type1,
        );
        assert_eq!(flipped[1], 100.0 / 255.0);
    }
}
