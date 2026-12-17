// SPDX-License-Identifier: GPL-3.0-or-later
//! The toplevels the image-copy sessions and the screen casts capture, each at the scales its
//! captures were fixed at, counted as the captures come and go (G1c-rt-a-1): whether a window
//! is captured is a lookup, not a walk of every session and cast at each commit, and the
//! shares of windows' frames are walked once each (a toplevel at a scale), not once a capture.
//!
//! A capture counts while its [`CaptureMark`] lives (in an image-copy session kokeWM holds, in
//! a cast), whichever way the capture ends. The cursor's sessions do not count: they show the
//! cursor, not the window.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use koke_geom::Scale120;

use super::SourceKey;
use crate::wm::export::ExportId;

/// How many captures of each toplevel live, by the scale each was fixed at (`None`: its
/// window's output's, as it is now).
type Counts = BTreeMap<ExportId, BTreeMap<Option<Scale120>, usize>>;

/// The toplevels captured now, with the scales they are captured at.
#[derive(Clone, Debug, Default)]
pub(super) struct CapturedToplevels(Rc<RefCell<Counts>>);

/// One capture of a toplevel, counted while it lives.
#[derive(Debug)]
pub(crate) struct CaptureMark {
    of: CapturedToplevels,
    id: ExportId,
    scale: Option<Scale120>,
}

impl CapturedToplevels {
    /// Counts a capture of `key` at `scale` while the mark lives; none for an output's.
    pub(super) fn mark(&self, key: SourceKey, scale: Option<Scale120>) -> Option<CaptureMark> {
        let SourceKey::Toplevel(id) = key else {
            return None;
        };
        let mut counts = self.0.borrow_mut();
        *counts.entry(id).or_default().entry(scale).or_default() += 1;
        Some(CaptureMark {
            of: self.clone(),
            id,
            scale,
        })
    }

    /// Whether no toplevel is currently captured.
    pub(super) fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    /// Whether a capture of toplevel `id` lives.
    pub(super) fn captures(&self, id: ExportId) -> bool {
        self.0.borrow().contains_key(&id)
    }

    /// Each toplevel captured at each scale its captures were fixed at, once, in order.
    pub(super) fn shares(&self) -> Vec<(ExportId, Option<Scale120>)> {
        let counts = self.0.borrow();
        (counts.iter())
            .flat_map(|(&id, scales)| scales.keys().map(move |&scale| (id, scale)))
            .collect()
    }
}

impl Drop for CaptureMark {
    fn drop(&mut self) {
        let mut counts = self.of.0.borrow_mut();
        let Some(scales) = counts.get_mut(&self.id) else {
            return;
        };
        if let Some(count) = scales.get_mut(&self.scale) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                scales.remove(&self.scale);
            }
        }
        if scales.is_empty() {
            counts.remove(&self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::Scale120;

    use super::CapturedToplevels;
    use crate::app::capture::SourceKey;
    use crate::input::OutputId;
    use crate::wm::export::ExportId;

    fn toplevel(id: u64) -> SourceKey {
        SourceKey::Toplevel(ExportId::for_tests(id))
    }

    /// L0 (G1c-rt-a-1): a toplevel is captured while one of its marks lives, at each scale
    /// once whatever the marks there; an output's capture is not counted.
    #[test]
    fn a_toplevel_is_captured_while_a_mark_of_it_lives() {
        let captured = CapturedToplevels::default();
        let half = Some(Scale120::from_wire(180).expect("a scale"));
        let marks: Vec<_> = (0..3)
            .map(|_| captured.mark(toplevel(1), half))
            .chain([
                captured.mark(toplevel(1), None),
                captured.mark(toplevel(2), None),
            ])
            .collect();
        assert!(
            captured
                .mark(SourceKey::Output(OutputId(1)), None)
                .is_none()
        );
        let id = ExportId::for_tests;
        assert_eq!(
            captured.shares(),
            [(id(1), None), (id(1), half), (id(2), None)]
        );
        let mut marks = marks.into_iter();
        let first: Vec<_> = marks.by_ref().take(3).collect();
        drop(first);
        assert_eq!(captured.shares(), [(id(1), None), (id(2), None)]);
        assert!(captured.captures(id(1)));
        drop(marks);
        assert!(!captured.captures(id(1)) && !captured.captures(id(2)));
        assert_eq!(captured.shares(), []);
    }
}
