// SPDX-License-Identifier: GPL-3.0-or-later
//! One lane's decoration built at rest from its inputs (m7-plan C16-4, C16-5): the selection (a
//! kept one when it is of the inputs: `app::ui::windows::kept`), the layout, the scene at rest,
//! the hit table and every present node's look at rest (`koke_ui::build_from`), what its tree
//! declares of motion (the shown revision's when it is of the same tree), on the layout worker
//! for a tree too large for the loop, in the loop for another. The main loop installs what was
//! built as a revision (`UiEntity::install`), which takes its id there.
//!
//! | On the layout worker | |
//! |---|---|
//! | its key ([`EntityKey`](super::EntityKey)) | a window's lane in one mapping |
//! | what it keeps of a key | the lane's selections ([`KeptSelections`]): let go by a release (the window draws no tree, the budget refused it), forgotten by a cancel (the window's end) |
//! | what it holds | the worker's copy of the main loop's measures ([`WorkerMeasures`]), followed by the notes the main loop sends ([`CopyNote`]) |
//! | what it hands back | [`BuiltRevision`]: the decoration with what its publication moves over the revision the window showed when it was asked for ([`Prepared`]: CX1-10; each changed channel's values and animation and FLIP's boxes, worked out here: J-5922), the epoch of the measures it measured with and the runs it measured by an estimate (their shapes are asked for), and a note its copy missed |
//!
//! The revision the window showed, which the job carries, is let go on the worker's thread.

use std::sync::Arc;

use koke_text::TextRequest;
use koke_ui::{Built, Combination, LayoutJob, PointerState, TextMeasure, Tree, WindowSize};

use crate::app::ui::entity::OwnedFacts;
use crate::app::ui::motion_decl::MotionDecl;
use crate::app::ui::playback::Prepared;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::measure::{CopyNote, LayoutMeasure, MeasureEpoch, WorkerMeasures};
use crate::app::ui::windows::kept::KeptSelections;

/// What one lane's decoration is built of: its tree in a combination, the pointer's nodes,
/// the window's facts and size, and the revision the window shows when it is asked for.
#[derive(Clone, Debug)]
pub(crate) struct RevisionJob {
    tree: Arc<Tree>,
    combination: Combination,
    pointer: PointerState,
    facts: OwnedFacts,
    size: WindowSize,
    shown: Option<UiSceneRevision>,
    /// The audit of the thread that made it, which counts its work wherever it runs.
    #[cfg(test)]
    audit: Option<crate::app::ui::revision::audit::Handle>,
}

/// A lane's decoration built at rest, to be installed as a revision.
#[derive(Clone, Debug)]
pub(crate) struct BuiltDecoration {
    /// The selection, layout, scene, hits and looks.
    pub(crate) built: Built,
    /// What its tree declares of motion.
    pub(crate) motion: Arc<MotionDecl>,
    /// What its publication moves over the revision the window showed when it was asked for
    /// (none: worked out where it is published).
    pub(crate) prepared: Option<Prepared>,
}

/// The most of the runs a result estimated that it hands the main loop to be asked for, and
/// the most a loop takes of all its results' (J-5878: each costs the main thread its handoff;
/// a result of the largest tree estimated about 2,000 before their shapes came): the rest are
/// estimated again by the results after the shapes of these came (inferred).
pub(crate) const MAX_ESTIMATED_RUNS: usize = 256;

/// What the worker built of a [`RevisionJob`].
#[derive(Debug)]
pub(crate) struct BuiltRevision {
    /// The decoration at rest, prepared over the revision the window showed.
    pub(crate) decoration: BuiltDecoration,
    /// The runs measured by an estimate, the first [`MAX_ESTIMATED_RUNS`] of them: their
    /// shapes are to be asked for.
    pub(crate) inexact: Vec<TextRequest>,
    /// Whether any run was measured by an estimate (so its measures may be known since).
    pub(crate) estimated: bool,
    /// The epoch of the main loop's measures it measured as.
    pub(crate) measured_at: MeasureEpoch,
    /// The worker's copy of the measures missed a note, after so many restarts: it is to be
    /// restarted.
    pub(crate) missed: Option<u32>,
    /// Whether the selection was made anew (not a kept one).
    #[cfg(test)]
    pub(crate) selected_anew: bool,
}

impl RevisionJob {
    /// The job of `tree` in `combination` with the pointer on `pointer`'s nodes, for a window
    /// of `facts` and `size` that shows `shown` (its tree's declared motion is taken when it
    /// is of the same tree; the worker's result is prepared over it).
    pub(crate) fn new(
        tree: Arc<Tree>,
        combination: Combination,
        pointer: PointerState,
        facts: OwnedFacts,
        size: WindowSize,
        shown: Option<UiSceneRevision>,
    ) -> Self {
        Self {
            tree,
            combination,
            pointer,
            facts,
            size,
            shown,
            #[cfg(test)]
            audit: crate::app::ui::revision::audit::current(),
        }
    }

    /// The decoration at rest, its texts measured by `measure`, its selection one of `kept`
    /// when one is of the inputs (else made, and kept); its publication worked out where it
    /// is published (the loop's trees).
    pub(crate) fn build(
        self,
        measure: &dyn TextMeasure,
        kept: &mut KeptSelections,
    ) -> BuiltDecoration {
        self.decoration(measure, kept, false)
    }

    /// [`Self::build`], with what its publication moves over the revision the window shows
    /// (the worker's trees).
    pub(crate) fn build_prepared(
        self,
        measure: &dyn TextMeasure,
        kept: &mut KeptSelections,
    ) -> BuiltDecoration {
        self.decoration(measure, kept, true)
    }

    fn decoration(
        self,
        measure: &dyn TextMeasure,
        kept: &mut KeptSelections,
        prepare: bool,
    ) -> BuiltDecoration {
        #[cfg(test)]
        let made = kept.made();
        let selection = kept.select(&self.tree, self.combination, &self.pointer);
        let built = koke_ui::build_from(
            &self.tree,
            selection,
            &self.facts.facts(),
            self.size,
            measure,
        );
        #[cfg(test)]
        if let Some(audit) = &self.audit {
            use crate::app::ui::revision::audit::Work;
            let anew = (kept.made() > made).then_some(Work::Selection);
            for work in anew
                .into_iter()
                .chain([Work::Layout, Work::Scene, Work::Hits])
            {
                audit.did(work, &self.tree, self.combination);
            }
        }
        let motion = match &self.shown {
            Some(shown) if Arc::ptr_eq(shown.tree_arc(), &self.tree) => Arc::clone(shown.motion()),
            _ => Arc::new(MotionDecl::of(&self.tree)),
        };
        let prepared = prepare.then(|| {
            Prepared::over(
                self.shown.as_ref(),
                &self.tree,
                self.combination,
                &built.looks,
                &built.layout,
                &motion,
            )
        });
        // Worked out on the audit's own thread, `Prepared::over` counted it.
        #[cfg(test)]
        if prepare
            && self.shown.is_some()
            && crate::app::ui::revision::audit::current().is_none()
            && let Some(audit) = &self.audit
        {
            audit.did(
                crate::app::ui::revision::audit::Work::Retarget,
                &self.tree,
                self.combination,
            );
        }
        BuiltDecoration {
            built,
            motion,
            prepared,
        }
    }
}

impl LayoutJob for RevisionJob {
    type Done = BuiltRevision;
    type Kept = KeptSelections;
    type Held = WorkerMeasures;
    type Note = CopyNote;

    fn run(self, held: &WorkerMeasures, kept: &mut KeptSelections) -> BuiltRevision {
        #[cfg(test)]
        assert!(
            !self
                .audit
                .as_ref()
                .is_some_and(crate::app::ui::revision::audit::Handle::takes_the_end),
            "the audit ends the layout worker's thread"
        );
        #[cfg(test)]
        let made = kept.made();
        let measure = LayoutMeasure::new(held.copy());
        let decoration = self.build_prepared(&measure, kept);
        let mut inexact = measure.into_inexact();
        let estimated = !inexact.is_empty();
        inexact.truncate(MAX_ESTIMATED_RUNS);
        BuiltRevision {
            decoration,
            estimated,
            inexact,
            measured_at: held.copy().epoch(),
            missed: held.missed().map(|(_, restarts)| restarts),
            #[cfg(test)]
            selected_anew: kept.made() > made,
        }
    }

    fn apply(held: &mut WorkerMeasures, note: CopyNote) {
        held.take(note);
    }
}

#[cfg(test)]
mod tests;
