// SPDX-License-Identifier: GPL-3.0-or-later
//! When an output's renders start (m5a-plan T2; ADR-006 decision 9 and its M5a addenda, 1
//! and 5–9).
//!
//! The output's frame clock decides as ever that it renders, and for which target. Its
//! [`RenderStarts`] then plans the start from the estimate of the frame's cost (koke-timing's
//! `RenderEstimate` and `StartPlan`): the frame waits until the target less the estimate, so
//! that the clients' commits that come meanwhile make it, or starts at once for a reason (a
//! cold or untrusted estimate, a miss before, a heavy path new to the estimate, no headroom,
//! VRR, the prediction off). A backend asks it whenever its clock asks for a render
//! ([`RenderStarts::ask`]: the target it gives is the next flip the frame callbacks tell),
//! draws when [`RenderStarts::start`] says so (a timer at [`RenderStarts::waits_until`]
//! wakes it), and tells it what happened: the damage, the frame queued, its flip with the
//! GPU's times (the estimate's sample), what started on the output (an effect, a capture:
//! a waiting frame is drawn at once) and what changed what its frames are seen by (a
//! generation: the waiting plan goes, and a mode, a rebuild or a change of the VRR applied
//! empties the estimate).
//!
//! Frame callbacks are still answered at the flip: a later start changes when a frame is
//! drawn, not when the clients are asked for the next.

use std::time::Duration;

use koke_render::FrameTimes;
use koke_time::MonoTime;
use koke_timing::{
    CostClass, Cut, Early, FrameSample, GenerationChange, GpuSample, Grid, PathKinds, PlanEvent,
    Planned, RenderEstimate, Replan, Start, StartFacts, StartPlan,
};

use super::stats::StartRecord;

/// A timer that fires within this of a planned start is on time: the event loop's own
/// latency is not a late timer.
pub(crate) const LATE_TIMER: Duration = Duration::from_micros(500);

/// What a backend sees of an output at the end of a loop iteration, which may make a waiting
/// frame start at once (m5a-plan 4.7).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Watch {
    /// The output's last frame drew something in motion (an effect, a window animated).
    pub(crate) animating: bool,
    /// A capture rides on the output's frames.
    pub(crate) captured: bool,
}

/// How a waiting frame's plan ended other than on time.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Replanned {
    /// Its timer fired this long after its start (more than [`LATE_TIMER`]).
    Late(Duration),
    /// It was drawn ahead of its start, for this.
    Early(Early),
}

/// How a frame's start was planned (its stats line's and `debug frames`' record), and when
/// it started: its cost, the estimate's sample, counts from then (cp-m5a-4-review G1-2).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameStart {
    pub(crate) record: StartRecord,
    pub(crate) replan: Option<Replanned>,
    pub(crate) started: MonoTime,
}

/// A frame whose start came: the target it is drawn for, and how it started.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Started {
    pub(crate) target: MonoTime,
    pub(crate) start: FrameStart,
}

/// The plan of the frame the clock asks for, until it is drawn.
#[derive(Copy, Clone, Debug)]
struct Pending {
    /// The clock's target it was planned for.
    clock_target: MonoTime,
    predictive: bool,
    record: StartRecord,
    /// Something made it start at once.
    early: Option<Early>,
}

/// The frame queued last, until its flip tells its GPU time.
#[derive(Copy, Clone, Debug)]
struct Queued {
    class: CostClass,
    started: MonoTime,
    /// When it was committed: its GPU work was submitted.
    committed: MonoTime,
    cpu: Duration,
    gpu_work: bool,
}

/// What a flip told the estimate of its frame's GPU work: the frame's commit, and when its
/// work was seen complete (the GPU tests' look at what the backends tell; CP-M5b-1 H1-1).
#[cfg(all(test, feature = "gpu-tests"))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompletionTold {
    pub(crate) committed: MonoTime,
    pub(crate) seen_done: Option<MonoTime>,
}

/// The starts of one output's renders (see the module documentation).
#[derive(Debug, Default)]
pub(crate) struct RenderStarts {
    estimate: RenderEstimate,
    plan: StartPlan,
    pending: Option<Pending>,
    /// The damage since the frame queued last: the cursor's alone (`Some(true)`), or not.
    cursor_only: Option<bool>,
    /// The class of the frame queued last.
    last_class: Option<CostClass>,
    /// A frame flipped with a heavy path its window held none of: the next starts at once.
    new_kinds: bool,
    queued: Option<Queued>,
    watched: Watch,
    #[cfg(all(test, feature = "gpu-tests"))]
    told: Vec<CompletionTold>,
}

impl RenderStarts {
    /// Damage came for the next frame: the cursor's alone if `cursor`.
    pub(crate) fn damaged(&mut self, cursor: bool) {
        self.cursor_only = Some(cursor && self.cursor_only.unwrap_or(true));
    }

    /// The clock asks at `now` for a render for `clock_target`, the output's frames seen on
    /// `grid`, with the prediction on or off: its start is planned (the plan made for the
    /// same target and switch stays, unless it waits for a frame of the cursor's alone and
    /// other damage came since: [`outgrown`](Self::outgrown)). Returns the target it is
    /// planned for: the next flip.
    pub(crate) fn ask(
        &mut self,
        clock_target: MonoTime,
        now: MonoTime,
        grid: Grid,
        predictive: bool,
    ) -> MonoTime {
        if let Some(pending) = &self.pending
            && pending.clock_target == clock_target
            && pending.predictive == predictive
            && pending.record.planned.generation == self.plan.generation()
            && !self.outgrown(pending)
        {
            return pending.record.planned.target;
        }
        let class = self.next_class();
        let estimate = self.estimate.estimate(class, now);
        let facts = StartFacts {
            predictive,
            new_path_kind: self.new_kinds,
        };
        let planned = self.plan.decide(clock_target, now, grid, estimate, facts);
        self.new_kinds = false;
        self.pending = Some(Pending {
            clock_target,
            predictive,
            record: StartRecord {
                planned,
                decided: now,
                class,
                estimate: estimate.ok(),
                grid,
            },
            early: None,
        });
        planned.target
    }

    /// The clock no longer asks for a render: the waiting plan goes.
    pub(crate) fn withdrawn(&mut self) {
        self.pending = None;
    }

    /// When the waiting frame starts, if it waits at `now` for a time still to come: a start
    /// that came is the loop iteration's to draw, or, held (a present the device's order
    /// keeps, a recovery), what holds it wakes the loop; a timer at a time passed would wake
    /// it again and again.
    pub(crate) fn waits_until(&self, now: MonoTime) -> Option<MonoTime> {
        let pending = self.pending.as_ref()?;
        match pending.record.planned.start {
            Start::At(t) if pending.early.is_none() && t > now => Some(t),
            _ => None,
        }
    }

    /// The plan of the frame that starts by `now`, if one does (to order the outputs whose
    /// starts are due together: `koke_timing::draw_order`).
    pub(crate) fn due(&self, now: MonoTime) -> Option<Planned> {
        let pending = self.pending.as_ref()?;
        let due = match pending.record.planned.start {
            Start::Now(_) => true,
            Start::At(t) => pending.early.is_some() || t <= now,
        };
        due.then_some(pending.record.planned)
    }

    /// What started on the output since the last call: an effect or a capture starting
    /// makes the waiting frame start at once.
    pub(crate) fn watch(&mut self, now: Watch) {
        let early = if now.captured && !self.watched.captured {
            Some(Early::CaptureStarted)
        } else if now.animating && !self.watched.animating {
            Some(Early::EffectStarted)
        } else {
            None
        };
        self.watched = now;
        if let Some(why) = early
            && let Some(pending) = &mut self.pending
            && pending.early.is_none()
        {
            pending.early = Some(why);
        }
    }

    /// The frame that starts at `now`, taken; `None` while it waits, or while nothing is
    /// asked.
    pub(crate) fn start(&mut self, now: MonoTime) -> Option<Started> {
        let pending = self.pending?;
        let event = pending.early.map_or(PlanEvent::Timer, PlanEvent::Early);
        let replan = match self.plan.replan(&pending.record.planned, event, now) {
            Replan::Wait => return None,
            Replan::Cancel => {
                self.pending = None;
                return None;
            }
            Replan::Draw => None,
            Replan::DrawLate(late) if late > LATE_TIMER => Some(Replanned::Late(late)),
            Replan::DrawLate(_) => None,
            Replan::DrawEarly(why) => Some(Replanned::Early(why)),
        };
        self.pending = None;
        Some(Started {
            target: pending.record.planned.target,
            start: FrameStart {
                record: pending.record,
                replan,
                started: now,
            },
        })
    }

    /// A frame of `class` started at `started` ([`FrameStart::started`]: before its scene was
    /// made) was committed at `committed` and queued, with GPU work or without.
    pub(crate) fn queued(
        &mut self,
        class: CostClass,
        started: MonoTime,
        committed: MonoTime,
        gpu_work: bool,
    ) {
        self.cursor_only = None;
        self.last_class = Some(class);
        self.queued = Some(Queued {
            class,
            started,
            committed,
            cpu: committed.saturating_duration_since(started),
            gpu_work,
        });
    }

    /// The frame queued last flipped at `at`, its GPU's times read then (`None`: none could
    /// be read) and its GPU work seen complete at `seen_done` (`None`: not seen): it is the
    /// estimate's sample, its GPU's time counted from its commit to `seen_done` (the wait of
    /// its submission in the GPU's queue included, J-2201), and a miss of its target starts
    /// the next frame at once.
    pub(crate) fn flipped(
        &mut self,
        at: MonoTime,
        times: Option<FrameTimes>,
        seen_done: Option<MonoTime>,
    ) {
        self.plan.shown(at);
        let Some(queued) = self.queued.take() else {
            return;
        };
        #[cfg(all(test, feature = "gpu-tests"))]
        self.told.push(CompletionTold {
            committed: queued.committed,
            seen_done,
        });
        let (gpu, kinds) = match (queued.gpu_work, times) {
            (false, _) => (GpuSample::NoWork, PathKinds::NONE),
            (true, Some(FrameTimes::Measured(passes))) => {
                let kind = |time: Option<Duration>, kind| time.map_or(PathKinds::NONE, |_| kind);
                let path = |took: bool, kind| if took { kind } else { PathKinds::NONE };
                (
                    GpuSample::measured(queued.committed, passes.total(), seen_done),
                    kind(passes.snapshot, PathKinds::SNAPSHOT)
                        | kind(passes.layer, PathKinds::LAYER)
                        | kind(passes.mip_gen, PathKinds::MIP_GEN)
                        | kind(passes.post, PathKinds::POST)
                        | kind(passes.tone_map, PathKinds::TONE_MAP)
                        | path(passes.color.decode, PathKinds::DECODE)
                        | path(passes.color.yuv, PathKinds::YUV)
                        | path(passes.color.adapt, PathKinds::ADAPT),
                )
            }
            (true, Some(FrameTimes::Pending)) => (GpuSample::Pending, PathKinds::NONE),
            (true, Some(FrameTimes::Unknown) | None) => (GpuSample::Unknown, PathKinds::NONE),
        };
        if !self.estimate.covers(queued.class, kinds) {
            self.new_kinds = true;
        }
        self.estimate.push(FrameSample {
            class: queued.class,
            started: queued.started,
            cpu: queued.cpu,
            gpu,
            kinds,
        });
    }

    /// What the output's frames are seen by changed (`why`): the waiting plan goes, and a
    /// change of the mode, the device or the VRR applied empties the estimate.
    pub(crate) fn change(&mut self, why: GenerationChange) {
        self.plan.change(why);
        self.pending = None;
        let cut = match why {
            GenerationChange::Mode => Some(Cut::ModeChanged),
            GenerationChange::Rebuild => Some(Cut::Rebuilt),
            GenerationChange::Vrr => Some(Cut::VrrChanged),
            GenerationChange::Pause
            | GenerationChange::Resume
            | GenerationChange::Configuration => None,
        };
        if let Some(cut) = cut {
            self.estimate.cut(cut);
        }
        if why == GenerationChange::Rebuild {
            // The frame queued on the device lost has no times to tell.
            self.queued = None;
        }
    }

    /// What each flip told of its frame's GPU work, in order.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn completions_told(&self) -> &[CompletionTold] {
        &self.told
    }

    /// The output's generation now.
    #[cfg(test)]
    pub(crate) fn generation(&self) -> koke_timing::Generation {
        self.plan.generation()
    }

    /// Whether `pending` waits for the start of a frame of the cursor's alone, which other
    /// damage since made a frame of another class (a client's answer to the hover): its
    /// start, planned from the cursor's estimate, would come too late for it, and it is
    /// planned again for the same clock target (cp-m5a-4-review G1-3). A frame that starts
    /// at once (planned so, or made so by what started on the output) is drawn as it is.
    fn outgrown(&self, pending: &Pending) -> bool {
        pending.record.class == CostClass::CursorOnly
            && matches!(pending.record.planned.start, Start::At(_))
            && pending.early.is_none()
            && self.next_class() != CostClass::CursorOnly
    }

    /// The class the next frame is planned for: the cursor's alone after damage of the
    /// cursor alone, else the class of the frame queued last (a client's buffer scanned out
    /// stays so), a composite without one.
    fn next_class(&self) -> CostClass {
        match (self.cursor_only, self.last_class) {
            (Some(true), _) => CostClass::CursorOnly,
            (_, Some(CostClass::Scanout)) => CostClass::Scanout,
            _ => CostClass::Composite,
        }
    }
}

/// The class of a frame's cost: a client's buffer on the primary plane is a scanout; a frame
/// without GPU work otherwise changed its planes alone (the cursor's); else it composited.
pub(crate) fn class_of(primary_scanout: bool, gpu_work: bool) -> CostClass {
    if primary_scanout {
        CostClass::Scanout
    } else if gpu_work {
        CostClass::Composite
    } else {
        CostClass::CursorOnly
    }
}

#[cfg(test)]
mod tests;
