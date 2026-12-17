// SPDX-License-Identifier: GPL-3.0-or-later
//! Pre-encoding 8-bit SDR cursor images into PQ/BT.2020 code values for an HDR10 hardware
//! cursor plane.
//!
//! Hardware cursor planes blend premultiplied `ARGB8888` pixels directly in output code space.
//! Fractional alpha blended in PQ code space produces large perceptual error, so only binary
//! alpha pixels (`0` or `255`) are accepted for hardware cursor pre-encoding.

use crate::blend_space::BlendSpace;
use crate::output::{EncodePlan, PqParams};
use crate::transfer::TransferFunction;

/// CPU encoder that turns premultiplied `ARGB8888` (`[B, G, R, A]`) SDR cursor pixels with
/// binary alpha into PQ/BT.2020 `ARGB8888` pixels for an HDR10 cursor plane.
#[derive(Debug, Clone, PartialEq)]
pub struct HdrCursorEncoder {
    pq: PqParams,
    /// Precomputed PQ code for every opaque neutral gray level `0..=255`.
    gray_lut: [u8; 256],
    /// Precomputed blend-space linear light for every 8-bit channel value `0..=255`.
    decode_lut: [f64; 256],
}

impl HdrCursorEncoder {
    /// Builds an HDR10 cursor encoder for `encode`, or `None` when `encode` is not PQ/BT.2020.
    pub fn from_encode(encode: &EncodePlan) -> Option<Self> {
        let pq = encode.pq()?;
        let mut gray_lut = [0u8; 256];
        let mut decode_lut = [0.0f64; 256];
        for i in 0..=255usize {
            let f = f64::from(u8::try_from(i).expect("0..=255 fits in u8")) / 255.0;
            decode_lut[i] = BlendSpace::TRANSFER.decode(f);
            let encoded = encode.apply([f, f, f]);
            gray_lut[i] = quantize_u8(encoded[0]);
        }
        Some(Self {
            pq,
            gray_lut,
            decode_lut,
        })
    }

    /// Encodes one premultiplied `ARGB8888` (`[B, G, R, A]`) pixel. Returns `None` if its
    /// alpha is fractional (`1..=254`).
    pub fn encode_pixel_argb8888(&self, bgra: [u8; 4]) -> Option<[u8; 4]> {
        let [b, g, r, a] = bgra;
        if a == 0 {
            return Some([0, 0, 0, 0]);
        }
        if a != u8::MAX {
            return None;
        }
        if b == g && g == r {
            let code = self.gray_lut[usize::from(b)];
            return Some([code, code, code, u8::MAX]);
        }
        let linear = [
            self.decode_lut[usize::from(r)],
            self.decode_lut[usize::from(g)],
            self.decode_lut[usize::from(b)],
        ];
        let [er, eg, eb] =
            self.pq.matrix.apply(linear).map(|v| {
                quantize_u8(TransferFunction::Pq.encode((v * self.pq.scale).clamp(0.0, 1.0)))
            });
        Some([eb, eg, er, u8::MAX])
    }

    /// Converts a private ARGB8888 snapshot in place. Discard it on failure
    /// (truncated pixels or fractional alpha), as it may be partially converted.
    pub fn encode_argb8888(&self, pixels: &mut [u8]) -> Option<()> {
        let (chunks, remainder) = pixels.as_chunks_mut::<4>();
        if !remainder.is_empty() {
            return None;
        }
        for pixel in chunks {
            *pixel = self.encode_pixel_argb8888(*pixel)?;
        }
        Some(())
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "value is clamped to [0, 1] before scaling to [0, 255]"
)]
fn quantize_u8(v: f64) -> u8 {
    if v.is_nan() {
        0
    } else {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}
