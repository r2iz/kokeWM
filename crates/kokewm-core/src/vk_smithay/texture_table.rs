// SPDX-License-Identifier: GPL-3.0-or-later
//! The renderer's live textures by handle (ADR-014, ADR-021): the only owner of a renderer's
//! textures outside a frame, so that the handles Smithay keeps hold no GPU object.

use std::collections::HashMap;
use std::rc::{Rc, Weak};

use koke_gpu::DeviceEpoch;
use koke_resource::census::{CensusKey, Tracked};
use smithay::backend::allocator::Fourcc;
use smithay::utils::{Buffer, Size};

use super::error::VkSmithayError;
use super::texture::VkTexture;

/// The textures a renderer's table holds, one per entry (live handles and those not swept
/// yet).
pub(crate) const TEXTURES: CensusKey = CensusKey::new("vk_smithay.textures");

/// An allocation shared by the table alone. Handles and caches only keep weak tokens.
type TableIdentity = ();

/// The part of a [`VkTexture`] that names its entry. Holds nothing alive.
#[derive(Debug)]
pub(crate) struct TextureHandle {
    owner: Weak<TableIdentity>,
    id: u64,
    /// The device generation of the issuing renderer, for diagnostics.
    epoch: DeviceEpoch,
}

#[derive(Debug)]
struct Entry<T> {
    handle: Weak<TextureHandle>,
    texture: T,
    _tracked: Tracked,
    /// The rows it is counted by too ([`TextureTable::count_also`]).
    also: Vec<Tracked>,
}

/// Textures of type `T` (koke-render's in the renderer) by the handles it issued. An entry
/// lives while a copy of its handle does, until the next [`sweep_with`](Self::sweep_with).
#[derive(Debug)]
pub(crate) struct TextureTable<T> {
    identity: Rc<TableIdentity>,
    next_id: u64,
    epoch: DeviceEpoch,
    entries: HashMap<u64, Entry<T>>,
}

impl<T> TextureTable<T> {
    /// An empty table of a renderer of the device generation `epoch`.
    pub(crate) fn new(epoch: DeviceEpoch) -> Self {
        Self {
            identity: Rc::new(()),
            next_id: 0,
            epoch,
            entries: HashMap::new(),
        }
    }

    /// Keeps `texture`, of `size`, with pixels of `format` whose rows are stored bottom-up
    /// if `y_invert`, counted by `tracked` while kept; returns its handle.
    pub(crate) fn insert(
        &mut self,
        texture: T,
        size: Size<i32, Buffer>,
        format: Fourcc,
        y_invert: bool,
        tracked: Tracked,
    ) -> VkTexture {
        let id = self.next_id;
        self.next_id += 1;
        let handle = Rc::new(TextureHandle {
            owner: Rc::downgrade(&self.identity),
            id,
            epoch: self.epoch,
        });
        self.entries.insert(
            id,
            Entry {
                handle: Rc::downgrade(&handle),
                texture,
                _tracked: tracked,
                also: Vec::new(),
            },
        );
        VkTexture::new(handle, size, format, y_invert)
    }

    pub(super) fn generation(&self) -> Weak<()> {
        Rc::downgrade(&self.identity)
    }

    /// An entry cannot be swept while its handle is alive.
    pub(super) fn owns(&self, texture: &VkTexture) -> bool {
        std::ptr::eq(texture.handle().owner.as_ptr(), Rc::as_ptr(&self.identity))
    }

    /// The texture of `t` if this table issued it; otherwise `StaleTexture`, as for a
    /// handle of an earlier renderer or of another one.
    pub(crate) fn resolve(&self, t: &VkTexture) -> Result<&T, VkSmithayError> {
        let handle = t.handle();
        self.owns(t)
            .then(|| self.entries.get(&handle.id))
            .flatten()
            .map(|entry| &entry.texture)
            .ok_or(VkSmithayError::StaleTexture {
                epoch: handle.epoch.get(),
            })
    }

    /// Counts `t`'s entry by `tracked` too, for as long as the entry lives (a UI texture's
    /// use: judgment-log 145); `StaleTexture` if this table did not issue it.
    pub(crate) fn count_also(
        &mut self,
        t: &VkTexture,
        tracked: Tracked,
    ) -> Result<(), VkSmithayError> {
        self.resolve(t)?;
        let entry = self
            .entries
            .get_mut(&t.handle().id)
            .expect("resolved above");
        entry.also.push(tracked);
        Ok(())
    }

    /// Drops the entries whose handles are all gone, handing each one's texture to `gone`
    /// (the offscreen images go back to the renderer's pool).
    pub(crate) fn sweep_with(&mut self, mut gone: impl FnMut(T)) {
        let dead: Vec<u64> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.handle.strong_count() == 0)
            .map(|(id, _)| *id)
            .collect();
        for id in dead {
            if let Some(entry) = self.entries.remove(&id) {
                gone(entry.texture);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_gpu::DeviceEpoch;
    use koke_resource::census::Census;
    use smithay::backend::allocator::Fourcc;

    use super::*;
    use crate::vk_smithay::VkSmithayError;

    fn insert(
        table: &mut TextureTable<&'static str>,
        census: &Census,
        t: &'static str,
    ) -> VkTexture {
        table.insert(
            t,
            (4, 2).into(),
            Fourcc::Argb8888,
            false,
            census.track(TEXTURES),
        )
    }

    #[test]
    fn a_handle_resolves_while_its_entry_lives() {
        let census = Census::default();
        let mut table = TextureTable::new(DeviceEpoch::FIRST);
        let handle = insert(&mut table, &census, "a");
        let clone = handle.clone();
        drop(handle);

        table.sweep_with(drop);

        assert_eq!(table.resolve(&clone).ok(), Some(&"a"));
        assert_eq!(census.snapshot().count(TEXTURES), 1);
    }

    #[test]
    fn entries_of_dropped_handles_are_swept() {
        let census = Census::default();
        let mut table = TextureTable::new(DeviceEpoch::FIRST);
        let kept = insert(&mut table, &census, "kept");
        let dropped = insert(&mut table, &census, "dropped");
        drop(dropped);
        assert_eq!(
            census.snapshot().count(TEXTURES),
            2,
            "counted until a sweep"
        );

        table.sweep_with(drop);

        assert_eq!(table.resolve(&kept).ok(), Some(&"kept"));
        assert_eq!(census.snapshot().count(TEXTURES), 1);
    }

    /// The textures of swept entries go to the caller, those of live handles stay.
    #[test]
    fn sweep_with_hands_over_the_swept_textures() {
        let census = Census::default();
        let mut table = TextureTable::new(DeviceEpoch::FIRST);
        let kept = insert(&mut table, &census, "kept");
        drop(insert(&mut table, &census, "first"));
        drop(insert(&mut table, &census, "second"));
        let mut gone = Vec::new();

        table.sweep_with(|t| gone.push(t));

        gone.sort_unstable();
        assert_eq!(gone, ["first", "second"]);
        assert_eq!(table.resolve(&kept).ok(), Some(&"kept"));
        assert_eq!(census.snapshot().count(TEXTURES), 1);
    }

    #[test]
    fn a_handle_of_another_table_is_stale() {
        let census = Census::default();
        let mut earlier = TextureTable::new(DeviceEpoch::FIRST);
        let handle = insert(&mut earlier, &census, "earlier");
        let mut next = TextureTable::new(DeviceEpoch::FIRST.next());
        insert(&mut next, &census, "next");
        insert(&mut next, &census, "next again");

        assert!(matches!(
            next.resolve(&handle),
            Err(VkSmithayError::StaleTexture { .. })
        ));
        drop(earlier);
        assert!(
            matches!(
                next.resolve(&handle),
                Err(VkSmithayError::StaleTexture { .. })
            ),
            "a handle that outlives its table"
        );
    }

    /// Judgment-log 145 (C2-6 of the M8 review): an entry counted by another row too (a UI
    /// texture's use) is counted so while it lives: past its last handle until the sweep, and
    /// no longer; a handle of another table is refused.
    #[test]
    fn an_entry_counted_by_another_row_too_is_counted_until_it_is_swept() {
        use koke_resource::census::CensusKey;
        const USE: CensusKey = CensusKey::new("test.texture_use");
        let census = Census::default();
        let mut table = TextureTable::new(DeviceEpoch::FIRST);
        let handle = insert(&mut table, &census, "a");
        table
            .count_also(&handle, census.track_bytes(USE, 32))
            .expect("issued by the table");
        let mut other = TextureTable::<&'static str>::new(DeviceEpoch::FIRST);
        assert!(matches!(
            other.count_also(&handle, census.track_bytes(USE, 8)),
            Err(VkSmithayError::StaleTexture { .. })
        ));
        let counted = |census: &Census| {
            let snapshot = census.snapshot();
            (snapshot.count(USE), snapshot.bytes(USE))
        };
        assert_eq!(
            counted(&census),
            (1, 32),
            "counted with its entry, the other table's refused"
        );

        let clone = handle.clone();
        drop(handle);
        table.sweep_with(drop);
        assert_eq!(counted(&census), (1, 32), "a handle lives");
        drop(clone);
        assert_eq!(counted(&census), (1, 32), "until the sweep");
        table.sweep_with(drop);
        assert_eq!(counted(&census), (0, 0));
    }

    /// Two independently opened devices both start at `DeviceEpoch::FIRST`, and each table
    /// counts its ids from the same start: neither the epoch nor the id tells the tables
    /// apart, the table's identity does (the rebuild plan's R7).
    #[test]
    fn a_handle_of_another_table_with_the_same_epoch_and_id_is_stale() {
        let census = Census::default();
        let mut first = TextureTable::new(DeviceEpoch::FIRST);
        let mut second = TextureTable::new(DeviceEpoch::FIRST);
        let of_first = insert(&mut first, &census, "first");
        let of_second = insert(&mut second, &census, "second");
        assert_eq!(of_first.handle().id, of_second.handle().id, "the same id");

        assert!(matches!(
            second.resolve(&of_first),
            Err(VkSmithayError::StaleTexture { .. })
        ));
        assert!(matches!(
            first.resolve(&of_second),
            Err(VkSmithayError::StaleTexture { .. })
        ));
        assert_eq!(second.resolve(&of_second).ok(), Some(&"second"));
    }
}
