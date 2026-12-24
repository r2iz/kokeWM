// SPDX-License-Identifier: GPL-3.0-or-later
//! The checks of a dmabuf's declared layout against its format, modifier and buffer object
//! (ADR-029 decision 29, m5b-tables 4.7.3), made before Vulkan sees the layout: Vulkan takes
//! an explicit plane layout as valid, so a plane past the BO or over another plane would be
//! undefined behavior, not an error.
//!
//! Three things are told apart. The color planes are the format's (Y and CbCr for NV12 and
//! P010, one for RGB); the memory planes are the modifier's, the color planes first and then
//! any auxiliary plane (the clear color of `RC_CCS_CC`); the BO holds them all.

use crate::error::ImportError;
use crate::format::{self, ColorPlane, Fourcc, Modifier, Tiling};

/// A memory plane as the client declared it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlaneSpan {
    /// The byte offset of the plane in the BO.
    pub(crate) offset: u32,
    /// The row pitch of the plane in bytes.
    pub(crate) stride: u32,
}

/// The extent of the image that a dmabuf of `format` and `extent` (width, height) is
/// imported as: `extent`, but an odd side of a 4:2:0 format rounded up to even (Vulkan's
/// 4:2:0 images have even extents, `VUID-VkImageCreateInfo-format-04712`, `-04713`). The
/// row or column it adds is not the picture's: draws sample the picture's crop only.
pub(crate) fn image_extent(format: Fourcc, extent: (u32, u32)) -> (u32, u32) {
    let subsampled = format::color_planes(format).iter().any(|p| p.subsampled);
    if subsampled {
        (extent.0.next_multiple_of(2), extent.1.next_multiple_of(2))
    } else {
        extent
    }
}

/// Checks `planes`, the memory planes of a dmabuf of `format`, `modifier` and `extent` in
/// one BO of `bo_size` bytes, and returns the extent of its image ([`image_extent`]).
///
/// The layout is checked at the client's `extent`, in this order: the row pitch of each
/// color plane (`Stride`), the bytes of every plane against the BO (`BufferTooSmall`), then
/// that no color plane overlaps an earlier one (`Offset`). A color plane takes its rows
/// rounded to whole tile rows; an auxiliary plane only has to start inside the BO. An image
/// larger than `extent` (an odd 4:2:0 side) must also fit: each pitch covers its width and
/// the BO holds its rows, or the dmabuf is `SubsampledExtent`. Its added row may lie on the
/// next plane: it is never shown, so overlaps are checked at `extent` only.
pub(crate) fn check_planes(
    format: Fourcc,
    modifier: Modifier,
    extent: (u32, u32),
    planes: &[PlaneSpan],
    bo_size: u64,
) -> Result<(u32, u32), ImportError> {
    let image = image_extent(format, extent);
    check_layout(format, modifier, extent, extent, planes, bo_size)?;
    if image != extent {
        check_layout(format, modifier, image, extent, planes, bo_size).map_err(|_| {
            ImportError::SubsampledExtent {
                width: extent.0,
                height: extent.1,
            }
        })?;
    }
    Ok(image)
}

/// The checks of [`check_planes`]: the pitches and the BO's bytes at the extent `rows`, the
/// overlaps at the extent `shown`.
fn check_layout(
    format: Fourcc,
    modifier: Modifier,
    rows: (u32, u32),
    shown: (u32, u32),
    planes: &[PlaneSpan],
    bo_size: u64,
) -> Result<(), ImportError> {
    let colors = format::color_planes(format);
    if planes.len() < colors.len() {
        return Err(ImportError::PlaneCount {
            expected: u32::try_from(colors.len()).unwrap_or(u32::MAX),
            got: u32::try_from(planes.len()).unwrap_or(u32::MAX),
        });
    }
    let tiling = format::tiling(modifier);
    let spans = |extent: (u32, u32)| -> Result<Vec<(u64, u64)>, ImportError> {
        colors
            .iter()
            .zip(planes)
            .enumerate()
            .map(|(i, (color, span))| {
                let plane = u32::try_from(i).unwrap_or(u32::MAX);
                check_stride(*color, tiling, extent, span.stride)
                    .then(|| color_span(*color, tiling, extent, *span))
                    .ok_or(ImportError::Stride { plane })
            })
            .collect()
    };
    let held = spans(rows)?;
    let auxiliary = planes[colors.len()..].iter().map(|p| u64::from(p.offset));
    let needed = held.iter().map(|&(_, end)| end).chain(auxiliary).max();
    if let Some(needed) = needed.filter(|&needed| needed > bo_size) {
        return Err(ImportError::BufferTooSmall {
            size: bo_size,
            needed,
        });
    }
    let spans = spans(shown)?;
    for (i, &(start, end)) in spans.iter().enumerate().skip(1) {
        if spans[..i].iter().any(|&(s, e)| start < e && s < end) {
            return Err(ImportError::Offset {
                plane: u32::try_from(i).unwrap_or(u32::MAX),
            });
        }
    }
    Ok(())
}

/// True if `stride` is a pitch for the color plane `color` of an image of `extent`: a
/// multiple of its texel size and of the tiling's pitch, and at least its width of texels
/// (rounded up to whole tiles).
fn check_stride(color: ColorPlane, tiling: Tiling, extent: (u32, u32), stride: u32) -> bool {
    let width = u64::from(color.extent(extent).0) * u64::from(color.texel_bytes);
    let (align, min) = match tiling {
        Tiling::Linear | Tiling::Unknown => (color.texel_bytes, width),
        Tiling::Tiled {
            width: tile,
            pitch_align,
            ..
        } => (pitch_align, width.next_multiple_of(u64::from(tile))),
    };
    stride.is_multiple_of(color.texel_bytes)
        && stride.is_multiple_of(align)
        && u64::from(stride) >= min
}

/// The bytes `[start, end)` of the BO that the color plane `color` at `span` takes: its rows,
/// rounded up to whole tile rows.
fn color_span(
    color: ColorPlane,
    tiling: Tiling,
    extent: (u32, u32),
    span: PlaneSpan,
) -> (u64, u64) {
    let height = color.extent(extent).1;
    let rows = match tiling {
        Tiling::Tiled { rows, .. } => height.next_multiple_of(rows),
        Tiling::Linear | Tiling::Unknown => height,
    };
    let start = u64::from(span.offset);
    (start, start + u64::from(span.stride) * u64::from(rows))
}

/// A zero-offset linear plane in its own allocation. Never borrow padding from the other BO.
pub(super) fn check_split_plane(
    color: ColorPlane,
    extent: (u32, u32),
    stride: u32,
    size: u64,
    plane: u32,
) -> Result<(), ImportError> {
    if !check_stride(color, Tiling::Linear, extent, stride) {
        return Err(ImportError::Stride { plane });
    }
    let (_, needed) = color_span(
        color,
        Tiling::Linear,
        extent,
        PlaneSpan { offset: 0, stride },
    );
    if needed > size {
        return Err(ImportError::BufferTooSmall { size, needed });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{PlaneSpan, check_planes, image_extent};
    use crate::error::ImportError;
    use crate::format::{Fourcc, Modifier};

    #[test]
    fn split_nv12_checks_both_allocations_and_padded_chroma() {
        let colors = crate::format::color_planes(Fourcc::NV12);
        let extent = image_extent(Fourcc::NV12, (853, 479));
        assert_eq!(extent, (854, 480));
        for (index, pitch, rows) in [(0, 896, 480), (1, 896, 240)] {
            let check = |stride, size| {
                super::check_split_plane(
                    colors[index],
                    extent,
                    stride,
                    size,
                    u32::try_from(index).unwrap(),
                )
            };
            let bytes = u64::from(pitch) * rows;
            check(pitch, bytes).unwrap();
            assert!(matches!(check(pitch, bytes - 1),
                Err(ImportError::BufferTooSmall { needed, .. }) if needed == bytes));
            assert!(matches!(check(852, bytes), Err(ImportError::Stride { .. })));
        }
        assert!(matches!(
            super::check_split_plane(colors[1], extent, 855, u64::MAX, 1),
            Err(ImportError::Stride { plane: 1 })
        ));
    }

    fn spans(planes: &[(u32, u32)]) -> Vec<PlaneSpan> {
        planes
            .iter()
            .map(|&(offset, stride)| PlaneSpan { offset, stride })
            .collect()
    }

    fn check(
        format: Fourcc,
        modifier: Modifier,
        extent: (u32, u32),
        planes: &[(u32, u32)],
        bo_size: u64,
    ) -> Result<(u32, u32), ImportError> {
        check_planes(format, modifier, extent, &spans(planes), bo_size)
    }

    fn too_small(result: Result<(u32, u32), ImportError>) -> (u64, u64) {
        match result {
            Err(ImportError::BufferTooSmall { size, needed }) => (size, needed),
            other => panic!("not BufferTooSmall: {other:?}"),
        }
    }

    fn stride_of(result: Result<(u32, u32), ImportError>) -> u32 {
        match result {
            Err(ImportError::Stride { plane }) => plane,
            other => panic!("not Stride: {other:?}"),
        }
    }

    #[test]
    fn a_linear_rgb_buffer_needs_its_rows() {
        let argb = |stride, bo| {
            check(
                Fourcc::ARGB8888,
                Modifier::LINEAR,
                (16, 16),
                &[(0, stride)],
                bo,
            )
        };
        assert!(argb(64, 1024).is_ok());
        assert_eq!(too_small(argb(64, 1023)), (1023, 1024));
        assert!(argb(128, 2048).is_ok(), "a longer pitch is fine");
        assert_eq!(too_small(argb(128, 2047)), (2047, 2048));
    }

    #[test]
    fn a_pitch_fits_the_texels_and_the_width() {
        let argb = |stride| {
            check(
                Fourcc::ARGB8888,
                Modifier::LINEAR,
                (16, 16),
                &[(0, stride)],
                1 << 20,
            )
        };
        assert_eq!(stride_of(argb(66)), 0, "not a whole texel");
        assert_eq!(stride_of(argb(60)), 0, "shorter than the width");
        assert_eq!(stride_of(argb(0)), 0);
        assert!(argb(68).is_ok());
    }

    /// Tile 4 is 128 bytes by 32 rows; the DG2 CCS modifiers' pitch is four tile widths.
    #[test]
    fn a_tiled_plane_takes_whole_tiles() {
        let tile4 =
            |modifier, stride, bo| check(Fourcc::ARGB8888, modifier, (16, 16), &[(0, stride)], bo);
        assert_eq!(stride_of(tile4(Modifier::I915_4_TILED, 64, 1 << 20)), 0);
        assert!(tile4(Modifier::I915_4_TILED, 128, 4096).is_ok());
        assert_eq!(
            too_small(tile4(Modifier::I915_4_TILED, 128, 4095)),
            (4095, 4096)
        );
        assert_eq!(stride_of(tile4(Modifier::I915_4_TILED, 192, 1 << 20)), 0);
        assert_eq!(
            stride_of(tile4(Modifier::I915_4_TILED_DG2_RC_CCS, 128, 1 << 20)),
            0
        );
        assert!(tile4(Modifier::I915_4_TILED_DG2_RC_CCS, 512, 16384).is_ok());
        // X tiles are 512 bytes by 8 rows.
        assert_eq!(stride_of(tile4(Modifier::I915_X_TILED, 128, 1 << 20)), 0);
        assert!(tile4(Modifier::I915_X_TILED, 512, 8192).is_ok());
        assert_eq!(
            too_small(tile4(Modifier::I915_X_TILED, 512, 8191)),
            (8191, 8192)
        );
    }

    /// The clear color plane of RC_CCS_CC is not a color plane: it only has to start in the BO.
    #[test]
    fn an_auxiliary_plane_starts_inside_the_bo() {
        let cc = |aux, bo| {
            check(
                Fourcc::ARGB8888,
                Modifier::I915_4_TILED_DG2_RC_CCS_CC,
                (16, 16),
                &[(0, 512), (aux, 64)],
                bo,
            )
        };
        assert!(cc(16384, 16384 + 4096).is_ok());
        assert!(cc(16384, 16384).is_ok(), "only the start is checked");
        assert_eq!(too_small(cc(20000, 16384 + 64)), (16448, 20000));
    }

    /// NV12 16 x 16: Y is 16 rows of 16 bytes, CbCr 8 rows of 8 pairs.
    #[test]
    fn every_color_plane_needs_its_rows() {
        let nv12 = |uv: (u32, u32), bo| {
            check(Fourcc::NV12, Modifier::LINEAR, (16, 16), &[(0, 16), uv], bo)
        };
        assert!(nv12((256, 16), 384).is_ok());
        assert_eq!(
            too_small(nv12((256, 16), 383)),
            (383, 384),
            "a short CbCr plane"
        );
        assert_eq!(
            stride_of(nv12((256, 14), 1 << 20)),
            1,
            "CbCr narrower than its width"
        );
        assert_eq!(stride_of(nv12((256, 17), 1 << 20)), 1, "half a CbCr pair");
        let p010 = |y: (u32, u32), uv: (u32, u32), bo| {
            check(Fourcc::P010, Modifier::LINEAR, (16, 16), &[y, uv], bo)
        };
        assert!(p010((0, 32), (512, 32), 768).is_ok());
        assert_eq!(
            stride_of(p010((0, 16), (512, 32), 1 << 20)),
            0,
            "16-bit Y words"
        );
        assert_eq!(
            stride_of(p010((0, 32), (512, 30), 1 << 20)),
            1,
            "32-bit CbCr texels"
        );
        assert_eq!(too_small(p010((0, 32), (512, 32), 767)), (767, 768));
    }

    #[test]
    fn color_planes_do_not_overlap() {
        let nv12 = |y: (u32, u32), uv: (u32, u32)| {
            check(Fourcc::NV12, Modifier::LINEAR, (16, 16), &[y, uv], 1 << 20)
        };
        assert!(matches!(
            nv12((0, 16), (128, 16)),
            Err(ImportError::Offset { plane: 1 })
        ));
        assert!(matches!(
            nv12((64, 16), (0, 16)),
            Err(ImportError::Offset { plane: 1 })
        ));
        assert!(matches!(
            nv12((0, 16), (0, 16)),
            Err(ImportError::Offset { plane: 1 })
        ));
        assert!(
            nv12((0, 16), (256, 16)).is_ok(),
            "the CbCr plane starts where Y ends"
        );
        assert!(nv12((128, 16), (0, 16)).is_ok(), "CbCr first, Y after it");
    }

    /// The three layouts iHD exported (m5b Y0b, m5b-tables 4.7.3): CbCr starts exactly where
    /// Y's rows end, rounded to Tile 4's 32 rows, and they pass with their BO and fail with a
    /// byte less than the end of the CbCr plane.
    #[test]
    fn the_ihd_layouts_pass_at_their_boundary() {
        let tile4 = Modifier::I915_4_TILED;
        for (name, format, extent, planes, end, bo) in [
            (
                "H.264 NV12",
                Fourcc::NV12,
                (1920, 1080),
                [(0, 1920), (2_088_960, 1920)],
                3_133_440,
                3_145_728,
            ),
            (
                "HEVC P010",
                Fourcc::P010,
                (1920, 1080),
                [(0, 3968), (4_317_184, 3968)],
                6_475_776,
                7_340_032,
            ),
            (
                "AV1 P010",
                Fourcc::P010,
                (1280, 720),
                [(0, 2688), (1_978_368, 2688)],
                3_010_560,
                3_145_728,
            ),
        ] {
            assert!(check(format, tile4, extent, &planes, bo).is_ok(), "{name}");
            assert!(
                check(format, tile4, extent, &planes, end).is_ok(),
                "{name} at its end"
            );
            assert_eq!(
                too_small(check(format, tile4, extent, &planes, end - 1)),
                (end - 1, end),
                "{name}"
            );
        }
    }

    /// A 1920 x 1088 NV12 export read as 1920 x 1080 (mpv's `create_immed` of an H.264
    /// surface): the planes keep their places.
    #[test]
    fn a_taller_export_imports_with_a_shorter_extent() {
        let planes = [(0, 1920), (2_088_960, 1920)];
        assert!(
            check(
                Fourcc::NV12,
                Modifier::I915_4_TILED,
                (1920, 1088),
                &planes,
                3_145_728
            )
            .is_ok()
        );
        assert!(
            check(
                Fourcc::NV12,
                Modifier::I915_4_TILED,
                (1920, 1080),
                &planes,
                3_145_728
            )
            .is_ok()
        );
    }

    #[test]
    fn an_unknown_modifier_is_checked_as_rows_of_texels() {
        let unknown = Modifier(0x0200_0000_0000_0001);
        assert!(check(Fourcc::ARGB8888, unknown, (16, 16), &[(0, 64)], 1024).is_ok());
        assert_eq!(
            stride_of(check(Fourcc::ARGB8888, unknown, (16, 16), &[(0, 62)], 1024)),
            0
        );
    }

    #[test]
    fn too_few_planes_for_the_color_planes_are_refused() {
        assert!(matches!(
            check(
                Fourcc::NV12,
                Modifier::LINEAR,
                (16, 16),
                &[(0, 16)],
                1 << 20
            ),
            Err(ImportError::PlaneCount {
                expected: 2,
                got: 1
            })
        ));
    }

    /// Vulkan's 4:2:0 images have even extents: an odd side is rounded up, and the picture
    /// is the crop of the image.
    #[test]
    fn a_4_2_0_image_has_even_sides() {
        for format in [Fourcc::NV12, Fourcc::P010] {
            for ((w, h), even) in [
                ((15, 9), (16, 10)),
                ((15, 10), (16, 10)),
                ((16, 9), (16, 10)),
                ((1, 1), (2, 2)),
                ((16, 10), (16, 10)),
            ] {
                assert_eq!(image_extent(format, (w, h)), even, "{format:?} {w}x{h}");
            }
        }
        assert_eq!(image_extent(Fourcc::ARGB8888, (15, 9)), (15, 9));
    }

    fn odd(result: Result<(u32, u32), ImportError>) -> (u32, u32) {
        match result {
            Err(ImportError::SubsampledExtent { width, height }) => (width, height),
            other => panic!("not SubsampledExtent: {other:?}"),
        }
    }

    /// The device's exports of the even sizes (ANV, dog3 E2), read as the WebRTC frame of odd
    /// size they hold (Google Meet's simulcast layers and scaling steps): the image is the
    /// export's even extent.
    #[test]
    fn an_odd_4_2_0_frame_in_an_even_export_imports_at_the_even_extent() {
        let (tile4, x_tiled) = (Modifier::I915_4_TILED, Modifier::I915_X_TILED);
        for (format, modifier, extent, planes, bo, image) in [
            (
                Fourcc::NV12,
                tile4,
                (853, 480),
                [(0, 896), (430_080, 896)],
                720_896,
                (854, 480),
            ),
            (
                Fourcc::NV12,
                tile4,
                (427, 240),
                [(0, 512), (131_072, 512)],
                196_608,
                (428, 240),
            ),
            (
                Fourcc::NV12,
                tile4,
                (641, 361),
                [(0, 768), (294_912, 768)],
                458_752,
                (642, 362),
            ),
            (
                Fourcc::NV12,
                tile4,
                (240, 135),
                [(0, 256), (40_960, 256)],
                65_536,
                (240, 136),
            ),
            (
                Fourcc::NV12,
                tile4,
                (720, 405),
                [(0, 768), (319_488, 768)],
                524_288,
                (720, 406),
            ),
            (
                Fourcc::NV12,
                tile4,
                (1, 1),
                [(0, 128), (4096, 128)],
                65_536,
                (2, 2),
            ),
            (
                Fourcc::NV12,
                x_tiled,
                (853, 480),
                [(0, 1024), (491_520, 1024)],
                786_432,
                (854, 480),
            ),
            (
                Fourcc::NV12,
                x_tiled,
                (240, 135),
                [(0, 512), (69_632, 512)],
                131_072,
                (240, 136),
            ),
            (
                Fourcc::P010,
                tile4,
                (853, 480),
                [(0, 1792), (860_160, 1792)],
                1_376_256,
                (854, 480),
            ),
            (
                Fourcc::P010,
                tile4,
                (240, 135),
                [(0, 512), (81_920, 512)],
                131_072,
                (240, 136),
            ),
            (
                Fourcc::P010,
                x_tiled,
                (720, 405),
                [(0, 1536), (626_688, 1536)],
                983_040,
                (720, 406),
            ),
        ] {
            assert_eq!(
                check(format, modifier, extent, &planes, bo).ok(),
                Some(image),
                "{format:?} {modifier:?} {extent:?}"
            );
        }
    }

    /// Layouts shaped as VA-API surfaces are (CbCr after Y's rows rounded to 16, or to Tile
    /// 4's 32), with 64-byte pitches, not only the device's own exports: the odd frame
    /// imports at the even extent where the planes hold its rows.
    #[test]
    fn va_shaped_layouts_of_odd_frames_import_at_the_even_extent() {
        let stride = |w: u32, align: u32| w.next_multiple_of(2).next_multiple_of(align);
        for (modifier, row_align, pitch_align) in [
            (Modifier::LINEAR, 16, 64),
            (Modifier::I915_X_TILED, 16, 512),
            (Modifier::I915_4_TILED, 32, 128),
        ] {
            for (w, h) in [
                (853u32, 480u32),
                (427, 240),
                (641, 361),
                (240, 135),
                (720, 405),
            ] {
                let pitch = stride(w, pitch_align);
                let cbcr = pitch * h.next_multiple_of(row_align);
                let chroma_rows = h.div_ceil(2).next_multiple_of(match modifier {
                    Modifier::I915_4_TILED => 32,
                    Modifier::I915_X_TILED => 8,
                    _ => 1,
                });
                let bo = u64::from(cbcr) + u64::from(pitch) * u64::from(chroma_rows);
                assert_eq!(
                    check(
                        Fourcc::NV12,
                        modifier,
                        (w, h),
                        &[(0, pitch), (cbcr, pitch)],
                        bo
                    )
                    .ok(),
                    Some((w.next_multiple_of(2), h.next_multiple_of(2))),
                    "{modifier:?} {w}x{h} pitch {pitch} CbCr at {cbcr}"
                );
            }
        }
    }

    /// The image's added row may lie on CbCr row 0 (a 16-row LINEAR rounding of 135 rows
    /// leaves none): it is never shown, so only the picture's rows must not overlap.
    #[test]
    fn the_added_row_may_lie_on_the_next_plane() {
        let planes = [(0, 256), (256 * 135, 256)];
        assert_eq!(
            check(Fourcc::NV12, Modifier::LINEAR, (240, 135), &planes, 1 << 20).ok(),
            Some((240, 136))
        );
    }

    /// A layout that cannot hold the even image is `SubsampledExtent`: a tight odd LINEAR
    /// pitch (stride = the odd width), or a BO that ends with the picture's last row.
    #[test]
    fn an_odd_frame_whose_layout_cannot_hold_the_even_image_is_refused() {
        let tight = [(0, 853), (853 * 480, 854)];
        assert_eq!(
            odd(check(
                Fourcc::NV12,
                Modifier::LINEAR,
                (853, 480),
                &tight,
                1 << 20
            )),
            (853, 480)
        );
        let short_y = [(240 * 68, 240), (0, 240)];
        assert_eq!(
            odd(check(
                Fourcc::NV12,
                Modifier::LINEAR,
                (240, 135),
                &short_y,
                240 * 68 + 240 * 135
            )),
            (240, 135),
            "Y last, its BO ending with the picture's 135th row"
        );
    }

    /// A layout that does not fit the client's own extent keeps its own error.
    #[test]
    fn an_odd_frame_whose_own_layout_does_not_fit_keeps_its_error() {
        assert_eq!(
            stride_of(check(
                Fourcc::NV12,
                Modifier::LINEAR,
                (853, 480),
                &[(0, 852), (852 * 480, 854)],
                1 << 20
            )),
            0
        );
        assert!(matches!(
            check(
                Fourcc::NV12,
                Modifier::LINEAR,
                (853, 480),
                &[(0, 854), (854 * 100, 854)],
                1 << 20
            ),
            Err(ImportError::Offset { plane: 1 })
        ));
    }
}
