// SPDX-License-Identifier: GPL-3.0-or-later
//! The YCbCr half of the start-up check of the client formats (ADR-029 decision 30, m5b-plan
//! D3): koke-gpu's check imports a buffer of each YCbCr pair with its plane views; the
//! renderer, which has the shader that samples them, then draws buffers of known codes the
//! device filled ([`GpuDevice::export_filled_ycbcr`]) and compares what it drew with the CPU's
//! model of the same draw ([`YcbcrPicture`], koke-color's decode and SDR encode), within one
//! 8-bit code. A pair is supported only if its 16 x 16 buffer draws right through each of the
//! six chroma locations (the steps and 1-px lines of [`CheckPicture`]; each location with
//! another of the six models) and a 15 x 9 crop of a 16 x 10 buffer draws right. A 15 x 9
//! buffer is no longer refused (dog3: Google Meet's odd WebRTC sizes): it imports as a
//! 16 x 10 image whose crop is drawn, which koke-render's GPU tests check per pair; whether
//! it imports does not decide whether the pair is supported.
//!
//! [`GpuDevice::export_filled_ycbcr`]: koke_gpu::GpuDevice::export_filled_ycbcr

use std::time::Duration;

use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{
    BufferFormat, EncodePlan, OutputColor, Representation, SurfaceColorState, SurfaceDecode,
};
use koke_geom::{Framebuffer, Point, Rect, Size, Transform};
use koke_gpu::{
    CapabilityTable, CheckOutcome, ClientFormat, ExportedDmabuf, Fourcc, Modifier, PlaneViews,
    SamplePath,
};

use crate::Backdrops;
use crate::encode::{EncodeDest, EncodeTarget};
use crate::frame::EncodeDamage;
use crate::ops::{DrawOp, Filter, TextureColor, TextureDraw};
use crate::renderer::{RenderError, Renderer};
use crate::texture::Texture;
use crate::ycbcr::YcbcrPicture;

/// The side of a tile of the check's scene: one 16 x 16 buffer drawn 1:1.
const TILE: i32 = 16;

/// The models of the six chroma locations' tiles, in the order of [`ChromaLocation::ALL`]:
/// each coefficient with each range once.
const MODELS: [(YcbcrCoefficients, YcbcrRange); 6] = [
    (YcbcrCoefficients::Bt601, YcbcrRange::Limited),
    (YcbcrCoefficients::Bt709, YcbcrRange::Full),
    (YcbcrCoefficients::Bt2020, YcbcrRange::Limited),
    (YcbcrCoefficients::Bt601, YcbcrRange::Full),
    (YcbcrCoefficients::Bt709, YcbcrRange::Limited),
    (YcbcrCoefficients::Bt2020, YcbcrRange::Full),
];

impl Renderer {
    /// `table` (koke-gpu's start-up check of the client formats) with each YCbCr pair it
    /// found supported checked by drawing (module docs): still `Supported` if the draws match,
    /// `InvalidResult` if they do not, and the outcome of a
    /// failure otherwise (`OutOfMemory`, `DeviceLost`, `Timeout` when the GPU work of a pair
    /// does not finish within `deadline`). The other pairs keep their outcomes.
    pub fn check_ycbcr_formats(
        &mut self,
        table: &CapabilityTable,
        deadline: Duration,
    ) -> CapabilityTable {
        let entries = table
            .entries()
            .iter()
            .map(|&(format, outcome)| {
                let drawn = match (format.path, outcome) {
                    (Some(SamplePath::Planes(views)), CheckOutcome::Supported) => {
                        self.check_ycbcr_pair(format, views, deadline)
                    }
                    _ => outcome,
                };
                (format, drawn)
            })
            .collect();
        let checked = CapabilityTable::new(entries);
        tracing::debug!(entries = ?checked.entries(), "the YCbCr client formats were drawn");
        checked
    }

    fn check_ycbcr_pair(
        &mut self,
        format: ClientFormat,
        views: PlaneViews,
        deadline: Duration,
    ) -> CheckOutcome {
        let depth = match views {
            PlaneViews::Unorm8 => CodeDepth::Bits8,
            PlaneViews::Unorm16 => CodeDepth::Bits10,
        };
        match self.draw_check(format.fourcc, format.modifier, depth, deadline) {
            Ok(outcome) => outcome,
            Err(outcome) => outcome,
        }
    }

    /// Draws the check of one pair and compares it: `Err` for a failure on the way.
    fn draw_check(
        &mut self,
        fourcc: Fourcc,
        modifier: Modifier,
        depth: CodeDepth,
        deadline: Duration,
    ) -> Result<CheckOutcome, CheckOutcome> {
        let pictures = [
            CheckPicture::steps((16, 16), depth),
            CheckPicture::steps((16, 10), depth),
        ];
        let exports = pictures
            .iter()
            .map(|p| {
                let [luma, chroma] = p.plane_bytes();
                self.gpu()
                    .export_filled_ycbcr(fourcc, modifier, p.size(), &[&luma, &chroma])
                    .map_err(|e| CheckOutcome::of_export(&e))
            })
            .collect::<Result<Vec<ExportedDmabuf>, _>>()?;
        let textures = exports
            .iter()
            .map(|e| {
                let planes = e.planes();
                self.import_texture(&e.desc(&planes)).map_err(of_render)
            })
            .collect::<Result<Vec<Texture>, _>>()?;
        let draws = check_draws(depth);
        let size = Size::<i32, Framebuffer>::new(TILE * 7, TILE).expect("a valid size");
        let mut scene = self.create_scene(size).map_err(of_render)?;
        let capture = self
            .create_capture_image(size, Fourcc::ABGR8888)
            .map_err(of_render)?;
        let plan = OutputColor::Sdr.encode_plan();
        let mut backdrops = Backdrops::new();
        let mut frame = self.offscreen_frame(&mut scene, &mut backdrops);
        for (picture, draw) in &draws {
            frame.record(DrawOp::TextureYuv {
                tex: textures[*picture].clone(),
                draw: *draw,
                damage: vec![draw.dst],
                blend: false,
            });
        }
        let readback = Rect::from_size(size);
        let encoded = frame
            .finish_with(
                EncodeDamage::Full,
                &plan,
                &[EncodeTarget {
                    dest: EncodeDest::Image(&capture),
                    damage: EncodeDamage::Full,
                    color: plan,
                    cursor: None,
                    readback: Some(readback),
                }],
            )
            .map_err(of_render)?;
        let waited = encoded.fence.wait_blocking(deadline);
        if let Err(e) = self.gpu().completed() {
            return Err(CheckOutcome::of_gpu(&e));
        }
        match waited {
            Ok(true) => {}
            Ok(false) => return Err(CheckOutcome::Timeout),
            Err(e) => return Err(CheckOutcome::of_gpu(&koke_gpu::GpuError::Sync(e))),
        }
        let read = encoded.readbacks.first().and_then(Option::as_ref);
        let Some((bytes, stride)) = read.and_then(|r| r.bytes().map(|b| (b, r.stride()))) else {
            return Ok(CheckOutcome::InvalidResult);
        };
        let expected = expected_codes(&pictures, &draws, &plan, size);
        Ok(if matches(&expected, bytes, stride) {
            CheckOutcome::Supported
        } else {
            CheckOutcome::InvalidResult
        })
    }
}

/// The outcome of a check that failed with the renderer's `e`.
fn of_render(e: RenderError) -> CheckOutcome {
    match &e {
        RenderError::Gpu(e) | RenderError::BlurImages(e) => CheckOutcome::of_gpu(e),
        RenderError::Import(e) => CheckOutcome::of_import(e),
        RenderError::Submit(e) => CheckOutcome::of_submit(e),
        RenderError::EmptyTarget
        | RenderError::OverBudget { .. }
        | RenderError::SnapshotOfOffscreen
        | RenderError::DelayTooLong { .. }
        | RenderError::UndrawnOffscreen => CheckOutcome::InvalidResult,
    }
}

/// The check's pictures ([`YcbcrPicture`]): Y a ramp of distinct codes inside the limited
/// range, and in the chroma plane a horizontal step (Cb and Cr apart at chroma column 4), a
/// vertical one (Cr at chroma row 5), a 1-px horizontal line (row 2) and a 1-px vertical
/// line (column 6), where a chroma sample a quarter of a chroma texel off its location is
/// many codes off (the six locations differ by a quarter or a half).
struct CheckPicture;

impl CheckPicture {
    fn steps((w, h): (u32, u32), depth: CodeDepth) -> YcbcrPicture {
        let scale = match depth {
            CodeDepth::Bits8 => 1,
            CodeDepth::Bits10 => 4,
        };
        let fine = move |x: u32, y: u32| match depth {
            CodeDepth::Bits8 => 0,
            CodeDepth::Bits10 => ((x + 2 * y) % 4) as u16,
        };
        YcbcrPicture::from_fn(
            (w, h),
            depth,
            move |x, y| (16 + ((x * 13 + y * 29) % 220) as u16) * scale + fine(x, y),
            move |x, y| {
                let [cb, cr] = if x == 6 {
                    [240, 16]
                } else if y == 2 {
                    [128, 128]
                } else {
                    [if x < 4 { 40 } else { 216 }, if y < 5 { 200 } else { 60 }]
                };
                [cb * scale + fine(x, y), cr * scale + fine(y, x)]
            },
        )
        .expect("the check's pictures have even sides and codes of their depth")
    }
}

/// The draws of the check on pictures of `depth`: the 16 x 16 picture (index 0) 1:1 in
/// tiles 0 to 5, one for each chroma location with its model of [`MODELS`]; the 15 x 9 crop
/// of the 16 x 10 picture (index 1) 1:1 in tile 6, decoded as an untagged YCbCr buffer is
/// (bt709 limited, type 0).
fn check_draws(depth: CodeDepth) -> Vec<(usize, TextureDraw)> {
    let decode = |model: Option<YcbcrModel>, location: Option<ChromaLocation>| {
        let decode = SurfaceDecode::from_state(&SurfaceColorState {
            description: None,
            representation: Representation {
                ycbcr: model,
                chroma_location: location,
                ..Representation::default()
            },
            format: BufferFormat::Ycbcr420(depth),
        })
        .expect("a YCbCr decode without a description");
        TextureColor::decoded(decode, None)
    };
    let draw = |tile: i32, (w, h): (i32, i32), color| TextureDraw {
        src: Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a rect"),
        dst: Rect::from_edges(tile * TILE, 0, tile * TILE + w, h).expect("a rect"),
        uv_transform: Transform::Normal,
        y_invert: false,
        alpha: 1.0,
        filter: Filter::Nearest,
        color,
        added_rows: 0,
    };
    let mut draws: Vec<(usize, TextureDraw)> = ChromaLocation::ALL
        .into_iter()
        .zip(MODELS)
        .zip(0..)
        .map(|((location, (c, r)), tile)| {
            let color = decode(Some(YcbcrModel::new(c, r)), Some(location));
            (0, draw(tile, (TILE, TILE), color))
        })
        .collect();
    draws.push((1, draw(6, (15, 9), decode(None, None))));
    draws
}

/// What the CPU's model of the draws gives: the 8-bit (R, G, B) codes of each pixel of the
/// scene of `size`, `None` where nothing is drawn.
fn expected_codes(
    pictures: &[YcbcrPicture; 2],
    draws: &[(usize, TextureDraw)],
    plan: &EncodePlan,
    size: Size<i32, Framebuffer>,
) -> Vec<Option<[u8; 3]>> {
    let mut codes = vec![None; (size.w() * size.h()) as usize];
    for (picture, draw) in draws {
        let picture = &pictures[*picture];
        let (Some(decode), Some(ycbcr)) = (draw.color.decode, draw.color.ycbcr()) else {
            continue;
        };
        for y in draw.dst.top()..draw.dst.bottom() {
            for x in draw.dst.left()..draw.dst.right() {
                let p = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                let sample = picture.sample(
                    draw.src_point(p),
                    draw.y_invert,
                    draw.filter,
                    ycbcr.chroma_location,
                );
                let [r, g, b, _] = decode.apply(sample);
                let encoded = plan.apply([r, g, b]);
                codes[(y * size.w() + x) as usize] =
                    Some(encoded.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
            }
        }
    }
    codes
}

/// True if the ABGR8888 rows of `stride` bytes in `bytes` hold `expected` within one code.
fn matches(expected: &[Option<[u8; 3]>], bytes: &[u8], stride: u32) -> bool {
    let width = (TILE * 7) as usize;
    expected.iter().enumerate().all(|(i, want)| {
        let Some(want) = want else {
            return true;
        };
        let at = (i / width) * stride as usize + (i % width) * 4;
        let Some(got) = bytes.get(at..at + 3) else {
            return false;
        };
        got.iter().zip(want).all(|(&g, &w)| g.abs_diff(w) <= 1)
    })
}

#[cfg(test)]
mod tests {
    use koke_color::ycbcr::{ChromaLocation, CodeDepth};
    use koke_color::{BufferFormat, OutputColor, SurfaceColorState, SurfaceDecode};
    use koke_geom::{Framebuffer, Size};

    use super::{CheckPicture, MODELS, TILE, check_draws, expected_codes, matches};
    use crate::ops::TextureColor;

    fn size() -> Size<i32, Framebuffer> {
        Size::new(TILE * 7, TILE).unwrap()
    }

    fn pictures(depth: CodeDepth) -> [crate::ycbcr::YcbcrPicture; 2] {
        [
            CheckPicture::steps((16, 16), depth),
            CheckPicture::steps((16, 10), depth),
        ]
    }

    /// The six tiles draw each chroma location with another model, all of them once, and
    /// the crop draws 15 x 9 of the 16 x 10 picture as an untagged buffer.
    #[test]
    fn the_draws_cover_every_location_and_model() {
        let draws = check_draws(CodeDepth::Bits8);
        assert_eq!(draws.len(), 7);
        for (i, (picture, draw)) in draws[..6].iter().enumerate() {
            let ycbcr = draw.color.ycbcr().expect("a YCbCr decode");
            assert_eq!(*picture, 0);
            assert_eq!(ycbcr.chroma_location, ChromaLocation::ALL[i]);
            assert_eq!(
                (ycbcr.model.coefficients, ycbcr.model.range),
                MODELS[i],
                "tile {i}"
            );
            assert_eq!(draw.dst.left(), i as i32 * TILE);
        }
        let (picture, crop) = draws[6];
        assert_eq!(picture, 1);
        assert_eq!((crop.dst.width(), crop.dst.height()), (15, 9));
        let untagged = SurfaceDecode::from_state(&SurfaceColorState::untagged(
            BufferFormat::Ycbcr420(CodeDepth::Bits8),
        ))
        .unwrap();
        assert_eq!(crop.color, TextureColor::decoded(untagged, None));
        for depth in [CodeDepth::Bits8, CodeDepth::Bits10] {
            let draws = check_draws(depth);
            assert!(
                draws
                    .iter()
                    .all(|(_, d)| d.color.ycbcr().unwrap().depth == depth)
            );
        }
    }

    /// A draw that puts the chroma samples at any other of the six locations is more than a
    /// code off somewhere in its tile, on 8-bit and 10-bit pictures: the check tells the
    /// locations apart.
    #[test]
    fn every_other_chroma_location_is_off_by_more_than_a_code() {
        let plan = OutputColor::Sdr.encode_plan();
        for depth in [CodeDepth::Bits8, CodeDepth::Bits10] {
            let pictures = pictures(depth);
            let draws = check_draws(depth);
            let right = expected_codes(&pictures, &draws, &plan, size());
            for (tile, (_, draw)) in draws[..6].iter().enumerate() {
                let decode = draw.color.decode.unwrap();
                let ycbcr = decode.ycbcr().unwrap();
                for other in ChromaLocation::ALL {
                    if other == ycbcr.chroma_location {
                        continue;
                    }
                    let state = SurfaceColorState {
                        description: None,
                        representation: koke_color::Representation {
                            ycbcr: Some(ycbcr.model),
                            chroma_location: Some(other),
                            ..Default::default()
                        },
                        format: BufferFormat::Ycbcr420(depth),
                    };
                    let mut moved = *draw;
                    moved.color =
                        TextureColor::decoded(SurfaceDecode::from_state(&state).unwrap(), None);
                    let wrong = expected_codes(&pictures, &[(0, moved)], &plan, size());
                    let apart = right.iter().zip(&wrong).any(|(r, w)| match (r, w) {
                        (Some(r), Some(w)) => r.iter().zip(w).any(|(a, b)| a.abs_diff(*b) > 1),
                        _ => false,
                    });
                    assert!(apart, "{depth:?} tile {tile}: {other:?} looks right");
                }
            }
        }
    }

    /// The comparison takes a code either way and no more, and a short readback fails.
    #[test]
    fn readbacks_match_within_one_code() {
        let plan = OutputColor::Sdr.encode_plan();
        let pictures = pictures(CodeDepth::Bits8);
        let expected = expected_codes(&pictures, &check_draws(CodeDepth::Bits8), &plan, size());
        let width = (TILE * 7) as usize;
        let stride = width as u32 * 4 + 32;
        let bytes_of = |shift: i16| {
            let mut bytes = vec![0u8; stride as usize * TILE as usize];
            for (i, want) in expected.iter().enumerate() {
                let at = (i / width) * stride as usize + (i % width) * 4;
                if let Some(want) = want {
                    for c in 0..3 {
                        bytes[at + c] = (i16::from(want[c]) + shift).clamp(0, 255) as u8;
                    }
                }
            }
            bytes
        };
        assert!(expected.iter().filter(|e| e.is_some()).count() == 6 * 256 + 15 * 9);
        assert!(matches(&expected, &bytes_of(0), stride));
        assert!(matches(&expected, &bytes_of(1), stride));
        assert!(!matches(&expected, &bytes_of(2), stride));
        let short = bytes_of(0);
        assert!(!matches(
            &expected,
            &short[..short.len() - stride as usize],
            stride
        ));
    }
}
