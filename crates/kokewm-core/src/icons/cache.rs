// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::VecDeque;
use std::sync::Arc;

use super::IconBitmap;

pub(super) struct Cache<K> {
    entries: VecDeque<(K, Option<Arc<IconBitmap>>)>,
    bytes: usize,
    max_bytes: usize,
    max_entries: usize,
}

impl<K: Eq> Cache<K> {
    pub(super) fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            max_bytes,
            max_entries,
        }
    }

    pub(super) fn get_or_load(
        &mut self,
        key: K,
        load: impl FnOnce(&K) -> Option<IconBitmap>,
    ) -> Option<Arc<IconBitmap>> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|(stored_key, _)| *stored_key == key)
        {
            let entry = self.entries.remove(index).expect("the cached key exists");
            let bitmap = entry.1.clone();
            self.entries.push_back(entry);
            return bitmap;
        }
        let bitmap = load(&key).map(Arc::new);
        let size = bytes(&bitmap);
        if self.max_entries == 0 || size > self.max_bytes {
            return bitmap;
        }
        while self.entries.len() == self.max_entries || size > self.max_bytes - self.bytes {
            let (_, removed) = self
                .entries
                .pop_front()
                .expect("the cache is over its limit");
            self.bytes -= bytes(&removed);
        }
        self.bytes += size;
        self.entries.push_back((key, bitmap.clone()));
        bitmap
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
}

fn bytes(bitmap: &Option<Arc<IconBitmap>>) -> usize {
    bitmap.as_ref().map_or(0, |bitmap| bitmap.rgba.len())
}
