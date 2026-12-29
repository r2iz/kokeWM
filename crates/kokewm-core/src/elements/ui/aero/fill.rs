// SPDX-License-Identifier: GPL-3.0-or-later
//! A gradient or an image fill of a node's box (m6-plan 4.3a; ADR-031 decision 38).
//!
//! | Fill | Drawn |
//! |---|---|
//! | linear, `angle` degrees clockwise from the top (none: 180, to the bottom) | along the line through the box's center at the angle, as long as the box's corners reach (CSS's gradient line), its stops from start to end |
//! | radial | around its center (a point of the box as fractions of it; none: the middle) to a radius of a fraction of the box's longer side |
//! | an image fixed to the node, the window (its decorated box) or the screen (the output) | that frame filled by the image's fit: stretched, tiled at its own size (logical px), or covering it, cut |
//! | a shader (G6) | the node's cache texture (its physical size) stretched over the box, as an image fixed to the node; a fill that reads the backdrop fills the texture first, in the frame's order ([`EffectOps::draw_user_fill`]) |
//!
//! While an effect draws the window, the fill is mapped with it and faded
//! ([`FillElement::under`]).
//!
//! A stop's or an image's color takes the item's opacity and tint through the app's one color
//! path ([`UiDraw`]); a gradient mixes its stops' straight colors.

use std::hash::Hasher;
use std::rc::Rc;

use koke_geom::{Homography, OutputPhysical, Point, Rect};
use koke_render::ops::{ImageAnchor, ImageFit};
use koke_ui::{Anchor, Fill, Fit, GradientShape, Item, Part, UiScene};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::{Element, Id};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Buffer, Physical, Rectangle, Scale, Transform};

use super::cuts::{Cut, Cuts};
use super::pieces::keeps_upright;
use crate::elements::commit::{DrawnBits, commit_of};
use crate::elements::effect::{
    EffectOps, EffectRenderer, FillPaint, GradientFill, GradientLine, ImageFill, PlaneTexture,
    Radii, RoundedArea, SdfShape, ShapePlace,
};
use crate::elements::ui::{
    UiDraw, UiElementIds, UiElementKey, UiPiece, UiPlace, UiShaderFillRun, UiUnder,
};

/// What a fill element fills its box with.
#[derive(Clone, Debug)]
enum Filled<T> {
    Gradient(GradientFill),
    Image {
        texture: T,
        size: (u32, u32),
        copy: Rect<f64, OutputPhysical>,
        /// What it is fixed to: the units `copy` lies in ([`copy_lies_in`]), and what moves it.
        anchor: Anchor,
        tile: bool,
        /// Opaque black lies under it: the box is opaque, whatever the image shows there.
        over_black: bool,
        tint: [f32; 4],
        /// What the texture shows (an image's key; a shader fill's cache's commit).
        identity: u64,
    },
}

/// The units an image fixed to `anchor` lies in: the node's own, before its map, or the
/// output's, where the window's or the screen's image lies and the node's own transform moves
/// the node over it (ADR-031 decision 38).
fn copy_lies_in(anchor: Anchor) -> ImageAnchor {
    match anchor {
        Anchor::Node => ImageAnchor::Shape,
        Anchor::Window | Anchor::Screen => ImageAnchor::Target,
    }
}

impl<T: Clone> Filled<T> {
    /// The paint of a node mapped by `own` as the effect `under` draws its window: its colors
    /// at the window's alpha, an image fixed to the window where the effect has the window. (A
    /// window turned or tilted has no upright place on the output for the image: it lies in the
    /// node's units then, turned with the window. A node that is itself turned within such a
    /// window takes its image along.)
    fn under(
        self: &Rc<Self>,
        own: &Homography<OutputPhysical, OutputPhysical>,
        under: &UiUnder<'_>,
    ) -> Rc<Self> {
        match &**self {
            Self::Gradient(_) if under.alpha == 1.0 => Rc::clone(self),
            Self::Gradient(gradient) => {
                let faded = |&(offset, [r, g, b, a]): &(f32, [f32; 4])| {
                    // Straight colors: the alpha alone fades.
                    (offset, [r, g, b, a * under.alpha])
                };
                Rc::new(Self::Gradient(GradientFill {
                    line: gradient.line,
                    stops: gradient.stops.iter().map(faded).collect(),
                }))
            }
            Self::Image {
                texture,
                size,
                copy,
                anchor,
                tile,
                over_black,
                tint,
                identity,
            } => {
                let (anchor, moves) = match anchor {
                    Anchor::Window if keeps_upright(under.map) => {
                        (Anchor::Window, Some(*under.map))
                    }
                    Anchor::Window => (Anchor::Node, own.inverse()),
                    fixed => (*fixed, None),
                };
                let copy = moves
                    .and_then(|map| upright_in(copy, &map))
                    .unwrap_or(*copy);
                Rc::new(Self::Image {
                    texture: texture.clone(),
                    size: *size,
                    copy,
                    anchor,
                    tile: *tile,
                    over_black: *over_black,
                    tint: tint.map(|channel| channel * under.alpha),
                    identity: *identity,
                })
            }
        }
    }
}

/// `r` where `map` has it, if `map` keeps it upright.
fn upright_in(
    r: &Rect<f64, OutputPhysical>,
    map: &Homography<OutputPhysical, OutputPhysical>,
) -> Option<Rect<f64, OutputPhysical>> {
    let there = keeps_upright(map).then(|| map.project(*r).ok()).flatten()?;
    Some(there.bounds())
}

/// The pixels a fill of `area` drawn at `place` may change.
fn covered(area: RoundedArea, place: &ShapePlace) -> Option<Rectangle<i32, Physical>> {
    let color = Color32F::TRANSPARENT;
    SdfShape::Fill { area, color }.reach_on(place)
}

// A node's fill keeps its element's id from a solid color (a shape, `SdfShape::Fill`'s tag 0)
// to a gradient or an image: what it draws starts with its kind's tag (1 a gradient, 2 an
// image), as `commit::commit_of` asks.

/// What a fill's commit follows besides where it lies ([`FillElement`]'s `content`): the
/// stops, or the image and its fit.
struct FillContent<'a, T>(&'a Filled<T>);

impl<T> DrawnBits for FillContent<'_, T> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        match self.0 {
            Filled::Gradient(g) => (1u8, &g.stops).feed(h),
            Filled::Image {
                texture: _,
                size,
                copy: _,
                anchor,
                tile,
                over_black,
                tint,
                identity,
            } => {
                let lies_in = copy_lies_in(*anchor);
                (2u8, identity, size, lies_in, tile, over_black, tint).feed(h);
            }
        }
    }
}

/// What a fill of `area` at `place` draws ([`FillElement`]'s commit).
struct FillDrawn<'a, T> {
    area: &'a RoundedArea,
    place: &'a ShapePlace,
    filled: &'a Filled<T>,
}

impl<T> DrawnBits for FillDrawn<'_, T> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self {
            area,
            place,
            filled,
        } = self;
        match filled {
            Filled::Gradient(g) => (1u8, area, place, g).feed(h),
            Filled::Image {
                texture: _,
                size,
                copy,
                anchor,
                tile,
                over_black,
                tint,
                identity,
            } => {
                let shown = (identity, size, copy, copy_lies_in(*anchor));
                (2u8, area, place, shown, tile, over_black, tint).feed(h);
            }
        }
    }
}

/// A node's box filled by a gradient or an image.
#[derive(Clone, Debug)]
pub(crate) struct FillElement<T> {
    id: Id,
    commit: CommitCounter,
    /// What its commit follows besides where it lies (the stops, the image and its fit).
    content: CommitCounter,
    reach: Rectangle<i32, Physical>,
    area: RoundedArea,
    place: ShapePlace,
    /// The paint, its cuts and its live draw are shared by the elements made of one piece.
    filled: Rc<Filled<T>>,
    /// Where it is drawn, if not all of its box (the parts around the client area).
    clips: Option<Cuts>,
    /// A shader fill that reads the backdrop: drawn into the image's texture first (G6).
    live: Option<Rc<koke_render::UserFillDraw>>,
}

impl<T> FillElement<T> {
    /// Draws the fill.
    pub(crate) fn draw<R: EffectRenderer<TextureId = T>>(
        &self,
        frame: &mut R::Frame<'_, '_>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), R::Error> {
        if let (Some(live), Filled::Image { texture, .. }) = (&self.live, &*self.filled) {
            R::effects(frame).draw_user_fill(texture, live, self.backdrop())?;
        }
        match &self.clips {
            None => self.draw_within::<R>(frame, &self.place, dst, damage),
            Some(Cuts::Boxes(boxes)) => boxes.iter().try_for_each(|clip| {
                let place = ShapePlace {
                    clip: Some(*clip),
                    ..self.place
                };
                self.draw_within::<R>(frame, &place, dst, damage)
            }),
            Some(Cuts::Pieces(pieces)) => {
                R::effects(frame).begin_pieces(pieces);
                let drawn = self.draw_within::<R>(frame, &self.place, dst, damage);
                R::effects(frame).end_pieces();
                drawn
            }
        }
    }

    fn draw_within<R: EffectRenderer<TextureId = T>>(
        &self,
        frame: &mut R::Frame<'_, '_>,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), R::Error> {
        let paint = match &*self.filled {
            Filled::Gradient(g) => FillPaint::Gradient(g),
            Filled::Image {
                texture,
                size,
                copy,
                anchor,
                tile,
                over_black,
                tint,
                ..
            } => FillPaint::Image(ImageFill {
                texture: PlaneTexture {
                    texture,
                    src: Rectangle::from_size((f64::from(size.0), f64::from(size.1)).into()),
                    transform: Transform::Normal,
                },
                copy: *copy,
                anchor: copy_lies_in(*anchor),
                tile: *tile,
                over_black: *over_black,
                tint: *tint,
            }),
        };
        R::effects(frame).draw_fill(paint, &self.area, place, dst, damage)
    }
}

/// An image that lies on an output: its texture (of `size` px), where it lies there (physical
/// px), and what names what it shows (a layer's revision).
#[derive(Clone, Debug)]
pub(crate) struct LyingImage<T> {
    pub(crate) texture: T,
    pub(crate) size: (u32, u32),
    pub(crate) at: Rect<f64, OutputPhysical>,
    pub(crate) identity: u64,
}

impl<T> FillElement<T> {
    /// `area` at `place` filled with what `image` shows there, as it is, over opaque black;
    /// `None` if it covers nothing.
    pub(crate) fn showing(
        area: RoundedArea,
        place: ShapePlace,
        image: LyingImage<T>,
    ) -> Option<Self> {
        let filled = Filled::Image {
            texture: image.texture,
            size: image.size,
            copy: image.at,
            anchor: Anchor::Window,
            tile: false,
            over_black: true,
            tint: [1.0; 4],
            identity: image.identity,
        };
        Some(Self {
            id: Id::new(),
            commit: commit_of(&FillDrawn {
                area: &area,
                place: &place,
                filled: &filled,
            }),
            content: commit_of(&FillContent(&filled)),
            reach: covered(area, &place)?,
            area,
            place,
            filled: Rc::new(filled),
            clips: None,
            live: None,
        })
    }

    /// Whether its draw captures the scene under its node: a user's shader draws it.
    pub(crate) fn reads_scene(&self) -> bool {
        self.live.is_some()
    }

    /// Where a live fill's binding 1 copies what lies under its node: the node's box on the
    /// output (its bounds, if it is turned there: the shader reads them as its box).
    fn backdrop(&self) -> Rectangle<i32, Physical> {
        upright_in(&self.area.rect, &self.place.map)
            .and_then(|there| there.round_out().ok())
            .map_or(self.reach, crate::geom_bridge::rect_to_smithay)
    }
}

impl<T: Clone> FillElement<T> {
    /// The fill as the effect `under` draws its window: mapped after its own map and faded, as
    /// the window's shapes are, its cuts around the client with it ([`Cuts::under`]); `None`
    /// if nothing of it is left there. An image fixed to the window moves with the window; one
    /// fixed to the screen stays where the screen has it.
    pub(crate) fn under(&self, under: &UiUnder<'_>) -> Option<Self> {
        let place = ShapePlace {
            map: self.place.map.then(under.map),
            ..self.place
        };
        let clips = match &self.clips {
            None => None,
            Some(cuts) => Some(cuts.under(&self.area.rect, &place.map)?),
        };
        let filled = self.filled.under(&self.place.map, under);
        Some(Self {
            id: under.effects.id(&self.id),
            commit: commit_of(&(
                &FillDrawn {
                    area: &self.area,
                    place: &place,
                    filled: &filled,
                },
                &clips,
            )),
            content: commit_of(&FillContent(&filled)),
            reach: covered(self.area, &place)?,
            area: self.area,
            place,
            filled,
            clips,
            live: self.live.clone(),
        })
    }

    /// The fill moved by `by` whole physical px, its paint and its cuts around the client
    /// with it (into its window's bent layer: m6-plan U9, `elements::ui::bent_elements`): its
    /// map moves them, as they lie in the units it maps from ([`ShapePlace`]). An image fixed
    /// to the target lies in the units the map maps onto: its copy moves too.
    pub(crate) fn moved(&self, by: (i32, i32)) -> Self {
        let (dx, dy) = (f64::from(by.0), f64::from(by.1));
        let map = koke_geom::Affine2::<OutputPhysical>::translation(dx, dy).homography();
        let shift = |c: &Rect<f64, OutputPhysical>| {
            Rect::new(Point::new(c.left() + dx, c.top() + dy), c.size()).ok()
        };
        Self {
            id: self.id.clone(),
            commit: self.commit,
            content: self.content,
            reach: Rectangle::new(
                self.reach.loc + smithay::utils::Point::<i32, Physical>::from(by),
                self.reach.size,
            ),
            area: self.area,
            place: ShapePlace {
                map: self.place.map.then(&map),
                ..self.place
            },
            clips: self.clips.clone(),
            filled: match &*self.filled {
                Filled::Image {
                    texture,
                    size,
                    copy,
                    anchor: anchor @ (Anchor::Window | Anchor::Screen),
                    tile,
                    over_black,
                    tint,
                    identity,
                } => Rc::new(Filled::Image {
                    texture: texture.clone(),
                    size: *size,
                    copy: shift(copy).unwrap_or(*copy),
                    anchor: *anchor,
                    tile: *tile,
                    over_black: *over_black,
                    tint: *tint,
                    identity: *identity,
                }),
                _ => Rc::clone(&self.filled),
            },
            live: self.live.clone(),
        }
        .with_layer_commit(by)
    }

    /// The commit of the fill moved by `by` into its window's bent layer (`self`, moved): of
    /// what it draws where it lies in the layer, at 1/256 px, so that it holds while the
    /// window moves on the output (a drag: the layer is not drawn again each frame; J-4458)
    /// and changes with an image fixed to the screen, which moves under it. Its area, cuts,
    /// gradient line and node-fixed copy (before its map) are taken moved by `by`, its map
    /// conjugated; a target-fixed copy (after the map) lies in the layer already.
    fn with_layer_commit(mut self, by: (i32, i32)) -> Self {
        let (dx, dy) = (f64::from(by.0), f64::from(by.1));
        let q = |v: f64| (v * 256.0).round() as i64;
        let point = |p: Point<f64, OutputPhysical>, moved: bool| {
            let (x, y) = if moved { (dx, dy) } else { (0.0, 0.0) };
            [q(p.x() + x), q(p.y() + y)]
        };
        let rect = |r: &Rect<f64, OutputPhysical>, moved: bool| {
            let [x, y] = point(r.origin(), moved);
            [x, y, q(r.width()), q(r.height())]
        };
        let back = koke_geom::Affine2::<OutputPhysical>::translation(-dx, -dy).homography();
        let map = back.then(&self.place.map).rows().map(|row| row.map(q));
        // Its kind first: a line and a circle may have the same numbers (CP-M6-4 H5-1).
        let lies: (u8, [i64; 4]) = match &*self.filled {
            Filled::Gradient(g) => match g.line {
                GradientLine::Linear { from, to } => {
                    let ([a, b], [c, d]) = (point(from, true), point(to, true));
                    (0, [a, b, c, d])
                }
                GradientLine::Radial { center, radius } => {
                    let [a, b] = point(center, true);
                    (1, [a, b, q(radius), 0])
                }
            },
            Filled::Image { copy, anchor, .. } => {
                let in_node = copy_lies_in(*anchor) == ImageAnchor::Shape;
                (2, rect(copy, in_node))
            }
        };
        let clip = self.place.clip.as_ref().map(|c| rect(c, true));
        // (Those drawn in pieces are under an effect: they go into no layer.)
        let clips = match &self.clips {
            Some(Cuts::Boxes(boxes)) => &boxes[..],
            Some(Cuts::Pieces(_)) | None => &[],
        };
        let clips: Vec<[i64; 4]> = clips.iter().map(|c| rect(c, true)).collect();
        self.commit = commit_of(&(
            self.content,
            rect(&self.area.rect, true),
            self.area.radii.0.map(q),
            map,
            lies,
            clip,
            clips,
        ));
        self
    }
}

impl<T> Element for FillElement<T> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((f64::from(self.reach.size.w), f64::from(self.reach.size.h)).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.reach
    }
}

/// The straight blend-space color of `premultiplied` (`declared`'s channels, tinted, where
/// its alpha is 0: a transparent stop keeps its hue for the mix).
fn straight(premultiplied: Color32F, declared: [f32; 4]) -> [f32; 4] {
    let [r, g, b, a] = premultiplied.components();
    if a > 0.0 {
        [r / a, g / a, b / a, a]
    } else {
        [declared[0], declared[1], declared[2], 0.0]
    }
}

/// The line of `shape` over `frame`.
pub(crate) fn line(shape: Option<GradientShape>, frame: Rect<f64, OutputPhysical>) -> GradientLine {
    let (w, h) = (frame.width(), frame.height());
    match shape {
        Some(GradientShape::Radial(radial)) => {
            let center = radial.center.unwrap_or_default();
            GradientLine::Radial {
                center: Point::new(
                    frame.left() + w * f64::from(center.x),
                    frame.top() + h * f64::from(center.y),
                ),
                radius: f64::from(radial.radius) * w.max(h),
            }
        }
        Some(GradientShape::Linear(angle)) => linear(f64::from(angle), frame),
        None => linear(180.0, frame),
    }
}

/// CSS's gradient line at `angle` degrees clockwise from the top over `frame`.
fn linear(angle: f64, frame: Rect<f64, OutputPhysical>) -> GradientLine {
    let a = angle.to_radians();
    let (dx, dy) = (a.sin(), -a.cos());
    let half = (frame.width() * dx.abs() + frame.height() * dy.abs()) / 2.0;
    let (cx, cy) = (
        frame.left() + frame.width() / 2.0,
        frame.top() + frame.height() / 2.0,
    );
    GradientLine::Linear {
        from: Point::new(cx - dx * half, cy - dy * half),
        to: Point::new(cx + dx * half, cy + dy * half),
    }
}

/// koke-render's fit of a decoration's.
fn image_fit(fit: Option<Fit>) -> ImageFit {
    match fit.unwrap_or(Fit::Stretch) {
        Fit::Stretch => ImageFit::Stretch,
        Fit::Tile => ImageFit::Tile,
        Fit::Cover => ImageFit::Cover,
    }
}

/// Where one copy of an image of `size` (px, as many physical px) lies when it fills
/// `frame` by `fit`, and whether it repeats.
pub(crate) fn copy_of(
    fit: Option<Fit>,
    frame: Rect<f64, OutputPhysical>,
    size: (f64, f64),
) -> Option<(Rect<f64, OutputPhysical>, bool)> {
    let fb = |r: Rect<f64, OutputPhysical>| {
        Rect::<f64, koke_geom::Framebuffer>::from_edges(r.left(), r.top(), r.right(), r.bottom())
    };
    let image = koke_geom::Size::new(size.0, size.1).ok()?;
    if image.is_empty() || frame.is_empty() {
        return None;
    }
    let (copy, tile) = image_fit(fit).place(fb(frame).ok()?, image);
    let copy = Rect::from_edges(copy.left(), copy.top(), copy.right(), copy.bottom()).ok()?;
    Some((copy, tile))
}

/// Appends the piece of `item`, a gradient or image fill of `scene`.
pub(super) fn item_pieces<T>(
    scene: &UiScene,
    item: &Item,
    fill: &Fill,
    place: &UiPlace,
    draw: &mut dyn UiDraw<T>,
    ids: &mut UiElementIds,
    out: &mut Vec<UiPiece<T>>,
) {
    let s = place.scale.as_f64();
    let map = place.map(&item.transform());
    let shape_place = if map.is_identity() {
        ShapePlace::identity()
    } else {
        ShapePlace::affine(&map)
    };
    let rect = place.rect(item.frame);
    let area = RoundedArea {
        rect,
        radii: Radii([f64::from(item.corner_radius) * s; 4]),
    };
    let mut live = None;
    let filled = match fill {
        Fill::Gradient(gradient) => {
            let stops = gradient
                .stops
                .iter()
                .map(|stop| {
                    let declared = stop.color.rgba().map(|c| f32::from(c) / 255.0);
                    let tint = item.tint.rgba().map(|c| f32::from(c) / 255.0);
                    let hue = [
                        declared[0] * tint[0],
                        declared[1] * tint[1],
                        declared[2] * tint[2],
                        0.0,
                    ];
                    let color = draw.shape_color(stop.color, item.opacity, item.tint);
                    (stop.offset, straight(color, hue))
                })
                .collect();
            Filled::Gradient(GradientFill {
                line: line(gradient.shape, rect),
                stops,
            })
        }
        Fill::Image(image) => {
            let Some(texture) = draw.image(&image.image_key) else {
                return;
            };
            let opacity = item.opacity * image.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
            let tint = draw.texture_tint(opacity, item.tint);
            let fixed = image.anchor.unwrap_or(Anchor::Node);
            let anchor = match fixed {
                Anchor::Node => rect,
                Anchor::Window => place.rect(scene.outer()),
                Anchor::Screen => match draw.aero() {
                    Some(frame) => {
                        let o = frame.output();
                        match Rect::from_edges(
                            f64::from(o.loc.x),
                            f64::from(o.loc.y),
                            f64::from(o.loc.x + o.size.w),
                            f64::from(o.loc.y + o.size.h),
                        ) {
                            Ok(r) => r,
                            Err(_) => return,
                        }
                    }
                    None => place.rect(scene.outer()),
                },
            };
            let (w, h) = texture.size;
            let Some((copy, tile)) =
                copy_of(image.fit, anchor, (f64::from(w) * s, f64::from(h) * s))
            else {
                return;
            };
            Filled::Image {
                texture: texture.texture,
                size: texture.size,
                copy,
                anchor: fixed,
                tile,
                over_black: false,
                tint,
                identity: {
                    use std::hash::{Hash, Hasher};
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    image.image_key.hash(&mut hasher);
                    hasher.finish()
                },
            }
        }
        Fill::Shader(shader) => {
            let side = |v: f64| (v.is_finite() && v > 0.0).then(|| v.ceil() as u32);
            let (Some(w), Some(h)) = (side(rect.width()), side(rect.height())) else {
                return;
            };
            let run = UiShaderFillRun {
                window: place.window,
                node: item.node,
                fill: shader,
                physical: (w, h),
                logical: (item.frame.width() as f32, item.frame.height() as f32),
                scale: s as f32,
            };
            let Some(cache) = draw.shader_fill(&run) else {
                return;
            };
            live = cache.live.map(Rc::new);
            Filled::Image {
                texture: cache.texture,
                size: cache.size,
                copy: rect,
                anchor: Anchor::Node,
                tile: false,
                over_black: false,
                tint: draw.texture_tint(item.opacity, item.tint),
                identity: cache.commit,
            }
        }
        Fill::Solid(_) => return,
    };
    let Some(reach) = covered(area, &shape_place) else {
        return;
    };
    let key = UiElementKey {
        window: place.window,
        node: item.node,
        part: Part::Fill,
        piece: 0,
    };
    out.push(UiPiece::Fill(Box::new(FillElement {
        id: ids.id(key),
        commit: commit_of(&FillDrawn {
            area: &area,
            place: &shape_place,
            filled: &filled,
        }),
        content: commit_of(&FillContent(&filled)),
        reach,
        area,
        place: shape_place,
        filled: Rc::new(filled),
        clips: None,
        live,
    })));
}

/// The pieces of `item`'s fill (`pieces`, of a node whose backdrop says `under_client:
/// false`) around the client area `hole`: each that lies where its item is is drawn within
/// the rectangles of its box the hole leaves (at most [`super::pieces::MAX_PIECES`]:
/// [`super::pieces::pieces_around`]): a solid fill as a shape on each (the item's pieces 0, 1, …), opaque nowhere;
/// a gradient or an image fill as its one element, clipped to each. A piece moved by its map
/// is not cut (what is not sure is drawn), nor is another kind.
pub(super) fn around_client<T>(
    hole: &super::pieces::ClientHole,
    item: &Item,
    place: &UiPlace,
    ids: &mut UiElementIds,
    pieces: Vec<UiPiece<T>>,
) -> Vec<UiPiece<T>> {
    let key = |piece: u16| UiElementKey {
        window: place.window,
        node: item.node,
        part: Part::Fill,
        piece,
    };
    let rects = |area: &RoundedArea| -> Option<Vec<Rect<f64, OutputPhysical>>> {
        let bounds = crate::geom_bridge::rect_to_smithay(area.rect.round_out().ok()?);
        Some(
            super::pieces::pieces_around(bounds, Some(hole), &[])
                .into_iter()
                .filter_map(|r| crate::geom_bridge::rect_from_smithay(r).ok())
                .map(|r| r.to_f64())
                .collect(),
        )
    };
    let id_of = |i: usize, ids: &mut UiElementIds| {
        ids.id(key(u16::try_from(i).expect("at most MAX_PIECES pieces")))
    };
    let mut out = Vec::new();
    for piece in pieces {
        match piece {
            UiPiece::Shape {
                shape: shape @ SdfShape::Fill { area, .. },
                map,
                clip: None,
                ..
            } if map.is_identity()
                && let Some(clips) = rects(&area) =>
            {
                for (i, clip) in Cut::each(clips).enumerate() {
                    out.push(UiPiece::Shape {
                        id: id_of(i, ids),
                        shape,
                        map,
                        clip: Some(Box::new(clip)),
                        opaque: false,
                    });
                }
            }
            UiPiece::Fill(mut fill)
                if fill.place == ShapePlace::identity()
                    && let Some(clips) = rects(&fill.area) =>
            {
                if clips.is_empty() {
                    continue;
                }
                fill.commit = commit_of(&(fill.commit, &clips));
                fill.clips = Some(Cuts::Boxes(clips.into()));
                out.push(UiPiece::Fill(fill));
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use koke_geom::{OutputPhysical, Point, Rect, Size};
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::Id;
    use smithay::backend::renderer::utils::CommitCounter;
    use smithay::utils::Rectangle;

    use koke_ui::Anchor;

    use super::{Cuts, FillContent, FillDrawn, FillElement, Filled, copy_lies_in, covered};
    use crate::elements::commit::commit_of;
    use crate::elements::commit::oracle::{
        Moved, assert_commits_like, neighbourhood, old_debug_commit, stream,
    };
    use crate::elements::effect::{
        GradientFill, GradientLine, Radii, RoundedArea, SdfShape, ShapePlace,
    };
    use crate::elements::scene::EffectNamespace;
    use crate::elements::ui::UiUnder;

    impl Moved for Filled<()> {
        fn sample() -> Self {
            Filled::Gradient(GradientFill::sample())
        }

        fn moved(&self) -> Vec<Self> {
            match self {
                Filled::Gradient(g) => {
                    let mut out: Vec<Self> = g.moved().into_iter().map(Filled::Gradient).collect();
                    out.push(image());
                    out
                }
                Filled::Image {
                    texture: (),
                    size,
                    copy,
                    anchor,
                    tile,
                    over_black,
                    tint,
                    identity,
                } => {
                    let (size, copy, anchor, tile, tint, identity) =
                        (*size, *copy, *anchor, *tile, *tint, *identity);
                    let on = |over_black, size, copy, anchor, tile, tint, identity| Filled::Image {
                        texture: (),
                        size,
                        copy,
                        anchor,
                        tile,
                        over_black,
                        tint,
                        identity,
                    };
                    let image = |size, copy, anchor, tile, tint, identity| {
                        on(*over_black, size, copy, anchor, tile, tint, identity)
                    };
                    let mut out: Vec<Self> = size
                        .moved()
                        .into_iter()
                        .map(|size| image(size, copy, anchor, tile, tint, identity))
                        .collect();
                    out.extend(
                        copy.moved()
                            .into_iter()
                            .map(|copy| image(size, copy, anchor, tile, tint, identity)),
                    );
                    out.extend(
                        anchor
                            .moved()
                            .into_iter()
                            .map(|anchor| image(size, copy, anchor, tile, tint, identity)),
                    );
                    out.extend(
                        tile.moved()
                            .into_iter()
                            .map(|tile| image(size, copy, anchor, tile, tint, identity)),
                    );
                    out.extend(
                        tint.moved()
                            .into_iter()
                            .map(|tint| image(size, copy, anchor, tile, tint, identity)),
                    );
                    out.extend(
                        identity
                            .moved()
                            .into_iter()
                            .map(|identity| image(size, copy, anchor, tile, tint, identity)),
                    );
                    out.push(on(!over_black, size, copy, anchor, tile, tint, identity));
                    out.push(Self::sample());
                    out
                }
            }
        }
    }

    fn image() -> Filled<()> {
        Filled::Image {
            texture: (),
            size: (64, 48),
            copy: Rect::sample(),
            anchor: Anchor::Window,
            tile: true,
            over_black: false,
            tint: [0.5, 0.25, 0.75, 1.0],
            identity: 0xfeed_beef,
        }
    }

    /// The content's commit before judgment-log 146.1.
    fn old_content(filled: &Filled<()>) -> CommitCounter {
        match filled {
            Filled::Gradient(g) => old_debug_commit(&g.stops),
            Filled::Image {
                size,
                anchor,
                tile,
                over_black,
                tint,
                identity,
                ..
            } => {
                let lies_in = copy_lies_in(*anchor);
                old_debug_commit(&(identity, size, lies_in, tile, over_black, tint))
            }
        }
    }

    /// The fill's commit before judgment-log 146.1.
    fn old_commit(area: &RoundedArea, place: &ShapePlace, filled: &Filled<()>) -> CommitCounter {
        match filled {
            Filled::Gradient(g) => old_debug_commit(&(area, place, g)),
            Filled::Image {
                size,
                copy,
                anchor,
                tile,
                over_black,
                tint,
                identity,
                ..
            } => {
                let shown = (identity, size, copy, copy_lies_in(*anchor));
                old_debug_commit(&(area, place, shown, tile, over_black, tint))
            }
        }
    }

    /// Judgment-log 146.1 (Codex's CPU-2d) and 146.4 (CC-02): a node's fill keeps its id from
    /// a solid color (a shape, whose bits start with `SdfShape::Fill`'s tag 0) to a gradient or
    /// an image, so each kind's bits start with its own tag, none of them 0; and both commits
    /// tell apart exactly what the old Debug-text commits did.
    #[test]
    fn a_fills_commits_take_its_kind_first_and_tell_apart_what_the_text_did() {
        let (area, place) = (RoundedArea::sample(), ShapePlace::sample());
        let solid = SdfShape::Fill {
            area,
            color: Color32F::new(0.5, 0.25, 0.75, 1.0),
        };
        assert_eq!(stream(&(&solid, &place))[0], 0, "the solid fill's shape");
        let gradient = Filled::sample();
        let image = image();
        assert_eq!(stream(&FillContent(&gradient))[0], 1);
        assert_eq!(stream(&FillContent(&image))[0], 2);
        for (filled, tag) in [(&gradient, 1), (&image, 2)] {
            let drawn = FillDrawn {
                area: &area,
                place: &place,
                filled,
            };
            assert_eq!(stream(&drawn)[0], tag);
        }
        for base in [gradient, image] {
            let inputs = neighbourhood(&(area, place, base));
            assert_commits_like(
                &inputs,
                |(_, _, filled)| commit_of(&FillContent(filled)),
                |(_, _, filled)| old_content(filled),
            );
            assert_commits_like(
                &inputs,
                |(area, place, filled)| {
                    commit_of(&FillDrawn {
                        area,
                        place,
                        filled,
                    })
                },
                |(area, place, filled)| old_commit(area, place, filled),
            );
        }
    }

    fn filled(line: GradientLine) -> FillElement<()> {
        let rect: Rect<f64, OutputPhysical> =
            Rect::new(Point::new(0.0, 0.0), Size::new(40.0, 40.0).expect("a size")).expect("a box");
        FillElement {
            id: Id::new(),
            commit: CommitCounter::default(),
            content: CommitCounter::default(),
            reach: Rectangle::from_size((40, 40).into()),
            area: RoundedArea {
                rect,
                radii: Radii([0.0; 4]),
            },
            place: ShapePlace::identity(),
            filled: Rc::new(Filled::Gradient(GradientFill {
                line,
                stops: vec![(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])],
            })),
            clips: None,
            live: None,
        }
    }

    /// A fill reads the scene where a user's shader draws it over what lies under its node, and
    /// so does one moved into its window's layer, and one an effect draws its window's: it
    /// copies what lies where the effect draws its box (J-12546).
    #[test]
    fn a_live_fill_reads_the_scene_and_the_others_do_not() {
        use koke_render::{UserDrawKey, UserFillDraw, UserVertex, ops::UserValues};

        let plain = filled(GradientLine::Radial {
            center: Point::new(20.0, 40.0),
            radius: 20.0,
        });
        assert!(!plain.reads_scene());
        let live = FillElement {
            live: Some(Rc::new(UserFillDraw {
                pipeline: UserDrawKey {
                    shader: [3; 32],
                    vertex: UserVertex::Plane,
                },
                size: [40.0; 4],
                time: 0.0,
                scale: 1.0,
                state: 0,
                values: UserValues::packed(&[], &[], UserVertex::Plane).expect("no values"),
            })),
            ..plain
        };
        assert!(live.reads_scene());
        assert!(live.moved((2, 3)).reads_scene());
        assert_eq!(live.backdrop(), Rectangle::from_size((40, 40).into()));
        let map = koke_geom::Affine2::translation(100.0, 50.0).homography();
        let under = UiUnder {
            map: &map,
            alpha: 0.5,
            effects: EffectNamespace::default(),
        };
        let mapped = live.under(&under).expect("on the output");
        assert!(mapped.reads_scene());
        let there = Rectangle::new((100, 50).into(), (40, 40).into());
        assert_eq!(mapped.backdrop(), there);
    }

    /// CP-M6-4's H5-1 (J-4544): a linear gradient and a radial one whose numbers happen to be
    /// the same where they lie in the layer (a line from (20,40) to (20,0), a circle around
    /// (20,40) of radius 20) are told apart by the commit, so the layer's picture of one is
    /// not used for the other.
    #[test]
    fn a_linear_and_a_radial_gradient_of_the_same_numbers_commit_apart() {
        let linear = filled(GradientLine::Linear {
            from: Point::new(20.0, 40.0),
            to: Point::new(20.0, 0.0),
        })
        .moved((0, 0));
        let radial = filled(GradientLine::Radial {
            center: Point::new(20.0, 40.0),
            radius: 20.0,
        })
        .moved((0, 0));
        assert_ne!(linear.commit, radial.commit);
        // The same fill moved keeps its commit (J-4458).
        let again = filled(GradientLine::Linear {
            from: Point::new(20.0, 40.0),
            to: Point::new(20.0, 0.0),
        })
        .moved((0, 0));
        assert_eq!(linear.commit, again.commit);
    }

    /// A cut lies in the units a fill's map maps from: a fill moved into a layer draws on the
    /// same part of its box there, wherever its window lies on the output (its map alone moves).
    #[test]
    fn a_moved_fill_is_drawn_within_its_cuts_where_it_lies() {
        let cut =
            Rect::new(Point::new(4.0, 6.0), Size::new(8.0, 10.0).expect("a size")).expect("a cut");
        let drawn = |fill: &FillElement<()>, clip: Rect<f64, OutputPhysical>| {
            let place = ShapePlace {
                clip: Some(clip),
                ..fill.place
            };
            covered(fill.area, &place).expect("within its box")
        };
        let fill = FillElement {
            clips: Some(Cuts::Boxes([cut].into())),
            place: ShapePlace {
                clip: Some(cut),
                ..ShapePlace::identity()
            },
            ..filled(GradientLine::Radial {
                center: Point::new(20.0, 40.0),
                radius: 20.0,
            })
        };
        let moved = fill.moved((-15, 90));
        // A mapped shape's reach holds a px more on each side.
        let there = Rectangle::new((4 - 15 - 1, 6 + 90 - 1).into(), (8 + 2, 10 + 2).into());
        assert_eq!(
            drawn(&fill, cut),
            Rectangle::new((4, 6).into(), (8, 10).into())
        );
        let Some(Cuts::Boxes(cuts)) = &moved.clips else {
            panic!("its cuts: {:?}", moved.clips);
        };
        assert_eq!(drawn(&moved, cuts[0]), there, "one of its cuts");
        let clip = moved.place.clip.expect("its clip");
        assert_eq!(drawn(&moved, clip), there, "its clip");
    }

    /// The elements made of a fill share its paint and cuts; only an image fixed to the
    /// target, which moves in the units its map maps onto, is of a paint of its own once moved.
    #[test]
    fn a_fills_elements_share_its_paint_and_cuts() {
        let cut =
            Rect::new(Point::new(4.0, 6.0), Size::new(8.0, 10.0).expect("a size")).expect("a cut");
        let gradient = FillElement {
            clips: Some(Cuts::Boxes([cut].into())),
            ..filled(GradientLine::Radial {
                center: Point::new(20.0, 40.0),
                radius: 20.0,
            })
        };
        let element = gradient.clone();
        assert!(Rc::ptr_eq(&gradient.filled, &element.filled));
        let cuts = |fill: &FillElement<()>| match &fill.clips {
            Some(Cuts::Boxes(cuts)) => cuts.as_ptr(),
            other => panic!("its cuts: {other:?}"),
        };
        assert_eq!(cuts(&gradient), cuts(&element));
        let moved = gradient.moved((3, -2));
        assert!(Rc::ptr_eq(&gradient.filled, &moved.filled));
        assert_eq!(cuts(&gradient), cuts(&moved));

        let fixed = FillElement {
            filled: Rc::new(image()),
            ..gradient
        };
        let moved = fixed.moved((3, -2));
        let copy = |fill: &FillElement<()>| match &*fill.filled {
            Filled::Image { copy, .. } => *copy,
            Filled::Gradient(_) => panic!("an image"),
        };
        assert_eq!(copy(&moved).left(), copy(&fixed).left() + 3.0);
        assert_eq!(copy(&moved).top(), copy(&fixed).top() - 2.0);
    }
}
