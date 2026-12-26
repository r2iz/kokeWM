// SPDX-License-Identifier: GPL-3.0-or-later
//! A bent window's glass (the user's request of 2026-11-16: the blur stays while a window is
//! dragged): while fx bends a window with its decoration in its bent layer
//! (`app::window_layers::bent`), each glass of the decoration blurs what lies under the
//! mesh's bounds and draws that blur on the mesh, where the glass's mask (a layer of the bent
//! layer's rectangle: where the glass lies in it) covers it, under the bent layer (which keeps
//! the glass's tint). The blur follows the bent shape exactly and never shows outside it.
//!
//! Where a user's shader draws the window on the mesh, it draws the glass's mask there too, with
//! the same values ([`BentGlassElement::with_user`]): the blur shows where the shader keeps the
//! window, and none is left where it makes the window clear (J-8077).
//!
//! As a [`super::GlassElement`], it is a framebuffer effect whose geometry is what it reads
//! (the mesh's bounds grown by the blur's reach): Smithay asks it to capture when anything
//! under it changes (a moving mesh: every frame of a drag), and the output keeps its blur
//! under the glass's id while nothing does.

use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Buffer, Physical, Rectangle, Scale, user_data::UserDataMap};

use super::glass::GlassSlot;
use super::pieces::{reach, read_region};
use crate::elements::commit::commit_of;
use crate::elements::effect::{
    EffectOps, EffectRenderer, GlassBlur, MeshEffect, PlaneTexture, UserShade,
};
use crate::elements::plane::Sampled;

/// The glass of a bent window drawn on its mesh: see the module documentation.
#[derive(Debug, Clone)]
pub(crate) struct BentGlassElement<T> {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    mask: Sampled<T>,
    effect: MeshEffect,
    /// The user's shader that draws the mask on the mesh; `None`: the mask as it lies.
    shade: Option<UserShade>,
    /// The blur, its region the mesh's bounds.
    blur: GlassBlur,
}

impl<T> BentGlassElement<T> {
    /// The glass of blur `blur` (its region is set here) on the mesh `effect`, where `mask`
    /// covers it, on an output whose physical px are `output`; `commit` changes with what it
    /// draws besides its mesh (its mask's revision, its blur, the backdrops table). `None` if
    /// the mesh has no bounds or reads nothing of the output.
    pub(crate) fn new(
        id: Id,
        commit: CommitCounter,
        mask: Sampled<T>,
        effect: MeshEffect,
        blur: GlassBlur,
        output: Rectangle<i32, Physical>,
    ) -> Option<Self> {
        let region = effect.reach()?;
        let geometry = read_region(region, reach(blur.radius), output)?;
        let blur = GlassBlur { region, ..blur };
        Some(Self {
            id,
            commit: commit_of(&(commit, &effect, &blur)),
            geometry,
            mask,
            effect,
            shade: None,
            blur,
        })
    }

    /// The same glass where the user's shader `shade`, which draws the window on this mesh,
    /// keeps the mask: its commit follows the shader's values too.
    pub(crate) fn with_user(mut self, shade: UserShade) -> Self {
        self.commit = commit_of(&(self.commit, &shade));
        self.shade = Some(shade);
        self
    }

    /// Its blur, its region the mesh's bounds.
    #[cfg(test)]
    pub(crate) fn blur(&self) -> GlassBlur {
        self.blur
    }
}

impl<T> Element for BentGlassElement<T> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.mask.src
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn is_framebuffer_effect(&self) -> bool {
        true
    }
}

impl<R: EffectRenderer> RenderElement<R> for BentGlassElement<R::TextureId> {
    fn capture_framebuffer(
        &self,
        _frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        _dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), R::Error> {
        *GlassSlot::<R::Backdrop>::in_cache(cache)
            .capture
            .borrow_mut() = true;
        Ok(())
    }

    /// As a glass's: blurs anew when Smithay asked it to capture (or its frame's backdrops no
    /// longer hold its blur), the damage it draws as what changed below; then draws the blur
    /// on the mesh within the mask.
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let Some(cache) = cache else {
            return Ok(());
        };
        let slot = GlassSlot::<R::Backdrop>::in_cache(cache);
        let mut ops = R::effects(frame);
        let mut blurs = slot.blurs.borrow_mut();
        let captured = std::mem::take(&mut *slot.capture.borrow_mut());
        if captured || blurs.len() != 1 || !blurs.iter().all(|b| ops.holds(b)) {
            let below: Vec<_> = damage
                .iter()
                .map(|d| Rectangle::new(d.loc + dst.loc, d.size))
                .collect();
            blurs.clear();
            blurs.push(ops.glass(&self.blur, &below)?);
        }
        let mask = PlaneTexture {
            texture: &self.mask.texture,
            src: self.mask.src,
            transform: self.mask.transform,
        };
        ops.draw_mesh_glass(
            &blurs[0],
            mask,
            &self.effect,
            self.shade.as_ref(),
            dst,
            damage,
        )
    }
}
