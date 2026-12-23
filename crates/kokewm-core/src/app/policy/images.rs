// SPDX-License-Identifier: GPL-3.0-or-later
//! The images the policy declares (`DeclareImage`), by their keys (m6-plan 3.52, 4.10, 4.11;
//! ADR-031 decisions 25–27): kokeWM checks each key against its image, keeps the images
//! across GPU generations and the host's restarts, and evicts the least recently used of
//! those nothing pins once they pass the budget, telling the host (`ImagesEvicted`), which
//! sends them again before it names them again.
//!
//! An image is pinned while an [`ImagePins`] of it lives. Whatever draws it or may draw it
//! holds one: the UI kept while the policy is handed over, and the one handed back until
//! its windows show it (`State::follow_held_policy_ui`), kokeWM's own tree (the copy's
//! default stage, `app::ui::drive`), each window's live trees (its current and pending
//! revisions, its hand-over's tree after a redeclaration) and the nodes fading out of them,
//! and the policy's cursors. A slot's tree no window draws pins nothing: the host names its
//! images again after their eviction. A holder takes its pins before it publishes what
//! names them (check, reserve, publish): [`ImageStore::pin`] pins every key or none.
//!
//! | Budget ([`ImageBudget::PLAN`]) | Past it |
//! |---|---|
//! | the unpinned images' bytes, 16 MiB | [`ImageStore::trim`], once a loop, evicts the least recently used unpinned images, and tells the loop's evictions in one `ImagesEvicted` |
//! | all the images' bytes, 64 MiB, and their count, 4096 | a new image evicts unpinned ones at once; one the pinned ones alone leave no room for is refused (`BUDGET`) |
//!
//! An image is used when it is declared (again) and pinned, and when its last pin goes
//! (images released together keep their earlier order).
//!
//! The GPU copy of an image is its renderer's (the renderer's texture table, m6-plan 4.9):
//! the store keeps the handle its caller uploaded with the CPU copy, and uploads the CPU copy
//! again when the handle no longer resolves (after a device rebuild, ADR-021 decision 3).

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "m6-plan K2 reads the images into it, U4 and U5 use them"
    )
)]

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use koke_policy::contract::{
    DeclarationKind, DeclarationRefusal, DeclareImage, Event, RefusedDeclaration,
};
use koke_policy::ui::{InvalidImage, KnownImages, check_image};
use koke_resource::census::{Census, Tracked};
use sha2::{Digest as _, Sha256};

use crate::app::census_keys::{POLICY_IMAGES, POLICY_IMAGES_PINNED};

/// What the key's hash starts with (m6-plan 3.52).
const KEY_DOMAIN: &[u8] = b"kokewm-image-v1";

/// An image's key: the SHA-256 of [`KEY_DOMAIN`], its width, height and scale (each a
/// little-endian u32), then its pixels.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ImageKey([u8; 32]);

impl ImageKey {
    /// The key of the image of `rgba`, `width` by `height` for the scale `scale120`.
    pub(crate) fn of(width: u32, height: u32, scale120: u32, rgba: &[u8]) -> Self {
        let mut hash = Sha256::new();
        hash.update(KEY_DOMAIN);
        for n in [width, height, scale120] {
            hash.update(n.to_le_bytes());
        }
        hash.update(rgba);
        let mut key = [0; 32];
        key.copy_from_slice(&hash.finalize());
        Self(key)
    }

    /// The key of the wire's `bytes`; `None` unless they are 32.
    pub(crate) fn from_wire(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }

    /// The key as the wire has it.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// How much the store holds before it evicts or refuses (m6-plan 4.11).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImageBudget {
    /// The pixels of all the images, in bytes.
    pub(crate) bytes: u64,
    /// The pixels of the images nothing pins, in bytes.
    pub(crate) unpinned_bytes: u64,
    /// The images.
    pub(crate) images: usize,
}

impl ImageBudget {
    /// 4.11's: 64 MiB in all, 16 MiB of it unpinned (64 images of 256x256), 4096 images
    /// (inferred: bounds what 1x1 images would hold).
    pub(crate) const PLAN: Self = Self {
        bytes: 64 << 20,
        unpinned_bytes: 16 << 20,
        images: 4096,
    };
}

/// Why kokeWM refused a [`DeclareImage`].
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ImageRefused {
    /// Its shape is past the contract's caps.
    #[error(transparent)]
    Invalid(#[from] InvalidImage),
    /// Its key is not the hash of its image.
    #[error("a key that is not the hash of its image")]
    KeyMismatch,
    /// The pinned images leave it no room.
    #[error("past the whole budget of images")]
    Budget,
}

impl ImageRefused {
    /// The refusal as kokeWM tells the policy of it.
    pub(crate) fn told(&self) -> RefusedDeclaration {
        let reason = match self {
            Self::Invalid(invalid) => return invalid.told(),
            Self::KeyMismatch => DeclarationRefusal::Invalid,
            Self::Budget => DeclarationRefusal::Budget,
        };
        RefusedDeclaration {
            kind: DeclarationKind::Image,
            index: 0,
            detail: self.to_string(),
            reason: Some(reason),
            image: Vec::new(),
            slot: None,
            declared_id: None,
            shader: Vec::new(),
        }
    }
}

/// A key the store does not hold (the declaration that names it is refused with
/// `UNKNOWN_IMAGE` and this key).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("an image kokeWM does not hold")]
pub(crate) struct UnknownImage(pub(crate) Vec<u8>);

/// One holder's mark on an image (shared by all the image's pins).
#[derive(Debug)]
struct Pin(Rc<Cell<bool>>);

impl Drop for Pin {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

/// Pins on a set of images: none of them is evicted while a clone of it lives.
#[derive(Clone, Debug, Default)]
pub(crate) struct ImagePins {
    _pins: Vec<Rc<Pin>>,
}

/// A held image, to upload or to copy.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ImageView<'a> {
    /// 1 to 256.
    pub(crate) width: u32,
    /// 1 to 256.
    pub(crate) height: u32,
    /// The output scale its pixels are for, in 120ths.
    pub(crate) scale120: u32,
    /// Premultiplied RGBA8, rows top to bottom: `width * height * 4` bytes.
    pub(crate) rgba: &'a [u8],
}

/// A held image's pixels shared off the loop (a live cursor's raster job: `app::cursor::raster`):
/// the image as it was declared, whatever the store does with it after.
#[derive(Clone, Debug)]
pub(crate) struct SharedImage {
    key: ImageKey,
    width: u32,
    height: u32,
    scale120: u32,
    rgba: Arc<Vec<u8>>,
}

impl SharedImage {
    /// Its key.
    pub(crate) fn key(&self) -> ImageKey {
        self.key
    }

    /// Its pixels, as the store's [`ImageStore::image`] gives them.
    pub(crate) fn view(&self) -> ImageView<'_> {
        ImageView {
            width: self.width,
            height: self.height,
            scale120: self.scale120,
            rgba: &self.rgba,
        }
    }
}

#[derive(Debug)]
struct Held<T> {
    width: u32,
    height: u32,
    scale120: u32,
    /// Shared with the jobs off the loop that read it ([`SharedImage`]); the declaration's own
    /// bytes, not copied into it.
    rgba: Arc<Vec<u8>>,
    /// Alive while a holder's pin is.
    pin: Weak<Pin>,
    /// Counted as pinned from the first pin until the trim after the last one goes.
    pinned: Option<Tracked>,
    used: u64,
    texture: Option<T>,
    _tracked: Tracked,
}

impl<T> Held<T> {
    fn bytes(&self) -> u64 {
        self.rgba.len() as u64
    }

    fn view(&self) -> ImageView<'_> {
        ImageView {
            width: self.width,
            height: self.height,
            scale120: self.scale120,
            rgba: &self.rgba,
        }
    }
}

/// The policy's images, with the GPU copy (`T`, the renderer's handle) uploaded of each.
#[derive(Debug)]
pub(crate) struct ImageStore<T> {
    census: Census,
    budget: ImageBudget,
    images: HashMap<ImageKey, Held<T>>,
    /// The keys counted as pinned.
    pinned: HashSet<ImageKey>,
    bytes: u64,
    pinned_bytes: u64,
    clock: u64,
    /// Evicted since the last trim, in their order.
    evicted: Vec<ImageKey>,
    /// Set by `Pin::drop` so `unpin_released` skips scanning when nothing was unpinned.
    unpinned_dirty: Rc<Cell<bool>>,
}

impl<T> ImageStore<T> {
    /// An empty store within `budget`, counting its images in `census`.
    pub(crate) fn new(census: &Census, budget: ImageBudget) -> Self {
        Self {
            census: census.clone(),
            budget,
            images: HashMap::new(),
            pinned: HashSet::new(),
            bytes: 0,
            pinned_bytes: 0,
            clock: 0,
            evicted: Vec::new(),
            unpinned_dirty: Rc::new(Cell::new(false)),
        }
    }

    /// Holds `image` once its shape and key check, as the most recently used; an image
    /// held already is only used (its hash is not checked again). A new image first evicts
    /// the least recently used unpinned ones it needs the room of.
    pub(crate) fn declare(&mut self, image: DeclareImage) -> Result<(), ImageRefused> {
        check_image(&image)?;
        let key =
            ImageKey::from_wire(&image.key).ok_or(InvalidImage::KeyLength(image.key.len()))?;
        if let Some(held) = self.images.get_mut(&key) {
            self.clock += 1;
            held.used = self.clock;
            return Ok(());
        }
        if ImageKey::of(image.width, image.height, image.scale120, &image.rgba) != key {
            return Err(ImageRefused::KeyMismatch);
        }
        let bytes = image.rgba.len() as u64;
        self.unpin_released();
        if self.pinned_bytes + bytes > self.budget.bytes || self.pinned.len() >= self.budget.images
        {
            return Err(ImageRefused::Budget);
        }
        self.evict_until(|store| {
            store.bytes + bytes <= store.budget.bytes && store.images.len() < store.budget.images
        });
        let used = self.tick();
        self.images.insert(
            key,
            Held {
                width: image.width,
                height: image.height,
                scale120: image.scale120,
                rgba: Arc::new(image.rgba),
                pin: Weak::new(),
                pinned: None,
                used,
                texture: None,
                _tracked: self.census.track_bytes(POLICY_IMAGES, bytes),
            },
        );
        self.bytes += bytes;
        self.evicted.retain(|k| *k != key);
        Ok(())
    }

    /// Pins the images of `keys` (the wire's), all of them, or none when one is not held.
    pub(crate) fn pin<'k>(
        &mut self,
        keys: impl IntoIterator<Item = &'k [u8]>,
    ) -> Result<ImagePins, UnknownImage> {
        let mut wanted = Vec::new();
        let mut seen = HashSet::new();
        for bytes in keys {
            match ImageKey::from_wire(bytes) {
                Some(key) if self.images.contains_key(&key) => {
                    if seen.insert(key) {
                        wanted.push(key);
                    }
                }
                _ => return Err(UnknownImage(bytes.to_vec())),
            }
        }
        let mut pins = Vec::with_capacity(wanted.len());
        for key in wanted {
            let used = self.tick();
            let Some(held) = self.images.get_mut(&key) else {
                continue;
            };
            held.used = used;
            let pin = held.pin.upgrade().unwrap_or_else(|| {
                let pin = Rc::new(Pin(Rc::clone(&self.unpinned_dirty)));
                held.pin = Rc::downgrade(&pin);
                pin
            });
            pins.push(pin);
            if held.pinned.is_none() {
                held.pinned = Some(self.census.track_bytes(POLICY_IMAGES_PINNED, held.bytes()));
                self.pinned_bytes += held.bytes();
                self.pinned.insert(key);
            }
        }
        Ok(ImagePins { _pins: pins })
    }

    /// Once a loop: unpins the images whose last pin went, evicts the least recently used
    /// unpinned images past the unpinned budget, and tells every image evicted since the last
    /// trim (`None`: none).
    pub(crate) fn trim(&mut self) -> Option<Event> {
        self.unpin_released();
        self.evict_until(|store| store.bytes - store.pinned_bytes <= store.budget.unpinned_bytes);
        (!self.evicted.is_empty()).then(|| Event::ImagesEvicted {
            keys: self
                .evicted
                .drain(..)
                .map(|key| key.as_bytes().to_vec())
                .collect(),
        })
    }

    /// The held image of `key` (the wire's).
    pub(crate) fn image(&self, key: &[u8]) -> Option<ImageView<'_>> {
        let key = ImageKey::from_wire(key)?;
        self.images.get(&key).map(Held::view)
    }

    /// The held image of `key`, shared (its pixels not copied) for a job off the loop.
    pub(crate) fn shared(&self, key: &ImageKey) -> Option<SharedImage> {
        self.images.get(key).map(|held| SharedImage {
            key: *key,
            width: held.width,
            height: held.height,
            scale120: held.scale120,
            rgba: Arc::clone(&held.rgba),
        })
    }

    /// Lets go of every image's GPU copy (the exit, the outputs gone); the CPU copies stay.
    pub(crate) fn let_go_of_textures(&mut self) {
        for held in self.images.values_mut() {
            held.texture = None;
        }
    }

    /// The GPU copy of the image of `key` (the wire's): the one uploaded before if it
    /// `resolves` (in the caller's renderer), else what `upload` makes of the CPU copy now
    /// (the earlier one is let go). `Ok(None)`: the image is not held. `upload`'s error
    /// leaves the earlier copy, for the caller to try again.
    pub(crate) fn texture<E>(
        &mut self,
        key: &[u8],
        resolves: impl Fn(&T) -> bool,
        upload: impl FnOnce(ImageView<'_>) -> Result<T, E>,
    ) -> Result<Option<&T>, E> {
        let Some(held) = ImageKey::from_wire(key).and_then(|key| self.images.get_mut(&key)) else {
            return Ok(None);
        };
        if !held.texture.as_ref().is_some_and(resolves) {
            let texture = upload(held.view())?;
            held.texture = Some(texture);
        }
        Ok(held.texture.as_ref())
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// Counts the pinned images whose last pin went as unpinned, used now (in their earlier
    /// order of use).
    fn unpin_released(&mut self) {
        if !self.unpinned_dirty.replace(false) {
            return;
        }
        let mut released: Vec<(u64, ImageKey)> = self
            .pinned
            .iter()
            .filter_map(|key| match self.images.get(key) {
                Some(held) if held.pin.strong_count() > 0 => None,
                held => Some((held.map_or(0, |held| held.used), *key)),
            })
            .collect();
        released.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in released {
            self.pinned.remove(&key);
            let used = self.tick();
            if let Some(held) = self.images.get_mut(&key) {
                held.pinned = None;
                held.used = used;
                self.pinned_bytes -= held.bytes();
            }
        }
    }

    /// Evicts the least recently used unpinned images until `enough` (or none is left).
    fn evict_until(&mut self, enough: impl Fn(&Self) -> bool) {
        if enough(self) {
            return;
        }
        let mut unpinned: Vec<(u64, ImageKey)> = self
            .images
            .iter()
            .filter(|(_, held)| held.pinned.is_none())
            .map(|(key, held)| (held.used, *key))
            .collect();
        unpinned.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in unpinned {
            if enough(self) {
                break;
            }
            if let Some(held) = self.images.remove(&key) {
                self.bytes -= held.bytes();
                self.evicted.push(key);
            }
        }
    }
}

impl<T> KnownImages for ImageStore<T> {
    fn knows(&self, key: &[u8]) -> bool {
        ImageKey::from_wire(key).is_some_and(|key| self.images.contains_key(&key))
    }
}

#[cfg(test)]
mod tests;
