// SPDX-License-Identifier: GPL-3.0-or-later
//! The known pattern of the WSI test client (m5b-plan E1; `examples/wsi_client`): a grid of
//! patches inside a border of reference white, as the texels of the swapchain's format.
//! e2e's `ext_wsi` hands the client its texels at the pattern's own size (`--texels`) and
//! reads it back against the CPU reference of the same pattern (its `wsi_pattern`); S10's
//! s10-wsi has the client draw it stretched over its window (`--pattern`, at 1920x1080), so
//! that both show one pattern (J-3187).

/// The border's width, in pixels.
const BORDER: u32 = 4;
/// A patch's side, in pixels.
const CELL: u32 = 16;
/// The patches in a row.
const COLUMNS: u32 = 3;
/// PQ's code of 203 cd/m² (BT.2408's reference white) in 10 bits.
const PQ_REFERENCE_WHITE: u16 = 594;

/// The texels of a swapchain format, premultiplied (Vulkan's `PRE_MULTIPLIED`, Wayland's
/// electrical premultiplication).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Texel {
    /// `A2B10G10R10_UNORM_PACK32`: 10-bit codes of R, G, B and a 2-bit α code.
    Unorm10([u16; 4]),
    /// `R16G16B16A16_SFLOAT`: R, G, B, α, each exactly a half float.
    Float16([f32; 4]),
}

impl Texel {
    /// The sample a UNORM or float view reads: R, G, B, α.
    pub fn sample(self) -> [f64; 4] {
        match self {
            Self::Unorm10([r, g, b, a]) => [
                f64::from(r) / 1023.0,
                f64::from(g) / 1023.0,
                f64::from(b) / 1023.0,
                f64::from(a) / 3.0,
            ],
            Self::Float16(v) => v.map(f64::from),
        }
    }

    /// The texel's bytes, as the image holds them.
    pub fn bytes(self) -> Vec<u8> {
        match self {
            Self::Unorm10([r, g, b, a]) => {
                assert!(r < 1024 && g < 1024 && b < 1024 && a < 4, "{self:?}");
                let packed =
                    u32::from(r) | u32::from(g) << 10 | u32::from(b) << 20 | u32::from(a) << 30;
                packed.to_le_bytes().to_vec()
            }
            Self::Float16(v) => v.into_iter().flat_map(|c| half(c).to_le_bytes()).collect(),
        }
    }
}

/// The bits of `value` as a half float.
///
/// # Panics
/// If `value` is no half float exactly (the pattern holds only such values: what the
/// client presents is then what the reference reads).
fn half(value: f32) -> u16 {
    let sign = if value.is_sign_negative() { 0x8000 } else { 0 };
    let magnitude = value.abs();
    if magnitude == 0.0 {
        return sign;
    }
    let exponent = magnitude.log2().floor() as i32;
    let mantissa = magnitude / 2f32.powi(exponent) - 1.0;
    let bits = mantissa * 1024.0;
    assert!(
        (-14..=15).contains(&exponent) && bits.fract() == 0.0,
        "{value} is no normal half float"
    );
    let exponent = u16::try_from(exponent + 15).expect("a biased exponent");
    sign | exponent << 10 | bits as u16
}

/// A named patch of the pattern.
#[derive(Clone, Copy, Debug)]
struct Patch {
    name: &'static str,
    texel: Texel,
}

/// The pattern: its border and its patches, row by row.
#[derive(Clone, Debug)]
pub struct Pattern {
    border: Texel,
    patches: Vec<Patch>,
}

impl Pattern {
    /// HDR10's pattern in 10-bit PQ codes on BT.2020: black, the reference white, the peak
    /// (10000 cd/m²), BT.2020's red, green and blue at the reference white's code, the
    /// reference white at α 2/3 and 1/3, and transparent black.
    pub fn hdr10() -> Self {
        let w = PQ_REFERENCE_WHITE;
        let patch = |name, texel| Patch {
            name,
            texel: Texel::Unorm10(texel),
        };
        Self {
            border: Texel::Unorm10([w, w, w, 3]),
            patches: vec![
                patch("black", [0, 0, 0, 3]),
                patch("reference white", [w, w, w, 3]),
                patch("peak", [1023, 1023, 1023, 3]),
                patch("saturated red", [w, 0, 0, 3]),
                patch("saturated green", [0, w, 0, 3]),
                patch("saturated blue", [0, 0, w, 3]),
                patch("alpha 2/3", [w * 2 / 3, w * 2 / 3, w * 2 / 3, 2]),
                patch("alpha 1/3", [w / 3, w / 3, w / 3, 1]),
                patch("transparent", [0, 0, 0, 0]),
            ],
        }
    }

    /// The pattern of a linear half-float swapchain on BT.709 (scRGB's or BT.709's linear
    /// one), 1.0 at the reference white: black, the reference white, 4 times it, BT.709's
    /// red, a color with a negative red (outside BT.709), a negative gray, the reference
    /// white at α 1/2 and 1/4, and transparent black.
    pub fn linear_half_float() -> Self {
        let patch = |name, texel| Patch {
            name,
            texel: Texel::Float16(texel),
        };
        Self {
            border: Texel::Float16([1.0, 1.0, 1.0, 1.0]),
            patches: vec![
                patch("black", [0.0, 0.0, 0.0, 1.0]),
                patch("reference white", [1.0, 1.0, 1.0, 1.0]),
                patch("above the reference white", [4.0, 4.0, 4.0, 1.0]),
                patch("saturated red", [1.0, 0.0, 0.0, 1.0]),
                patch("negative red", [-0.25, 0.5, 0.5, 1.0]),
                patch("negative gray", [-0.5, -0.5, -0.5, 1.0]),
                patch("alpha 1/2", [0.5, 0.5, 0.5, 0.5]),
                patch("alpha 1/4", [0.25, 0.25, 0.25, 0.25]),
                patch("transparent", [0.0, 0.0, 0.0, 0.0]),
            ],
        }
    }

    fn rows(&self) -> u32 {
        u32::try_from(self.patches.len())
            .expect("a few patches")
            .div_ceil(COLUMNS)
    }

    /// The pattern's size in pixels: the swapchain's extent.
    pub fn extent(&self) -> (u32, u32) {
        (2 * BORDER + COLUMNS * CELL, 2 * BORDER + self.rows() * CELL)
    }

    /// The patch at (`x`, `y`), or `None` on the border.
    fn patch_at(&self, x: u32, y: u32) -> Option<&Patch> {
        let (w, h) = self.extent();
        if x < BORDER || y < BORDER || x >= w - BORDER || y >= h - BORDER {
            return None;
        }
        let index = (y - BORDER) / CELL * COLUMNS + (x - BORDER) / CELL;
        self.patches.get(usize::try_from(index).expect("an index"))
    }

    pub fn texel_at(&self, x: u32, y: u32) -> Texel {
        self.patch_at(x, y).map_or(self.border, |p| p.texel)
    }

    /// The name of what is at (`x`, `y`): a patch, or the border.
    pub fn name_at(&self, x: u32, y: u32) -> &'static str {
        self.patch_at(x, y).map_or("border", |p| p.name)
    }

    /// The texels, row by row, tightly packed (the client's `--texels`).
    pub fn texels(&self) -> Vec<u8> {
        let (w, h) = self.extent();
        self.stretched(w, h)
    }

    /// The pattern's texels stretched over `width` x `height` pixels (the nearest of its own
    /// pixels), row by row, tightly packed: what the client draws of `--pattern`.
    pub fn stretched(&self, width: u32, height: u32) -> Vec<u8> {
        let (w, h) = self.extent();
        let at = |i: u32, of: u32, own: u32| {
            u32::try_from(u64::from(i) * u64::from(own) / u64::from(of)).expect("within its own")
        };
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| self.texel_at(at(x, width, w), at(y, height, h)).bytes())
            .collect()
    }

    /// The pattern named `name` (`hdr10`, `linear-half-float`), if there is one.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "hdr10" => Some(Self::hdr10()),
            "linear-half-float" => Some(Self::linear_half_float()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_are_exact() {
        assert_eq!(half(0.0), 0);
        assert_eq!(half(1.0), 0x3c00);
        assert_eq!(half(4.0), 0x4400);
        assert_eq!(half(0.25), 0x3400);
        assert_eq!(half(-0.25), 0xb400);
        assert_eq!(half(-0.5), 0xb800);
    }

    #[test]
    #[should_panic(expected = "no normal half float")]
    fn a_value_that_is_no_half_float_is_refused() {
        half(0.1);
    }

    #[test]
    fn the_texels_are_packed_as_the_formats_hold_them() {
        let hdr10 = Pattern::hdr10();
        assert_eq!(hdr10.extent(), (56, 56));
        let texels = hdr10.texels();
        assert_eq!(texels.len(), 56 * 56 * 4);
        // The border, then the first patch (black) from (4, 4).
        let at = |x: usize, y: usize| {
            let i = (y * 56 + x) * 4;
            u32::from_le_bytes(texels[i..i + 4].try_into().unwrap())
        };
        assert_eq!(at(0, 0), 594 | 594 << 10 | 594 << 20 | 3 << 30);
        assert_eq!(at(4, 4), 3 << 30);
        assert_eq!(hdr10.name_at(4 + 16, 4), "reference white");
        assert_eq!(at(4 + 2 * 16, 4), 1023 | 1023 << 10 | 1023 << 20 | 3 << 30);
        assert_eq!(at(55, 55), at(0, 0));

        let linear = Pattern::linear_half_float();
        let texels = linear.texels();
        assert_eq!(texels.len(), 56 * 56 * 8);
        // The negative red at the second row's second patch.
        let i = ((4 + 16) * 56 + 4 + 16) * 8;
        assert_eq!(
            texels[i..i + 8],
            [0x00, 0xb4, 0x00, 0x38, 0x00, 0x38, 0x00, 0x3c]
        );
        assert_eq!(linear.name_at(4 + 16, 4 + 16), "negative red");
    }

    /// `--pattern`'s texels: the pattern stretched, each of its pixels the nearest of the
    /// pattern's own; at its own size, its `--texels`.
    #[test]
    fn the_stretched_pattern_covers_the_window_with_the_nearest_texels() {
        let hdr10 = Pattern::hdr10();
        assert_eq!(hdr10.stretched(56, 56), hdr10.texels());
        let (w, h) = (1920, 1080);
        let texels = hdr10.stretched(w, h);
        assert_eq!(texels.len(), 1920 * 1080 * 4);
        let at = |x: u32, y: u32| {
            let i = usize::try_from((y * w + x) * 4).unwrap();
            texels[i..i + 4].to_vec()
        };
        assert_eq!(at(0, 0), hdr10.texel_at(0, 0).bytes(), "the border");
        // The peak, the first row's third patch: from 1920 * 36 / 56 on.
        assert_eq!(at(1235, 300), hdr10.texel_at(38, 15).bytes());
        assert_eq!(hdr10.name_at(38, 15), "peak");
        assert_eq!(at(1919, 1079), at(0, 0));
        assert!(Pattern::named("linear-half-float").is_some());
        assert!(Pattern::named("scrgb").is_none());
    }
}
