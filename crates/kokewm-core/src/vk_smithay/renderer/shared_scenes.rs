// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes that the frames of other outputs draw (ADR-041): a mirror composes the scene of the
//! output it mirrors in a scene of its own ([`OutputScene`]), which its frames then draw as
//! one texture.
//!
//! What a mirror's scene carries is a key ([`SharedSceneKey`]), as a thumbnail's is
//! (`renderer::thumbnails`): the renderer's table resolves it while a [`SharedScene`] lives,
//! and in no later renderer (ADR-021).

use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use smithay::backend::allocator::Fourcc;

use super::VkRenderer;
use crate::elements::effect::SharedSceneKey;
use crate::vk_smithay::OutputScene;
use crate::vk_smithay::texture::VkTexture;

/// A scene shared with the frames of other scenes, for as long as this lives. Holds no GPU
/// object.
#[derive(Debug)]
pub(crate) struct SharedScene(Rc<SharedSceneInner>);

#[derive(Debug)]
struct SharedSceneInner {
    key: SharedSceneKey,
    texture: VkTexture,
}

impl SharedScene {
    /// What a scene names it by ([`VkRenderer::shared_scene_texture`]).
    pub(crate) fn key(&self) -> SharedSceneKey {
        self.0.key
    }
}

/// The shared scenes of a renderer by key: weak, so that the handles alone keep them.
#[derive(Debug, Default)]
pub(crate) struct SharedSceneTable(Vec<Weak<SharedSceneInner>>);

impl SharedSceneTable {
    /// Forgets the scenes no longer shared.
    pub(super) fn sweep(&mut self) {
        self.0.retain(|entry| entry.strong_count() > 0);
    }
}

/// The keys of every renderer of the process: a key names one scene only, so that a stale one
/// resolves in no later renderer even by chance.
static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

impl VkRenderer {
    /// Shares `scene`: frames submitted after its own draw what they left in it.
    pub(crate) fn share_scene(&mut self, scene: &OutputScene) -> SharedScene {
        let inner = Rc::new(SharedSceneInner {
            key: SharedSceneKey(NEXT_KEY.fetch_add(1, Ordering::Relaxed)),
            texture: self.keep(scene.texture(), Fourcc::Abgr16161616f, false),
        });
        self.shared_scenes.0.push(Rc::downgrade(&inner));
        SharedScene(inner)
    }

    /// The texture of the scene shared as `key`, while its handle lives and if this renderer
    /// shares it.
    pub(crate) fn shared_scene_texture(&self, key: SharedSceneKey) -> Option<VkTexture> {
        let inner = (self.shared_scenes.0.iter())
            .filter_map(Weak::upgrade)
            .find(|inner| inner.key == key)?;
        self.textures.resolve(&inner.texture).ok()?;
        Some(inner.texture.clone())
    }
}
