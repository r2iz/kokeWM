// SPDX-License-Identifier: GPL-3.0-or-later
//! A manager's most recent successful copy of each output.
//! The renderer intersects damage since that copy with the newly requested crop.

use std::collections::HashMap;

use koke_geom::OutputFrame;

use crate::capture::ScenePoint;
use crate::input::OutputId;
use crate::output::capture::CaptureTone;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct View {
    pub(super) frame: OutputFrame,
    pub(super) cursor: bool,
    pub(super) tone: CaptureTone,
}

#[derive(Clone, Copy)]
pub(super) struct Sample {
    output: OutputId,
    view: View,
    order: u64,
}

#[derive(Default)]
pub(super) struct History {
    next: u64,
    latest: HashMap<OutputId, (Sample, ScenePoint)>,
}

impl History {
    pub(super) fn retain(&mut self, mut live: impl FnMut(OutputId) -> bool) {
        self.latest.retain(|id, _| live(*id));
    }

    pub(super) fn begin(&mut self, output: OutputId, view: View) -> (Sample, Option<ScenePoint>) {
        let previous = self
            .latest
            .get(&output)
            .filter(|(sample, _)| sample.view == view)
            .map(|(_, scene)| *scene);
        self.next += 1;
        (
            Sample {
                output,
                view,
                order: self.next,
            },
            previous,
        )
    }

    pub(super) fn delivered(&mut self, sample: Sample, scene: ScenePoint) {
        if self
            .latest
            .get(&sample.output)
            .is_some_and(|(last, _)| last.order > sample.order)
        {
            return;
        }
        self.latest.insert(sample.output, (sample, scene));
    }
}
