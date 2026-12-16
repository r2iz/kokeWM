// SPDX-License-Identifier: GPL-3.0-or-later
//! The layers kept by what they show (m4-plan 3 の 39; ADR-003's M4 addendum, 3 and 4): a
//! view over the renderer's offscreen images that tells, for a layer's key, whether its
//! image still shows what the layer depends on now ([`LayerRevision`]), so that it is drawn
//! again only when that changed. A raw layer shows one window's surface tree; a composite
//! layer (a cube's face, an overview's thumbnail) samples raw layers, and its revision also
//! holds what it composes. The store holds the images' handles only (no GPU object): a
//! layer it forgets goes back to the renderer's pool once no other handle holds it.

/// What a layer's contents depend on: a layer whose image was drawn at another revision is
/// drawn again (whole; m4-plan 3 の 39, v1).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LayerRevision {
    /// What it shows: a raw layer's surface tree (its surfaces' commits and the tree's
    /// shape), counted by a [`ChangeCounter`].
    pub(crate) content: u64,
    /// Its size in its own pixels, and the scale (120ths) it is drawn at.
    pub(crate) geometry: ((i32, i32), u32),
    /// What a composite layer composes (the revisions of the layers it samples, the
    /// windows' places and stacking, their groups, the decorations' state, the output's
    /// frame), counted by a [`ChangeCounter`]; 0 for a raw layer.
    pub(crate) composition: u64,
    /// The renderer's generation: its device's epoch. A layer of another generation shows
    /// nothing on this one.
    pub(crate) device: u64,
}

/// Counts the changes of a value: the count of the last value seen, a new one each time a
/// different value is seen. The first value counts 1.
#[derive(Debug)]
pub(crate) struct ChangeCounter<S> {
    last: Option<S>,
    count: u64,
}

impl<S> Default for ChangeCounter<S> {
    fn default() -> Self {
        Self {
            last: None,
            count: 0,
        }
    }
}

impl<S: PartialEq> ChangeCounter<S> {
    /// The count of the last value seen (0 before any).
    pub(crate) fn current(&self) -> u64 {
        self.count
    }

    /// The last value seen.
    pub(crate) fn last(&self) -> Option<&S> {
        self.last.as_ref()
    }

    /// The count of `value`: the last count if it is the last value seen, the next one
    /// otherwise.
    pub(crate) fn count(&mut self, value: S) -> u64 {
        if self.last.as_ref() != Some(&value) {
            self.count += 1;
            self.last = Some(value);
        }
        self.count
    }
}

/// The layers by key `K`: each with its image (`I`, a handle) and what the image shows,
/// drawn by a pending or recorded draw (`D`, the renderer's draw id).
#[derive(Debug)]
pub(crate) struct LayerStore<K, I, D> {
    entries: Vec<Entry<K, I, D>>,
}

#[derive(Debug)]
struct Entry<K, I, D> {
    key: K,
    image: I,
    /// The revision the image shows once its last draw is recorded; `None`: nothing known.
    shows: Option<LayerRevision>,
    /// The last draw of the image.
    draw: D,
    /// Looked up since the last [`LayerStore::forget_unused`].
    used: bool,
}

impl<K, I, D> Default for LayerStore<K, I, D> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<K: PartialEq, I: Clone, D: PartialEq> LayerStore<K, I, D> {
    /// The image of `key`'s layer if it shows `revision` (its draw recorded, or pending:
    /// a pending draw is recorded before anything samples the image, at the start of the
    /// next submission); `None` if it is to be drawn ([`LayerStore::drawing`]).
    pub(crate) fn current(&mut self, key: &K, revision: &LayerRevision) -> Option<I> {
        let entry = self.entries.iter_mut().find(|e| e.key == *key)?;
        entry.used = true;
        (entry.shows.as_ref() == Some(revision)).then(|| entry.image.clone())
    }

    /// The image `key`'s layer has, to draw again, if `fits` it (of the generation and the
    /// size class needed); `None`: lease a new one.
    pub(crate) fn image(&mut self, key: &K, fits: impl FnOnce(&I) -> bool) -> Option<I> {
        let entry = self.entries.iter_mut().find(|e| e.key == *key)?;
        entry.used = true;
        fits(&entry.image).then(|| entry.image.clone())
    }

    /// The image of `key`'s layer and the revision it shows, whatever is to be shown now;
    /// `None` if it has none, or its draw was dropped.
    pub(crate) fn shown(&mut self, key: &K) -> Option<(I, LayerRevision)> {
        let entry = self.entries.iter_mut().find(|e| e.key == *key)?;
        entry.used = true;
        Some((entry.image.clone(), entry.shows?))
    }

    /// As [`LayerStore::shown`], without looking it up: it is still forgotten at the end of a
    /// period in which nothing else looked it up (what an overview's stood-down card shows of
    /// the layer it leaves, so that the layer goes back to the pool: judgment-log 142.10).
    pub(crate) fn peek(&self, key: &K) -> Option<(I, LayerRevision)> {
        let entry = self.entries.iter().find(|e| e.key == *key)?;
        Some((entry.image.clone(), entry.shows?))
    }

    /// `key`'s layer is `image`, which `draw` (queued) draws whole at `revision`. It
    /// replaces the layer's image, if it had another.
    pub(crate) fn drawing(&mut self, key: K, image: I, revision: LayerRevision, draw: D) {
        let entry = Entry {
            key,
            image,
            shows: Some(revision),
            draw,
            used: true,
        };
        match self.entries.iter_mut().find(|e| e.key == entry.key) {
            Some(old) => *old = entry,
            None => self.entries.push(entry),
        }
    }

    /// The renderer dropped `draws` (it could not record them, or a draw they sample): the
    /// layers they drew show nothing known, and are drawn again when next needed.
    pub(crate) fn dropped(&mut self, draws: &[D]) {
        for entry in &mut self.entries {
            if draws.contains(&entry.draw) {
                entry.shows = None;
            }
        }
    }

    /// Forgets the layers not looked up since the last call (their images go back to the
    /// renderer's pool once no other handle holds them), and starts a new period.
    pub(crate) fn forget_unused(&mut self) {
        self.entries.retain(|e| e.used);
        for entry in &mut self.entries {
            entry.used = false;
        }
    }

    /// Forgets the layers whose keys `keep` refuses (their windows are gone).
    pub(crate) fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.entries.retain(|e| keep(&e.key));
    }

    /// The images of the layers whose keys `of` picks, as they are kept, without looking them
    /// up.
    pub(crate) fn images<'a>(
        &'a self,
        of: impl Fn(&K) -> bool + 'a,
    ) -> impl Iterator<Item = &'a I> {
        (self.entries.iter())
            .filter(move |e| of(&e.key))
            .map(|e| &e.image)
    }

    /// Forgets every layer (the renderer's generation ended, or the session does).
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// True if it keeps a layer of `key`.
    #[cfg(test)]
    pub(crate) fn has(&self, key: &K) -> bool {
        self.entries.iter().any(|e| e.key == *key)
    }

    /// How many layers it keeps.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{ChangeCounter, LayerRevision, LayerStore};

    fn revision(content: u64) -> LayerRevision {
        LayerRevision {
            content,
            geometry: ((100, 60), 120),
            composition: 0,
            device: 1,
        }
    }

    #[test]
    fn a_change_counter_counts_changes_only() {
        let mut counter = ChangeCounter::default();
        assert_eq!((counter.current(), counter.last()), (0, None));
        assert_eq!(counter.count(vec![1, 2]), 1);
        assert_eq!(counter.last(), Some(&vec![1, 2]));
        assert_eq!(counter.count(vec![1, 2]), 1, "the same value");
        assert_eq!(counter.count(vec![1, 3]), 2);
        assert_eq!(
            counter.count(vec![1, 2]),
            3,
            "back to an older value is a change"
        );
    }

    /// The revision table (m4-plan 5 章の G6 の L0): a layer is drawn again when any part
    /// of its revision changed (its contents, its size or scale, what it composes, the
    /// renderer's generation), and not otherwise.
    #[test]
    fn a_layer_is_drawn_again_only_when_its_revision_changed() {
        let mut store = LayerStore::<&str, &str, u32>::default();
        let base = revision(1);
        assert_eq!(store.current(&"w", &base), None, "never drawn");
        store.drawing("w", "image", base, 7);
        assert_eq!(
            store.current(&"w", &base),
            Some("image"),
            "the same revision"
        );
        let changed = [
            LayerRevision { content: 2, ..base },
            LayerRevision {
                geometry: ((100, 61), 120),
                ..base
            },
            LayerRevision {
                geometry: ((100, 60), 180),
                ..base
            },
            LayerRevision {
                composition: 1,
                ..base
            },
            LayerRevision { device: 2, ..base },
        ];
        for other in changed {
            assert_eq!(store.current(&"w", &other), None, "{other:?}");
        }
        assert_eq!(store.current(&"other", &base), None, "another key");
    }

    /// What a layer shows, whatever is to be shown now: its image and revision while known
    /// (a stale thumbnail shown until its turn to be drawn again: J-1163), none once its
    /// draw was dropped; looking it up keeps it past the period.
    #[test]
    fn a_layer_tells_what_it_shows() {
        let mut store = LayerStore::<&str, &str, u32>::default();
        assert_eq!(store.shown(&"w"), None);
        store.drawing("w", "image", revision(1), 7);
        assert_eq!(store.current(&"w", &revision(2)), None, "out of date");
        store.forget_unused();
        assert_eq!(store.shown(&"w"), Some(("image", revision(1))));
        store.forget_unused();
        assert!(store.has(&"w"), "looked up in the period");
        store.dropped(&[7]);
        assert_eq!(store.shown(&"w"), None, "nothing known");
    }

    /// A peek shows what a layer shows without keeping it past the period: one only peeked at
    /// is forgotten at the end of the next period, one looked up is kept (judgment-log 142.10).
    #[test]
    fn a_peek_keeps_no_layer() {
        let mut store = LayerStore::<&str, &str, u32>::default();
        store.drawing("a", "ia", revision(1), 1);
        store.drawing("b", "ib", revision(1), 2);
        store.forget_unused();
        assert_eq!(store.peek(&"a"), Some(("ia", revision(1))));
        assert_eq!(store.shown(&"b"), Some(("ib", revision(1))));
        store.forget_unused();
        assert!(!store.has(&"a"), "only peeked at: forgotten");
        assert!(store.has(&"b"), "looked up: kept");
        assert_eq!(store.peek(&"a"), None);
    }

    /// A dropped draw leaves its layer showing nothing known: it is drawn again even at the
    /// same revision. A draw of another layer that was dropped changes nothing.
    #[test]
    fn a_dropped_draw_is_drawn_again() {
        let mut store = LayerStore::<&str, &str, u32>::default();
        store.drawing("a", "ia", revision(1), 1);
        store.drawing("b", "ib", revision(1), 2);
        store.dropped(&[1, 9]);
        assert_eq!(store.current(&"a", &revision(1)), None);
        assert_eq!(store.current(&"b", &revision(1)), Some("ib"));
        assert_eq!(
            store.image(&"a", |_| true),
            Some("ia"),
            "its image is reused"
        );
        store.drawing("a", "ia", revision(1), 3);
        store.dropped(&[1]);
        assert_eq!(
            store.current(&"a", &revision(1)),
            Some("ia"),
            "an older draw's drop does not undo the new one"
        );
    }

    /// The image a layer has is reused for its next draw only if it fits.
    #[test]
    fn a_layers_image_is_reused_if_it_fits() {
        let mut store = LayerStore::<&str, &str, u32>::default();
        assert_eq!(store.image(&"a", |_| true), None);
        store.drawing("a", "small", revision(1), 1);
        assert_eq!(store.image(&"a", |i| *i == "small"), Some("small"));
        assert_eq!(store.image(&"a", |i| *i == "large"), None);
        store.drawing("a", "large", revision(2), 2);
        assert_eq!(store.len(), 1, "the new image replaces the old");
        assert_eq!(store.current(&"a", &revision(2)), Some("large"));
    }

    /// Layers not looked up for a whole period are forgotten, so that their images go back
    /// to the pool; so are those whose keys are refused, and all of them at a clear.
    #[test]
    fn unused_layers_are_forgotten() {
        let mut store = LayerStore::<&str, &str, u32>::default();
        store.drawing("a", "ia", revision(1), 1);
        store.drawing("b", "ib", revision(1), 2);
        store.forget_unused();
        assert_eq!(store.len(), 2, "both used in the first period");
        assert_eq!(store.current(&"a", &revision(1)), Some("ia"));
        store.forget_unused();
        assert_eq!(store.len(), 1, "b was not looked up");
        assert!(store.has(&"a") && !store.has(&"b"));
        assert_eq!(store.current(&"b", &revision(1)), None);
        store.drawing("c", "ic", revision(1), 3);
        store.retain(|k| *k != "c");
        assert_eq!(store.len(), 1);
        store.clear();
        assert_eq!(store.len(), 0);
    }
}
