// SPDX-License-Identifier: GPL-3.0-or-later
use std::io::Write as _;

use super::*;

/// A PNG file of `bytes` of `color` samples.
fn png(size: (u32, u32), color: ColorType, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, size.0, size.1);
    encoder.set_color(color);
    encoder.set_depth(BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(bytes).unwrap();
    writer.finish().unwrap();
    out
}

fn load_bytes(bytes: &[u8], wrap: SkyWrap) -> Result<SkyImage, SkyImageError> {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(bytes).unwrap();
    load(file.path(), wrap)
}

/// The header of a PNG that claims to be `size`, with no image data.
fn header((width, height): (u32, u32), interlaced: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 1, 1);
    encoder.set_color(ColorType::Rgb);
    encoder.write_header().unwrap();
    let mut chunk = b"IHDR".to_vec();
    chunk.extend(width.to_be_bytes());
    chunk.extend(height.to_be_bytes());
    chunk.extend([8, 2, 0, 0, u8::from(interlaced)]);
    let crc = crc32(&chunk);
    out.truncate(8);
    out.extend(13u32.to_be_bytes());
    out.extend(chunk);
    out.extend(crc.to_be_bytes());
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &b| {
        (0..8).fold(crc ^ u32::from(b), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

#[test]
fn a_small_image_is_kept_pixel_for_pixel() {
    let rgb = [10, 20, 30, 40, 50, 60, 70, 80, 90, 1, 2, 3];
    let image = load_bytes(&png((2, 2), ColorType::Rgb, &rgb), SkyWrap::Mirrored).unwrap();
    assert_eq!((image.width, image.height, image.opaque), (2, 2, true));
    assert_eq!(
        image.pixels,
        [
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 1, 2, 3, 255
        ]
    );
}

/// The texture of an image that goes round repeats its first column after its last, for the
/// filter across the joint.
#[test]
fn an_image_that_goes_round_repeats_its_first_column() {
    let gray = [1, 2, 3, 4, 5, 6];
    let image = load_bytes(&png((3, 2), ColorType::Grayscale, &gray), SkyWrap::Around).unwrap();
    assert_eq!((image.width, image.height), (4, 2));
    let reds: Vec<u8> = image.pixels.iter().step_by(4).copied().collect();
    assert_eq!(reds, [1, 2, 3, 1, 4, 5, 6, 4]);
}

#[test]
fn a_translucent_image_is_premultiplied() {
    let rgba = [200, 100, 50, 128, 9, 9, 9, 255];
    let image = load_bytes(&png((2, 1), ColorType::Rgba, &rgba), SkyWrap::Mirrored).unwrap();
    assert!(!image.opaque);
    assert_eq!(image.pixels, [100, 50, 25, 128, 9, 9, 9, 255]);
    let gray = [200, 128];
    let image = load_bytes(
        &png((1, 1), ColorType::GrayscaleAlpha, &gray),
        SkyWrap::Mirrored,
    );
    assert_eq!(image.unwrap().pixels, [100, 100, 100, 128]);
}

/// Each side is averaged down on its own to what the texture may be.
#[test]
fn a_wide_image_is_averaged_down_to_the_texture() {
    let width = 2 * MAX_WIDTH;
    let row: Vec<u8> = (0..width)
        .map(|x| if x % 2 == 0 { 100 } else { 201 })
        .collect();
    let image = load_bytes(
        &png((width, 1), ColorType::Grayscale, &row),
        SkyWrap::Mirrored,
    )
    .unwrap();
    assert_eq!((image.width, image.height), (MAX_WIDTH, 1));
    assert!(
        image
            .pixels
            .as_chunks()
            .0
            .iter()
            .all(|p| *p == [151, 151, 151, 255])
    );
    assert!(image.opaque);
}

/// An average over a fraction of pixels loses nothing: a plain color stays itself, and the
/// mean of the image is kept.
#[test]
fn averaging_keeps_a_plain_color_and_the_mean() {
    for (from, to) in [((7, 5), (3, 2)), ((5, 5), (5, 1)), ((9, 4), (8, 3))] {
        let shrink = |pixel: &dyn Fn(u32, u32) -> u8| {
            let mut shrink = Shrink::new(from, SkyWrap::Mirrored).unwrap();
            shrink.across.to = to.0;
            shrink.down.to = to.1;
            for y in 0..from.1 {
                let row: Vec<u8> = (0..from.0).map(|x| pixel(x, y)).collect();
                shrink.row(&row, Samples::Gray);
            }
            shrink.finish()
        };
        let plain = shrink(&|_, _| 77);
        assert_eq!(plain.pixels.len(), (to.0 * to.1 * 4) as usize);
        let (pixels, _) = plain.pixels.as_chunks();
        assert!(pixels.iter().all(|p| *p == [77, 77, 77, 255]));
        let slope = |x: u32, y: u32| (20 * x + 10 * y) as u8;
        let sum: u32 = (0..from.1)
            .flat_map(|y| (0..from.0).map(move |x| u32::from(slope(x, y))))
            .sum();
        let mean = f64::from(sum) / f64::from(from.0 * from.1);
        let shrunk = shrink(&slope);
        let kept: f64 = shrunk.pixels.iter().step_by(4).map(|&v| f64::from(v)).sum();
        let kept = kept / f64::from(to.0 * to.1);
        assert!(
            (kept - mean).abs() < 0.6,
            "{from:?} to {to:?}: {kept} for {mean}"
        );
    }
}

/// An image too large is told by its header, before anything is allocated for it.
#[test]
fn an_image_too_large_is_refused_by_its_header() {
    for size in [(MAX_SOURCE_SIDE + 1, 1), (1, u32::MAX >> 1), (16384, 8193)] {
        let refused = load_bytes(&header(size, false), SkyWrap::Around).unwrap_err();
        assert!(
            matches!(refused, SkyImageError::TooLarge { width, height } if (width, height) == size),
            "{refused:?}"
        );
        assert!(
            refused
                .to_string()
                .contains(&format!("{}x{}", size.0, size.1))
        );
    }
    let refused = load_bytes(&header((4, 4), true), SkyWrap::Around).unwrap_err();
    assert!(matches!(refused, SkyImageError::Interlaced), "{refused:?}");
}

#[test]
fn what_is_no_whole_png_file_is_refused() {
    let whole = png((4, 4), ColorType::Rgb, &[9; 48]);
    let cut = &whole[..whole.len() - 24];
    for bytes in [&b""[..], b"\x89PNG", b"GIF89a, not a PNG image", cut] {
        let refused = load_bytes(bytes, SkyWrap::Around).unwrap_err();
        assert!(matches!(refused, SkyImageError::Png(_)), "{refused:?}");
    }
    let dir = tempfile::tempdir().unwrap();
    let missing = load(&dir.path().join("sky.png"), SkyWrap::Around).unwrap_err();
    assert!(matches!(missing, SkyImageError::Read(_)), "{missing:?}");
    let directory = load(dir.path(), SkyWrap::Around).unwrap_err();
    assert!(
        matches!(directory, SkyImageError::NotAFile),
        "{directory:?}"
    );
}

/// Every row reads, but the file ends in the check of its last chunk, or before that chunk: it
/// is no whole PNG file, so none of it is shown.
#[test]
fn an_image_cut_after_its_last_row_is_refused() {
    let whole = png((4, 4), ColorType::Rgb, &[9; 48]);
    assert_eq!(whole[whole.len() - 8..][..4], *b"IEND");
    load_bytes(&whole, SkyWrap::Around).unwrap();
    for (what, cut) in [("its check", 4), ("the last chunk", 12)] {
        let refused = load_bytes(&whole[..whole.len() - cut], SkyWrap::Around);
        assert!(
            matches!(refused, Err(SkyImageError::Png(_))),
            "without {what}: {refused:?}"
        );
    }
}

/// A FIFO at the path does not hold the reader until someone writes to it.
#[test]
fn a_fifo_is_refused_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fifo");
    rustix::fs::mknodat(
        rustix::fs::CWD,
        &path,
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        0,
    )
    .unwrap();
    let refused = load(&path, SkyWrap::Around).unwrap_err();
    assert!(matches!(refused, SkyImageError::NotAFile), "{refused:?}");
}
