// SPDX-License-Identifier: GPL-3.0-or-later
//! The rich controls' colors. A policy changes none of them.

use koke_ui::Color;

pub(super) const SURFACE: Color = Color(0x1119_24FF);
pub(super) const RAISED: Color = Color(0x2430_41FF);
pub(super) const WELL: Color = Color(0x1A24_32FF);
pub(super) const HAIRLINE: Color = Color(0x3240_53FF);
pub(super) const TRACK: Color = Color(0x2B38_4AFF);
pub(super) const TEXT: Color = Color(0xF3F6_FBFF);
pub(super) const QUIET: Color = Color(0xACB8_C9FF);
pub(super) const INK: Color = Color(0x0716_1CFF);

pub(super) const VIEW: Color = Color(0x64AE_FFFF);
/// The two frames' colors (`layout::TEAL`, `layout::GOLD`).
pub(super) const CONTROL: Color = Color(0x08D4_B3FF);
pub(super) const DESKTOP: Color = Color(0xFFA3_17FF);

/// The width of a figure's cell in a caption.
pub(super) const FIGURE: f64 = 7.5;

/// `part` of `b` in `a`, opaque.
pub(super) fn mix(a: Color, b: Color, part: f32) -> Color {
    let (a, b) = (a.rgba(), b.rgba());
    let channel = |i: usize| {
        let (a, b) = (f32::from(a[i]), f32::from(b[i]));
        (a + (b - a) * part).round() as u8
    };
    Color(u32::from_be_bytes([
        channel(0),
        channel(1),
        channel(2),
        0xFF,
    ]))
}
