// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5b-plan W5): the formats koke-color decodes a buffer as. Every other format is kept
//! off the planes (`ScanoutBlock::Format`).

use koke_color::BufferFormat as B;
use koke_color::ycbcr::CodeDepth;
use smithay::backend::allocator::Fourcc;

use super::buffer_format;

#[test]
fn the_formats_koke_color_decodes() {
    let table = [
        (Fourcc::Xrgb8888, Some(B::Unorm8Rgb)),
        (Fourcc::Argb8888, Some(B::Unorm8Rgb)),
        (Fourcc::Xbgr8888, Some(B::Unorm8Rgb)),
        (Fourcc::Abgr8888, Some(B::Unorm8Rgb)),
        (Fourcc::Xrgb2101010, Some(B::Unorm10Rgb)),
        (Fourcc::Argb2101010, Some(B::Unorm10Rgb)),
        (Fourcc::Xbgr2101010, Some(B::Unorm10Rgb)),
        (Fourcc::Abgr2101010, Some(B::Unorm10Rgb)),
        (Fourcc::Xbgr16161616f, Some(B::Float16Rgb)),
        (Fourcc::Abgr16161616f, Some(B::Float16Rgb)),
        (Fourcc::Nv12, Some(B::Ycbcr420(CodeDepth::Bits8))),
        (Fourcc::P010, Some(B::Ycbcr420(CodeDepth::Bits10))),
        // Formats a plane might take but koke-color does not decode.
        (Fourcc::Rgbx8888, None),
        (Fourcc::Bgra8888, None),
        (Fourcc::Rgb565, None),
        (Fourcc::Xrgb16161616f, None),
        (Fourcc::Rgbx1010102, None),
        (Fourcc::Nv21, None),
        (Fourcc::Yuyv, None),
        (Fourcc::P012, None),
    ];
    for (fourcc, format) in table {
        assert_eq!(buffer_format(fourcc), format, "{fourcc:?}");
    }
}
