// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor in front of what a frame draws on its scanout alone
//! ([`DisplayList::draw_on_scanout`]).
//!
//! The scanout pass draws over the encoded target, so the cursor that the encode read from the
//! cursor tile would lie under every scanout operation. Where the cursor meets one recorded
//! before it, the target's encode shows the scene without the cursor, and the scanout pass
//! draws the cursor in its place among the operations, from its cover: the cursor's operations
//! over nothing, in an image of the tile's size. Everywhere else the encode reads the tile as
//! it does without such operations, and the tile itself is the same: the captures read it.
//!
//! As a scanout texture, the cover blends with the target's code values.

use koke_geom::{Buffer, Framebuffer, Rect, Size};
use koke_gpu::{ContractError, Load};

use super::{
    CursorList, CursorPass, Draw, DrawPass, Ndc, QuadPush, ScanoutEncoding, SceneDraws, Source,
    disjoint,
};
use crate::backdrop::BackdropKey;
use crate::cursor::CursorTile;
use crate::ops::{DrawOp, ScanoutOp};

/// Where a frame's cursor covers the scanout operations before it.
pub(super) struct Cover<'a, T> {
    /// The cursor's region of the scene.
    region: Rect<i32, Framebuffer>,
    cursor: &'a CursorList<T>,
    /// The pixels of the region that such an operation draws and the target's encode writes,
    /// as disjoint rectangles; never empty.
    at: Vec<Rect<i32, Framebuffer>>,
}

impl<'a, T> Cover<'a, T> {
    /// The cover of `cursor`, whose region within the scene is `region`, over `scanout` (the
    /// frame's operations) on a target whose encode writes `encoded`; `None` if they do not
    /// meet there.
    pub(super) fn new(
        cursor: &'a CursorList<T>,
        region: Rect<i32, Framebuffer>,
        scanout: &[ScanoutOp<T>],
        encoded: &[Rect<i32, Framebuffer>],
    ) -> Option<Self> {
        let at = disjoint(
            (scanout[..cursor.over].iter())
                .flat_map(ScanoutOp::drawn)
                .filter_map(|drawn| drawn.intersection(&region))
                .flat_map(|drawn| encoded.iter().filter_map(move |e| drawn.intersection(e))),
        );
        (!at.is_empty()).then_some(Self { region, cursor, at })
    }

    /// The number of scanout operations it lies over.
    pub(super) fn over(&self) -> usize {
        self.cursor.over
    }

    /// The parts of `rect` where the encode shows the cursor from its tile.
    pub(super) fn outside(&self, rect: Rect<i32, Framebuffer>) -> Vec<Rect<i32, Framebuffer>> {
        self.at.iter().fold(vec![rect], |parts, covered| {
            parts.iter().flat_map(|p| p.subtract(covered)).collect()
        })
    }

    /// The pass that draws the cover: the cursor's operations as its tile has them
    /// (`super::cursor_pass`), over nothing.
    pub(super) fn pass(&self, texture_size: impl Fn(&T) -> Size<i32, Buffer>) -> CursorPass {
        let tile = CursorTile::size_for(self.region.size());
        let origin = self.region.origin();
        let draws = SceneDraws {
            target: Ndc::at(tile, origin),
            full: self.region,
            drawable: |_: &BackdropKey| None,
            texture_size,
            opaque: false,
            users: false,
        };
        let ops: &[DrawOp<T>] = &self.cursor.ops;
        CursorPass {
            tile,
            origin,
            pass: DrawPass {
                load: Load::Clear([0.0; 4]),
                area: Rect::from_size(self.region.size()),
                draws: draws.of(ops, 0),
            },
        }
    }

    /// The draws of the cover on `target`, its colors as `encoding` makes them.
    pub(super) fn draws(
        &self,
        target: &Ndc,
        encoding: &ScanoutEncoding<'_>,
    ) -> Result<Vec<Draw>, ContractError> {
        let tile = CursorTile::size_for(self.region.size());
        let of = |part: i32, whole: i32| (f64::from(part) / f64::from(whole)) as f32;
        let (pipeline, push, second) = encoding.texture(QuadPush {
            dst: target.rect(self.region),
            color: [1.0; 4],
            uv_origin: [0.0; 2],
            uv_s: [of(self.region.width(), tile.w()), 0.0],
            uv_t: [0.0, of(self.region.height(), tile.h())],
        })?;
        let draw = |&scissor: &Rect<i32, Framebuffer>| Draw {
            pipeline,
            scissor,
            push,
            source: Some(Source::CursorCover),
            second,
        };
        Ok(self.at.iter().map(draw).collect())
    }
}

#[cfg(test)]
mod tests;
