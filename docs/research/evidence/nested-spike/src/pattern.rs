// SPDX-License-Identifier: GPL-3.0-or-later
//! The known test pattern: a list of opaque draw operations that the GPU records and the CPU
//! rasterizes, so the expected image and the presented buffer come from one description.
//!
//! Every operation is opaque and pixel-aligned, so the expected image is exact (no ±1).

/// Pixel rectangle `[x0, x1) x [y0, y1)` in buffer pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// The `TEX` x `TEX` texture repeated from the buffer origin, sampled 1:1.
    Texture(Rect),
    Solid(Rect, [u8; 3]),
}

/// Edge of the square client texture.
pub const TEX: u32 = 256;

/// Texel (RGB) of the client texture; exercises all 8-bit levels in every channel.
pub fn texel(x: u32, y: u32) -> [u8; 3] {
    let (x, y) = (x % TEX, y % TEX);
    [
        ((x * 7 + y * 13) & 255) as u8,
        ((x ^ y) & 255) as u8,
        ((x * y) & 255) as u8,
    ]
}

const CORNER: u32 = 24;
const MARK: u32 = 8;
const MOVER: u32 = 32;

/// Operations for a `w` x `h` buffer at animation step `frame`.
pub fn scene(w: u32, h: u32, frame: u64) -> Vec<Op> {
    let r = |x0: u32, y0: u32, x1: u32, y1: u32| Rect {
        x0: x0.min(w),
        y0: y0.min(h),
        x1: x1.min(w),
        y1: y1.min(h),
    };
    let mut ops = vec![Op::Texture(r(0, 0, w, h))];
    // One black mark per texture tile at a tile-specific spot, so tiles are distinguishable.
    for ty in 0..h.div_ceil(TEX) {
        for tx in 0..w.div_ceil(TEX) {
            let (x, y) = (
                tx * TEX + 32 + 12 * (tx % 16),
                ty * TEX + 32 + 12 * (ty % 16),
            );
            ops.push(Op::Solid(r(x, y, x + MARK, y + MARK), [0, 0, 0]));
        }
    }
    if w > MOVER && h > MOVER {
        let x = (frame * 8 % (w - MOVER) as u64) as u32;
        let y = h / 2 - MOVER / 2;
        ops.push(Op::Solid(r(x, y, x + MOVER, y + MOVER), [255, 0, 255]));
    }
    let yellow = [255, 255, 0];
    ops.push(Op::Solid(r(0, 0, w, 1), yellow));
    ops.push(Op::Solid(r(0, h.saturating_sub(1), w, h), yellow));
    ops.push(Op::Solid(r(0, 0, 1, h), yellow));
    ops.push(Op::Solid(r(w.saturating_sub(1), 0, w, h), yellow));
    let (cx, cy) = (w.saturating_sub(CORNER), h.saturating_sub(CORNER));
    ops.push(Op::Solid(r(0, 0, CORNER, CORNER), [255, 0, 0]));
    ops.push(Op::Solid(r(cx, 0, w, CORNER), [0, 255, 0]));
    ops.push(Op::Solid(r(0, cy, CORNER, h), [0, 0, 255]));
    ops.push(Op::Solid(r(cx, cy, w, h), [255, 255, 255]));
    ops
}

/// CPU reference: RGB bytes, row-major, `w * h * 3`.
pub fn rasterize(ops: &[Op], w: u32, h: u32) -> Vec<u8> {
    let mut img = vec![0u8; (w * h * 3) as usize];
    for op in ops {
        let (rect, solid) = match *op {
            Op::Texture(r) => (r, None),
            Op::Solid(r, c) => (r, Some(c)),
        };
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                let o = ((y * w + x) * 3) as usize;
                img[o..o + 3].copy_from_slice(&solid.unwrap_or_else(|| texel(x, y)));
            }
        }
    }
    img
}

/// Binary PPM (P6) of an RGB image, as grim writes with `-t ppm`.
pub fn ppm(rgb: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    out.extend_from_slice(rgb);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
        let o = ((y * w + x) * 3) as usize;
        [img[o], img[o + 1], img[o + 2]]
    }

    #[test]
    fn corners_border_and_texture_are_where_expected() {
        let (w, h) = (640, 480);
        let img = rasterize(&scene(w, h, 0), w, h);
        assert_eq!(px(&img, w, 0, 0), [255, 0, 0]);
        assert_eq!(px(&img, w, w - 1, 0), [0, 255, 0]);
        assert_eq!(px(&img, w, 0, h - 1), [0, 0, 255]);
        assert_eq!(px(&img, w, w - 1, h - 1), [255, 255, 255]);
        assert_eq!(px(&img, w, 100, 0), [255, 255, 0]);
        assert_eq!(px(&img, w, 300, 100), texel(300, 100));
    }

    #[test]
    fn tile_marks_differ_between_tiles() {
        let (w, h) = (600, 300);
        let img = rasterize(&scene(w, h, 0), w, h);
        assert_eq!(px(&img, w, 32, 32), [0, 0, 0]);
        assert_eq!(px(&img, w, 256 + 44, 32), [0, 0, 0]);
        assert_eq!(px(&img, w, 256 + 32, 32), texel(256 + 32, 32));
    }

    #[test]
    fn mover_depends_on_frame() {
        let (w, h) = (640, 480);
        let a = rasterize(&scene(w, h, 0), w, h);
        let b = rasterize(&scene(w, h, 10), w, h);
        assert_eq!(px(&a, w, 1, h / 2), [255, 0, 255]);
        assert_eq!(px(&b, w, 81, h / 2), [255, 0, 255]);
        assert_ne!(a, b);
    }

    #[test]
    fn tiny_buffers_do_not_panic() {
        for (w, h) in [(1, 1), (2, 3), (24, 24), (33, 33)] {
            assert_eq!(rasterize(&scene(w, h, 7), w, h).len(), (w * h * 3) as usize);
        }
    }

    #[test]
    fn ppm_header() {
        assert!(ppm(&[1, 2, 3], 1, 1).starts_with(b"P6\n1 1\n255\n"));
    }
}
