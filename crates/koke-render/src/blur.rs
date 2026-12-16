// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a glass's blur reads and writes ([`BlurLayout`]): its rectangle at each level of the
//! output's chain of halved images, anchored to the scene's pixel grid, so that a glass reads
//! the same texels whatever else is blurred with it and wherever it moves by whole texels.
//!
//! Level `j` has a texel for every `2^j`x`2^j` block of scene px, `⌈w / 2^j⌉`x`⌈h / 2^j⌉`
//! of them ([`level_size`]); level 0 is the scene. A halving writes texel `x` of level `j`
//! from texels `2x − 1` to `2x + 2` of level `j − 1` (the dual Kawase down filter: its
//! centre and four diagonal bilinear taps a texel away), so each level's rectangle is the
//! next one's doubled and grown by a texel each way. The glass's own image is its rectangle
//! of the last level: the glass's region in that level's texels grown by the disc's
//! [`margin`](crate::ops::BlurFilter::margin). Every rectangle is clipped to its level, whose
//! edge texels the sampler repeats.

use koke_geom::{Framebuffer, Rect, Size};

use crate::ops::BlurFilter;

/// The size of level `level` of the chain of a scene of `scene` size: `⌈w / 2^level⌉` by
/// `⌈h / 2^level⌉`.
pub(crate) fn level_size(scene: Size<i32, Framebuffer>, level: u32) -> Size<i32, Framebuffer> {
    let div = |v: i32| {
        let d = 1i64 << level;
        ((i64::from(v) + d - 1) / d) as i32
    };
    Size::new(div(scene.w()), div(scene.h())).expect("a level of a valid size")
}

/// The rectangles of one glass's blur at each level ([`BlurLayout::at`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlurLayout {
    /// Level `j`'s rectangle at index `j`, from the scene (0) to the glass's own image.
    rects: Vec<Rect<i32, Framebuffer>>,
}

impl BlurLayout {
    /// The layout of a glass over `region` of a scene of `scene` size blurred by `filter`;
    /// `None` if `region` lies outside the scene.
    pub(crate) fn new(
        scene: Size<i32, Framebuffer>,
        region: Rect<i32, Framebuffer>,
        filter: &BlurFilter,
    ) -> Option<Self> {
        let visible = region
            .intersection(&Rect::from_size(scene))
            .filter(|r| !r.is_empty())?;
        let k = filter.level();
        let level_rect = |j: u32| Rect::from_size(level_size(scene, j));
        let m = filter.margin();
        let d = 1i32 << k;
        let floor = |v: i32| v.div_euclid(d);
        let ceil = |v: i32| -(-v).div_euclid(d);
        let last = Rect::from_edges(
            floor(visible.left()) - m,
            floor(visible.top()) - m,
            ceil(visible.right()) + m,
            ceil(visible.bottom()) + m,
        )
        .expect("a grown rectangle")
        .intersection(&level_rect(k))
        .expect("the visible region lies inside the scene");
        let mut rects = vec![last];
        for j in (0..k).rev() {
            let up = rects.last().expect("a level");
            let grown = Rect::from_edges(
                2 * up.left() - 1,
                2 * up.top() - 1,
                2 * up.right() + 1,
                2 * up.bottom() + 1,
            )
            .expect("a grown rectangle")
            .intersection(&level_rect(j))
            .expect("a level's rectangle meets the one below it");
            rects.push(grown);
        }
        rects.reverse();
        Some(Self { rects })
    }

    /// The glass's level: its own image is [`BlurLayout::at`] this level.
    pub(crate) fn level(&self) -> u32 {
        (self.rects.len() - 1) as u32
    }

    /// Its rectangle of level `j` (0: the scene, which it reads; up to [`BlurLayout::level`]).
    pub(crate) fn at(&self, j: u32) -> Rect<i32, Framebuffer> {
        self.rects[j as usize]
    }

    /// The part of the scene it reads.
    pub(crate) fn read_region(&self) -> Rect<i32, Framebuffer> {
        self.rects[0]
    }

    /// Its own image's size: its rectangle of the last level.
    pub(crate) fn image_size(&self) -> Size<i32, Framebuffer> {
        self.at(self.level()).size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn size(w: i32, h: i32) -> Size<i32, Framebuffer> {
        Size::new(w, h).unwrap()
    }

    #[test]
    fn levels_round_up() {
        assert_eq!(level_size(size(3840, 2160), 1), size(1920, 1080));
        assert_eq!(level_size(size(3840, 2160), 5), size(120, 68));
        assert_eq!(level_size(size(5, 3), 1), size(3, 2));
        assert_eq!(level_size(size(5, 3), 3), size(1, 1));
    }

    /// Each level's rectangle holds every texel the halving into the next one reads (texels
    /// `2x − 1` to `2x + 2`), within the level; the last one holds the region's texels and
    /// the disc's margin.
    #[test]
    fn each_level_holds_what_the_next_one_reads() {
        let scene = size(400, 300);
        for (region, radius) in [
            (rect(100, 80, 260, 200), 12.0),
            (rect(-50, -20, 30, 40), 24.0),
            (rect(390, 290, 500, 400), 3.0),
            (rect(0, 0, 400, 300), 64.0),
        ] {
            let filter = BlurFilter::new(radius);
            let layout = BlurLayout::new(scene, region, &filter).unwrap();
            let k = layout.level();
            assert_eq!(k, filter.level());
            for j in 1..=k {
                let (up, down) = (layout.at(j), layout.at(j - 1));
                let need = rect(
                    2 * up.left() - 1,
                    2 * up.top() - 1,
                    2 * up.right() + 1,
                    2 * up.bottom() + 1,
                )
                .intersection(&Rect::from_size(level_size(scene, j - 1)))
                .unwrap();
                assert_eq!(down, need, "{region:?} level {j}");
            }
            let visible = region.intersection(&Rect::from_size(scene)).unwrap();
            let last = layout.at(k);
            let d = 1 << k;
            let m = filter.margin();
            let level = Rect::from_size(level_size(scene, k));
            let want = rect(
                visible.left().div_euclid(d) - m,
                visible.top().div_euclid(d) - m,
                -(-visible.right()).div_euclid(d) + m,
                -(-visible.bottom()).div_euclid(d) + m,
            )
            .intersection(&level)
            .unwrap();
            assert_eq!(last, want, "{region:?}");
            assert_eq!(layout.read_region(), layout.at(0));
        }
        assert_eq!(
            BlurLayout::new(scene, rect(400, 0, 500, 10), &BlurFilter::new(4.0)),
            None
        );
    }
}
