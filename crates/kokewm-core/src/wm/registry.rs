// SPDX-License-Identifier: GPL-3.0-or-later
//! The window registry: the single owner of per-window records, addressed by generational ids.

/// Identifies one window in a [`WindowRegistry`].
///
/// An id stays unique for the registry's lifetime: once its window is removed,
/// the id never resolves again, even after the slot is reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId {
    index: u32,
    generation: u32,
}

impl WindowId {
    /// The id made of `index` and `generation`, as [`parts`](Self::parts) gives them (an id
    /// from outside, which may name no window).
    pub(crate) fn from_parts(index: u32, generation: u32) -> Self {
        Self { index, generation }
    }

    /// The slot and generation of the id.
    pub(crate) fn parts(self) -> (u32, u32) {
        (self.index, self.generation)
    }
}

impl std::fmt::Display for WindowId {
    /// The slot and generation (`3.1`): how kokewm's log names a window, never by its title
    /// or app id.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.index, self.generation)
    }
}

struct Slot<P> {
    generation: u32,
    payload: Option<P>,
}

/// Owns one payload per window and hands out [`WindowId`]s for them.
///
/// Removing a window drops the registry's payload, so the registry is the only
/// place a window's record has to be released from.
pub struct WindowRegistry<P> {
    slots: Vec<Slot<P>>,
    free: Vec<u32>,
    len: usize,
    /// The highest slot index this registry may use.
    last_index: u32,
}

impl<P> Default for WindowRegistry<P> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
            last_index: u32::MAX,
        }
    }
}

impl<P> WindowRegistry<P> {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a window and returns its new id.
    ///
    /// # Panics
    ///
    /// If all `u32::MAX + 1` slots are live or retired, which takes about 2^64 insertions.
    pub fn insert(&mut self, payload: P) -> WindowId {
        let index = match self.free.pop() {
            Some(index) => index,
            None => {
                let index = u32::try_from(self.slots.len())
                    .ok()
                    .filter(|&index| index <= self.last_index)
                    .expect("window registry slots exhausted");
                self.slots.push(Slot {
                    generation: 0,
                    payload: None,
                });
                index
            }
        };
        let slot = &mut self.slots[index as usize];
        slot.payload = Some(payload);
        self.len += 1;
        WindowId {
            index,
            generation: slot.generation,
        }
    }

    /// Removes the window `id` and returns its payload, or `None` if `id` is stale.
    pub fn remove(&mut self, id: WindowId) -> Option<P> {
        let slot = self.live_slot_mut(id)?;
        let payload = slot.payload.take();
        // A slot at the last generation is retired: reusing it would repeat an id.
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(id.index);
        }
        self.len -= 1;
        payload
    }

    /// The payload of window `id`, or `None` if `id` is stale.
    pub fn get(&self, id: WindowId) -> Option<&P> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.payload.as_ref()
    }

    /// The payload of window `id` for mutation, or `None` if `id` is stale.
    pub fn get_mut(&mut self, id: WindowId) -> Option<&mut P> {
        self.live_slot_mut(id)?.payload.as_mut()
    }

    /// The live windows in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (WindowId, &P)> + '_ {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            let payload = slot.payload.as_ref()?;
            let id = WindowId {
                index: index as u32,
                generation: slot.generation,
            };
            Some((id, payload))
        })
    }

    /// Number of live windows.
    pub fn len(&self) -> usize {
        self.len
    }

    /// True if no window is live.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn live_slot_mut(&mut self, id: WindowId) -> Option<&mut Slot<P>> {
        let slot = self.slots.get_mut(id.index as usize)?;
        (slot.generation == id.generation && slot.payload.is_some()).then_some(slot)
    }
}

#[cfg(test)]
mod tests;
