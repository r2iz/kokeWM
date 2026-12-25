// SPDX-License-Identifier: GPL-3.0-or-later
//! The image of another output, which is all that a mirror shows (ADR-041): one texture,
//! scaled to the largest place of its aspect in the middle of the output ([`letterbox`]); the
//! output's clear color, black, is the bars.
//!
//! The texture is a scene the renderer shares ([`SharedSceneKey`]), in the blend space and
//! already adapted to the output that shows it: it is drawn as it is. What changed in it is
//! mapped onto the place it shows in ([`MirroredElement::damage_since`]), so that a small
//! change of the image is a small change of the output.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, DamageSnapshot, OpaqueRegions};
use smithay::backend::renderer::{Frame, Renderer, Texture};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform};

use super::effect::{EffectRenderer, SharedSceneKey};

/// The image a mirror shows, as its scene carries it: data only.
#[derive(Clone, Debug)]
pub(crate) struct SceneMirrored {
    /// Names its element across the frames of the mirror.
    pub(crate) id: Id,
    pub(crate) key: SharedSceneKey,
    /// The part of the image that shows, in its pixels: all of it, or what a zoom magnifies.
    pub(crate) view: Rectangle<f64, Physical>,
    /// What changed in the image, in its pixels. A new `view` is new contents all over.
    pub(crate) damage: DamageSnapshot<i32, Physical>,
}

/// The largest rectangle of `content`'s aspect in the middle of `output` (both upright).
pub(crate) fn letterbox(
    content: Size<i32, Physical>,
    output: Size<i32, Physical>,
) -> Rectangle<i32, Physical> {
    let [cw, ch, ow, oh] = [content.w, content.h, output.w, output.h].map(i64::from);
    if [cw, ch, ow, oh].iter().any(|&side| side <= 0) {
        return Rectangle::default();
    }
    // `a · b / c` to the nearest pixel, at least one.
    let share = |a: i64, b: i64, c: i64| ((a * b + c / 2) / c).max(1);
    let (w, h) = if cw * oh >= ch * ow {
        (ow, share(ch, ow, cw).min(oh))
    } else {
        (share(cw, oh, ch).min(ow), oh)
    };
    // Both fit in the output, whose sides are `i32`.
    let [x, y, w, h] = [(ow - w) / 2, (oh - h) / 2, w, h].map(|v| v as i32);
    Rectangle::new((x, y).into(), (w, h).into())
}

/// The part of an image of `size` that shows when it is magnified by `factor` about `center`
/// (in its pixels), over the place all of it showed in.
pub(crate) fn magnified(
    size: Size<i32, Physical>,
    center: Point<f64, Physical>,
    factor: f64,
) -> Rectangle<f64, Physical> {
    let whole = size.to_f64();
    if !factor.is_finite() || factor <= 1.0 {
        return Rectangle::from_size(whole);
    }
    let keep = 1.0 - 1.0 / factor;
    let corner = |c: f64, side: f64| c.clamp(0.0, side) * keep;
    Rectangle::new(
        (corner(center.x, whole.w), corner(center.y, whole.h)).into(),
        (whole.w / factor, whole.h / factor).into(),
    )
}

/// The element of a [`SceneMirrored`]: opaque, over its place in the output.
#[derive(Debug)]
pub(crate) struct MirroredElement<T> {
    id: Id,
    texture: T,
    view: Rectangle<f64, Physical>,
    place: Rectangle<i32, Physical>,
    damage: DamageSnapshot<i32, Physical>,
}

impl<T: Texture + Clone> MirroredElement<T> {
    /// `image` in the middle of an output of `output` (upright, in physical pixels). `None`
    /// without its texture (the renderer that shared it is gone).
    pub(crate) fn new<R>(r: &R, image: &SceneMirrored, output: Size<i32, Physical>) -> Option<Self>
    where
        R: EffectRenderer<TextureId = T>,
    {
        let texture = r.shared_scene_texture(image.key)?;
        let size = texture.size();
        Some(Self {
            id: image.id.clone(),
            place: letterbox((size.w, size.h).into(), output),
            texture,
            view: image.view,
            damage: image.damage.clone(),
        })
    }
}

/// The pixels, from `0` to `end`, that the image's pixels `from..to` change when the part of
/// the image that starts at `start` shows `scale` times as large, sampled linearly: a sample
/// reads the two pixels nearest to it, unless each pixel shows as one.
fn reached(from: i32, to: i32, start: f64, scale: f64, end: i32) -> (i32, i32) {
    let reach = if scale == 1.0 && start.fract() == 0.0 {
        0.0
    } else {
        1.0
    };
    let near = ((f64::from(from) - reach - start) * scale).floor();
    let far = ((f64::from(to) + reach - start) * scale).ceil();
    // Saturating casts, then within the place.
    ((near as i32).clamp(0, end), (far as i32).clamp(0, end))
}

impl<T> MirroredElement<T> {
    /// Where the image's pixels `of` show, relative to the place; `None` where they do not.
    fn shown(&self, of: Rectangle<i32, Physical>) -> Option<Rectangle<i32, Physical>> {
        let Size { w, h, .. } = self.place.size;
        let (sx, sy) = (
            f64::from(w) / self.view.size.w,
            f64::from(h) / self.view.size.h,
        );
        let (left, right) = reached(of.loc.x, of.loc.x + of.size.w, self.view.loc.x, sx, w);
        let (top, bottom) = reached(of.loc.y, of.loc.y + of.size.h, self.view.loc.y, sy, h);
        (left < right && top < bottom)
            .then(|| Rectangle::new((left, top).into(), (right - left, bottom - top).into()))
    }
}

impl<T: Texture> Element for MirroredElement<T> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.damage.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        let Rectangle { loc, size, .. } = self.view;
        Rectangle::new((loc.x, loc.y).into(), (size.w, size.h).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.place
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        match self.damage.damage_since(commit) {
            Some(damage) => damage.iter().filter_map(|d| self.shown(*d)).collect(),
            None => DamageSet::from_slice(&[Rectangle::from_size(self.place.size)]),
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&[Rectangle::from_size(self.place.size)])
    }
}

impl<R, T> RenderElement<R> for MirroredElement<T>
where
    R: Renderer<TextureId = T>,
    T: Texture,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            1.0,
        )
    }
}
