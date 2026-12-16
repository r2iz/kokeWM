// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU copies of the policy's declared images that the decorations draw (m6-plan 4.9,
//! 4.10, 4.11; ADR-031 decisions 26, 27): the image store keeps each image's copy with its
//! CPU pixels; a copy is a texture of the renderer's generation (its handle), and one of an
//! earlier generation, or none, is made from the CPU pixels again within a loop's upload
//! budget. Drawing never uploads: an image not up is drawn once a later loop took it up.

use koke_resource::census::{Census, CensusKey};

use super::super::text_cache::{UiTextureStore, UploadBudget};
use crate::app::policy::images::ImageStore;
use crate::elements::ui::UiImage;

/// The GPU copies of the declared images the decorations hold.
pub(crate) const UI_IMAGE_TEXTURES: CensusKey = CensusKey::new("gpu.image.ui_image");

/// A declared image's GPU copy: its texture of a renderer's generation (counted while the
/// generation keeps it: judgment-log 145).
#[derive(Debug)]
pub(crate) struct ImageCopy<T> {
    texture: T,
    size: (u32, u32),
}

/// What [`upload`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImageUp {
    /// The copy is of the generation (it was, or it went up now).
    Up,
    /// It waits for a later loop (the budget).
    Waits,
    /// Its upload failed (tried again at a later loop).
    Failed,
    /// The store no longer holds the image.
    Gone,
}

/// The texture of the image of `key` if its copy is of `store`'s generation; `None`: it is
/// not up (or not held), and waits for [`upload`].
pub(crate) fn drawn<T, S>(
    images: &mut ImageStore<ImageCopy<T>>,
    key: &[u8],
    store: &S,
) -> Option<UiImage<T>>
where
    T: Clone,
    S: UiTextureStore<Texture = T>,
{
    let copy = images
        .texture(key, |copy| store.holds(&copy.texture), |_| Err(()))
        .ok()??;
    Some(UiImage {
        texture: copy.texture.clone(),
        size: copy.size,
    })
}

/// Takes the image of `key` up into `store`'s generation from its CPU pixels, if its copy is
/// not of it, within `budget`; its texture is counted in `census` while the generation keeps
/// it (a frame's pieces may hold it past the copy).
pub(crate) fn upload<T, S>(
    images: &mut ImageStore<ImageCopy<T>>,
    key: &[u8],
    store: &mut S,
    budget: &mut UploadBudget,
    census: &Census,
) -> ImageUp
where
    S: UiTextureStore<Texture = T>,
{
    let present = images.texture(key, |copy| store.holds(&copy.texture), |_| Err(()));
    match present {
        Ok(Some(_)) => return ImageUp::Up,
        Ok(None) => return ImageUp::Gone,
        Err(_) => {}
    }
    // Not of this generation: made again (the earlier copy is let go once this one is up).
    let held = images.texture(
        key,
        |_| false,
        |view| {
            if !budget.take(view.rgba.len()) {
                return Err(None::<String>);
            }
            let counted = census.track_bytes(UI_IMAGE_TEXTURES, view.rgba.len() as u64);
            let texture = store
                .upload(view.width, view.height, view.rgba, counted)
                .map_err(|e| Some(e.to_string()))?;
            Ok(ImageCopy {
                texture,
                size: (view.width, view.height),
            })
        },
    );
    match held {
        Ok(Some(_)) => ImageUp::Up,
        Ok(None) => ImageUp::Gone,
        Err(None) => ImageUp::Waits,
        Err(Some(e)) => {
            tracing::debug!("a declared image's upload failed: {e}");
            ImageUp::Failed
        }
    }
}

#[cfg(test)]
mod tests;
