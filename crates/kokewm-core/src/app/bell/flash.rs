// SPDX-License-Identifier: GPL-3.0-or-later
//! The flashes the outputs show for rings of the bell: when each starts, how opaque it is, and
//! which output still has to draw one's end. A flash is whole, then fades, and one marks a
//! window (or an output) at a time.

use std::collections::BTreeMap;
use std::time::Duration;

use koke_time::MonoTime;
use smithay::backend::renderer::element::Id;

use crate::input::OutputId;
use crate::wm::WindowId;

/// How long a flash is whole before it fades.
const WHOLE: Duration = Duration::from_millis(150);

/// How long a flash lasts: under [`super::RING_SPACING`], so that each has an end.
pub(super) const LASTS: Duration = Duration::from_millis(400);

/// What a flash marks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Marked {
    /// A window's frame.
    Window(WindowId),
    /// An output's edge.
    Output(OutputId),
}

/// One flash.
#[derive(Clone, Debug)]
pub(super) struct Flash {
    pub(super) marked: Marked,
    /// Its element's identity.
    pub(super) id: Id,
    began: MonoTime,
}

impl Flash {
    /// How opaque it is at `t` (0 once it ended): whole for a frame whose target is before it
    /// began.
    pub(super) fn opacity(&self, t: MonoTime) -> f32 {
        let gone = t.saturating_duration_since(self.began);
        let left = LASTS.saturating_sub(gone);
        (left.as_secs_f32() / (LASTS - WHOLE).as_secs_f32()).min(1.0)
    }
}

/// Whether a flash that began at `began` goes on at `t`.
fn goes_on(began: MonoTime, t: MonoTime) -> bool {
    t.saturating_duration_since(began) < LASTS
}

#[derive(Debug, Default)]
pub(super) struct Flashes {
    going: Vec<Flash>,
    /// When the last to begin of the flashes each output's latest scene drew did.
    drawn: BTreeMap<OutputId, MonoTime>,
}

impl Flashes {
    /// Flashes `marked` from `now`. False if one of it began less than [`super::RING_SPACING`]
    /// ago, whoever rang.
    pub(super) fn start(&mut self, marked: Marked, now: MonoTime) -> bool {
        self.going
            .retain(|flash| now.saturating_duration_since(flash.began) < super::RING_SPACING);
        if self.going.iter().any(|flash| flash.marked == marked) {
            return false;
        }
        self.going.push(Flash {
            marked,
            id: Id::new(),
            began: now,
        });
        true
    }

    /// Output `id`'s scene for `t` begins: the flashes that go on then, the newest first.
    pub(super) fn begin(&mut self, id: OutputId, t: MonoTime) -> Vec<Flash> {
        self.drawn.remove(&id);
        self.going
            .iter()
            .rev()
            .filter(|flash| goes_on(flash.began, t))
            .cloned()
            .collect()
    }

    /// Output `id`'s scene draws `flash`.
    pub(super) fn drew(&mut self, id: OutputId, flash: &Flash) {
        let began = self.drawn.entry(id).or_insert(flash.began);
        *began = (*began).max(flash.began);
    }

    /// Whether output `id`'s latest scene, drawn for `t`, has a flash whose fade or end is
    /// still to draw.
    pub(super) fn needs_frame(&self, id: OutputId, t: MonoTime) -> bool {
        (self.drawn.get(&id)).is_some_and(|&began| goes_on(began, t))
    }

    /// Whether no flash goes on at `t`.
    #[cfg(test)]
    pub(super) fn is_idle(&self, t: MonoTime) -> bool {
        !self.going.iter().any(|flash| goes_on(flash.began, t))
    }

    /// Output `id` went.
    pub(super) fn output_gone(&mut self, id: OutputId) {
        self.drawn.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: OutputId = OutputId(1);
    const RIGHT: OutputId = OutputId(2);

    fn ms(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    #[test]
    fn a_flash_is_whole_then_fades_then_ends() {
        let mut flashes = Flashes::default();
        assert!(flashes.start(Marked::Output(LEFT), ms(1000)));
        let opacity = |t: u64| flashes.going[0].opacity(ms(t));
        assert_eq!([990, 1000, 1150].map(opacity), [1.0; 3]);
        assert!((opacity(1275) - 0.5).abs() < 0.001, "half way of the fade");
        assert_eq!([1400, 9000].map(opacity), [0.0; 2]);
        assert_eq!(flashes.begin(LEFT, ms(1399)).len(), 1);
        assert!(flashes.begin(LEFT, ms(1400)).is_empty());
        assert!(LASTS < super::super::RING_SPACING);
    }

    /// A window that rings on does not flicker faster; another's flash is its own.
    #[test]
    fn one_flash_marks_a_window_at_a_time() {
        let window = |n| Marked::Window(WindowId::from_parts(n, 0));
        let mut flashes = Flashes::default();
        assert!(flashes.start(window(1), ms(0)));
        assert!(!flashes.start(window(1), ms(399)));
        assert!(flashes.start(window(2), ms(399)));
        let marked = |flashes: Vec<Flash>| flashes.iter().map(|f| f.marked).collect::<Vec<_>>();
        assert_eq!(marked(flashes.begin(LEFT, ms(399))), [window(2), window(1)]);
        assert_eq!(
            marked(flashes.begin(LEFT, ms(400))),
            [window(2)],
            "it ended"
        );
        assert!(!flashes.start(window(1), ms(499)), "too soon after it");
        assert!(flashes.start(window(1), ms(500)));
        assert_eq!(flashes.going.len(), 2, "the first is forgotten");
    }

    /// An output draws on while a scene of its had a flash that did not end, its end too, and
    /// nothing for a flash it did not draw.
    #[test]
    fn an_output_draws_until_its_scene_has_no_flash() {
        let mut flashes = Flashes::default();
        flashes.start(Marked::Output(LEFT), ms(0));
        let flash = flashes.begin(LEFT, ms(10)).remove(0);
        assert!(!flashes.needs_frame(LEFT, ms(10)), "not drawn yet");
        flashes.drew(LEFT, &flash);
        assert!(flashes.needs_frame(LEFT, ms(10)) && !flashes.needs_frame(RIGHT, ms(10)));

        let last = flashes.begin(LEFT, ms(399)).remove(0);
        flashes.drew(LEFT, &last);
        assert!(flashes.needs_frame(LEFT, ms(399)), "its end is to draw");
        assert!(flashes.begin(LEFT, ms(410)).is_empty());
        assert!(!flashes.needs_frame(LEFT, ms(410)));

        flashes.drew(LEFT, &last);
        flashes.output_gone(LEFT);
        assert!(!flashes.needs_frame(LEFT, ms(0)));
    }
}
