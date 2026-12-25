// SPDX-License-Identifier: GPL-3.0-or-later
//! The glasses each window's decoration blurred on each output (m6-plan U8, 4.12's content
//! cache): an output keeps its glasses' blurs (koke-render's `Backdrops`, by `GlassId`) for
//! reuse, so a window that goes lets go of its glasses on every output at the output's next
//! frame, not only once 256 others were drawn since (the cache's bound). A closed window's
//! ghost's glasses are the ghost's own (judgment-log 145): an output lets go of them once its
//! frame no longer draws the ghost, whether its window is still there or not.
//!
//! Pure: the render path tells which glasses blurred ([`WindowGlasses::blurred`]) and which
//! ghosts each frame drew ([`WindowGlasses::ghosts_drawn`]), the app which windows there are
//! ([`WindowGlasses::follow_windows`]), and each output's frame takes what its scene is to
//! forget ([`WindowGlasses::take_gone`]).

use std::collections::{BTreeMap, BTreeSet};

use crate::elements::effect::SnapshotKey;
use crate::input::OutputId;
use crate::wm::WindowId;

/// The glasses of the windows by output, those of the ghosts each output's latest frame drew
/// (by the ghost's image's key), and those of the windows and ghosts that went, to forget.
#[derive(Debug, Default)]
pub(crate) struct WindowGlasses {
    held: BTreeMap<OutputId, BTreeMap<WindowId, BTreeSet<u64>>>,
    ghosts: BTreeMap<OutputId, Vec<(SnapshotKey, BTreeSet<u64>)>>,
    clients: BTreeMap<OutputId, BTreeSet<u64>>,
    gone: BTreeMap<OutputId, Vec<u64>>,
}

impl WindowGlasses {
    /// `output`'s frame admitted `glasses` (each window's glass ids) to blur.
    pub(crate) fn blurred(&mut self, output: OutputId, glasses: BTreeMap<WindowId, BTreeSet<u64>>) {
        if glasses.is_empty() {
            return;
        }
        let held = self.held.entry(output).or_default();
        for (window, ids) in glasses {
            held.entry(window).or_default().extend(ids);
        }
    }

    /// The windows there are now: the glasses of any other are to be forgotten, on every
    /// output that blurred them, but those of its ghosts the output still draws (they go with
    /// their ghosts: [`Self::ghosts_drawn`]).
    pub(crate) fn follow_windows(&mut self, windows: &[WindowId]) {
        let now: BTreeSet<WindowId> = windows.iter().copied().collect();
        for (output, held) in &mut self.held {
            let ghosts = self.ghosts.get(output);
            let drawn =
                |id: &u64| ghosts.is_some_and(|g| g.iter().any(|(_, ids)| ids.contains(id)));
            let gone: Vec<WindowId> = held.keys().filter(|w| !now.contains(w)).copied().collect();
            for window in gone {
                if let Some(ids) = held.remove(&window) {
                    let ids = ids.into_iter().filter(|id| !drawn(id));
                    self.gone.entry(*output).or_default().extend(ids);
                }
            }
        }
        self.held.retain(|_, held| !held.is_empty());
    }

    /// The glasses `output`'s scene is to forget, taken.
    pub(crate) fn take_gone(&mut self, output: OutputId) -> Vec<u64> {
        self.gone.remove(&output).unwrap_or_default()
    }

    /// How many glasses `output`'s scene is to forget.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn gone(&self, output: OutputId) -> usize {
        self.gone.get(&output).map_or(0, Vec::len)
    }

    /// `output`'s frame drew the closed windows' ghosts `ghosts` (each by its image's key, with
    /// the ids of the glasses the frame admitted of it, if any; judgment-log 145): the glasses
    /// of a ghost it drew before and draws no more (it ended) are to be forgotten there, and
    /// are no longer its window's.
    pub(crate) fn ghosts_drawn(&mut self, output: OutputId, ghosts: Vec<(SnapshotKey, Vec<u64>)>) {
        let before = self.ghosts.remove(&output).unwrap_or_default();
        let mut now: Vec<(SnapshotKey, BTreeSet<u64>)> = Vec::with_capacity(ghosts.len());
        for (key, ids) in ghosts {
            let held = before
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, ids)| ids.clone())
                .unwrap_or_default();
            now.push((key, held.into_iter().chain(ids).collect()));
        }
        for (key, ids) in before {
            if now.iter().any(|(k, _)| *k == key) {
                continue;
            }
            if let Some(held) = self.held.get_mut(&output) {
                for window in held.values_mut() {
                    window.retain(|id| !ids.contains(id));
                }
                held.retain(|_, ids| !ids.is_empty());
            }
            self.gone.entry(output).or_default().extend(ids);
        }
        self.held.retain(|_, held| !held.is_empty());
        if !now.is_empty() {
            self.ghosts.insert(output, now);
        }
    }

    /// `output`'s frame admitted the clients' glasses `ids` (ADR-040): those of its frame
    /// before that are not among them are to be forgotten there. A client's surface may come
    /// and go (a menu) or change its region while its window stays.
    pub(crate) fn clients_blurred(&mut self, output: OutputId, ids: BTreeSet<u64>) {
        let before = if ids.is_empty() {
            self.clients.remove(&output)
        } else {
            self.clients.insert(output, ids)
        };
        let Some(before) = before else {
            return;
        };
        let now = self.clients.get(&output);
        let gone: Vec<u64> = before
            .into_iter()
            .filter(|id| !now.is_some_and(|now| now.contains(id)))
            .collect();
        if !gone.is_empty() {
            self.gone.entry(output).or_default().extend(gone);
        }
    }

    /// `output` went (its scene with it).
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.held.remove(&output);
        self.clients.remove(&output);
        self.ghosts.remove(&output);
        self.gone.remove(&output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(i: u32) -> WindowId {
        WindowId::from_parts(i, 1)
    }

    fn ids(window: WindowId, ids: &[u64]) -> BTreeMap<WindowId, BTreeSet<u64>> {
        BTreeMap::from([(window, ids.iter().copied().collect())])
    }

    #[test]
    fn a_window_that_goes_is_forgotten_on_each_output_that_blurred_it() {
        let mut glasses = WindowGlasses::default();
        glasses.blurred(OutputId(1), ids(window(1), &[10, 11]));
        glasses.blurred(OutputId(2), ids(window(1), &[10]));
        glasses.blurred(OutputId(1), ids(window(2), &[20]));
        glasses.follow_windows(&[window(1), window(2)]);
        assert!(glasses.take_gone(OutputId(1)).is_empty(), "both are there");

        glasses.follow_windows(&[window(2)]);
        assert_eq!(glasses.take_gone(OutputId(1)), [10, 11]);
        assert_eq!(glasses.take_gone(OutputId(2)), [10]);
        assert!(glasses.take_gone(OutputId(1)).is_empty(), "taken");
        glasses.follow_windows(&[]);
        assert_eq!(glasses.take_gone(OutputId(1)), [20]);
    }

    /// Judgment-log 145 (C8-4 of the M8 review): a ghost's glasses are its own (kept under
    /// its image's key): once an output's frame no longer draws the ghost (it ended), they
    /// are forgotten there and leave its window's glasses, so that its window, when it goes,
    /// does not forget them again, and a window that closes again and again (unmapped and
    /// mapped) holds no more glasses for it. A ghost drawn whose glass its frame did not admit
    /// keeps what it holds; one on another output is that output's.
    #[test]
    fn a_ghosts_glasses_are_forgotten_once_its_output_draws_it_no_more() {
        let mut glasses = WindowGlasses::default();
        let (first, second) = (SnapshotKey(1), SnapshotKey(2));
        // The window's resting glass (10) and its two ghosts' (50, 60) on output 1, and the
        // second ghost's on output 2.
        glasses.blurred(OutputId(1), ids(window(1), &[10, 50, 60]));
        glasses.ghosts_drawn(OutputId(1), vec![(first, vec![50]), (second, vec![60])]);
        glasses.blurred(OutputId(2), ids(window(1), &[60]));
        glasses.ghosts_drawn(OutputId(2), vec![(second, vec![60])]);
        assert!(
            glasses.take_gone(OutputId(1)).is_empty(),
            "both ghosts drawn"
        );

        glasses.blurred(OutputId(1), ids(window(1), &[10, 60]));
        glasses.ghosts_drawn(OutputId(1), vec![(second, vec![60])]);
        assert_eq!(
            glasses.take_gone(OutputId(1)),
            [50],
            "the first ghost ended"
        );
        glasses.ghosts_drawn(OutputId(1), vec![(second, Vec::new())]);
        assert!(
            glasses.take_gone(OutputId(1)).is_empty(),
            "the second ghost drawn, its glass not admitted this frame"
        );
        glasses.ghosts_drawn(OutputId(1), Vec::new());
        assert_eq!(
            glasses.take_gone(OutputId(1)),
            [60],
            "the second ghost ended"
        );
        assert!(
            glasses.take_gone(OutputId(2)).is_empty(),
            "drawn on output 2 still"
        );

        glasses.follow_windows(&[]);
        assert_eq!(
            glasses.take_gone(OutputId(1)),
            [10],
            "the window's own, its ghosts' not again"
        );
        assert_eq!(glasses.take_gone(OutputId(2)), Vec::<u64>::new());
        glasses.ghosts_drawn(OutputId(2), Vec::new());
        assert_eq!(glasses.take_gone(OutputId(2)), [60]);
    }

    #[test]
    fn a_clients_glass_is_forgotten_once_a_frame_admits_it_no_more() {
        let mut glasses = WindowGlasses::default();
        glasses.clients_blurred(OutputId(1), BTreeSet::from([1, 2]));
        glasses.clients_blurred(OutputId(2), BTreeSet::from([1]));
        glasses.clients_blurred(OutputId(1), BTreeSet::from([2, 3]));
        assert_eq!(glasses.take_gone(OutputId(1)), [1]);
        assert!(glasses.take_gone(OutputId(2)).is_empty(), "drawn there");
        glasses.clients_blurred(OutputId(1), BTreeSet::new());
        assert_eq!(glasses.take_gone(OutputId(1)), [2, 3]);
        glasses.clients_blurred(OutputId(1), BTreeSet::new());
        assert!(glasses.take_gone(OutputId(1)).is_empty());
        glasses.output_gone(OutputId(2));
        glasses.clients_blurred(OutputId(2), BTreeSet::new());
        assert!(glasses.take_gone(OutputId(2)).is_empty(), "went with it");
    }

    #[test]
    fn an_output_that_goes_forgets_its_glasses_with_its_scene() {
        let mut glasses = WindowGlasses::default();
        glasses.blurred(OutputId(1), ids(window(1), &[10]));
        glasses.ghosts_drawn(OutputId(1), vec![(SnapshotKey(1), vec![10])]);
        glasses.output_gone(OutputId(1));
        glasses.follow_windows(&[]);
        glasses.ghosts_drawn(OutputId(1), Vec::new());
        assert!(glasses.take_gone(OutputId(1)).is_empty());
    }
}
