// SPDX-License-Identifier: GPL-3.0-or-later
//! RGB images: grim's captures (binary PPM) and the pictures a capture must show.

use std::fmt;

/// An 8-bit RGB image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RgbImage {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

/// A rectangle of pixels.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

/// How an image differs from the picture it should show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Diff {
    /// The largest difference of one channel.
    pub(crate) max: u8,
    /// Pixels with any difference (or outside the image).
    pub(crate) differing: usize,
    /// The first differing pixel.
    pub(crate) first: Option<Mismatch>,
}

/// A pixel that differs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mismatch {
    pub(crate) at: (u32, u32),
    /// Black outside the image.
    pub(crate) found: [u8; 3],
    pub(crate) expected: [u8; 3],
}

impl Diff {
    /// True if every pixel is equal.
    pub(crate) fn is_exact(&self) -> bool {
        self.differing == 0
    }
}

impl fmt::Display for Diff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "max diff {}, {} pixels differ", self.max, self.differing)?;
        if let Some(Mismatch {
            at: (x, y),
            found,
            expected,
        }) = self.first
        {
            write!(
                f,
                ", first at ({x}, {y}): {found:?} instead of {expected:?}"
            )?;
        }
        Ok(())
    }
}

impl RgbImage {
    /// An image whose pixel at (x, y) is `pixel(x, y)`.
    pub(crate) fn from_fn(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Self {
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height {
            for x in 0..width {
                rgb.extend_from_slice(&pixel(x, y));
            }
        }
        Self { width, height, rgb }
    }

    /// Parses a binary PPM (`P6`, maximum value 255), as `grim -t ppm` writes.
    pub(crate) fn from_ppm(bytes: &[u8]) -> Result<Self, String> {
        let mut rest = bytes;
        let mut fields = [0u32; 3];
        let magic = next_token(&mut rest).ok_or("an empty PPM")?;
        if magic != b"P6" {
            return Err(format!(
                "not a binary PPM: {:?}",
                String::from_utf8_lossy(magic)
            ));
        }
        for field in &mut fields {
            let token = next_token(&mut rest).ok_or("a truncated PPM header")?;
            *field = std::str::from_utf8(token)
                .ok()
                .and_then(|t| t.parse().ok())
                .ok_or_else(|| format!("a bad PPM header field {token:?}"))?;
        }
        let [width, height, max] = fields;
        if max != 255 {
            return Err(format!("a PPM with maximum value {max}"));
        }
        // One whitespace byte ends the header.
        let data = rest.get(1..).ok_or("a PPM without pixels")?;
        let len = width as usize * height as usize * 3;
        if data.len() != len {
            return Err(format!(
                "a {width}x{height} PPM with {} bytes of pixels instead of {len}",
                data.len()
            ));
        }
        Ok(Self {
            width,
            height,
            rgb: data.to_vec(),
        })
    }

    /// The image as a binary PPM.
    pub(crate) fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        out.extend_from_slice(&self.rgb);
        out
    }

    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    /// The pixel at (x, y).
    ///
    /// # Panics
    /// If (x, y) is outside the image.
    pub(crate) fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        assert!(x < self.width && y < self.height, "({x}, {y}) is outside");
        let i = (y as usize * self.width as usize + x as usize) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// Compares the part of this image under `expected`, placed with its top-left corner
    /// at `at`. Pixels of `expected` outside this image count as differing.
    pub(crate) fn diff_at(&self, expected: &RgbImage, at: (u32, u32)) -> Diff {
        let mut diff = Diff {
            max: 0,
            differing: 0,
            first: None,
        };
        for y in 0..expected.height {
            for x in 0..expected.width {
                let want = expected.pixel(x, y);
                let (sx, sy) = (at.0 + x, at.1 + y);
                let found = (sx < self.width && sy < self.height).then(|| self.pixel(sx, sy));
                let channel_max = found.map_or(u8::MAX, |found| {
                    (0..3)
                        .map(|c| found[c].abs_diff(want[c]))
                        .max()
                        .unwrap_or(0)
                });
                if channel_max > 0 {
                    diff.differing += 1;
                    diff.max = diff.max.max(channel_max);
                    if diff.first.is_none() {
                        diff.first = Some(Mismatch {
                            at: (sx, sy),
                            found: found.unwrap_or_default(),
                            expected: want,
                        });
                    }
                }
            }
        }
        diff
    }

    /// The smallest rectangle holding every pixel that is not `background`.
    pub(crate) fn bounding_box(&self, background: [u8; 3]) -> Option<Rect> {
        let mut bounds: Option<(u32, u32, u32, u32)> = None;
        for (y, row) in (0..).zip(self.rows()) {
            let mut drawn = (0..)
                .zip(row.as_chunks::<3>().0)
                .filter(|&(_, &p)| p != background);
            let Some((first, _)) = drawn.next() else {
                continue;
            };
            let last = drawn.last().map_or(first, |(x, _)| x);
            let (x0, y0, x1, _) = bounds.unwrap_or((first, y, last, y));
            bounds = Some((x0.min(first), y0, x1.max(last), y));
        }
        bounds.map(|(x0, y0, x1, y1)| Rect {
            x: x0,
            y: y0,
            w: x1 - x0 + 1,
            h: y1 - y0 + 1,
        })
    }

    /// The part of the image in `rect`.
    ///
    /// # Panics
    /// If `rect` reaches outside the image.
    pub(crate) fn crop(&self, rect: Rect) -> RgbImage {
        RgbImage::from_fn(rect.w, rect.h, |x, y| self.pixel(rect.x + x, rect.y + y))
    }

    /// How many pixels of `rect` are not `background`.
    ///
    /// # Panics
    /// If `rect` reaches outside the image.
    pub(crate) fn count_not(&self, background: [u8; 3], rect: Rect) -> usize {
        self.count_where(rect, |p| p != background)
    }

    /// How many pixels of `rect` `matches` takes.
    ///
    /// # Panics
    /// If `rect` reaches outside the image.
    pub(crate) fn count_where(&self, rect: Rect, matches: impl Fn([u8; 3]) -> bool) -> usize {
        assert!(rect.x + rect.w <= self.width && rect.y + rect.h <= self.height);
        let span = rect.x as usize * 3..(rect.x + rect.w) as usize * 3;
        self.rows()
            .skip(rect.y as usize)
            .take(rect.h as usize)
            .map(|row| {
                row[span.clone()]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|&&p| matches(p))
                    .count()
            })
            .sum()
    }

    fn rows(&self) -> std::slice::ChunksExact<'_, u8> {
        self.rgb.chunks_exact(self.width as usize * 3)
    }
}

/// The next whitespace-separated token of a PPM header (no comments: grim writes none).
fn next_token<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let start = rest.iter().position(|b| !b.is_ascii_whitespace())?;
    let len = rest[start..]
        .iter()
        .position(u8::is_ascii_whitespace)
        .unwrap_or(rest.len() - start);
    let token = &rest[start..start + len];
    *rest = &rest[start + len..];
    Some(token)
}

#[cfg(test)]
mod tests {
    use super::{Rect, RgbImage};

    fn gradient(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| [x as u8, y as u8, (x * y) as u8])
    }

    #[test]
    fn ppm_round_trips_and_rejects_what_grim_does_not_write() {
        let image = gradient(5, 3);
        assert_eq!(RgbImage::from_ppm(&image.to_ppm()), Ok(image.clone()));
        let mut truncated = image.to_ppm();
        truncated.pop();
        assert!(RgbImage::from_ppm(&truncated).is_err());
        assert!(RgbImage::from_ppm(b"P3\n1 1\n255\n0 0 0\n").is_err());
        assert!(RgbImage::from_ppm(b"P6\n1 1\n65535\n\0\0\0\0\0\0").is_err());
    }

    #[test]
    fn diff_finds_every_changed_pixel_including_those_outside() {
        let screen = gradient(8, 8);
        let window = RgbImage::from_fn(3, 2, |x, y| screen.pixel(x + 2, y + 5));
        assert!(screen.diff_at(&window, (2, 5)).is_exact());

        let shifted = screen.diff_at(&window, (3, 5));
        assert!(!shifted.is_exact());
        assert_eq!(shifted.first.map(|f| f.at), Some((3, 5)));

        let outside = screen.diff_at(&window, (6, 7));
        assert_eq!(outside.max, u8::MAX);
        assert!(outside.differing >= 4, "{outside}");

        let blank = RgbImage::from_fn(8, 8, |_, _| [0, 0, 0]);
        assert!(!blank.diff_at(&window, (2, 5)).is_exact());
    }

    #[test]
    fn bounding_box_and_count_see_only_other_pixels() {
        let image = RgbImage::from_fn(10, 6, |x, y| {
            if (2..5).contains(&x) && (1..4).contains(&y) && (x, y) != (3, 2) {
                [9, 9, 9]
            } else {
                [0, 0, 0]
            }
        });
        let rect = Rect {
            x: 2,
            y: 1,
            w: 3,
            h: 3,
        };
        assert_eq!(image.bounding_box([0, 0, 0]), Some(rect));
        assert_eq!(image.count_not([0, 0, 0], rect), 8);
        assert_eq!(image.count_where(rect, |p| p == [9, 9, 9]), 8);
        assert_eq!(image.count_where(rect, |p| p[0] < 9), 1);
        let whole = Rect {
            x: 0,
            y: 0,
            w: 10,
            h: 6,
        };
        assert_eq!(image.count_where(whole, |p| p == [0, 0, 0]), 60 - 8);
        let crop = image.crop(rect);
        assert_eq!((crop.width(), crop.height()), (3, 3));
        assert_eq!((crop.pixel(0, 0), crop.pixel(1, 1)), ([9, 9, 9], [0, 0, 0]));
        assert_eq!(
            RgbImage::from_fn(2, 2, |_, _| [0, 0, 0]).bounding_box([0, 0, 0]),
            None
        );
    }
}
