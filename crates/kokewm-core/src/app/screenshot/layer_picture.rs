// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's layer read back with its alpha, and its pixels as a PNG's picture: straight
//! alpha, cut to what shows (judgment-log 149: the window shot of `kokectl screenshot
//! window`).
//!
//! - [`layer_readback`] is the one place that chooses how a capture of a window's layer is
//!   read back: into the compositor's memory with its alpha ([`HostFormat::Alpha`]: each
//!   pixel's bytes red, green, blue and alpha as the encode writes them; with SDR's encode,
//!   the clip's, the colour premultiplied by the alpha in the blend space's encoding, each
//!   channel clamped alone).
//! - [`picture_of`] makes a PNG's pixels of them: each pixel's colour divided by its alpha
//!   (rounded, at most 255) in the same encoding, as a PNG's straight alpha is; a pixel of
//!   alpha 0 keeps no colour (an additive glow's colour where nothing is covered is
//!   dropped); the rows and columns at the edges that show nothing (alpha 0) are cut away.
//!   Pixels that show nothing at all have no picture. Pure.
//!
//! A pixel of low alpha (a shadow's tail) keeps only the precision of its 8-bit
//! premultiplied values (accepted: judgment-log 149). A tone-mapped or gamut-mapped encode
//! adapts the premultiplied colour as if it were opaque and then writes the alpha, so a
//! translucent pixel's straight colour is approximate there (judgment-log 149.4: the shot's
//! tone answers it).

use super::compose::Picture;
use crate::output::capture::{CaptureDest, CaptureImageKey, HostFormat, HostImage, HostPixels};

/// Why read-back pixels make no picture.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PictureError {
    /// Every pixel's alpha is 0.
    #[error("nothing of the window is drawn")]
    NothingShown,
    /// The bytes hold fewer rows than the pixels' size, or a row's stride is narrower than
    /// its width.
    #[error("the read-back pixels are fewer than their size")]
    Short,
}

/// A capture of a window's layer read back into the compositor's memory with its alpha:
/// where the capture's encode writes, and its pixels once read back.
pub(crate) fn layer_readback() -> (CaptureDest, LayerPixels) {
    let image = CaptureImageKey::new();
    let pixels = HostPixels::new();
    let dest = CaptureDest::Host {
        image: image.clone(),
        pixels: pixels.clone(),
        format: HostFormat::Alpha,
        crop: None,
    };
    (
        dest,
        LayerPixels {
            pixels,
            _image: image,
        },
    )
}

/// The pixels of [`layer_readback`]'s capture.
#[derive(Debug)]
pub(crate) struct LayerPixels {
    pixels: HostPixels,
    /// Keeps the capture's own image while the pixels are awaited (the renderer's cache
    /// holds it only while a clone of its key lives).
    _image: CaptureImageKey,
}

impl LayerPixels {
    /// The pixels, once the capture's delivery completed (taken once).
    pub(crate) fn take(&self) -> Option<HostImage> {
        self.pixels.take()
    }
}

/// The rows of `image`, without their padding.
fn rows_of(image: &HostImage) -> Result<Vec<&[u8]>, PictureError> {
    let width = image.size.w().unsigned_abs() as usize;
    let height = image.size.h().unsigned_abs() as usize;
    if image.stride < width * 4 {
        return Err(PictureError::Short);
    }
    (0..height)
        .map(|y| image.bytes.get(y * image.stride..)?.get(..width * 4))
        .collect::<Option<_>>()
        .ok_or(PictureError::Short)
}

/// [`picture_of`] without the cut: every pixel of `image` stays where it is, even if none of
/// them shows anything. The picture is made in the read-back pixels' own memory.
pub(super) fn uncut_picture_of(image: HostImage) -> Result<Picture, PictureError> {
    let size = image.size;
    let mut rgba = image.into_packed().ok_or(PictureError::Short)?;
    for pixel in rgba.as_chunks_mut::<4>().0 {
        *pixel = straight(*pixel);
    }
    Ok(Picture {
        width: size.w().unsigned_abs(),
        height: size.h().unsigned_abs(),
        rgba,
    })
}

/// The PNG picture of a window layer's read-back pixels (its [`HostFormat::Alpha`] rows).
pub(crate) fn picture_of(image: &HostImage) -> Result<Picture, PictureError> {
    let width = image.size.w().unsigned_abs() as usize;
    let rows = rows_of(image)?;
    let shows = |row: &[u8], x: usize| row[x * 4 + 3] > 0;
    let row_shows = |row: &&[u8]| (0..width).any(|x| shows(row, x));
    let top = rows
        .iter()
        .position(row_shows)
        .ok_or(PictureError::NothingShown)?;
    let bottom = rows.iter().rposition(row_shows).unwrap_or(top);
    let shown = &rows[top..=bottom];
    let column_shows = |x: &usize| shown.iter().any(|row| shows(row, *x));
    let left = (0..width).find(column_shows).unwrap_or(0);
    let right = (0..width).rev().find(column_shows).unwrap_or(left);
    let mut rgba = Vec::with_capacity((right + 1 - left) * 4 * shown.len());
    for row in shown {
        let pixels = row[left * 4..(right + 1) * 4].as_chunks::<4>().0;
        rgba.extend(pixels.iter().flat_map(|pixel| straight(*pixel)));
    }
    Ok(Picture {
        width: (right + 1 - left) as u32,
        height: shown.len() as u32,
        rgba,
    })
}

/// The straight RGBA of a premultiplied pixel: no colour where it shows nothing.
fn straight([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    if a == 0 {
        return [0; 4];
    }
    let alpha = u32::from(a);
    let divided = |c: u8| ((u32::from(c) * 255 + alpha / 2) / alpha).min(255) as u8;
    [divided(r), divided(g), divided(b), a]
}

#[cfg(test)]
mod tests {
    use koke_geom::Size;

    use super::*;

    /// Read-back pixels of `w` by `h`, `stride` bytes a row, from `bytes`.
    fn image(w: i32, h: i32, stride: usize, bytes: &[u8]) -> HostImage {
        HostImage {
            size: Size::new(w, h).expect("a size"),
            stride,
            bytes: bytes.to_vec(),
        }
    }

    /// Read-back pixels of `w` by `h` without padding, from `pixels`.
    fn rows(w: i32, h: i32, pixels: &[[u8; 4]]) -> HostImage {
        image(w, h, w as usize * 4, pixels.as_flattened())
    }

    fn picture(width: u32, height: u32, pixels: &[[u8; 4]]) -> Picture {
        Picture {
            width,
            height,
            rgba: pixels.as_flattened().to_vec(),
        }
    }

    /// The readback asks for the layer with its alpha, into the compositor's memory, gives
    /// its pixels once, and keeps the capture's own image until it goes.
    #[test]
    fn a_layer_is_read_back_into_kokewms_memory_with_its_alpha() {
        let (dest, pixels) = layer_readback();
        let CaptureDest::Host {
            image: key,
            pixels: delivered,
            format,
            crop: None,
        } = dest
        else {
            panic!("into kokeWM's memory: {dest:?}");
        };
        assert_eq!(format, HostFormat::Alpha);
        let kept = key.downgrade();
        drop(key);
        assert!(kept.upgrade().is_some(), "the capture's own image is kept");
        assert_eq!(pixels.take(), None, "nothing read back yet");
        let shown = rows(1, 1, &[[1, 2, 3, 4]]);
        delivered.put(shown.clone());
        assert_eq!(pixels.take(), Some(shown));
        assert_eq!(pixels.take(), None, "taken once");
        drop(pixels);
        assert!(kept.upgrade().is_none(), "and let go with the pixels");
    }

    /// D4 of the plan: each colour divided by its alpha, rounded; a fully transparent pixel
    /// stays transparent, an opaque one as it is.
    #[test]
    fn premultiplied_pixels_become_straight() {
        let got = picture_of(&rows(
            3,
            1,
            &[[64, 32, 0, 128], [0; 4], [200, 100, 50, 255]],
        ));
        assert_eq!(
            got,
            Ok(picture(
                3,
                1,
                &[[128, 64, 0, 128], [0; 4], [200, 100, 50, 255]]
            ))
        );
    }

    /// The encode clamps each channel alone, so a colour can be past its alpha: it is
    /// clamped at 255.
    #[test]
    fn a_channel_past_its_alpha_is_clamped() {
        let got = picture_of(&rows(1, 1, &[[200, 0, 0, 100]]));
        assert_eq!(got, Ok(picture(1, 1, &[[255, 0, 0, 100]])));
    }

    /// An additive glow's colour where nothing is covered (alpha 0) is no colour of the
    /// picture's.
    #[test]
    fn a_transparent_pixel_keeps_no_colour() {
        let white = [255; 4];
        let got = picture_of(&rows(3, 1, &[white, [10, 20, 30, 0], white]));
        assert_eq!(got, Ok(picture(3, 1, &[white, [0; 4], white])));
    }

    /// The rows and columns at the edges whose every pixel is transparent go: a 6x5 layer
    /// that shows a 2x2 block at (3, 1) is the block's picture.
    #[test]
    fn transparent_edges_are_trimmed_to_what_shows() {
        let block = [
            [10, 20, 30, 40],
            [255, 0, 0, 255],
            [0, 0, 64, 128],
            [8, 8, 8, 8],
        ];
        let mut pixels = vec![[0u8; 4]; 30];
        for (i, at) in [(3, 1), (4, 1), (3, 2), (4, 2)].into_iter().enumerate() {
            pixels[at.1 * 6 + at.0] = block[i];
        }
        pixels[0] = [5, 5, 5, 0];
        let got = picture_of(&rows(6, 5, &pixels));
        assert_eq!(
            got,
            Ok(picture(
                2,
                2,
                &[
                    [64, 128, 191, 40],
                    [255, 0, 0, 255],
                    [0, 0, 128, 128],
                    [255, 255, 255, 8]
                ]
            ))
        );
    }

    #[test]
    fn an_uncut_picture_keeps_every_pixel_in_its_place() {
        let padding = [7, 7, 7, 255];
        let bytes = [[0; 4], [0; 4], padding, [0; 4], [64, 32, 0, 128], padding];
        let padded = image(2, 2, 12, bytes.as_flattened());
        let at = padded.bytes.as_ptr();
        let got = uncut_picture_of(padded).expect("a picture");
        assert_eq!(got.rgba.as_ptr(), at, "made where it was read back");
        assert_eq!(
            got,
            picture(2, 2, &[[0; 4], [0; 4], [0; 4], [128, 64, 0, 128]])
        );
        assert_eq!(
            uncut_picture_of(rows(2, 1, &[[0; 4], [9, 9, 9, 0]])),
            Ok(picture(2, 1, &[[0; 4]; 2])),
            "transparent alone keeps its size"
        );
        let short = image(2, 2, 8, &[255; 12]);
        assert_eq!(uncut_picture_of(short), Err(PictureError::Short));
    }

    #[test]
    fn a_picture_that_shows_nothing_is_an_error() {
        let got = picture_of(&rows(2, 2, &[[0; 4], [10, 20, 30, 0], [0; 4], [0; 4]]));
        assert_eq!(got, Err(PictureError::NothingShown));
    }

    /// A row of the readback is `stride` bytes, past the width's: the padding is no pixel.
    #[test]
    fn rows_are_read_by_their_stride() {
        let padding = [7, 7, 7, 255];
        let bytes = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            padding,
            [0, 0, 255, 255],
            [255; 4],
            padding,
        ];
        let got = picture_of(&image(2, 2, 12, bytes.as_flattened()));
        assert_eq!(
            got,
            Ok(picture(
                2,
                2,
                &[
                    [255, 0, 0, 255],
                    [0, 255, 0, 255],
                    [0, 0, 255, 255],
                    [255; 4]
                ]
            ))
        );
    }

    /// SHOT-A#6 (chapter 151): the picture's pixels are one allocation of their size (a shot
    /// of a large window doubles no buffer up to twice its picture): a 3x3 block cropped from
    /// a 5x4 readback whose rows are padded but its last.
    #[test]
    fn picture_rgba_is_allocated_once() {
        let (clear, padding) = ([0u8; 4], [7, 7, 7, 255]);
        let px = |n: u8| [n, 0, 255 - n, 255];
        let row = |n: u8, end: [u8; 4]| [clear, px(n), px(n + 1), px(n + 2), clear, end];
        let bytes = [[clear; 6], row(1, padding), row(4, padding), row(7, clear)];
        let bytes = &bytes.as_flattened().as_flattened()[..3 * 24 + 20];
        let got = picture_of(&image(5, 4, 24, bytes)).expect("a picture");
        let pixels: Vec<[u8; 4]> = (1..=9).map(px).collect();
        assert_eq!(got, picture(3, 3, &pixels));
        assert_eq!(
            got.rgba.capacity(),
            got.rgba.len(),
            "its pixels allocated once, of their size"
        );
    }

    /// Bytes that do not hold the pixels' size make no picture (and no panic), nor do rows
    /// whose stride is narrower than the width, even with bytes enough for every row.
    #[test]
    fn a_readback_shorter_than_its_size_is_an_error() {
        let short_rows = image(2, 2, 8, &[255; 12]);
        assert_eq!(picture_of(&short_rows), Err(PictureError::Short));
        let narrow = image(2, 1, 4, &[255; 4]);
        assert_eq!(picture_of(&narrow), Err(PictureError::Short));
        let overlapping = image(2, 2, 4, &[255; 16]);
        assert_eq!(picture_of(&overlapping), Err(PictureError::Short));
    }
}
