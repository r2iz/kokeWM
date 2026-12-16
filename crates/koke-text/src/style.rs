// SPDX-License-Identifier: GPL-3.0-or-later
//! How a run of text is set: its family, size, weight and overflow, on one line in logical
//! px (m6-plan 4.3: the UI tree's text style; a run never wraps).

/// A font family: generic, mapped to a name by the [`FontLibrary`](crate::FontLibrary)'s
/// [`Families`](crate::Families), or by name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// `sans-serif`.
    SansSerif,
    /// `serif`.
    Serif,
    /// `monospace`.
    Monospace,
    /// A family by name (at most 64 bytes in the contract).
    Named(String),
}

/// What happens to a run wider than its room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Overflow {
    /// The run is cut at its room's edge.
    Clip,
    /// The run ends with `…` inside its room.
    Ellipsis,
}

/// The style of a run: family, size, weight and overflow. The size is kept in 1/64 logical
/// px, so that equal styles are equal keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextStyle {
    family: FontFamily,
    size_64: u32,
    weight: u16,
    overflow: Overflow,
}

impl TextStyle {
    /// The smallest size in logical px (the contract's lower bound).
    pub const MIN_SIZE: f32 = 4.0;
    /// The largest size in logical px (the contract's upper bound).
    pub const MAX_SIZE: f32 = 256.0;
    /// A line's height over the size (WF's title: a 20 px font in a 25 px bar).
    pub const LINE_HEIGHT: f32 = 1.25;

    /// A style of `family` at `size` logical px (clamped to
    /// [`MIN_SIZE`](Self::MIN_SIZE)..=[`MAX_SIZE`](Self::MAX_SIZE); not a number is the
    /// smallest), `weight` (clamped to 100..=900) and `overflow`.
    pub fn new(family: FontFamily, size: f32, weight: u16, overflow: Overflow) -> Self {
        let size = if size.is_nan() {
            Self::MIN_SIZE
        } else {
            size.clamp(Self::MIN_SIZE, Self::MAX_SIZE)
        };
        Self {
            family,
            size_64: (size * 64.0).round() as u32,
            weight: weight.clamp(100, 900),
            overflow,
        }
    }

    /// The family.
    pub fn family(&self) -> &FontFamily {
        &self.family
    }

    /// The size in logical px.
    pub fn size(&self) -> f32 {
        self.size_64 as f32 / 64.0
    }

    /// The weight, 100..=900.
    pub fn weight(&self) -> u16 {
        self.weight
    }

    /// The overflow.
    pub fn overflow(&self) -> Overflow {
        self.overflow
    }

    /// A line's height in logical px.
    pub fn line_height(&self) -> f32 {
        self.size() * Self::LINE_HEIGHT
    }
}
