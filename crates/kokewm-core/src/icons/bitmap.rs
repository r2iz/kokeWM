// SPDX-License-Identifier: GPL-3.0-or-later
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use png::{BitDepth, ColorType, Decoder, Limits, Transformations};
use resvg::{tiny_skia, usvg};

use super::files::read_regular;
use super::{IconBitmap, MAX_ICON_DIM, svg_render_budget, svg_xml};

pub(super) const MAX_PNG_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SVG_BYTES: u64 = 1024 * 1024;

pub(super) enum NamedIcon {
    Png(IconBitmap),
    Svg(IconBitmap),
}

impl NamedIcon {
    pub(super) fn into_bitmap(self) -> IconBitmap {
        match self {
            Self::Png(bitmap) | Self::Svg(bitmap) => bitmap,
        }
    }
}

/// Loads a named icon from one directory, preferring PNG when both formats are usable.
pub(super) fn load_named_icon(dir: &Path, name: &str, target_px: u32) -> Option<NamedIcon> {
    load_png(&dir.join(format!("{name}.png")))
        .map(NamedIcon::Png)
        .or_else(|| load_svg(&dir.join(format!("{name}.svg")), target_px).map(NamedIcon::Svg))
}

/// Decodes the PNG's default image as a static icon.
pub(super) fn load_png(path: &Path) -> Option<IconBitmap> {
    let bytes = read_regular(path, MAX_PNG_BYTES)?;
    let mut decoder = Decoder::new_with_limits(
        Cursor::new(bytes),
        Limits {
            bytes: MAX_PNG_BYTES as usize,
        },
    );
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let (width, height) = decoder.read_header_info().ok()?.size();
    rgba_len(width, height)?;
    let mut reader = decoder.read_info().ok()?;
    let mut bytes = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut bytes).ok()?;
    reader.finish().ok()?;
    if (frame.width, frame.height, frame.bit_depth) != (width, height, BitDepth::Eight) {
        return None;
    }
    bytes.truncate(frame.buffer_size());
    let mut rgba = match frame.color_type {
        ColorType::Rgba => bytes,
        ColorType::Rgb => widened(&bytes, |[r, g, b]| [r, g, b, 255]),
        ColorType::GrayscaleAlpha => widened(&bytes, |[gray, a]| [gray, gray, gray, a]),
        ColorType::Grayscale => widened(&bytes, |[gray]| [gray, gray, gray, 255]),
        ColorType::Indexed => return None,
    };
    for pixel in rgba.as_chunks_mut::<4>().0 {
        *pixel = premultiplied(*pixel);
    }
    Some(IconBitmap::new(width, height, rgba))
}

/// The pixels of `N` samples each as RGBA ones.
fn widened<const N: usize>(samples: &[u8], rgba: impl Fn([u8; N]) -> [u8; 4]) -> Vec<u8> {
    let pixels = samples.as_chunks::<N>().0;
    pixels.iter().flat_map(|pixel| rgba(*pixel)).collect()
}

/// A straight RGBA8 pixel premultiplied, each channel rounded to the nearest.
pub(super) fn premultiplied([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    // `c·a / 255` is never halfway between two integers: 255 is odd.
    let over = |channel: u8| ((u32::from(channel) * u32::from(a) + 127) / 255) as u8;
    [over(r), over(g), over(b), a]
}

/// Rasterizes an uncompressed SVG at the requested physical long edge.
pub(super) fn load_svg(path: &Path, target_px: u32) -> Option<IconBitmap> {
    let bytes = read_regular(path, MAX_SVG_BYTES)?;
    // usvg decompresses SVGZ without a size limit.
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return None;
    }
    let document = svg_xml::parse(&bytes)?;
    let options = usvg::Options {
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    // usvg can panic while converting numerically invalid object bounding boxes.
    let tree = catch_unwind(AssertUnwindSafe(|| {
        usvg::Tree::from_xmltree(&document, &options)
    }))
    .ok()?
    .ok()?;
    if tree.root().children().is_empty() {
        return None;
    }
    let width = tree.size().width();
    let height = tree.size().height();
    if ![width, height]
        .into_iter()
        .all(|dim| dim.is_finite() && dim > 0.0)
    {
        return None;
    }

    let target = f64::from(target_px.clamp(1, MAX_ICON_DIM));
    let long_edge = f64::from(width.max(height));
    let fit = |dim| (f64::from(dim) * target / long_edge).ceil() as u32;
    let (out_w, out_h) = (fit(width), fit(height));
    let scale = (target / long_edge) as f32;
    if !scale.is_finite() {
        return None;
    }

    let transform = tiny_skia::Transform::from_scale(scale, scale);
    svg_render_budget::validate(tree.root(), transform, out_w, out_h)?;
    let mut pixmap = tiny_skia::Pixmap::new(out_w, out_h)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    let mut visible = false;
    for [red, green, blue, alpha] in rgba.as_chunks_mut::<4>().0 {
        *red = (*red).min(*alpha);
        *green = (*green).min(*alpha);
        *blue = (*blue).min(*alpha);
        visible |= *alpha > 0;
    }
    visible.then(|| IconBitmap::new(out_w, out_h, rgba))
}

pub(super) fn rgba_len(width: u32, height: u32) -> Option<usize> {
    ((1..=MAX_ICON_DIM).contains(&width) && (1..=MAX_ICON_DIM).contains(&height))
        .then(|| (width * height * 4) as usize)
}
