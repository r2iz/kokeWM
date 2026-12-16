// SPDX-License-Identifier: GPL-3.0-or-later
//! 8-bit and 10-bit images in the DRM formats of the renderer.

use std::io::{self, Write};
use std::path::Path;

use koke_gpu::Fourcc;

/// An 8-bit image in a DRM format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image8 {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The row pitch in bytes.
    pub stride: u32,
    /// The pixel format.
    pub format: Fourcc,
    /// The pixels.
    pub bytes: Vec<u8>,
}

impl Image8 {
    /// A tightly packed image whose pixel (x, y) has the channels `rgba(x, y)` (red,
    /// green, blue, alpha; for X formats the alpha is stored in the ignored byte).
    ///
    /// Panics on a format the reference does not support.
    pub fn from_fn(
        width: u32,
        height: u32,
        format: Fourcc,
        mut rgba: impl FnMut(u32, u32) -> [u8; 4],
    ) -> Self {
        let layout = Layout::of(format);
        let stride = width.checked_mul(4).expect("image row fits in u32");
        let mut bytes = vec![0; stride as usize * height as usize];
        for y in 0..height {
            for x in 0..width {
                let at = y as usize * stride as usize + x as usize * 4;
                layout.store(&mut bytes[at..at + 4], rgba(x, y));
            }
        }
        Self {
            width,
            height,
            stride,
            format,
            bytes,
        }
    }

    /// The channels of pixel (x, y): red, green, blue, alpha (for X formats, the byte
    /// stored in place of alpha).
    pub fn rgba(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(
            x < self.width && y < self.height,
            "({x}, {y}) is outside the image"
        );
        let at = y as usize * self.stride as usize + x as usize * 4;
        Layout::of(self.format).load(&self.bytes[at..at + 4])
    }
}

/// Where the channels of a 4-byte DRM format lie in memory.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    /// The byte offsets of red, green, blue and alpha.
    offsets: [usize; 4],
    /// The alpha byte is ignored (X formats): the pixel is opaque.
    pub(super) opaque: bool,
}

impl Layout {
    /// The layout of `format`; panics on a format the reference does not support.
    pub(super) fn of(format: Fourcc) -> Self {
        Self::get(format)
            .unwrap_or_else(|| panic!("format {format:?} is not supported by the reference"))
    }

    /// The layout of `format`, or `None` if it is not an 8-bit format.
    pub(super) fn get(format: Fourcc) -> Option<Self> {
        // DRM formats name the channels of a little-endian 32-bit word, most significant
        // first: ARGB8888 is B, G, R, A in memory.
        let (offsets, opaque) = match format {
            Fourcc::ARGB8888 => ([2, 1, 0, 3], false),
            Fourcc::XRGB8888 => ([2, 1, 0, 3], true),
            Fourcc::ABGR8888 => ([0, 1, 2, 3], false),
            Fourcc::XBGR8888 => ([0, 1, 2, 3], true),
            _ => return None,
        };
        Some(Self { offsets, opaque })
    }

    /// Writes red, green, blue, alpha into one pixel's bytes.
    pub(super) fn store(self, pixel: &mut [u8], rgba: [u8; 4]) {
        for (offset, value) in self.offsets.into_iter().zip(rgba) {
            pixel[offset] = value;
        }
    }

    /// Reads red, green, blue, alpha from one pixel's bytes.
    pub(super) fn load(self, pixel: &[u8]) -> [u8; 4] {
        self.offsets.map(|offset| pixel[offset])
    }
}

/// A 10-bit image in a 2:10:10:10 DRM format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image10 {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The row pitch in bytes.
    pub stride: u32,
    /// The pixel format.
    pub format: Fourcc,
    /// The pixels.
    pub bytes: Vec<u8>,
}

impl Image10 {
    /// The largest code of a color component.
    pub const MAX_COLOR: u16 = 1023;
    /// The largest code of alpha.
    pub const MAX_ALPHA: u16 = 3;

    /// A tightly packed image whose pixel (x, y) has the codes `rgba(x, y)`: red, green,
    /// blue in 0..=1023 and alpha in 0..=3 (for X formats the alpha is stored in the ignored
    /// bits).
    ///
    /// Panics on a format the reference does not support or a code out of range.
    pub fn from_fn(
        width: u32,
        height: u32,
        format: Fourcc,
        mut rgba: impl FnMut(u32, u32) -> [u16; 4],
    ) -> Self {
        let layout = Layout10::of(format);
        let stride = width.checked_mul(4).expect("image row fits in u32");
        let mut bytes = vec![0; stride as usize * height as usize];
        for y in 0..height {
            for x in 0..width {
                let at = y as usize * stride as usize + x as usize * 4;
                layout.store(&mut bytes[at..at + 4], rgba(x, y));
            }
        }
        Self {
            width,
            height,
            stride,
            format,
            bytes,
        }
    }

    /// The codes of pixel (x, y): red, green, blue, alpha (for X formats, the bits stored in
    /// place of alpha).
    pub fn rgba(&self, x: u32, y: u32) -> [u16; 4] {
        assert!(
            x < self.width && y < self.height,
            "({x}, {y}) is outside the image"
        );
        let at = y as usize * self.stride as usize + x as usize * 4;
        Layout10::of(self.format).load(&self.bytes[at..at + 4])
    }
}

/// Where the channels of a 2:10:10:10 DRM format lie in its little-endian 32-bit word.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Layout10 {
    /// The bit offsets of red, green, blue and alpha.
    shifts: [u32; 4],
    /// The alpha bits are ignored (X formats): the pixel is opaque.
    pub(super) opaque: bool,
}

impl Layout10 {
    /// The layout of `format`; panics on a format the reference does not support.
    pub(super) fn of(format: Fourcc) -> Self {
        Self::get(format)
            .unwrap_or_else(|| panic!("format {format:?} is not a 10-bit format of the reference"))
    }

    /// The layout of `format`, or `None` if it is not a 2:10:10:10 format.
    pub(super) fn get(format: Fourcc) -> Option<Self> {
        let (shifts, opaque) = match format {
            Fourcc::ARGB2101010 => ([20, 10, 0, 30], false),
            Fourcc::XRGB2101010 => ([20, 10, 0, 30], true),
            Fourcc::ABGR2101010 => ([0, 10, 20, 30], false),
            Fourcc::XBGR2101010 => ([0, 10, 20, 30], true),
            _ => return None,
        };
        Some(Self { shifts, opaque })
    }

    /// Writes red, green, blue, alpha into one pixel's bytes.
    pub(super) fn store(self, pixel: &mut [u8], rgba: [u16; 4]) {
        let max = [Image10::MAX_COLOR; 3]
            .into_iter()
            .chain([Image10::MAX_ALPHA]);
        let mut word = 0u32;
        for ((shift, code), max) in self.shifts.into_iter().zip(rgba).zip(max) {
            assert!(code <= max, "code {code} is out of range (max {max})");
            word |= u32::from(code) << shift;
        }
        pixel.copy_from_slice(&word.to_le_bytes());
    }

    /// Reads red, green, blue, alpha from one pixel's bytes.
    pub(super) fn load(self, pixel: &[u8]) -> [u16; 4] {
        let word = u32::from_le_bytes(pixel.try_into().expect("a pixel is 4 bytes"));
        let masks = [0x3ff, 0x3ff, 0x3ff, 0x3];
        std::array::from_fn(|c| ((word >> self.shifts[c]) & masks[c]) as u16)
    }
}

/// Writes `img` as a binary PPM: red, green, blue; alpha is dropped.
pub fn write_ppm(path: &Path, img: &Image8) -> io::Result<()> {
    let mut out = format!("P6\n{} {}\n255\n", img.width, img.height).into_bytes();
    for y in 0..img.height {
        for x in 0..img.width {
            let [r, g, b, _] = img.rgba(x, y);
            out.extend([r, g, b]);
        }
    }
    std::fs::File::create(path)?.write_all(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMATS: [Fourcc; 4] = [
        Fourcc::ARGB8888,
        Fourcc::XRGB8888,
        Fourcc::ABGR8888,
        Fourcc::XBGR8888,
    ];

    fn pattern(x: u32, y: u32) -> [u8; 4] {
        [x as u8, y as u8, (x + y) as u8, 200]
    }

    #[test]
    fn from_fn_and_rgba_round_trip_for_all_formats() {
        for format in FORMATS {
            let img = Image8::from_fn(3, 2, format, pattern);
            assert_eq!((img.stride, img.bytes.len()), (12, 24), "{format:?}");
            for y in 0..2 {
                for x in 0..3 {
                    assert_eq!(img.rgba(x, y), pattern(x, y), "{format:?} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn byte_order_follows_drm_little_endian() {
        let px = |format| Image8::from_fn(1, 1, format, |_, _| [1, 2, 3, 4]).bytes;
        assert_eq!(px(Fourcc::ARGB8888), [3, 2, 1, 4]);
        assert_eq!(px(Fourcc::XRGB8888), [3, 2, 1, 4]);
        assert_eq!(px(Fourcc::ABGR8888), [1, 2, 3, 4]);
        assert_eq!(px(Fourcc::XBGR8888), [1, 2, 3, 4]);
    }

    #[test]
    fn x_formats_are_opaque() {
        assert!(Layout::of(Fourcc::XRGB8888).opaque);
        assert!(Layout::of(Fourcc::XBGR8888).opaque);
        assert!(!Layout::of(Fourcc::ARGB8888).opaque);
        assert!(!Layout::of(Fourcc::ABGR8888).opaque);
    }

    #[test]
    fn rgba_honors_the_stride() {
        let mut img = Image8::from_fn(2, 2, Fourcc::ABGR8888, pattern);
        let padded: Vec<u8> = img
            .bytes
            .chunks(8)
            .flat_map(|row| row.iter().copied().chain([0xee; 4]))
            .collect();
        img.stride = 12;
        img.bytes = padded;
        assert_eq!(img.rgba(1, 1), pattern(1, 1));
    }

    #[test]
    #[should_panic(expected = "not supported")]
    fn unsupported_format_panics() {
        let _ = Layout::of(Fourcc(u32::from_le_bytes(*b"NV12")));
    }

    const FORMATS_10: [Fourcc; 4] = [
        Fourcc::ARGB2101010,
        Fourcc::XRGB2101010,
        Fourcc::ABGR2101010,
        Fourcc::XBGR2101010,
    ];

    #[test]
    fn image10_from_fn_and_rgba_round_trip_for_all_formats() {
        let pattern = |x: u32, y: u32| [x as u16 * 300, 1023 - y as u16, 512, (x + y) as u16 % 4];
        for format in FORMATS_10 {
            let img = Image10::from_fn(3, 2, format, pattern);
            assert_eq!((img.stride, img.bytes.len()), (12, 24), "{format:?}");
            for y in 0..2 {
                for x in 0..3 {
                    assert_eq!(img.rgba(x, y), pattern(x, y), "{format:?} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn image10_packs_drm_2101010_little_endian() {
        let word = |format| {
            let img = Image10::from_fn(1, 1, format, |_, _| [0x3ff, 0x155, 0x001, 2]);
            u32::from_le_bytes(img.bytes[..4].try_into().unwrap())
        };
        // A in 31:30, then R, G, B from bit 29 down (ARGB), or B, G, R (ABGR).
        let argb = (2 << 30) | (0x3ff << 20) | (0x155 << 10) | 0x001;
        let abgr = (2 << 30) | (0x001 << 20) | (0x155 << 10) | 0x3ff;
        assert_eq!(word(Fourcc::ARGB2101010), argb);
        assert_eq!(word(Fourcc::XRGB2101010), argb);
        assert_eq!(word(Fourcc::ABGR2101010), abgr);
        assert_eq!(word(Fourcc::XBGR2101010), abgr);
        assert!(Layout10::of(Fourcc::XRGB2101010).opaque);
        assert!(!Layout10::of(Fourcc::ABGR2101010).opaque);
        assert_eq!(Layout10::get(Fourcc::ARGB8888), None);
    }

    #[test]
    #[should_panic(expected = "out of range")]
    fn image10_refuses_codes_out_of_range() {
        let _ = Image10::from_fn(1, 1, Fourcc::XRGB2101010, |_, _| [1024, 0, 0, 0]);
    }

    #[test]
    fn write_ppm_writes_rgb() {
        let dir = std::env::temp_dir().join(format!("koke-render-ppm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("img.ppm");
        let img = Image8::from_fn(2, 1, Fourcc::XRGB8888, |x, _| [10 + x as u8, 20, 30, 0]);
        write_ppm(&path, &img).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let mut expected = b"P6\n2 1\n255\n".to_vec();
        expected.extend([10, 20, 30, 11, 20, 30]);
        assert_eq!(bytes, expected);
    }
}
