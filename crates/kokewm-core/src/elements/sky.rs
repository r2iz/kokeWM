// SPDX-License-Identifier: GPL-3.0-or-later
//! The sky behind a cube (ADR-027 decision 9): an image all round the eye over the whole
//! output, each pixel showing the direction it is seen in (koke-render's `DrawOp::Sky`), under
//! the faces and over the cube's plain background, which shows through a translucent one.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::any::Any;
use std::rc::Rc;

use koke_geom::{OutputFrame, Rect};
use koke_render::ops::SkyWrap;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Rectangle, Scale};

use super::commit::commit_of;
use super::effect::{EffectOps as _, EffectRenderer};
use crate::geom_bridge::rect_to_smithay;

/// How a sky is seen (`EffectOps::draw_sky`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SkyLook {
    /// The matrix, by rows, that takes a point `(x, y, 1)` of the output's physical space to
    /// the direction it is seen in: right, down and ahead of the sky (of any length).
    pub view: [[f64; 3]; 3],
    /// How the image goes round.
    pub wrap: SkyWrap,
    /// Its opacity.
    pub alpha: f32,
}

/// The sky of an output's scene.
#[derive(Clone, Debug)]
pub(crate) struct SceneSky {
    /// Names its element across frames; another image comes with another id.
    pub(crate) id: Id,
    /// The renderer's texture of the image; one of another renderer is not drawn.
    pub(crate) texture: Rc<dyn Any>,
    /// The image has no translucent pixel.
    pub(crate) opaque: bool,
    pub(crate) look: SkyLook,
}

/// The element of a [`SceneSky`].
#[derive(Debug)]
pub(crate) struct SkyElement<T> {
    id: Id,
    texture: T,
    look: SkyLook,
    opaque: bool,
    place: Rectangle<i32, Physical>,
}

impl<T: Clone + 'static> SkyElement<T> {
    /// `sky` over the whole of `out`; `None` if its texture is not a `T`.
    pub(crate) fn new(sky: &SceneSky, out: &OutputFrame) -> Option<Self> {
        Some(Self {
            id: sky.id.clone(),
            texture: sky.texture.downcast_ref::<T>()?.clone(),
            look: sky.look,
            opaque: sky.opaque && sky.look.alpha >= 1.0,
            place: rect_to_smithay(Rect::from_size(out.physical_size())),
        })
    }
}

impl<T> Element for SkyElement<T> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        let SkyLook { view, wrap, alpha } = self.look;
        commit_of(&(view.as_flattened(), wrap == SkyWrap::Around, alpha))
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        let size = self.place.size;
        Rectangle::from_size((f64::from(size.w), f64::from(size.h)).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.place
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let whole = Rectangle::from_size(self.place.size);
        OpaqueRegions::from_slice(self.opaque.then_some(whole).as_slice())
    }
}

impl<R> RenderElement<R> for SkyElement<R::TextureId>
where
    R: EffectRenderer,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        R::effects(frame).draw_sky(&self.texture, &self.look, dst, damage)
    }
}
