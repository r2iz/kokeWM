// SPDX-License-Identifier: GPL-3.0-or-later
//! An element of a decoration mixed with what is under it by a blend other than normal
//! (m6-plan 4.3a's blend formula): the element's draws between `EffectOps::begin_blend` and
//! `end_blend`.

use koke_render::ops::BlendMode;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Buffer, Physical, Rectangle, Scale, user_data::UserDataMap};

use smithay::backend::renderer::Renderer;

use crate::elements::commit::commit_of;
use crate::elements::effect::{EffectOps, EffectRenderer};
use crate::elements::ui::UiElement;

/// `inner` mixed by `blend`: its id, geometry and alpha, a commit that changes with the blend
/// too.
pub(crate) struct BlendedElement<R: Renderer> {
    blend: BlendMode,
    commit: CommitCounter,
    inner: Box<UiElement<R>>,
}

impl<R: Renderer> BlendedElement<R> {
    /// `inner` mixed by `blend`.
    pub(crate) fn new(blend: BlendMode, inner: UiElement<R>) -> Self {
        Self {
            blend,
            commit: commit_of(&(inner.current_commit(), blend)),
            inner: Box::new(inner),
        }
    }

    /// Whether what it mixes writes a texture that lives past the frame
    /// ([`super::AeroElement::writes_shared`]).
    pub(super) fn writes_shared(&self) -> bool {
        matches!(&*self.inner, UiElement::Aero(e) if e.writes_shared())
    }

    /// The blend.
    #[cfg(test)]
    pub(crate) fn blend(&self) -> BlendMode {
        self.blend
    }

    /// The element it mixes.
    #[cfg(test)]
    pub(crate) fn inner(&self) -> &UiElement<R> {
        &self.inner
    }
}

impl<R: EffectRenderer> BlendedElement<R> {
    /// Draws the inner element mixed.
    pub(crate) fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        R::effects(frame).begin_blend(self.blend);
        let drawn = self
            .inner
            .draw(frame, src, dst, damage, opaque_regions, cache);
        R::effects(frame).end_blend();
        drawn
    }
}

impl<R: Renderer> From<BlendedElement<R>> for UiElement<R> {
    fn from(e: BlendedElement<R>) -> Self {
        super::AeroElement::Blended(e).into()
    }
}

impl<R: Renderer> std::fmt::Debug for BlendedElement<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlendedElement")
            .field("blend", &self.blend)
            .field("inner", &self.inner)
            .finish()
    }
}

impl<R: Renderer> Element for BlendedElement<R> {
    fn id(&self) -> &Id {
        self.inner.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
}
