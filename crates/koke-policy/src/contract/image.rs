// SPDX-License-Identifier: GPL-3.0-or-later
//! The images the policy's declarations name by their keys (version 3; m6-plan 3.52, 4.10;
//! m6-stage3-freeze 1.3).

/// An image the policy sends once per connection before its first use. kokeWM checks its key
/// and keeps it across generations and the host's restarts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeclareImage {
    /// SHA-256 of `kokewm-image-v1`, `width`, `height` and `scale120` (each a little-endian
    /// u32), then `rgba`.
    pub key: Vec<u8>,
    /// 1 to 256.
    pub width: u32,
    /// 1 to 256.
    pub height: u32,
    /// The output scale the pixels are for, in 120ths (120 to 480).
    pub scale120: u32,
    /// Premultiplied RGBA8, rows top to bottom, SDR colors: `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}
