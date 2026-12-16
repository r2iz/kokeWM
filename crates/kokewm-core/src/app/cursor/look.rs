// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cursor of the policy's looks like (m6-plan 4.8, C4): a declared image of the
//! policy's store, or a small UI tree, and the pictures the outputs draw of it.
//!
//! | Look | Its size | Its picture at an output's scale |
//! |---|---|---|
//! | an image | its pixels at its own scale (`scale120`) | the image's pixels as they are (the tile stretches them to the output's scale) |
//! | a tree | its root's width and height if they are px, else 24 logical px; whole px, 1 to 256 (the picture's size whatever its raster's rounding) | the tree laid out alone (koke-ui's standalone tree: its own ids and depth) once at that size and rasterized on the CPU once a scale, at the scale (at most 256 px a side: past it at a lower scale; the tile stretches it over the tree's size) |
//! | a live cursor's tree (version 5) | as a tree's | as a tree's, laid out at rest and with every node pressed ([`LiveScenes`]); the images it pins and whether it draws are both scenes' (J-8434) |
//!
//! A picture is premultiplied ARGB8888 (B, G, R, A bytes), as the theme's cursor images
//! are, its SDR colors as they were declared. A raster ([`raster`]) walks each item's bounding
//! box alone: the item's box widened by its edge's ramp in its own space, mapped onto the
//! picture, a pixel more each way (J-8469), which is every pixel the item covers (the same
//! bytes as a walk of every pixel); its bytes are rounded half up (J-8470). A live cursor's
//! pictures are its scenes at a time, rasterized off the loop (`super::raster`). A tree is laid out at rest (no window state,
//! no pointer: its `:hover` does not move, v1) and drawn as kokeWM's UI draws its paints
//! ([`crate::app::ui::paint`]'s colors and alphas): a solid fill, a border and a declared
//! image (a node's or an image fill's, stretched), each in its box with its corner radius,
//! its transform, opacity and tint. Its texts, icons, shadows and gradients are not drawn
//! (M6: m6-plan 12 の 27 draws a tree once, with no ripple), so a replacement whose tree has
//! none of the paints drawn makes no look ([`NoLook::DrawsNothing`]): it would hide the
//! plain cursor and show nothing (J-4653).

use std::rc::Rc;
use std::sync::Arc;

use koke_geom::{Affine2, Point, Scale120};
use koke_policy::contract::ui::{UiDecoration, UiLength, UiNode, UiStyle};
use koke_ui::{
    AtRest, Color, Combination, Fill, FixedAdvance, Item, LayoutInput, Paint, PointerState,
    Selection, Tree, UiScene, UiSpace, WindowFacts, WindowSize, layout,
};

use super::live::LiveScenes;
use crate::app::policy::images::{ImageKey, ImageStore, ImageView};
use crate::app::ui::paint::{premultiplied, texture_tint};

/// A tree's side without px, logical px (the theme cursor's size).
const DEFAULT_SIDE: u32 = 24;
/// A tree's largest side, logical px (a declared image's largest, at scale 1).
const MAX_SIDE: u32 = 256;
/// A tree's raster's largest side, px: past it the tree is rasterized at a lower scale and
/// stretched (a picture's memory and its time on the loop bounded).
const MAX_RASTER_SIDE: u32 = 256;

/// A cursor's look.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Look {
    /// A declared image of the policy's store.
    Image(ImageKey),
    /// A small UI tree, laid out when it was declared.
    Tree(Rc<TreeLook>),
}

impl Look {
    /// The images it names, which its declaration pins.
    pub(crate) fn images(&self) -> Vec<ImageKey> {
        match self {
            Self::Image(key) => vec![*key],
            Self::Tree(tree) => tree.images.clone(),
        }
    }
}

/// A tree laid out at rest: what it draws, and its size.
#[derive(Debug)]
pub(crate) struct TreeLook {
    /// The tree as the policy declared it (two looks of one tree are the same look).
    source: UiNode,
    scene: UiScene,
    /// Its size, logical px.
    size: (u32, u32),
    images: Vec<ImageKey>,
    /// Whether it has a paint its raster draws ([`Canvas::paint`]).
    draws: bool,
    /// A live cursor's tree's scenes at rest and pressed.
    live: Option<LiveScenes>,
}

impl PartialEq for TreeLook {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source && self.live.is_some() == other.live.is_some()
    }
}

/// Why a declaration makes no look, past the contract's checks (`koke_policy::cursor`).
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoLook {
    /// koke-ui refuses its tree.
    #[error("a cursor's tree kokeWM cannot lay out: {0}")]
    Tree(#[from] koke_ui::TreeError),
    /// An image's key of another length than 32 bytes.
    #[error("a cursor's image key of {0} bytes")]
    Key(usize),
    /// A replacement's tree of which kokeWM draws nothing (its texts, icons, shadows,
    /// gradients alone): it would hide the plain cursor and show nothing (J-4653).
    #[error("a replacing cursor's tree of which kokeWM draws nothing")]
    DrawsNothing,
}

impl TreeLook {
    /// `root` laid out at rest at its size (the table of [`self`](self)).
    pub(crate) fn new(root: &UiNode) -> Result<Self, NoLook> {
        Self::laid_out(root, false)
    }

    /// `root` of a live cursor laid out at rest and pressed at its size (the table of
    /// [`self`](self)).
    pub(crate) fn live(root: &UiNode) -> Result<Self, NoLook> {
        Self::laid_out(root, true)
    }

    fn laid_out(root: &UiNode, live: bool) -> Result<Self, NoLook> {
        let side = |length: Option<UiLength>| match length {
            Some(UiLength::Px(px)) if px.is_finite() => (px.round().max(1.0) as u32).min(MAX_SIDE),
            _ => DEFAULT_SIDE,
        };
        let style = root.style.clone().unwrap_or_default();
        let size = (side(style.width), side(style.height));
        let mut sized = root.clone();
        sized.style = Some(UiStyle {
            width: Some(UiLength::Px(size.0 as f32)),
            height: Some(UiLength::Px(size.1 as f32)),
            margin: None,
            ..style
        });
        // Laid out alone (koke-ui's standalone tree: its ids and depth are the declaration's
        // own, cp-m6-4-review I2-1), its root at its size: the "window" of no client area
        // and no insets.
        let decoration = UiDecoration {
            window_match: None,
            insets: None,
            root: sized,
            space: None,
            insets_cases: Vec::new(),
            default_package: false,
            rebuild_on: None,
        };
        let tree = Tree::standalone(crate::app::ui::convert::decoration(&decoration))?;
        let (scene, live) = if live {
            let scenes = LiveScenes::of(Arc::new(tree), size);
            (scenes.scenes()[0].clone(), Some(scenes))
        } else {
            let selection = Selection::new(&tree, Combination(0), &PointerState::default());
            let facts = WindowFacts::default();
            let input = LayoutInput::new(
                &tree,
                &selection,
                &facts,
                WindowSize {
                    width: size.0,
                    height: size.1,
                },
                &FixedAdvance::default(),
            );
            let laid = layout(&input);
            (
                UiScene::new(&tree, &selection, &laid, &facts, &AtRest),
                None,
            )
        };
        let pressed = live.as_ref().map(|l| l.scenes()[1]);
        let images_of = |scene: &UiScene| -> Vec<ImageKey> {
            scene
                .items()
                .iter()
                .filter_map(|item| match &item.paint {
                    Paint::Image(key) => Some(key.as_slice()),
                    Paint::Fill(Fill::Image(fill)) => Some(fill.image_key.as_slice()),
                    _ => None,
                })
                .filter_map(ImageKey::from_wire)
                .collect()
        };
        let mut images = images_of(&scene);
        for key in pressed.map(images_of).unwrap_or_default() {
            if !images.contains(&key) {
                images.push(key);
            }
        }
        let items = || {
            scene
                .items()
                .iter()
                .chain(pressed.iter().flat_map(|p| p.items()))
        };
        let draws = items().any(|item| {
            matches!(
                item.paint,
                Paint::Fill(Fill::Solid(_) | Fill::Image(_))
                    | Paint::Border { .. }
                    | Paint::Image(_)
            ) && item.frame.width() > 0.0
                && item.frame.height() > 0.0
        });
        Ok(Self {
            source: root.clone(),
            scene,
            size,
            images,
            draws,
            live,
        })
    }

    /// A live cursor's tree's scenes at rest and pressed; `None` for a tree that is not live.
    pub(crate) fn live_scenes(&self) -> Option<&LiveScenes> {
        self.live.as_ref()
    }

    /// Whether its raster draws anything of it: a tree of texts, icons, shadows or
    /// gradients alone rasters transparent.
    pub(crate) fn draws(&self) -> bool {
        self.draws
    }

    /// Its size, logical px.
    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Its scene at rest (what its still picture draws).
    #[cfg(test)]
    pub(crate) fn scene(&self) -> &UiScene {
        &self.scene
    }

    /// Its picture at rest at `scale` ([`raster`] of its scene), its images read from
    /// `images`.
    pub(crate) fn raster(&self, scale: Scale120, images: &(impl ImageSource + ?Sized)) -> Picture {
        raster(self.scene.items(), self.size, scale, images).into_picture()
    }
}

/// Where a raster reads the declared images its items name, by their keys (the wire's): the
/// policy's store on the loop, the images a job carries to the raster worker.
pub(crate) trait ImageSource {
    /// The image of `key`, if it is held.
    fn image(&self, key: &[u8]) -> Option<ImageView<'_>>;
}

impl<T> ImageSource for ImageStore<T> {
    fn image(&self, key: &[u8]) -> Option<ImageView<'_>> {
        ImageStore::image(self, key)
    }
}

/// The raster of `items` (a tree's scene, the tree `size` logical px) at `scale`: round(size ×
/// scale) px a side, at the largest scale in 120ths that keeps it within [`MAX_RASTER_SIDE`] px
/// a side if `scale` does not; its images read from `images`. Its logical size is the tree's,
/// not its raster's rounded back (cp-m6-4-review I2-2): the tile stretches the raster over it.
pub(crate) fn raster(
    items: &[Item],
    size: (u32, u32),
    scale: Scale120,
    images: &(impl ImageSource + ?Sized),
) -> Raster {
    raster_walking(items, size, scale, images, Walk::Bounds)
}

/// [`raster`], walking the canvas as `walk` says.
fn raster_walking(
    items: &[Item],
    size: (u32, u32),
    scale: Scale120,
    images: &(impl ImageSource + ?Sized),
    walk: Walk,
) -> Raster {
    let longest = size.0.max(size.1).max(1);
    let scale120 = scale
        .wire()
        .get()
        .min(MAX_RASTER_SIDE * 120 / longest)
        .max(1);
    let at = f64::from(scale120) / 120.0;
    let px = |side: u32| (f64::from(side) * at).round().max(1.0) as u32;
    let (w, h) = (px(size.0), px(size.1));
    let mut canvas = Canvas::new(w, h, at, walk);
    for item in items {
        canvas.paint(item, images);
    }
    let mut raster = canvas.raster(scale120);
    raster.logical = (f64::from(size.0), f64::from(size.1));
    raster
}

/// [`raster`] walking every pixel of the canvas for every item (the walk before J-8469): the
/// bytes a bounded walk must keep.
#[cfg(test)]
pub(crate) fn raster_whole(
    items: &[Item],
    size: (u32, u32),
    scale: Scale120,
    images: &(impl ImageSource + ?Sized),
) -> Raster {
    raster_walking(items, size, scale, images, Walk::Whole)
}

/// A raster's pixels before they are a [`Picture`] (made off the loop, and sent back).
#[derive(Debug)]
pub(crate) struct Raster {
    /// Premultiplied ARGB8888 (B, G, R, A bytes), rows top-down.
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    scale120: u32,
    logical: (f64, f64),
    /// The pixels its items' walks visited, summed (px·item): the work it took.
    walked: u64,
}

impl Raster {
    /// The pixels its items' walks visited, summed (px·item).
    pub(crate) fn walked(&self) -> u64 {
        self.walked
    }

    /// Its picture (its pixels a new `Rc`).
    pub(crate) fn into_picture(self) -> Picture {
        Picture {
            pixels: self.pixels.into(),
            width: self.width,
            height: self.height,
            scale120: self.scale120,
            logical: self.logical,
        }
    }
}

/// What an output draws of a cursor: premultiplied ARGB8888 pixels (B, G, R, A bytes), rows
/// top-down, at a scale. New pixels are a new `Rc` (the elements compare the pointer).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub(crate) pixels: Rc<[u8]>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// The scale its pixels are for, in 120ths.
    pub(crate) scale120: u32,
    /// Its size, logical px: a declared image's pixels at its scale, a tree's own size.
    logical: (f64, f64),
}

impl Picture {
    /// The picture of a declared image: its premultiplied RGBA8 as ARGB8888.
    pub(crate) fn of_image(view: ImageView<'_>) -> Self {
        let pixels: Vec<u8> = view
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        let side = |px: u32| f64::from(px) * 120.0 / f64::from(view.scale120);
        Self {
            pixels: pixels.into(),
            width: view.width,
            height: view.height,
            scale120: view.scale120,
            logical: (side(view.width), side(view.height)),
        }
    }

    /// Its size, logical px (the tile stretches its pixels over it at an output's scale).
    pub(crate) fn logical_size(&self) -> (f64, f64) {
        self.logical
    }

    /// The bytes of its pixels.
    pub(crate) fn bytes(&self) -> u64 {
        self.pixels.len() as u64
    }
}

/// Which pixels a canvas visits for an item.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Walk {
    /// The item's bounding box ([`Canvas::bounds`]).
    Bounds,
    /// Every pixel of the canvas.
    #[cfg(test)]
    Whole,
}

/// A premultiplied RGBA picture being painted, in `f32`, `scale` physical px a logical px.
struct Canvas {
    width: u32,
    height: u32,
    scale: f64,
    pixels: Vec<[f32; 4]>,
    walk: Walk,
    /// The pixels visited so far, of every item.
    walked: u64,
}

/// The pixels a canvas visits for an item: `x0..x1` by `y0..y1`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Bounds {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl Canvas {
    fn new(width: u32, height: u32, scale: f64, walk: Walk) -> Self {
        Self {
            width,
            height,
            scale,
            pixels: vec![[0.0; 4]; (width * height) as usize],
            walk,
            walked: 0,
        }
    }

    /// The whole canvas.
    fn whole(&self) -> Bounds {
        Bounds {
            x0: 0,
            y0: 0,
            x1: self.width,
            y1: self.height,
        }
    }

    /// The pixels an item of `shape` under `transform` may cover, `stretch` px a logical px of
    /// its own space: its box widened by its cover's ramp there (`0.5 / stretch`, where
    /// [`RoundedBox::cover`] ends), mapped onto the canvas, the bounds widened by a pixel and
    /// cut to the canvas (J-8469); the whole canvas where they are not finite.
    fn bounds(&self, transform: &Affine2<UiSpace>, shape: &RoundedBox, stretch: f64) -> Bounds {
        let ramp = 0.5 / stretch;
        if self.walk != Walk::Bounds || !ramp.is_finite() {
            return self.whole();
        }
        let (left, top) = (shape.x - ramp, shape.y - ramp);
        let (right, bottom) = (shape.x + shape.w + ramp, shape.y + shape.h + ramp);
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
            let corner = transform.map(Point::new(x, y));
            let (x, y) = (corner.x() * self.scale, corner.y() * self.scale);
            if !(x.is_finite() && y.is_finite()) {
                return self.whole();
            }
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let cut = |v: f64, end: u32| v.clamp(0.0, f64::from(end)) as u32;
        Bounds {
            x0: cut(x0.floor() - 1.0, self.width),
            y0: cut(y0.floor() - 1.0, self.height),
            x1: cut(x1.ceil() + 1.0, self.width),
            y1: cut(y1.ceil() + 1.0, self.height),
        }
    }

    /// Paints `item` source-over what is there, if kokeWM draws its paint in a cursor.
    fn paint(&mut self, item: &Item, images: &(impl ImageSource + ?Sized)) {
        let Some(inverse) = item.transform().inverse() else {
            return;
        };
        let rows = item.transform().rows();
        // The item's px per logical px along its own axes (a rotation keeps it).
        let stretch = (rows[0][0] * rows[1][1] - rows[0][1] * rows[1][0])
            .abs()
            .sqrt()
            * self.scale;
        let shape = RoundedBox {
            x: item.frame.left(),
            y: item.frame.top(),
            w: item.frame.width(),
            h: item.frame.height(),
            r: f64::from(item.corner_radius.max(0.0)),
        };
        let walk = Mapped {
            inverse,
            bounds: self.bounds(&item.transform(), &shape, stretch),
        };
        match &item.paint {
            Paint::Fill(Fill::Solid(color)) => {
                let c = color_of(*color, item);
                self.each(&walk, |q| c.map(|v| v * shape.cover(q, stretch)));
            }
            Paint::Border { width, color } => {
                let c = color_of(*color, item);
                let inner = shape.inset(f64::from(width.max(0.0)));
                self.each(&walk, |q| {
                    let ring = shape.cover(q, stretch) - inner.cover(q, stretch);
                    c.map(|v| v * ring.max(0.0))
                });
            }
            Paint::Image(key) => self.image(key, &shape, item, &walk, stretch, 1.0, images),
            Paint::Fill(Fill::Image(fill)) => {
                let opacity = fill.opacity.unwrap_or(1.0);
                self.image(
                    &fill.image_key,
                    &shape,
                    item,
                    &walk,
                    stretch,
                    opacity,
                    images,
                );
            }
            // A cursor is painted on the CPU once a scale: a shader fill draws its fallback,
            // transparent, there (G6, J-7149).
            Paint::Fill(Fill::Shader(_)) => {}
            _ => {}
        }
    }

    /// Paints the declared image of `key` stretched over `shape`, multiplied as a texture
    /// of the UI is ([`texture_tint`]) at `opacity` of the item's.
    #[allow(clippy::too_many_arguments)]
    fn image(
        &mut self,
        key: &[u8],
        shape: &RoundedBox,
        item: &Item,
        walk: &Mapped,
        stretch: f64,
        opacity: f32,
        images: &(impl ImageSource + ?Sized),
    ) {
        let Some(view) = images.image(key) else {
            return;
        };
        if shape.w <= 0.0 || shape.h <= 0.0 {
            return;
        }
        let tint = texture_tint(item.opacity * opacity, item.tint);
        self.each(walk, |q| {
            let cover = shape.cover(q, stretch);
            if cover <= 0.0 {
                return [0.0; 4];
            }
            let u = (q.x() - shape.x) / shape.w * f64::from(view.width);
            let v = (q.y() - shape.y) / shape.h * f64::from(view.height);
            let texel = bilinear(&view, u, v);
            std::array::from_fn(|c| texel[c] * tint[c] * cover)
        });
    }

    /// Source-over at every pixel of `walk`'s bounds the premultiplied color `at` gives at its
    /// center, mapped into the item's space by `walk`'s inverse.
    fn each(&mut self, walk: &Mapped, at: impl Fn(Point<f64, UiSpace>) -> [f32; 4]) {
        let Bounds { x0, y0, x1, y1 } = walk.bounds;
        self.walked += u64::from(x1.saturating_sub(x0)) * u64::from(y1.saturating_sub(y0));
        for y in y0..y1 {
            for x in x0..x1 {
                let center = Point::new(
                    (f64::from(x) + 0.5) / self.scale,
                    (f64::from(y) + 0.5) / self.scale,
                );
                let src = at(walk.inverse.map(center));
                if src[3] <= 0.0 && src[..3].iter().all(|v| *v <= 0.0) {
                    continue;
                }
                let dst = &mut self.pixels[(y * self.width + x) as usize];
                let keep = 1.0 - src[3].clamp(0.0, 1.0);
                *dst = std::array::from_fn(|c| src[c] + dst[c] * keep);
            }
        }
    }

    fn raster(self, scale120: u32) -> Raster {
        let mut pixels = vec![0; self.pixels.len() * 4];
        for (out, [r, g, b, a]) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(&self.pixels) {
            *out = [byte(*b), byte(*g), byte(*r), byte(*a)];
        }
        let side = |px: u32| f64::from(px) / self.scale;
        Raster {
            pixels,
            width: self.width,
            height: self.height,
            scale120,
            logical: (side(self.width), side(self.height)),
            walked: self.walked,
        }
    }
}

/// What an item's paint visits: its pixels' bounds, and the map from the canvas into its space.
struct Mapped {
    inverse: Affine2<UiSpace>,
    bounds: Bounds,
}

/// A premultiplied channel `v` (clamped to 0 to 1) as a byte, rounded half up: the f32 product
/// plus a half in f64, which is exactly its `round()` for every value (a half added in f32 would
/// round 0.49999997 up to 1) and 2.4–2.6 times as fast (J-8470).
fn byte(v: f32) -> u8 {
    (f64::from(v.clamp(0.0, 1.0) * 255.0) + 0.5) as u8
}

/// `color` as a shape of `item` is drawn with: premultiplied at its opacity, under its tint.
fn color_of(color: Color, item: &Item) -> [f32; 4] {
    let c = premultiplied(color, item.opacity, item.tint);
    [c.r(), c.g(), c.b(), c.a()]
}

/// The premultiplied RGBA texel of `view` at `(u, v)` (its px), bilinear, clamped to its
/// edges.
fn bilinear(view: &ImageView<'_>, u: f64, v: f64) -> [f32; 4] {
    let (w, h) = (i64::from(view.width), i64::from(view.height));
    let texel = |x: i64, y: i64| -> [f32; 4] {
        let at = ((y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) * 4) as usize;
        std::array::from_fn(|c| f32::from(view.rgba[at + c]) / 255.0)
    };
    let (fx, fy) = (u - 0.5, v - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = ((fx - x0) as f32, (fy - y0) as f32);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let [a, b, c, d] = [
        texel(x0, y0),
        texel(x0 + 1, y0),
        texel(x0, y0 + 1),
        texel(x0 + 1, y0 + 1),
    ];
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * tx;
        let bottom = c[i] + (d[i] - c[i]) * tx;
        top + (bottom - top) * ty
    })
}

/// A box with rounded corners, logical px.
#[derive(Copy, Clone, Debug)]
struct RoundedBox {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    r: f64,
}

impl RoundedBox {
    /// The box `by` inside this one, its radius as much smaller.
    fn inset(&self, by: f64) -> Self {
        Self {
            x: self.x + by,
            y: self.y + by,
            w: (self.w - 2.0 * by).max(0.0),
            h: (self.h - 2.0 * by).max(0.0),
            r: (self.r - by).max(0.0),
        }
    }

    /// How much of a pixel centered on `p` the box covers, `stretch` px a logical px: by the
    /// signed distance to its edge, a pixel's width of ramp.
    fn cover(&self, p: Point<f64, UiSpace>, stretch: f64) -> f32 {
        if self.w <= 0.0 || self.h <= 0.0 {
            return 0.0;
        }
        let r = self.r.min(self.w / 2.0).min(self.h / 2.0);
        let (hw, hh) = (self.w / 2.0, self.h / 2.0);
        let dx = (p.x() - (self.x + hw)).abs() - (hw - r);
        let dy = (p.y() - (self.y + hh)).abs() - (hh - r);
        let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
        let distance = outside + dx.max(dy).min(0.0) - r;
        (0.5 - distance * stretch).clamp(0.0, 1.0) as f32
    }
}

#[cfg(test)]
mod tests;
