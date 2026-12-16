// SPDX-License-Identifier: GPL-3.0-or-later
//! koke-ui's text measure over the text worker's shapes (ADR-031 decisions 3 and 5, J-3768:
//! the app's wrapper, so that koke-text needs no edge to koke-ui), and the one map of the UI
//! tree's text style onto koke-text's.
//!
//! A layout measures each run's natural width from the shapes taken so far
//! (`koke_text::TextWorker::measure`); a run measured without its own shape (an estimate) is
//! listed, so that its shape is asked for and the layout is made again once it comes
//! ([`LayoutMeasure::into_inexact`]; m6-plan 3 の 26).
//!
//! The layout worker measures from a copy of the main loop's learned measures (m7-plan
//! C16-3): [`MeasureFeed`] turns what each poll learned into a [`MeasureNote`] numbered by
//! the main loop's learnings (`LearnedMeasures::learnings`), and a [`MeasureCopy`] started
//! from the main loop's measures (at any time) applies the notes after its start, in their
//! order. A copy that applied every note up to the main loop's [`MeasureEpoch`] measures every
//! run, and lists every estimated run, as the main loop does at that epoch; a poll whose
//! learning never became a note is a hole the copy refuses at the next note ([`MissedNote`]).

use std::cell::RefCell;

use koke_text::{LearnedMeasures, Measure, MeasureDiff, TextRequest, TextStyle, TextWorker};
use koke_ui::{TextMeasure, TextRun, TextSize};

/// Where a run's measure comes from: the shapes the worker answered.
pub(crate) trait ShapeMeasures {
    /// `text` in `style` within `room` logical px (infinite: its natural width).
    fn measure(&self, text: &str, style: &TextStyle, room: f32) -> Measure;
}

impl ShapeMeasures for TextWorker {
    fn measure(&self, text: &str, style: &TextStyle, room: f32) -> Measure {
        TextWorker::measure(self, text, style, room)
    }
}

/// A [`TextMeasure`] of one layout: the natural widths of `shapes`, with the runs it had to
/// estimate.
pub(crate) struct LayoutMeasure<'a, M: ?Sized> {
    shapes: &'a M,
    inexact: RefCell<Vec<TextRequest>>,
}

impl<'a, M: ShapeMeasures + ?Sized> LayoutMeasure<'a, M> {
    /// A measure of one layout from `shapes`.
    pub(crate) fn new(shapes: &'a M) -> Self {
        Self {
            shapes,
            inexact: RefCell::new(Vec::new()),
        }
    }

    /// The shapes to ask the worker for (natural widths, no raster): the runs measured by an
    /// estimate, each once. Empty: the layout's measures are exact.
    pub(crate) fn into_inexact(self) -> Vec<TextRequest> {
        self.inexact.into_inner()
    }
}

impl<M: ShapeMeasures + ?Sized> TextMeasure for LayoutMeasure<'_, M> {
    fn measure(&self, run: &TextRun<'_>) -> TextSize {
        let style = run_style(
            run.family,
            run.size,
            run.weight,
            koke_ui::Overflow::Ellipsis,
        );
        let measure = self.shapes.measure(run.text, &style, f32::INFINITY);
        if !measure.exact {
            let mut inexact = self.inexact.borrow_mut();
            if !inexact
                .iter()
                .any(|r| r.text == run.text && r.style == style)
            {
                inexact.push(TextRequest {
                    text: run.text.to_owned(),
                    style,
                    max_width: f32::INFINITY,
                    raster: None,
                });
            }
        }
        TextSize {
            width: measure.width,
            height: measure.height,
            baseline: measure.baseline,
        }
    }
}

/// The text style of a UI run: its family (the generic ones by name), size, weight
/// (clamped to 100..=900) and overflow, as koke-text sets it. A layout measures with the
/// default overflow, `…` (a run's natural width does not depend on it).
pub(crate) fn run_style(
    family: &koke_ui::FontFamily,
    size: f32,
    weight: u32,
    overflow: koke_ui::Overflow,
) -> TextStyle {
    let family = match family {
        koke_ui::FontFamily::Generic(koke_ui::GenericFamily::SansSerif) => {
            koke_text::FontFamily::SansSerif
        }
        koke_ui::FontFamily::Generic(koke_ui::GenericFamily::Serif) => koke_text::FontFamily::Serif,
        koke_ui::FontFamily::Generic(koke_ui::GenericFamily::Monospace) => {
            koke_text::FontFamily::Monospace
        }
        koke_ui::FontFamily::Name(name) => koke_text::FontFamily::Named(name.clone()),
    };
    let overflow = match overflow {
        koke_ui::Overflow::Clip => koke_text::Overflow::Clip,
        koke_ui::Overflow::Ellipsis => koke_text::Overflow::Ellipsis,
    };
    let weight = u16::try_from(weight.clamp(100, 900)).expect("clamped to 900");
    TextStyle::new(family, size, weight, overflow)
}

/// How many learnings the main loop's measures hold (`LearnedMeasures::learnings`: the polls
/// that changed them): a copy at the same epoch measures as they do.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct MeasureEpoch(u64);

#[cfg(test)]
impl MeasureEpoch {
    /// The epoch of `learnings` learnings.
    pub(crate) fn of(learnings: u64) -> Self {
        Self(learnings)
    }
}

/// What one poll learned, numbered in the order of the polls.
#[derive(Clone, Debug)]
pub(crate) struct MeasureNote {
    learned: MeasureDiff,
}

impl MeasureNote {
    /// The epoch its copy is at once it is applied.
    pub(crate) fn epoch(&self) -> MeasureEpoch {
        MeasureEpoch(self.learned.after())
    }

    /// The epoch a copy must be at to apply it.
    fn from(&self) -> MeasureEpoch {
        MeasureEpoch(self.learned.before())
    }
}

/// The main loop's side: turns what its polls learned into notes, for the copies elsewhere.
#[derive(Debug, Default)]
pub(crate) struct MeasureFeed {
    epoch: MeasureEpoch,
}

impl MeasureFeed {
    /// A copy of `measures` (the main loop's, at any time: a note it holds already is passed
    /// over), at their epoch.
    pub(crate) fn start(&self, measures: &LearnedMeasures) -> MeasureCopy {
        MeasureCopy {
            measures: measures.clone(),
            epoch: MeasureEpoch(measures.learnings()),
        }
    }

    /// The note of `learned` (what a poll learned: `TextWorker::last_learned`, after every
    /// poll); none when the poll changed nothing.
    pub(crate) fn note(&mut self, learned: &MeasureDiff) -> Option<MeasureNote> {
        if learned.after() == learned.before() {
            return None;
        }
        self.epoch = self.epoch.max(MeasureEpoch(learned.after()));
        Some(MeasureNote {
            learned: learned.clone(),
        })
    }

    /// The main loop's epoch: the last note's.
    #[cfg(test)]
    pub(crate) fn epoch(&self) -> MeasureEpoch {
        self.epoch
    }
}

/// A note came past one the copy has not applied.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a measure note of epoch {} after epoch {}: one between is missing", got.0, applied.0)]
pub(crate) struct MissedNote {
    /// The copy's epoch.
    pub(crate) applied: MeasureEpoch,
    /// The note's.
    pub(crate) got: MeasureEpoch,
}

/// A copy of the main loop's learned measures, held where they are not (the layout worker).
#[derive(Clone, Debug)]
pub(crate) struct MeasureCopy {
    measures: LearnedMeasures,
    epoch: MeasureEpoch,
}

impl MeasureCopy {
    /// Applies `note`, the next after its epoch; a note it holds already (one from before its
    /// start) is passed over.
    pub(crate) fn apply(&mut self, note: MeasureNote) -> Result<(), MissedNote> {
        if note.epoch() <= self.epoch {
            return Ok(());
        }
        if note.from() != self.epoch {
            return Err(MissedNote {
                applied: self.epoch,
                got: note.epoch(),
            });
        }
        self.measures.apply(&note.learned);
        self.epoch = note.epoch();
        Ok(())
    }

    /// The epoch of the main loop's measures it measures as.
    pub(crate) fn epoch(&self) -> MeasureEpoch {
        self.epoch
    }
}

/// What the layout worker is sent of the main loop's measures (m7-plan C16-4), in order.
#[derive(Clone, Debug)]
pub(crate) enum CopyNote {
    /// What a poll learned.
    Learned(MeasureNote),
    /// A copy started anew from the main loop's measures, in place of one that missed a note.
    Restart(MeasureCopy),
}

/// The layout worker's measures: its copy, and the note it missed since it started, if it
/// did (it then measures as the main loop did before that note, until it is restarted).
#[derive(Debug)]
pub(crate) struct WorkerMeasures {
    copy: MeasureCopy,
    restarts: u32,
    missed: Option<MissedNote>,
}

impl WorkerMeasures {
    /// The measures of `copy`, never restarted.
    pub(crate) fn new(copy: MeasureCopy) -> Self {
        Self {
            copy,
            restarts: 0,
            missed: None,
        }
    }

    /// Takes `note` in: a learning is applied unless a note was missed already (the ones after
    /// it would be refused too); a restart replaces the copy and forgets the miss.
    pub(crate) fn take(&mut self, note: CopyNote) {
        match note {
            CopyNote::Learned(note) if self.missed.is_none() => {
                if let Err(missed) = self.copy.apply(note) {
                    self.missed = Some(missed);
                }
            }
            CopyNote::Learned(_) => {}
            CopyNote::Restart(copy) => {
                self.copy = copy;
                self.restarts += 1;
                self.missed = None;
            }
        }
    }

    /// The copy it measures from.
    pub(crate) fn copy(&self) -> &MeasureCopy {
        &self.copy
    }

    /// The note it missed, if it did since its last restart; with the restarts it took
    /// before (so that the main loop restarts it once for each miss).
    pub(crate) fn missed(&self) -> Option<(MissedNote, u32)> {
        self.missed.map(|m| (m, self.restarts))
    }
}

impl ShapeMeasures for MeasureCopy {
    fn measure(&self, text: &str, style: &TextStyle, room: f32) -> Measure {
        self.measures.measure(text, style, room)
    }
}

#[cfg(test)]
mod tests;
