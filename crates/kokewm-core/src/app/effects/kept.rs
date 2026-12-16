// SPDX-License-Identifier: GPL-3.0-or-later
//! The blurs each output keeps of its glasses that went stale (judgment-log 134; m6-plan 4.11):
//! a glass past the output's blur area draws the blur the output kept of it, and a change below
//! it makes that blur stale (koke-render marks it: `Backdrops::stale_glasses`). [`KeptGlasses`]
//! follows those marks after each of the output's frame attempts, and tells the output's next
//! frame each stale glass's wait and the look of each glass its latest frame made
//! (`AeroFrame::with_kept`): due once it waited [`REFRESH_AFTER_FRAMES`] attempts (the frame
//! then lets it blur again ahead of the glasses in front of it, but the frontmost window's and
//! the moving ones made mapped: judgment-log 136), expired once it has been stale for
//! [`KEPT_FOR`] (past the area it then draws nothing until it blurs again), and eligible while
//! no refresh of it was tried since its last mark. A stale glass whose own look changed (moved,
//! resized, cut again, its filter animated: it has no kept blur of its new look) waits again
//! from that attempt, so that one that keeps changing shows its tints steadily and blurs again
//! once it settles (J-10097). A glass that blurs again moves on to its next refresh generation,
//! which its commit carries; the generations of the glasses the output's latest frame made are
//! kept here. The scene keeps the stale marks of those glasses and of the ones it keeps a blur
//! of, no others ([`KeptGlasses::in_latest_frame`]; judgment-log 145): a glass made again with
//! no kept blur, after a frame that did not make it, waits anew.
//!
//! The output asks for its next frame while one of its glasses that the scene draws is stale,
//! eligible and admissible (the frame can let it blur after the frontmost window's glasses),
//! as a window in motion does (`State::output_animating`: after an attempt that showed nothing
//! new, at the output's next refresh; J-10094): a static desktop goes idle once each such
//! glass blurred again, or once none can (judgment-log 134, J-10034, J-10050, J-10051).

use std::collections::BTreeMap;
use std::time::Duration;

use koke_time::MonoTime;

use crate::elements::ui::aero::{KeptReport, KeptView, MadeGlass, Wait};
use crate::input::OutputId;

/// K: how many of its output's frame attempts a stale glass waits before a frame lets it blur
/// again ahead of the others (judgment-log 134, J-10032, J-10047). A glass first seen stale
/// after attempt n (whose frame marked it) waits attempts n + 1 to n + K, and is due from
/// attempt n + K + 1 on (J-10047 as judgment-log 145 amended it).
pub(crate) const REFRESH_AFTER_FRAMES: u64 = 3;

/// How long a glass draws the blur its output kept of it once that blur went stale: past it,
/// until the glass blurs again, its tints alone (judgment-log 134, J-10033).
pub(crate) const KEPT_FOR: Duration = Duration::from_millis(250);

/// Each output's stale glasses and its glasses' refresh generations (see the module
/// documentation).
#[derive(Debug, Default)]
pub(crate) struct KeptGlasses {
    outputs: BTreeMap<OutputId, OutputKept>,
}

/// One output's.
#[derive(Debug, Default)]
struct OutputKept {
    /// Its frame attempts so far (drawn, skipped or failed).
    attempts: u64,
    /// Its stale pieces, by glass id.
    stale: BTreeMap<u64, StalePiece>,
    /// The refresh generations of the glasses its latest frame made, by their first piece's
    /// id (none at generation 0).
    generations: BTreeMap<u64, u64>,
    /// The glasses its latest frame made.
    made: Vec<MadeGlass>,
    /// The pieces of the glasses its latest frame made whose look changed since the frame
    /// before: those stale wait again from this attempt.
    changed: Vec<u64>,
    /// Whether its latest attempt left a glass that can blur again waiting
    /// ([`KeptGlasses::frame_done`]).
    wants_frame: bool,
}

/// A stale piece of a glass.
#[derive(Copy, Clone, Debug)]
struct StalePiece {
    /// The attempt it was first seen stale at, and when (or its glass's look last changed at,
    /// since).
    since_attempt: u64,
    since: MonoTime,
    /// How often it was marked stale since it was last blurred (koke-render's count).
    marks: u64,
    /// Its count when a refresh of it was last tried, if one was.
    marks_at_refresh: Option<u64>,
}

impl StalePiece {
    /// Whether no refresh of it was tried since it was last marked.
    fn eligible(&self) -> bool {
        self.marks_at_refresh.is_none_or(|at| self.marks > at)
    }
}

impl KeptGlasses {
    /// What `output`'s frame that begins at `now` knows of its kept blurs: each stale piece's
    /// wait, and the generation and the look of each glass its latest frame made.
    pub(crate) fn view(&self, output: OutputId, now: MonoTime) -> KeptView {
        let Some(kept) = self.outputs.get(&output) else {
            return KeptView::default();
        };
        KeptView::new(
            kept.stale.iter().map(|(&id, piece)| {
                (
                    id,
                    Wait {
                        since: piece.since_attempt,
                        due: kept.attempts
                            >= piece.since_attempt.saturating_add(REFRESH_AFTER_FRAMES),
                        expired: now.saturating_duration_since(piece.since) >= KEPT_FOR,
                        eligible: piece.eligible(),
                    },
                )
            }),
            kept.generations.iter().map(|(&key, &g)| (key, g)),
        )
        .with_looks(kept.made.iter().map(|glass| (glass.key, glass.look)))
    }

    /// `output`'s frame made and admitted the glasses of `report`: their generations are kept
    /// (those of the glasses it did not make are forgotten: such a glass comes back as a new
    /// element, which Smithay asks to capture anyway), of each that blurs again the marks are
    /// noted, so that a refresh that does not take asks nothing until a new mark, and the
    /// pieces of each whose look changed since the frame before wait again from this attempt.
    pub(crate) fn made(&mut self, output: OutputId, report: KeptReport) {
        let kept = self.outputs.entry(output).or_default();
        kept.changed = report
            .glasses
            .iter()
            .filter(|glass| {
                kept.made
                    .iter()
                    .any(|before| before.key == glass.key && before.look != glass.look)
            })
            .flat_map(|glass| glass.ids.iter().copied())
            .collect();
        kept.generations = report
            .glasses
            .iter()
            .filter(|g| g.generation > 0)
            .map(|g| (g.key, g.generation))
            .collect();
        for glass in report.glasses.iter().filter(|g| g.refreshed) {
            for id in &glass.ids {
                if let Some(piece) = kept.stale.get_mut(id) {
                    piece.marks_at_refresh = Some(piece.marks);
                }
            }
        }
        kept.made = report.glasses;
    }

    /// After `output`'s frame attempt at `now` (drawn, skipped or failed), its scene's stale
    /// pieces are `stale` (glass id, marks: koke-render's `Backdrops::stale_glasses`): whether
    /// the output must draw again, for a glass its latest frame made that the scene draws and
    /// that is stale, eligible and admissible (kept for [`Self::wants_frame`]).
    pub(crate) fn frame_done(
        &mut self,
        output: OutputId,
        stale: impl IntoIterator<Item = (u64, u64)>,
        now: MonoTime,
    ) -> bool {
        let kept = self.outputs.entry(output).or_default();
        kept.attempts += 1;
        let seen: BTreeMap<u64, u64> = stale.into_iter().collect();
        kept.stale.retain(|id, _| seen.contains_key(id));
        for (id, marks) in seen {
            let attempts = kept.attempts;
            kept.stale
                .entry(id)
                .and_modify(|piece| piece.marks = marks)
                .or_insert(StalePiece {
                    since_attempt: attempts,
                    since: now,
                    marks,
                    marks_at_refresh: None,
                });
        }
        for id in std::mem::take(&mut kept.changed) {
            if let Some(piece) = kept.stale.get_mut(&id) {
                piece.since_attempt = kept.attempts;
                piece.since = now;
            }
        }
        kept.wants_frame = kept.made.iter().any(|glass| {
            glass.drawn
                && glass.admissible
                && glass
                    .ids
                    .iter()
                    .any(|id| kept.stale.get(id).is_some_and(StalePiece::eligible))
        });
        kept.wants_frame
    }

    /// Whether `output`'s latest frame made (and admitted) a glass of which `id` is a piece:
    /// the scene keeps the stale marks of those alone, and of the glasses whose blur it keeps
    /// (koke-render's `Backdrops::retain_stale`; judgment-log 145).
    pub(crate) fn in_latest_frame(&self, output: OutputId, id: u64) -> bool {
        self.outputs
            .get(&output)
            .is_some_and(|kept| kept.made.iter().any(|glass| glass.ids.contains(&id)))
    }

    /// Whether `output`'s latest attempt left a glass of its scene that can blur again
    /// waiting ([`Self::frame_done`]): the output asks for its next frame, as a window in
    /// motion does.
    pub(crate) fn wants_frame(&self, output: OutputId) -> bool {
        self.outputs
            .get(&output)
            .is_some_and(|kept| kept.wants_frame)
    }

    /// `output` went.
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.outputs.remove(&output);
    }

    /// How many stale pieces `output`'s kept blurs follow.
    #[cfg(test)]
    pub(crate) fn stale_pieces(&self, output: OutputId) -> usize {
        self.outputs.get(&output).map_or(0, |kept| kept.stale.len())
    }
}

#[cfg(test)]
mod tests;
