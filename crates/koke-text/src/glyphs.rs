// SPDX-License-Identifier: GPL-3.0-or-later
//! The glyph images a [`Typesetter`](crate::Typesetter) keeps for rasterizing: rendered by
//! swash from the fonts, in an LRU bounded by count and bytes (ADR-031 decision 19; an
//! image past the bytes alone is used once and not kept).

use std::collections::{BTreeMap, HashMap};

use cosmic_text::{CacheKey, FontSystem, SwashCache, SwashImage};

use crate::worker::{Bound, Usage};

struct Entry {
    image: Option<SwashImage>,
    bytes: usize,
    used: u64,
}

/// Glyph images by cosmic-text's cache key (the face, the glyph, the size and the
/// subpixel bin), the least recently used evicted past the bound.
pub(crate) struct GlyphImages {
    scaler: SwashCache,
    bound: Bound,
    entries: HashMap<CacheKey, Entry>,
    by_use: BTreeMap<u64, CacheKey>,
    usage: Usage,
    clock: u64,
}

impl GlyphImages {
    pub(crate) fn new(bound: Bound) -> Self {
        Self {
            scaler: SwashCache::new(),
            bound,
            entries: HashMap::new(),
            by_use: BTreeMap::new(),
            usage: Usage::default(),
            clock: 0,
        }
    }

    /// Calls `draw` with `key`'s image (rendered from `fonts` unless kept), or returns
    /// `None` when the glyph has no image.
    pub(crate) fn with_image<R>(
        &mut self,
        fonts: &mut FontSystem,
        key: CacheKey,
        draw: impl FnOnce(&SwashImage) -> R,
    ) -> Option<R> {
        self.clock += 1;
        if let Some(entry) = self.entries.get_mut(&key) {
            self.by_use.remove(&entry.used);
            entry.used = self.clock;
            self.by_use.insert(self.clock, key);
            return entry.image.as_ref().map(draw);
        }
        let image = self.scaler.get_image_uncached(fonts, key);
        let bytes = ENTRY_BYTES + image.as_ref().map_or(0, |image| image.data.len());
        if bytes > self.bound.bytes || self.bound.count == 0 {
            return image.as_ref().map(draw);
        }
        while self.usage.count >= self.bound.count || self.usage.bytes + bytes > self.bound.bytes {
            let Some((_, oldest)) = self.by_use.pop_first() else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&oldest) {
                self.usage.count -= 1;
                self.usage.bytes -= evicted.bytes;
            }
        }
        let drawn = image.as_ref().map(draw);
        self.entries.insert(
            key,
            Entry {
                image,
                bytes,
                used: self.clock,
            },
        );
        self.by_use.insert(self.clock, key);
        self.usage.count += 1;
        self.usage.bytes += bytes;
        drawn
    }

    /// Drops what the scaler keeps of the faces it read; the images stay (they hold no
    /// font data, and a rebuilt font system keeps the faces' ids).
    pub(crate) fn release_fonts(&mut self) {
        self.scaler = SwashCache::new();
    }

    /// The images kept: their count and bytes.
    #[cfg(test)]
    pub(crate) fn usage(&self) -> Usage {
        self.usage
    }
}

/// An entry's own bytes besides its image's data: an estimate for the account.
const ENTRY_BYTES: usize = std::mem::size_of::<(CacheKey, Entry)>() + 16;

#[cfg(test)]
mod tests {
    use std::path::Path;

    use cosmic_text::{CacheKeyFlags, Weight, fontdb};

    use super::*;
    use crate::FontLibrary;

    fn fonts() -> (FontSystem, fontdb::ID) {
        let library = FontLibrary::from_dirs(
            [Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts")],
            "ja-JP",
        );
        let fonts = library.load().system;
        let id = fonts
            .db()
            .faces()
            .find(|face| face.post_script_name == "NotoSans-Regular")
            .expect("the test font")
            .id;
        (fonts, id)
    }

    fn key(fonts: &mut FontSystem, id: fontdb::ID, c: char, size: f32) -> CacheKey {
        let glyph = fonts
            .get_font(id, Weight::NORMAL)
            .expect("the face")
            .as_swash()
            .charmap()
            .map(c);
        let (key, _, _) = CacheKey::new(
            id,
            glyph,
            size,
            (0.0, 0.0),
            Weight::NORMAL,
            CacheKeyFlags::empty(),
        );
        key
    }

    fn data_len(images: &mut GlyphImages, fonts: &mut FontSystem, key: CacheKey) -> usize {
        images
            .with_image(fonts, key, |image| image.data.len())
            .expect("an image")
    }

    #[test]
    fn the_least_recently_used_image_goes_past_the_count() {
        let (mut fonts, id) = fonts();
        let mut images = GlyphImages::new(Bound {
            count: 2,
            bytes: usize::MAX,
        });
        let [a, b, c] = ['a', 'b', 'c'].map(|c| key(&mut fonts, id, c, 20.0));
        data_len(&mut images, &mut fonts, a);
        data_len(&mut images, &mut fonts, b);
        data_len(&mut images, &mut fonts, a);
        data_len(&mut images, &mut fonts, c);
        assert_eq!(images.usage().count, 2);
        assert!(images.entries.contains_key(&a));
        assert!(
            !images.entries.contains_key(&b),
            "b was the least recently used"
        );
        assert!(images.entries.contains_key(&c));
    }

    #[test]
    fn an_image_past_the_bytes_alone_is_drawn_and_not_kept() {
        let (mut fonts, id) = fonts();
        let mut images = GlyphImages::new(Bound {
            count: 16,
            bytes: 4096,
        });
        let small = key(&mut fonts, id, 'A', 8.0);
        let large = key(&mut fonts, id, 'A', 256.0);
        assert!(data_len(&mut images, &mut fonts, small) > 0);
        assert!(data_len(&mut images, &mut fonts, large) > 4096);
        assert_eq!(images.usage().count, 1);
        assert!(images.usage().bytes <= 4096);
        assert!(images.entries.contains_key(&small));
    }
}
