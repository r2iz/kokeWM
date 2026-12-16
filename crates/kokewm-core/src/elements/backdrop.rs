// SPDX-License-Identifier: GPL-3.0-or-later
//! A framebuffer-effect element that draws a capture of what lies behind it.

use std::cell::RefCell;

use smithay::{
    backend::renderer::{
        element::{Element, Id, RenderElement},
        utils::CommitCounter,
    },
    utils::{Buffer, Physical, Rectangle, Scale, user_data::UserDataMap},
};

use super::effect::{BackdropEffect, EffectOps, EffectRenderer};

/// A framebuffer-effect element: Smithay asks it to capture the framebuffer behind it
/// whenever that area changed, and it draws the last capture otherwise.
#[derive(Debug, Clone)]
pub(crate) struct BackdropElement {
    id: Id,
    geometry: Rectangle<i32, Physical>,
    commit: CommitCounter,
    effect: BackdropEffect,
}

impl BackdropElement {
    /// An element that draws what lies behind `geometry`, processed by `effect`. `id` must
    /// stay the same across frames for the capture to be reused.
    pub(crate) fn new(
        id: Id,
        geometry: Rectangle<i32, Physical>,
        commit: CommitCounter,
        effect: BackdropEffect,
    ) -> Self {
        Self {
            id,
            geometry,
            commit,
            effect,
        }
    }
}

/// The per-element effect cache entry holding the last captured backdrop.
struct BackdropSlot<B>(RefCell<Option<B>>);

impl<B: Clone + 'static> BackdropSlot<B> {
    fn in_cache(cache: &UserDataMap) -> &Self {
        cache.get_or_insert(|| Self(RefCell::new(None)))
    }

    fn store(&self, backdrop: B) {
        *self.0.borrow_mut() = Some(backdrop);
    }

    fn current(&self) -> Option<B> {
        self.0.borrow().clone()
    }
}

impl Element for BackdropElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(
            (
                f64::from(self.geometry.size.w),
                f64::from(self.geometry.size.h),
            )
                .into(),
        )
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn is_framebuffer_effect(&self) -> bool {
        true
    }
}

impl<R: EffectRenderer> RenderElement<R> for BackdropElement {
    fn capture_framebuffer(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), R::Error> {
        let backdrop = R::effects(frame).capture_backdrop(dst, self.effect)?;
        BackdropSlot::in_cache(cache).store(backdrop);
        Ok(())
    }

    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let backdrop = cache
            .and_then(|cache| cache.get::<BackdropSlot<R::Backdrop>>())
            .and_then(BackdropSlot::current);
        match backdrop {
            Some(backdrop) => R::effects(frame).draw_backdrop(&backdrop, dst, damage),
            None => Ok(()),
        }
    }
}
