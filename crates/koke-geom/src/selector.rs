// SPDX-License-Identifier: GPL-3.0-or-later
use crate::rect::Rect;
use crate::space::GlobalLogical;

/// How much more of a surface another output must hold before the surface switches to it.
const SWITCH_RATIO: f64 = 1.5;

/// Chooses the output whose scale a surface uses, keyed by `K`: the output it overlaps most
/// at first, then another output only once that one holds more than 1.5 times the area
/// the current one holds, so a surface straddling an edge (or dragged back and forth across
/// it) does not flip between scales.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaleSelector<K> {
    current: Option<K>,
}

impl<K: Copy + Ord> Default for ScaleSelector<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Copy + Ord> ScaleSelector<K> {
    /// A selector that has chosen no output yet.
    pub fn new() -> Self {
        Self { current: None }
    }

    /// The output chosen last, if any.
    pub fn current(&self) -> Option<K> {
        self.current
    }

    /// Chooses again for a surface at `surface` among `outputs`, and returns the choice.
    ///
    /// A surface without a choice takes the output it overlaps most (the smaller key of
    /// equal ones), and one with a choice switches to the output it overlaps most once that
    /// holds more than 1.5 times the area of the current one. An output missing from
    /// `outputs` overlaps nothing. A surface that overlaps no output keeps its choice if that
    /// output is still listed, and has none otherwise.
    pub fn update(
        &mut self,
        surface: Rect<f64, GlobalLogical>,
        outputs: impl IntoIterator<Item = (K, Rect<i32, GlobalLogical>)>,
    ) -> Option<K> {
        let mut best: Option<(K, f64)> = None;
        let mut current_area = None;
        for (key, output) in outputs {
            let area = surface
                .intersection(&output.to_f64())
                .map_or(0.0, |shared| shared.width() * shared.height());
            if Some(key) == self.current {
                current_area = Some(area);
            }
            if best.is_none_or(|(best_key, best_area)| {
                area > best_area || (area == best_area && key < best_key)
            }) {
                best = Some((key, area));
            }
        }
        match best {
            Some((key, area)) if area > 0.0 => {
                if area > SWITCH_RATIO * current_area.unwrap_or(0.0) {
                    self.current = Some(key);
                }
            }
            _ if current_area.is_none() => self.current = None,
            _ => {}
        }
        self.current
    }
}
