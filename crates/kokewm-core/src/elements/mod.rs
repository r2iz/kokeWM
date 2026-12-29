// SPDX-License-Identifier: GPL-3.0-or-later
//! Smithay render elements and the effect extension of the renderer they draw with.
pub(crate) mod backdrop;
pub(crate) mod client_glass;
pub(crate) mod color;
pub(crate) mod commit;
pub(crate) mod cube;
pub(crate) mod cursor;
pub(crate) mod declared;
pub(crate) mod effect;
pub(crate) mod fold;
pub(crate) mod folded;
pub(crate) mod ghost;
pub(crate) mod image;
pub(crate) mod joined;
pub(crate) mod layer;
pub(crate) mod mirrored;
pub(crate) mod overlay;
pub(crate) mod overview;
pub(crate) mod pixels;
pub(crate) mod plane;
pub(crate) mod scanout;
pub(crate) mod scene;
pub(crate) mod sky;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "m6 wave 3b: U5 wires the decorations' elements in"
    )
)]
pub(crate) mod ui;
pub(crate) mod withheld;

#[cfg(all(test, feature = "testkit"))]
mod tests;
